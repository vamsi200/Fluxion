use crate::{
    activity::ResourceKind,
    app::{app::ResourceObject, state::ObjectType},
};
use futures::StreamExt;
use kube::{
    Api, Client,
    api::{ListParams, WatchEvent, WatchParams},
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::mpsc, task::JoinHandle};

#[derive(Debug, Clone, PartialEq)]
pub enum ResourceEvent {
    Added(ResourceObject),
    Modified(ResourceObject),
    Deleted(ResourceObject),
}

#[derive(Debug)]
pub enum WatchUpdate {
    Snapshot(ObjectType),
    Added(ObjectType),
    Modified(ObjectType),
    Request(String),
    Delete(String),
    Unavailable(String),
    Watching,
}

#[derive(Debug)]
pub struct WatchMessage {
    pub generation: u64,
    pub kind: ResourceKind,
    pub update: WatchUpdate,
}

pub const WATCH_COUNT: usize = crate::ui::collection::KINDS.len();
pub struct WatchSupervisor {
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for WatchSupervisor {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}
impl WatchSupervisor {
    pub async fn stop(mut self) {
        for task in &self.tasks {
            task.abort();
        }
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
    }
    pub fn start(client: Client, generation: u64, sender: mpsc::Sender<WatchMessage>) -> Self {
        let mut tasks = Vec::new();
        // Match the resource kinds supported by the existing SQLite writer.
        macro_rules! spawn {
            ($api: ty, $kind: ident, $variant: ident) => {
                spawn!($api, $kind, $variant, list, watch)
            };
            ($api: ty, $kind: ident, $variant: ident, $list: ident, $watch: ident) => {{
                let api = Api::<$api>::all(client.clone());
                let sender = sender.clone();
                tasks.push(tokio::spawn(async move {
                    let send = |update| {
                        sender.send(WatchMessage {
                            generation,
                            kind: ResourceKind::$kind,
                            update,
                        })
                    };

                    let mut delay = 1u64;

                    loop {
                        let result: anyhow::Result<()> = async {
                            send(WatchUpdate::Request(format!(
                                "{} {:?} (cluster-wide)",
                                stringify!($list).to_uppercase(),
                                ResourceKind::$kind
                            )))
                            .await?;
                            let mut items = Vec::new();
                            let mut continuation = None::<String>;
                            let mut list_version = None::<String>;

                            loop {
                                let mut params = ListParams::default().limit(500);
                                if let Some(token) = continuation.as_deref() {
                                    params = params.continue_token(token);
                                }

                                let list = tokio::time::timeout(
                                    Duration::from_secs(20),
                                    api.$list(&params),
                                )
                                .await??;

                                let version = list.metadata.resource_version.ok_or_else(|| {
                                    anyhow::anyhow!("LIST returned no resource version")
                                })?;

                                if let Some(first) = &list_version {
                                    anyhow::ensure!(
                                        first == &version,
                                        "Inconsistent paginated LIST version"
                                    );
                                } else {
                                    list_version = Some(version);
                                }

                                continuation =
                                    list.metadata.continue_.filter(|token| !token.is_empty());
                                for item in list.items {
                                    items.push(item.try_into()?);
                                }

                                if continuation.is_none() {
                                    break;
                                }
                            }

                            let mut rv = list_version.ok_or_else(|| {
                                anyhow::anyhow!("LIST returned no resource version")
                            })?;

                            send(WatchUpdate::Snapshot(ObjectType::$variant(Arc::new(items))))
                                .await?;

                            loop {
                                let params = WatchParams::default().timeout(60);
                                send(WatchUpdate::Request(format!(
                                    "{} {:?} (resourceVersion={})",
                                    stringify!($watch).to_uppercase(),
                                    ResourceKind::$kind,
                                    rv
                                )))
                                .await?;

                                let mut stream = tokio::time::timeout(
                                    Duration::from_secs(20),
                                    api.$watch(&params, &rv),
                                )
                                .await??
                                .boxed();
                                send(WatchUpdate::Watching).await?;

                                let started = std::time::Instant::now();

                                while let Some(event) =
                                    tokio::time::timeout(Duration::from_secs(75), stream.next())
                                        .await?
                                {
                                    match event? {
                                        WatchEvent::Added(item) => {
                                            rv =
                                                item.metadata.resource_version.clone().ok_or_else(
                                                    || {
                                                        anyhow::anyhow!(
                                                            "WATCH returned no resource version"
                                                        )
                                                    },
                                                )?;
                                            send(WatchUpdate::Added(ObjectType::$variant(
                                                Arc::new(vec![item.try_into()?]),
                                            )))
                                            .await?;
                                        }
                                        WatchEvent::Modified(item) => {
                                            rv =
                                                item.metadata.resource_version.clone().ok_or_else(
                                                    || {
                                                        anyhow::anyhow!(
                                                            "WATCH returned no resource version"
                                                        )
                                                    },
                                                )?;
                                            send(WatchUpdate::Modified(ObjectType::$variant(
                                                Arc::new(vec![item.try_into()?]),
                                            )))
                                            .await?;
                                        }
                                        WatchEvent::Deleted(item) => {
                                            rv = item.metadata.resource_version.ok_or_else(
                                                || {
                                                    anyhow::anyhow!(
                                                        "DELETE returned no resource version"
                                                    )
                                                },
                                            )?;
                                            let uid = item.metadata.uid.ok_or_else(|| {
                                                anyhow::anyhow!("DELETE returned no UID")
                                            })?;
                                            send(WatchUpdate::Delete(uid)).await?;
                                        }
                                        WatchEvent::Bookmark(bookmark) => {
                                            rv = bookmark.metadata.resource_version;
                                        }
                                        WatchEvent::Error(error) => {
                                            anyhow::bail!("WATCH error: {:?}", error)
                                        }
                                    }
                                }
                                let elapsed = started.elapsed();
                                if elapsed < Duration::from_secs(1) {
                                    anyhow::bail!("Watch closed immediately");
                                }
                                if elapsed >= Duration::from_secs(30) {
                                    delay = 1;
                                }

                                tokio::time::sleep(Duration::from_millis(250)).await;
                            }
                        }
                        .await;

                        if let Err(error) = result {
                            if send(WatchUpdate::Unavailable(error.to_string()))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        tokio::time::sleep(Duration::from_secs(delay)).await;
                        delay = (delay * 2).min(30);
                    }
                }));
            }};
        }

        spawn!(k8s_openapi::api::core::v1::Pod, Pod, Pods);
        spawn!(k8s_openapi::api::core::v1::Node, Node, Nodes);
        spawn!(k8s_openapi::api::core::v1::Namespace, Namespace, Namespaces);
        spawn!(
            k8s_openapi::api::apps::v1::Deployment,
            Deployment,
            Deployments
        );
        spawn!(k8s_openapi::api::apps::v1::DaemonSet, DaemonSet, DaemonSets);
        spawn!(
            k8s_openapi::api::apps::v1::StatefulSet,
            StatefulSet,
            StatefulSets
        );
        spawn!(k8s_openapi::api::batch::v1::CronJob, CronJob, CronJobs);
        spawn!(k8s_openapi::api::apps::v1::ReplicaSet, ReplicaSet, Extra);
        spawn!(k8s_openapi::api::batch::v1::Job, Job, Extra);
        spawn!(k8s_openapi::api::core::v1::Service, Service, Extra);
        spawn!(k8s_openapi::api::networking::v1::Ingress, Ingress, Extra);
        spawn!(
            k8s_openapi::api::networking::v1::NetworkPolicy,
            NetworkPolicy,
            Extra
        );
        spawn!(k8s_openapi::api::core::v1::ConfigMap, ConfigMap, Extra);
        spawn!(
            k8s_openapi::api::core::v1::Secret,
            Secret,
            Extra,
            list_metadata,
            watch_metadata
        );
        spawn!(
            k8s_openapi::api::core::v1::PersistentVolumeClaim,
            PersistentVolumeClaim,
            Extra
        );
        spawn!(
            k8s_openapi::api::core::v1::ServiceAccount,
            ServiceAccount,
            Extra
        );
        spawn!(
            k8s_openapi::api::core::v1::PersistentVolume,
            PersistentVolume,
            Extra
        );
        spawn!(
            k8s_openapi::api::storage::v1::StorageClass,
            StorageClass,
            Extra
        );
        spawn!(k8s_openapi::api::rbac::v1::Role, Role, Extra);
        spawn!(k8s_openapi::api::rbac::v1::RoleBinding, RoleBinding, Extra);
        spawn!(k8s_openapi::api::rbac::v1::ClusterRole, ClusterRole, Extra);
        spawn!(
            k8s_openapi::api::rbac::v1::ClusterRoleBinding,
            ClusterRoleBinding,
            Extra
        );
        Self { tasks }
    }
}
