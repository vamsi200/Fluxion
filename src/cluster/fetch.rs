#![allow(unused)]

use crate::app::query::ResourceKey;
use crate::cluster::init::ObjectBatch;
use crate::{BATCH_LIST_LIMIT, fetch_batch, fetch_by_name, fetch_by_name_with_namespace};
use anyhow::Context;
use k8s_openapi::{
    ClusterResourceScope, NamespaceResourceScope,
    api::core::v1::Service,
    apimachinery::pkg::apis::meta::v1::{OwnerReference, Time},
    jiff::{self, Timestamp},
};
use kube::{Api, Client, api::ListParams};
use kube::{Resource, ResourceExt};
use uuid::Uuid;

use crate::{
    activity::{ResourceKind, ResourceRef},
    app::state::{AppEvent, BackendCommand, ObjectType, ResourceScope},
    cluster::search::{SearchData, Searchable},
    cluster_owner, fetch_all_namespaced, impl_has_spec,
    model::resource::*,
    namespaced_owner,
    record_cmds::KubectlCommand,
    setup::{Cluster, get_init_config},
};

use std::sync::{Arc, Mutex};

pub async fn connect_to_cluster(
    tx: &tokio::sync::mpsc::Sender<AppEvent>,
) -> anyhow::Result<Cluster> {
    let config = get_init_config()?;
    let clusters = config.clusters().await?;
    let context_name = config.config.selected_context.unwrap();

    let out = clusters
        .iter()
        .find(|&x| x.context == context_name)
        .cloned();

    if out.is_none() {
        anyhow::bail!("failed to find context");
        tx.send(AppEvent::ContextNotFound).await?;
    }

    if out
        .as_ref()
        .unwrap()
        .client
        .apiserver_version()
        .await
        .is_ok()
    {
        tx.send(AppEvent::ContextConnected).await?;
    } else {
        tx.send(AppEvent::ContextConnectionFailed(format!(
            "Failed to connect to context: {context_name}"
        )))
        .await?;
    }

    Ok(out.unwrap())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FetchType {
    Fetch,
    WithNamespaced(String),
}

// pub async fn fetch_objects(
//     fetch_type: FetchType,
//     client: Client,
//     app_event_tx: tokio::sync::mpsc::Sender<AppEvent>,
//     index_cmds_tx: tokio::sync::mpsc::Sender<AppEvent>,
//     db_tx: tokio::sync::mpsc::Sender<AppEvent>,
//     kc_tx: tokio::sync::mpsc::Sender<KubectlCommand>,
// ) -> anyhow::Result<()> {
//     match fetch_type {
//         FetchType::Fetch => {
//             let pods = Arc::new(fetch_pods(client.clone(), &kc_tx, ).await.unwrap());
//             let namespaces = Arc::new(fetch_namespaces(client.clone(), &kc_tx).await.unwrap());
//             let nodes = Arc::new(fetch_nodes(client, &kc_tx).await.unwrap());
//
//             tokio::spawn(async move {
//                 send_object!(
//                     pods,
//                     None,
//                     index_cmds_tx,
//                     app_event_tx => ObjectType::Pods,
//                     db_tx => ObjectType::Pods
//                 );
//
//                 send_object!(
//                     namespaces,
//                     None,
//                     index_cmds_tx,
//                     app_event_tx => ObjectType::Namespaces,
//                     db_tx => ObjectType::Namespaces
//                 );
//
//                 send_object!(
//                     nodes,
//                     None,
//                     index_cmds_tx,
//                     app_event_tx => ObjectType::Nodes,
//                     db_tx => ObjectType::Nodes
//                 );
//             });
//         }
//
//         FetchType::WithNamespaced(ns) => {
//             let pods = Arc::new(
//                 fetch_pods_with_namespace(client.clone(), &ns, kc_tx.clone())
//                     .await
//                     .unwrap(),
//             );
//
//             let deployments = Arc::new(
//                 fetch_deployments_with_namespace(client.clone(), &ns, kc_tx.clone())
//                     .await
//                     .unwrap(),
//             );
//
//             let service_accounts = Arc::new(
//                 fetch_services_with_namespace(client.clone(), &ns, kc_tx.clone())
//                     .await
//                     .unwrap(),
//             );
//
//             let config_maps = Arc::new(
//                 fetch_config_maps_with_namespace(client.clone(), &ns, kc_tx.clone())
//                     .await
//                     .unwrap(),
//             );
//
//             let secrets = Arc::new(
//                 fetch_secrets_with_namespace(client.clone(), &ns, kc_tx.clone())
//                     .await
//                     .unwrap(),
//             );
//
//             tokio::spawn(async move {
//                 send_object!(
//                     pods,
//                     Some(ns.clone()),
//                     index_cmds_tx ,
//                     app_event_tx => ObjectType::Pods,
//                     db_tx => ObjectType::Pods
//                 );
//
//                 send_object!(
//                     deployments,
//                     Some(ns.clone()),
//                     index_cmds_tx ,
//                     app_event_tx => ObjectType::Deployments,
//                     db_tx => ObjectType::Deployments
//                 );
//
//                 send_object!(
//                     service_accounts,
//                     Some(ns.clone()),
//                     index_cmds_tx ,
//                     app_event_tx => ObjectType::ServiceAccounts,
//                     db_tx => ObjectType::ServiceAccounts
//                 );
//
//                 send_object!(
//                     config_maps,
//                     Some(ns.clone()),
//                     index_cmds_tx ,
//                     app_event_tx => ObjectType::ConfigMaps,
//                     db_tx => ObjectType::ConfigMaps
//                 );
//
//                 send_object!(
//                     secrets,
//                     Some(ns.clone()),
//                     index_cmds_tx ,
//                     app_event_tx => ObjectType::Secrets,
//                     db_tx => ObjectType::Secrets
//                 );
//             });
//         }
//     }
//     Ok(())
// }

async fn fetch_and_send_index_object<F>(
    object: Arc<Vec<F>>,
    app_event_tx: tokio::sync::mpsc::Sender<AppEvent>,
) -> anyhow::Result<()>
where
    F: std::fmt::Debug + Searchable,
{
    let object_search_data: Vec<SearchData> = object.iter().map(|x| x.search_data()).collect();

    app_event_tx
        .send(AppEvent::SearchDataAdded(object_search_data))
        .await?;

    Ok(())
}

pub trait HasSpec {
    type Spec;
    fn spec(&self) -> Option<&Self::Spec>;
    fn spec_mut(&mut self) -> Option<&mut Self::Spec>;
}

impl_has_spec!(
    k8s_openapi::api::core::v1::Node,
    k8s_openapi::api::core::v1::NodeSpec
);

impl_has_spec!(
    k8s_openapi::api::core::v1::Pod,
    k8s_openapi::api::core::v1::PodSpec
);

impl_has_spec!(
    k8s_openapi::api::apps::v1::Deployment,
    k8s_openapi::api::apps::v1::DeploymentSpec
);

impl_has_spec!(
    k8s_openapi::api::apps::v1::StatefulSet,
    k8s_openapi::api::apps::v1::StatefulSetSpec
);

impl_has_spec!(
    k8s_openapi::api::apps::v1::DaemonSet,
    k8s_openapi::api::apps::v1::DaemonSetSpec
);

impl_has_spec!(
    required k8s_openapi::api::batch::v1::CronJob,
    k8s_openapi::api::batch::v1::CronJobSpec
);

impl_has_spec!(
    k8s_openapi::api::core::v1::Service,
    k8s_openapi::api::core::v1::ServiceSpec
);

impl_has_spec!(
    k8s_openapi::api::networking::v1::Ingress,
    k8s_openapi::api::networking::v1::IngressSpec
);

impl_has_spec!(
    k8s_openapi::api::networking::v1::NetworkPolicy,
    k8s_openapi::api::networking::v1::NetworkPolicySpec
);

impl_has_spec!(direct k8s_openapi::api::core::v1::ConfigMap);
impl_has_spec!(direct k8s_openapi::api::core::v1::Secret);
impl_has_spec!(direct k8s_openapi::api::core::v1::ServiceAccount);

impl_has_spec!(
    k8s_openapi::api::core::v1::PersistentVolume,
    k8s_openapi::api::core::v1::PersistentVolumeSpec
);

impl_has_spec!(
    k8s_openapi::api::core::v1::PersistentVolumeClaim,
    k8s_openapi::api::core::v1::PersistentVolumeClaimSpec
);

impl_has_spec!(direct k8s_openapi::api::storage::v1::StorageClass);
impl_has_spec!(direct k8s_openapi::api::rbac::v1::Role);
impl_has_spec!(direct k8s_openapi::api::rbac::v1::RoleBinding);
impl_has_spec!(direct k8s_openapi::api::rbac::v1::ClusterRole);
impl_has_spec!(direct k8s_openapi::api::rbac::v1::ClusterRoleBinding);

pub async fn fetch_nodes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Node>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::Node,
        crate::record_cmds::KubectlResource::Nodes,
        Node,
        continue_token
    )
}

type CmdSender = tokio::sync::mpsc::Sender<KubectlCommand>;

fetch_by_name!(fetch_node, fetch_nodes, Node);

pub fn convert_time(time: &Time) -> anyhow::Result<String> {
    let duration = Timestamp::now() - time.0;
    let secs = duration.total(jiff::Unit::Second)?;

    let (prefix, secs) = if secs < 0.0 {
        ("in ", -secs)
    } else {
        ("", secs)
    };

    let hours = secs / 3600.0;

    let out = if hours >= 24.0 {
        format!("{}d", (hours / 24.0).floor())
    } else if hours >= 1.0 {
        format!("{}h", hours.floor())
    } else if secs < 60.0 {
        format!("{}s", secs.floor().max(1.0))
    } else {
        format!("{}m", (secs / 60.0).floor())
    };

    Ok(format!("{prefix}{out}"))
}

pub async fn fetch_namespaces(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Namespace>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::Namespace,
        crate::record_cmds::KubectlResource::Namespaces,
        Namespace,
        continue_token
    )
}

fetch_by_name!(fetch_pod, fetch_pods, Pod);

pub async fn fetch_pods(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Pod>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::Pod,
        crate::record_cmds::KubectlResource::Pods,
        Pod,
        continue_token
    )
}

fetch_by_name_with_namespace!(fetch_pod_with_namespace, fetch_pods_with_namespace, Pod);

pub async fn fetch_pods_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Pod>> {
    fetch_all_namespaced!(
        client,
        tx,
        k8s_openapi::api::core::v1::Pod,
        crate::record_cmds::KubectlResource::Pods,
        Pod,
        namespace,
        continue_token
    )
}

pub async fn fetch_deployments_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Deployment>> {
    fetch_all_namespaced!(
        client,
        tx,
        k8s_openapi::api::apps::v1::Deployment,
        crate::record_cmds::KubectlResource::Deployments,
        Deployment,
        namespace,
        continue_token
    )
}

pub async fn fetch_services_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ServiceAccount>> {
    fetch_all_namespaced!(
        client,
        tx,
        k8s_openapi::api::core::v1::ServiceAccount,
        crate::record_cmds::KubectlResource::ServiceAccounts,
        ServiceAccount,
        namespace,
        continue_token
    )
}

pub async fn fetch_config_maps_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ConfigMap>> {
    fetch_all_namespaced!(
        client,
        tx,
        k8s_openapi::api::core::v1::ConfigMap,
        crate::record_cmds::KubectlResource::ConfigMaps,
        ConfigMap,
        namespace,
        continue_token
    )
}

pub async fn fetch_secrets_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Secret>> {
    fetch_all_namespaced!(
        client,
        tx,
        k8s_openapi::api::core::v1::Secret,
        crate::record_cmds::KubectlResource::Secrets,
        Secret,
        namespace,
        continue_token
    )
}

pub async fn fetch_deployments(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Deployment>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::apps::v1::Deployment,
        crate::record_cmds::KubectlResource::Deployments,
        Deployment,
        continue_token
    )
}

pub async fn fetch_statefulsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<StatefulSet>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::apps::v1::StatefulSet,
        crate::record_cmds::KubectlResource::StatefulSets,
        StatefulSet,
        continue_token
    )
}

pub async fn fetch_daemonsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<DaemonSet>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::apps::v1::DaemonSet,
        crate::record_cmds::KubectlResource::DaemonSets,
        DaemonSet,
        continue_token
    )
}

pub async fn fetch_cronjobs(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<CronJob>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::batch::v1::CronJob,
        crate::record_cmds::KubectlResource::CronJobs,
        CronJob,
        continue_token
    )
}

pub async fn fetch_services(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<NetworkService>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::Service,
        crate::record_cmds::KubectlResource::Services,
        NetworkService,
        continue_token
    )
}

pub async fn fetch_ingresses(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Ingress>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::networking::v1::Ingress,
        crate::record_cmds::KubectlResource::Ingresses,
        Ingress,
        continue_token
    )
}

pub async fn fetch_network_policies(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<NetworkPolicy>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        crate::record_cmds::KubectlResource::NetworkPolicies,
        NetworkPolicy,
        continue_token
    )
}

pub async fn fetch_config_maps(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ConfigMap>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::ConfigMap,
        crate::record_cmds::KubectlResource::ConfigMaps,
        ConfigMap,
        continue_token
    )
}

pub async fn fetch_secrets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Secret>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::Secret,
        crate::record_cmds::KubectlResource::Secrets,
        Secret,
        continue_token
    )
}

pub async fn fetch_service_accounts(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ServiceAccount>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::ServiceAccount,
        crate::record_cmds::KubectlResource::ServiceAccounts,
        ServiceAccount,
        continue_token
    )
}

pub async fn fetch_persistent_volumes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<PersistentVolume>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolume,
        crate::record_cmds::KubectlResource::PersistentVolumes,
        PersistentVolume,
        continue_token
    )
}

pub async fn fetch_persistent_volume_claims(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<PersistentVolumeClaim>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolumeClaim,
        crate::record_cmds::KubectlResource::PersistentVolumeClaims,
        PersistentVolumeClaim,
        continue_token
    )
}

pub async fn fetch_storage_classes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<StorageClass>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::storage::v1::StorageClass,
        crate::record_cmds::KubectlResource::StorageClasses,
        StorageClass,
        continue_token
    )
}

pub async fn fetch_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<Role>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::Role,
        crate::record_cmds::KubectlResource::Roles,
        Role,
        continue_token
    )
}

pub async fn fetch_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<RoleBinding>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::RoleBinding,
        crate::record_cmds::KubectlResource::RoleBindings,
        RoleBinding,
        continue_token
    )
}

pub async fn fetch_cluster_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ClusterRole>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRole,
        crate::record_cmds::KubectlResource::ClusterRoles,
        ClusterRole,
        continue_token
    )
}

pub async fn fetch_cluster_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ClusterRoleBinding>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRoleBinding,
        crate::record_cmds::KubectlResource::ClusterRoleBindings,
        ClusterRoleBinding,
        continue_token
    )
}

pub async fn fetch_replicasets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    continue_token: Option<&str>,
) -> anyhow::Result<ObjectBatch<ReplicaSet>> {
    fetch_batch!(
        client,
        sender,
        k8s_openapi::api::apps::v1::ReplicaSet,
        crate::record_cmds::KubectlResource::ReplicaSets,
        ReplicaSet,
        continue_token
    )
}
// Cluster-scoped: Node, Namespace, ClusterRole, PV, etc.
pub async fn fetch_cluster_obj<T>(client: Client, name: &str) -> anyhow::Result<T>
where
    T: kube::Resource<Scope = ClusterResourceScope, DynamicType = ()>
        + Clone
        + serde::de::DeserializeOwned
        + std::fmt::Debug,
{
    let api = kube::api::Api::<T>::all(client);
    Ok(api.get(name).await?)
}

// Namespaced: Pod, ConfigMap, Deployment, etc.
pub async fn fetch_ns_obj<T>(client: Client, namespace: &str, name: &str) -> anyhow::Result<T>
where
    T: kube::Resource<Scope = NamespaceResourceScope, DynamicType = ()>
        + Clone
        + serde::de::DeserializeOwned
        + std::fmt::Debug,
{
    let api = kube::api::Api::<T>::namespaced(client, namespace);
    Ok(api.get(name).await?)
}

pub fn fetch_spec<T>(spec_object: T) -> anyhow::Result<String>
where
    T: HasSpec,
    T::Spec: std::fmt::Debug,
    T::Spec: k8s_openapi::serde::Serialize,
{
    let spec = if let Some(spec) = spec_object.spec() {
        serde_yaml::to_string(&spec)?
    } else {
        String::new()
    };

    Ok(spec)
}

pub fn convert_object_info<T>(object: T) -> anyhow::Result<String>
where
    T: serde::Serialize + std::fmt::Debug,
{
    Ok(serde_yaml::to_string(&object)?)
}

#[derive(Debug, Clone)]
pub struct RelationshipKey {
    cluster_id: i64,
    source_uid: String,
    target_kind: Option<ResourceKind>,
    continue_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResourceRelationships {
    pub source_uid: String,
    pub relationships: Vec<Relationship>,
}

#[derive(Debug, Clone)]
pub struct Relationship {
    pub target_uid: String,
    pub kind: RelationKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationKind {
    Contains, // Ns -> Pod
    RunsOn,   // Pod -> Node
    Owns,     //
    OwnedBy,  // ReplicaSet -> Pod
    Selects,  // Service -> Pod
    Targets,  // Ingress -> Service
    Hosts,    // Node -> Pod
}

pub async fn fetch_resource_ownership(
    client: Client,
    resource_kind: ResourceKind,
    namespace: &str,
    resource_name: &str,
) -> anyhow::Result<Option<Vec<OwnerReference>>> {
    let owner_ref = match resource_kind {
        ResourceKind::Namespace => {
            cluster_owner!(
                client.clone(),
                namespace,
                k8s_openapi::api::core::v1::Namespace
            )
        }
        ResourceKind::ReplicaSet => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::apps::v1::ReplicaSet
            )
        }
        ResourceKind::Pod => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::core::v1::Pod
            )
        }
        ResourceKind::Node => {
            cluster_owner!(client.clone(), namespace, k8s_openapi::api::core::v1::Node)
        }
        ResourceKind::Deployment => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::apps::v1::Deployment
            )
        }
        ResourceKind::Service => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::core::v1::Pod
            )
        }
        ResourceKind::DaemonSet => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::apps::v1::DaemonSet
            )
        }
        ResourceKind::StatefulSet => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::apps::v1::StatefulSet
            )
        }
        ResourceKind::CronJob => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::batch::v1::CronJob
            )
        }
        ResourceKind::Ingress => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::networking::v1::Ingress
            )
        }
        ResourceKind::NetworkPolicy => {
            namespaced_owner!(
                client.clone(),
                namespace,
                resource_name,
                k8s_openapi::api::networking::v1::NetworkPolicy
            )
        }
        _ => panic!(),
    };

    Ok(owner_ref)
}

pub async fn collect_targets<K, T>(
    api: Api<K>,
    params: ListParams,
    relation: RelationKind,
) -> anyhow::Result<Vec<Relationship>>
where
    K: kube::Resource<DynamicType = ()> + Clone + std::fmt::Debug + serde::de::DeserializeOwned,
    T: TryFrom<K> + Into<ResourceRef>,
    T::Error: Into<anyhow::Error>,
{
    let list = api.list(&params).await?;

    let continue_token = list.metadata.continue_;

    let relationships = list
        .items
        .into_iter()
        .map(|obj| {
            Ok(Relationship {
                target_uid: obj.uid().context("Uid missing obj")?,
                kind: relation.clone(),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(relationships)
}

pub async fn collect_owned_targets<K>(
    api: Api<K>,
    owner_uid: &str,
    relation: RelationKind,
) -> anyhow::Result<Vec<Relationship>>
where
    K: kube::Resource<DynamicType = ()> + Clone + std::fmt::Debug + serde::de::DeserializeOwned,
{
    let mut params = ListParams::default();

    let list = api.list(&params).await?;

    let relationships = list
        .items
        .into_iter()
        .filter(|obj| {
            obj.meta()
                .owner_references
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|owner| owner.uid == owner_uid)
        })
        .map(|obj| {
            Ok(Relationship {
                target_uid: obj.meta().uid.clone().context("Resource missing UID")?,
                kind: relation.clone(),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(relationships)
}

pub async fn collect_pod_reference_targets(
    client: Client,
    namespace: &str,
    predicate: impl Fn(&k8s_openapi::api::core::v1::Pod) -> bool,
) -> anyhow::Result<Vec<Relationship>> {
    let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let mut targets = Vec::new();

    for pod in api.list(&ListParams::default()).await?.items {
        if predicate(&pod) {
            if let Some(uid) = pod.uid() {
                targets.push(Relationship {
                    target_uid: uid,
                    kind: RelationKind::Targets,
                });
            }
        }
    }

    Ok(targets)
}

// Pod
// Resolve all direct relationships of a particular Pod.
pub async fn fetch_pod_relationships(
    client: Client,
    source: ResourceRef,
) -> anyhow::Result<ResourceRelationships> {
    let namespace = source
        .namespace
        .as_deref()
        .context("Pod missing namespace")?;

    let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);

    let pod = api.get(&source.name).await?;

    let mut relationships = Vec::new();

    if let Some(node_name) = pod.spec.as_ref().and_then(|spec| spec.node_name.as_deref()) {
        let nodes = Api::<k8s_openapi::api::core::v1::Node>::all(api.into_client());

        let node = nodes.get(node_name).await?;

        relationships.push(Relationship {
            target_uid: node.uid().context("Uid missing node")?,
            kind: RelationKind::RunsOn,
        });
    }

    for owner in pod.metadata.owner_references.unwrap_or_default() {
        let kind = match owner.kind.as_str() {
            "ReplicaSet" => ResourceKind::ReplicaSet,
            "StatefulSet" => ResourceKind::StatefulSet,
            "DaemonSet" => ResourceKind::DaemonSet,
            // "Job" => ResourceKind::Job,
            _ => continue,
        };

        relationships.push(Relationship {
            target_uid: owner.uid,
            kind: RelationKind::OwnedBy,
        });
    }

    Ok(ResourceRelationships {
        source_uid: source.uid,
        relationships,
    })
}

// Node
pub async fn fetch_node_relationships(
    client: Client,
    source: ResourceRef,
) -> anyhow::Result<ResourceRelationships> {
    let api = Api::<k8s_openapi::api::core::v1::Pod>::all(client);

    let mut params = ListParams::default().fields(&format!("spec.nodeName={}", source.name));

    let batch = collect_targets::<_, Pod>(api, params, RelationKind::Hosts).await?;

    Ok(ResourceRelationships {
        source_uid: source.uid,
        relationships: batch,
    })
}

// Namespace
pub async fn fetch_namespace_relationships(
    client: Client,
    source: ResourceRef,
    target_kind: ResourceKind,
) -> anyhow::Result<ResourceRelationships> {
    let namespace = source.name.as_str();
    let mut params = ListParams::default();

    let batch = match target_kind {
        ResourceKind::Pod => {
            let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
            collect_targets::<_, Pod>(api, params, RelationKind::Contains).await?
        }

        ResourceKind::ReplicaSet => {
            let api = Api::<k8s_openapi::api::apps::v1::ReplicaSet>::namespaced(client, namespace);
            collect_targets::<_, ReplicaSet>(api, params, RelationKind::Contains).await?
        }

        ResourceKind::Deployment => {
            let api = Api::<k8s_openapi::api::apps::v1::Deployment>::namespaced(client, namespace);
            collect_targets::<_, Deployment>(api, params, RelationKind::Contains).await?
        }

        ResourceKind::DaemonSet => {
            let api = Api::<k8s_openapi::api::apps::v1::DaemonSet>::namespaced(client, namespace);
            collect_targets::<_, DaemonSet>(api, params, RelationKind::Contains).await?
        }

        ResourceKind::StatefulSet => {
            let api = Api::<k8s_openapi::api::apps::v1::StatefulSet>::namespaced(client, namespace);
            collect_targets::<_, StatefulSet>(api, params, RelationKind::Contains).await?
        }

        ResourceKind::CronJob => {
            let api = Api::<k8s_openapi::api::batch::v1::CronJob>::namespaced(client, namespace);
            collect_targets::<_, CronJob>(api, params, RelationKind::Contains).await?
        }

        _ => anyhow::bail!(
            "Unsupported namespace relationship target: {:?}",
            target_kind
        ),
    };

    Ok(ResourceRelationships {
        source_uid: source.uid,
        relationships: batch,
    })
}

// ReplicaSet
pub async fn fetch_replicaset_relationships(
    client: Client,
    namespace: &str,
    replicaset_name: &str,
    replicaset_uid: &str,
) -> anyhow::Result<ResourceRelationships> {
    let api = Api::<k8s_openapi::api::apps::v1::ReplicaSet>::namespaced(client.clone(), namespace);

    let replicaset = api.get(replicaset_name).await?;

    let mut relationships = replicaset
        .metadata
        .owner_references
        .unwrap_or_default()
        .into_iter()
        .map(|owner| Relationship {
            target_uid: owner.uid,
            kind: RelationKind::OwnedBy,
        })
        .collect::<Vec<_>>();

    let batch = collect_replicaset_targets(client, namespace, replicaset_uid).await?;

    relationships.extend(batch);

    Ok(ResourceRelationships {
        source_uid: replicaset_uid.to_owned(),
        relationships,
    })
}

// Collect Pods owned by the specified ReplicaSet.
pub async fn collect_replicaset_targets(
    client: Client,
    namespace: &str,
    replicaset_uid: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    collect_owned_targets(api, replicaset_uid, RelationKind::Owns).await
}

// StatefulSet

pub async fn fetch_statefulset_relationships(
    client: Client,
    namespace: &str,
    statefulset_name: &str,
    statefulset_uid: &str,
) -> anyhow::Result<ResourceRelationships> {
    let api = Api::<k8s_openapi::api::apps::v1::StatefulSet>::namespaced(client.clone(), namespace);

    let replicaset = api.get(statefulset_name).await?;

    let mut relationships = replicaset
        .metadata
        .owner_references
        .unwrap_or_default()
        .into_iter()
        .map(|owner| Relationship {
            target_uid: owner.uid,
            kind: RelationKind::OwnedBy,
        })
        .collect::<Vec<_>>();

    let batch = collect_statefulset_targets(client, namespace, statefulset_uid).await?;

    relationships.extend(batch);

    Ok(ResourceRelationships {
        source_uid: statefulset_uid.to_owned(),
        relationships,
    })
}

// Collect Pods owned by the specified StatefulSet.
pub async fn collect_statefulset_targets(
    client: Client,
    namespace: &str,
    statefulset_uid: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    collect_owned_targets(api, statefulset_uid, RelationKind::Owns).await
}

// DaemonSet

pub async fn fetch_daemonset_relationships(
    client: Client,
    namespace: &str,
    daemonset_name: &str,
    daemonset_uid: &str,
) -> anyhow::Result<ResourceRelationships> {
    let api = Api::<k8s_openapi::api::apps::v1::DaemonSet>::namespaced(client.clone(), namespace);

    let replicaset = api.get(daemonset_name).await?;

    let mut relationships = replicaset
        .metadata
        .owner_references
        .unwrap_or_default()
        .into_iter()
        .map(|owner| Relationship {
            target_uid: owner.uid,
            kind: RelationKind::OwnedBy,
        })
        .collect::<Vec<_>>();

    let batch = collect_daemonset_targets(client, namespace, daemonset_uid).await?;

    relationships.extend(batch);

    Ok(ResourceRelationships {
        source_uid: daemonset_uid.to_owned(),
        relationships,
    })
}

// Collect Pods owned by the specified DaemonSet
pub async fn collect_daemonset_targets(
    client: Client,
    daemonset_uid: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let api = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);

    collect_owned_targets(api, daemonset_uid, RelationKind::Owns).await
}

// CronJob

pub async fn fetch_cronjob_relationships(
    client: Client,
    cronjob_uid: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_cronjob_targets(client, cronjob_uid, namespace).await
}

pub async fn collect_cronjob_targets(
    client: Client,
    cronjob_uid: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let api = Api::<k8s_openapi::api::batch::v1::CronJob>::namespaced(client, namespace);
    collect_owned_targets(api, cronjob_uid, RelationKind::Owns).await
}

// Service

pub async fn fetch_network_services_relationships(
    client: Client,
    service_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_network_service_targets(client, service_name, namespace).await
}

pub async fn collect_network_service_targets(
    client: Client,
    service_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let services = Api::<Service>::namespaced(client.clone(), namespace);
    let service = services.get(service_name).await?;

    let Some(selector) = service.spec.as_ref().and_then(|s| s.selector.as_ref()) else {
        return Ok(Vec::new());
    };

    if selector.is_empty() {
        return Ok(Vec::new());
    }

    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);

    let mut targets = Vec::new();

    for pod in pods.list(&ListParams::default()).await?.items {
        let labels = pod.metadata.labels.as_ref();

        if selector
            .iter()
            .all(|(k, v)| labels.and_then(|l| l.get(k)) == Some(v))
        {
            if let Some(uid) = pod.uid() {
                targets.push(Relationship {
                    target_uid: uid,
                    kind: RelationKind::Selects,
                });
            }
        }
    }

    Ok(targets)
}

// Ingress

pub async fn fetch_ingress_relationships(
    client: Client,
    ingress_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_ingress_targets(client, ingress_name, namespace).await
}

pub async fn collect_ingress_targets(
    client: Client,
    ingress_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let ingress_api =
        Api::<k8s_openapi::api::networking::v1::Ingress>::namespaced(client.clone(), namespace);
    let service_api = Api::<Service>::namespaced(client, namespace);

    let ingress = ingress_api.get(ingress_name).await?;
    let mut names = std::collections::HashSet::new();

    if let Some(spec) = ingress.spec {
        if let Some(default_backend) = spec.default_backend {
            if let Some(service) = default_backend.service {
                names.insert(service.name);
            }
        }

        for rule in spec.rules.unwrap_or_default() {
            if let Some(http) = rule.http {
                for path in http.paths {
                    if let Some(service) = path.backend.service {
                        names.insert(service.name);
                    }
                }
            }
        }
    }

    let mut targets = Vec::new();

    for name in names {
        let Some(service) = service_api.get_opt(&name).await? else {
            continue;
        };

        if let Some(uid) = service.uid() {
            targets.push(Relationship {
                target_uid: uid,
                kind: RelationKind::Targets,
            });
        }
    }

    Ok(targets)
}

// NetworkPolicy
pub async fn fetch_network_policy_relationships(
    client: Client,
    policy_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_network_policy_targets(client, policy_name, namespace).await
}

pub async fn collect_network_policy_targets(
    client: Client,
    policy_name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let policies = Api::<k8s_openapi::api::networking::v1::NetworkPolicy>::namespaced(
        client.clone(),
        namespace,
    );
    let policy = policies.get(policy_name).await?;

    let selector = &policy
        .spec
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("NetworkPolicy has no spec"))?
        .pod_selector;

    let Some(selector) = selector else {
        anyhow::bail!("no label");
    };

    if selector
        .match_expressions
        .as_ref()
        .is_some_and(|x| !x.is_empty())
    {
        anyhow::bail!("match_expressions not implemented");
    }

    let labels = selector.match_labels.as_ref();

    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let mut targets = Vec::new();

    for pod in pods.list(&ListParams::default()).await?.items {
        let matches = labels.is_none_or(|selector_labels| {
            selector_labels
                .iter()
                .all(|(k, v)| pod.metadata.labels.as_ref().and_then(|l| l.get(k)) == Some(v))
        });

        if matches {
            if let Some(uid) = pod.uid() {
                targets.push(Relationship {
                    target_uid: uid,
                    kind: RelationKind::Selects,
                });
            }
        }
    }

    Ok(targets)
}

// ServiceAccount
pub async fn fetch_service_account_relationships(
    client: Client,
    name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_service_account_targets(client, name, namespace).await
}

pub async fn collect_service_account_targets(
    client: Client,
    name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_pod_reference_targets(client, namespace, |pod| {
        pod.spec
            .as_ref()
            .and_then(|spec| spec.service_account_name.as_deref())
            .unwrap_or("default")
            == name
    })
    .await
}

// PersistentVolumeClaim
pub async fn fetch_persistent_volume_claim_relationships(
    client: Client,
    name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_persistent_volume_claim_targets(client, name, namespace).await
}

pub async fn collect_persistent_volume_claim_targets(
    client: Client,
    name: &str,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    collect_pod_reference_targets(client, namespace, |pod| {
        pod.spec
            .as_ref()
            .and_then(|spec| spec.volumes.as_ref())
            .is_some_and(|volumes| {
                volumes.iter().any(|volume| {
                    volume
                        .persistent_volume_claim
                        .as_ref()
                        .is_some_and(|pvc| pvc.claim_name == name)
                })
            })
    })
    .await
}
