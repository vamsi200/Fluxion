use crate::activity::{ResourceKind, ResourceRef};
use anyhow::{Context, Result, ensure};
use k8s_openapi::api::core::v1::{Event, Pod};
use kube::{
    Client,
    api::{Api, ApiResource, DynamicObject, ListParams, PostParams},
};

pub(crate) fn descriptor(kind: &ResourceKind) -> Result<ApiResource> {
    use ResourceKind::*;

    let (group, version, plural) = match kind {
        Pod => ("", "v1", "pods"),
        Node => ("", "v1", "nodes"),
        Namespace => ("", "v1", "namespaces"),
        Deployment => ("apps", "v1", "deployments"),
        StatefulSet => ("apps", "v1", "statefulsets"),
        DaemonSet => ("apps", "v1", "daemonsets"),
        CronJob => ("batch", "v1", "cronjobs"),
        Job => ("batch", "v1", "jobs"),
        ReplicaSet => ("apps", "v1", "replicasets"),
        Service => ("", "v1", "services"),
        Ingress => ("networking.k8s.io", "v1", "ingresses"),
        NetworkPolicy => ("networking.k8s.io", "v1", "networkpolicies"),
        ConfigMap => ("", "v1", "configmaps"),
        Secret => ("", "v1", "secrets"),
        PersistentVolumeClaim => ("", "v1", "persistentvolumeclaims"),
        ServiceAccount => ("", "v1", "serviceaccounts"),
        PersistentVolume => ("", "v1", "persistentvolumes"),
        StorageClass => ("storage.k8s.io", "v1", "storageclasses"),
        Role => ("rbac.authorization.k8s.io", "v1", "roles"),
        RoleBinding => ("rbac.authorization.k8s.io", "v1", "rolebindings"),
        ClusterRole => ("rbac.authorization.k8s.io", "v1", "clusterroles"),
        ClusterRoleBinding => ("rbac.authorization.k8s.io", "v1", "clusterrolebindings"),
        _ => anyhow::bail!("Unsupported resource kind"),
    };

    Ok(ApiResource {
        group: group.into(),
        version: version.into(),
        api_version: if group.is_empty() {
            version.into()
        } else {
            format!("{group}/{version}")
        },
        kind: kind.as_str().into(),
        plural: plural.into(),
    })
}

fn api(client: Client, r: &ResourceRef) -> Result<Api<DynamicObject>> {
    let ar = descriptor(&r.kind)?;

    if r.kind.is_cluster_scoped() {
        Ok(Api::all_with(client, &ar))
    } else {
        Ok(Api::namespaced_with(
            client,
            r.namespace.as_deref().context("Missing namespace")?,
            &ar,
        ))
    }
}

fn verify_identity(object: &DynamicObject, r: &ResourceRef) -> Result<()> {
    ensure!(
        object.metadata.uid.as_deref() == Some(r.uid.as_str()),
        "Resource was replaced"
    );
    ensure!(
        object.metadata.name.as_deref() == Some(r.name.as_str()),
        "Resource name changed"
    );
    ensure!(
        object.metadata.namespace == r.namespace,
        "Resource namespace changed"
    );

    Ok(())
}

pub async fn yaml(client: Client, r: &ResourceRef) -> Result<String> {
    ensure!(
        r.kind != ResourceKind::Secret,
        "Secret values are not exposed by Fluxion"
    );

    let object = api(client, r)?.get(&r.name).await?;
    verify_identity(&object, r)?;

    Ok(serde_yaml::to_string(&object)?)
}

pub async fn replace_yaml(
    client: Client,
    r: &ResourceRef,
    original: &str,
    edited: &str,
) -> Result<String> {
    ensure!(r.kind != ResourceKind::Secret, "Secret editing is disabled");

    let api = api(client, r)?;
    let baseline: DynamicObject = serde_yaml::from_str(original)?;
    let candidate: DynamicObject = serde_yaml::from_str(edited)?;

    verify_identity(&baseline, r)?;
    verify_identity(&candidate, r)?;

    let ar = descriptor(&r.kind)?;
    let ty = candidate
        .types
        .as_ref()
        .context("Missing apiVersion/kind")?;

    ensure!(
        ty.api_version == ar.api_version && ty.kind == ar.kind,
        "apiVersion/kind cannot change"
    );

    let rv = baseline
        .metadata
        .resource_version
        .as_deref()
        .context("Missing original resourceVersion")?;

    ensure!(
        candidate.metadata.resource_version.as_deref() == Some(rv),
        "Do not modify resourceVersion"
    );
    ensure!(
        candidate.data.get("status") == baseline.data.get("status"),
        "Status cannot be edited through the main resource endpoint"
    );
    ensure!(
        candidate.metadata.managed_fields == baseline.metadata.managed_fields,
        "Managed fields cannot be edited"
    );

    let current = api.get(&r.name).await?;
    verify_identity(&current, r)?;

    ensure!(
        current.metadata.resource_version.as_deref() == Some(rv),
        "Resource changed since fetch; refresh YAML before editing"
    );

    let dry_run = PostParams {
        dry_run: true,
        ..Default::default()
    };

    api.replace(&r.name, &dry_run, &candidate).await?;

    let updated = api
        .replace(&r.name, &PostParams::default(), &candidate)
        .await?;

    Ok(serde_yaml::to_string(&updated)?)
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventRow {
    pub time: String,
    pub reason: String,
    pub severity: String,
    pub message: String,
    pub count: i32,
}

pub async fn events(client: Client, r: &ResourceRef) -> Result<Vec<EventRow>> {
    let api: Api<Event> = match r.namespace.as_deref() {
        Some(ns) => Api::namespaced(client, ns),
        None => Api::all(client),
    };

    let mut result = Vec::new();
    let mut params = ListParams::default()
        .fields(&format!("involvedObject.uid={}", r.uid))
        .limit(200);

    loop {
        let list = api.list(&params).await?;

        for event in list.items {
            if event.involved_object.uid.as_deref() != Some(r.uid.as_str()) {
                continue;
            }

            let time = event
                .last_timestamp
                .as_ref()
                .or(event.metadata.creation_timestamp.as_ref())
                .map(|t| t.0.to_string())
                .unwrap_or_default();

            result.push(EventRow {
                time,
                reason: event.reason.unwrap_or_default(),
                severity: event.type_.unwrap_or_default(),
                message: event.message.unwrap_or_default(),
                count: event.count.unwrap_or(1),
            });
        }

        let Some(next) = list.metadata.continue_.filter(|s| !s.is_empty()) else {
            break;
        };

        params = params.continue_token(&next);

        if result.len() >= 1000 {
            break;
        }
    }

    result.sort_by(|a, b| b.time.cmp(&a.time));

    Ok(result)
}

struct ForwardGuard(kube::api::Portforwarder);

impl Drop for ForwardGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub async fn forward_listener(
    client: Client,
    r: ResourceRef,
    local: u16,
    remote: u16,
    errors: tokio::sync::mpsc::Sender<crate::app::state::AppEvent>,
) -> Result<(u16, tokio::task::JoinHandle<()>)> {
    use tokio::{
        net::TcpListener,
        task::JoinSet,
        time::{Duration, timeout},
    };

    ensure!(r.kind == ResourceKind::Pod, "Port forwarding supports Pods");
    ensure!(remote != 0, "Remote port must be nonzero");

    let api: Api<Pod> =
        Api::namespaced(client, r.namespace.as_deref().context("Missing namespace")?);

    let pod = timeout(Duration::from_secs(10), api.get(&r.name)).await??;

    ensure!(
        pod.metadata.uid.as_deref() == Some(r.uid.as_str()),
        "Pod was replaced"
    );

    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, local)).await?;
    let port = listener.local_addr()?.port();

    let task = tokio::spawn(async move {
        let mut connections = JoinSet::new();

        loop {
            tokio::select! {
                result = listener.accept(), if connections.len() < 16 => {
                    let (mut socket, _) = match result {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = errors.try_send(
                                crate::app::state::AppEvent::BackendError(
                                    format!("Port-forward listener failed: {e}")
                                )
                            );
                            break;
                        }
                    };

                    let api = api.clone();
                    let resource = r.clone();
                    let errors = errors.clone();

                    connections.spawn(async move {
                        let result: Result<()> = async {
                            let pod = timeout(Duration::from_secs(10), api.get(&resource.name)).await??;

                            ensure!(
                                pod.metadata.uid.as_deref() == Some(resource.uid.as_str()),
                                "Pod was replaced; stop this forward"
                            );

                            let mut forward = ForwardGuard(
                                timeout(
                                    Duration::from_secs(15),
                                    api.portforward(&resource.name, &[remote])
                                ).await??
                            );

                            let mut stream = forward
                                .0
                                .take_stream(remote)
                                .context("No port-forward stream")?;

                            let result = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;

                            drop(stream);
                            drop(forward);

                            result?;

                            Ok(())
                        }.await;

                        if let Err(e) = result {
                            let _ = errors.try_send(
                                crate::app::state::AppEvent::BackendError(
                                    format!("Port-forward connection failed: {e}")
                                )
                            );
                        }
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    });

    Ok((port, task))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickAction {
    Restart,
    Delete,
}

impl QuickAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Restart => "Restart",
            Self::Delete => "Delete",
        }
    }

    pub fn allowed(self, kind: &str) -> bool {
        match self {
            Self::Restart => matches!(kind, "Deployment" | "StatefulSet" | "DaemonSet"),
            Self::Delete => matches!(
                kind,
                "Pod"
                    | "Deployment"
                    | "StatefulSet"
                    | "DaemonSet"
                    | "ReplicaSet"
                    | "Job"
                    | "CronJob"
                    | "Service"
                    | "Ingress"
                    | "NetworkPolicy"
                    | "ConfigMap"
            ),
        }
    }
}

pub async fn quick_action(client: Client, r: &ResourceRef, action: QuickAction) -> Result<()> {
    use k8s_openapi::serde_json::json;
    use kube::api::{DeleteParams, Patch, PatchParams, Preconditions};

    ensure!(
        action.allowed(r.kind.as_str()),
        "Action is not supported for this resource kind"
    );

    let api = api(client, r)?;
    let current = api.get(&r.name).await?;

    verify_identity(&current, r)?;

    let version = r
        .resource_version
        .as_ref()
        .context("Missing observed resourceVersion")?;

    ensure!(
        current.metadata.resource_version.as_ref() == Some(version),
        "Resource changed since confirmation; reopen the action"
    );

    match action {
        QuickAction::Delete => {
            let params = DeleteParams {
                preconditions: Some(Preconditions {
                    uid: Some(r.uid.clone()),
                    resource_version: Some(version.clone()),
                }),
                ..Default::default()
            };

            api.delete(&r.name, &params).await?;
        }
        QuickAction::Restart => {
            let patch = json!({
                "metadata": {
                    "uid": r.uid,
                    "resourceVersion": version
                },
                "spec": {
                    "template": {
                        "metadata": {
                            "annotations": {
                                "kubectl.kubernetes.io/restartedAt": chrono::Utc::now().to_rfc3339()
                            }
                        }
                    }
                }
            });

            api.patch(
                &r.name,
                &PatchParams::default().dry_run(),
                &Patch::Merge(&patch),
            )
            .await?;

            api.patch(&r.name, &PatchParams::default(), &Patch::Merge(&patch))
                .await?;
        }
    }

    Ok(())
}
