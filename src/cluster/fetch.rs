#![allow(unused)]

use k8s_openapi::{
    ClusterResourceScope, NamespaceResourceScope,
    api::core::v1::Service,
    apimachinery::pkg::apis::meta::v1::{OwnerReference, Time},
    jiff::{self, Timestamp},
};
use kube::{Api, Client, api::ListParams};
use uuid::Uuid;

use crate::{
    activity::{ResourceKind, ResourceRef},
    app::state::{AppEvent, BackendCommand, IndexObjectType, ObjectType, ResourceScope},
    cluster::search::{SearchData, Searchable},
    cluster_owner, fetch_all, fetch_all_namespaced, fetch_by_name, impl_has_spec,
    model::resource::*,
    namespaced_owner,
    record_cmds::KubectlCommand,
    send_object,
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

pub async fn fetch_objects(
    fetch_type: FetchType,
    client: Client,
    app_event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    index_cmds_tx: tokio::sync::mpsc::Sender<AppEvent>,
    db_tx: tokio::sync::mpsc::Sender<AppEvent>,
    kc_tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<()> {
    match fetch_type {
        FetchType::Fetch => {
            let pods = Arc::new(fetch_pods(client.clone(), &kc_tx).await.unwrap());
            let namespaces = Arc::new(fetch_namespaces(client.clone(), &kc_tx).await.unwrap());
            let nodes = Arc::new(fetch_nodes(client, &kc_tx).await.unwrap());

            tokio::spawn(async move {
                send_object!(
                    pods,
                    None,
                    index_cmds_tx => IndexObjectType::Pods,
                    app_event_tx => ObjectType::Pods,
                    db_tx => ObjectType::Pods
                );

                send_object!(
                    namespaces,
                    None,
                    index_cmds_tx => IndexObjectType::Namespaces,
                    app_event_tx => ObjectType::Namespaces,
                    db_tx => ObjectType::Namespaces
                );

                send_object!(
                    nodes,
                    None,
                    index_cmds_tx => IndexObjectType::Nodes,
                    app_event_tx => ObjectType::Nodes,
                    db_tx => ObjectType::Nodes
                );
            });
        }

        FetchType::WithNamespaced(ns) => {
            let pods = Arc::new(
                fetch_pods_with_namespace(client.clone(), &ns, kc_tx.clone())
                    .await
                    .unwrap(),
            );

            let deployments = Arc::new(
                fetch_deployments_with_namespace(client.clone(), &ns, kc_tx.clone())
                    .await
                    .unwrap(),
            );

            let service_accounts = Arc::new(
                fetch_services_with_namespace(client.clone(), &ns, kc_tx.clone())
                    .await
                    .unwrap(),
            );

            let config_maps = Arc::new(
                fetch_config_maps_with_namespace(client.clone(), &ns, kc_tx.clone())
                    .await
                    .unwrap(),
            );

            let secrets = Arc::new(
                fetch_secrets_with_namespace(client.clone(), &ns, kc_tx.clone())
                    .await
                    .unwrap(),
            );

            tokio::spawn(async move {
                send_object!(
                    pods,
                    Some(ns.clone()),
                    index_cmds_tx => IndexObjectType::Pods,
                    app_event_tx => ObjectType::Pods,
                    db_tx => ObjectType::Pods
                );

                send_object!(
                    deployments,
                    Some(ns.clone()),
                    index_cmds_tx => IndexObjectType::Deployments,
                    app_event_tx => ObjectType::Deployments,
                    db_tx => ObjectType::Deployments
                );

                send_object!(
                    service_accounts,
                    Some(ns.clone()),
                    index_cmds_tx => IndexObjectType::ServiceAccounts,
                    app_event_tx => ObjectType::ServiceAccounts,
                    db_tx => ObjectType::ServiceAccounts
                );

                send_object!(
                    config_maps,
                    Some(ns.clone()),
                    index_cmds_tx => IndexObjectType::ConfigMaps,
                    app_event_tx => ObjectType::ConfigMaps,
                    db_tx => ObjectType::ConfigMaps
                );

                send_object!(
                    secrets,
                    Some(ns.clone()),
                    index_cmds_tx => IndexObjectType::Secrets,
                    app_event_tx => ObjectType::Secrets,
                    db_tx => ObjectType::Secrets
                );
            });
        }
    }
    Ok(())
}

async fn fetch_and_send_index_object<F>(
    object: Arc<Vec<F>>,
    app_event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    object_type: impl Fn(Vec<SearchData>) -> IndexObjectType,
) -> anyhow::Result<()>
where
    F: std::fmt::Debug + Searchable,
{
    let object_search_data: Vec<SearchData> = object.iter().map(|x| x.search_data()).collect();

    app_event_tx
        .send(AppEvent::IndexObject(object_type(object_search_data)))
        .await?;

    Ok(())
}

async fn fetch_and_send<F>(
    object: Arc<Vec<F>>,
    app_event_tx: tokio::sync::mpsc::Sender<AppEvent>,
    namespace: Option<String>,
    object_type: impl Fn(Arc<Vec<F>>) -> ObjectType,
) -> anyhow::Result<()>
where
    F: std::fmt::Debug,
{
    let scope = match namespace {
        Some(ns) => ResourceScope::Namespace(ns),
        None => ResourceScope::Cluster,
    };

    app_event_tx
        .send(AppEvent::ObjectLoaded {
            scope,
            object: object_type(object),
        })
        .await?;

    Ok(())
}

pub async fn load_objects_with_ns(
    namespace: String,
    client: Client,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    sender: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<()> {
    // let (pods, deployments, services, config_maps, secrets) = tokio::join!(
    //     fetch_and_send(
    //         fetch_pods_with_namespace(client.clone(), &namespace, sender.clone(),),
    //         &tx,
    //         Some(namespace.clone()),
    //         ObjectType::Pods,
    //     ),
    //     fetch_and_send(
    //         fetch_deployments_with_namespace(client.clone(), &namespace, sender.clone(),),
    //         &tx,
    //         Some(namespace.clone()),
    //         ObjectType::Deployments,
    //     ),
    //     fetch_and_send(
    //         fetch_services_with_namespace(client.clone(), &namespace, sender.clone(),),
    //         &tx,
    //         Some(namespace.clone()),
    //         ObjectType::ServiceAccounts,
    //     ),
    //     fetch_and_send(
    //         fetch_config_maps_with_namespace(client.clone(), &namespace, sender.clone(),),
    //         &tx,
    //         Some(namespace.clone()),
    //         ObjectType::ConfigMaps,
    //     ),
    //     fetch_and_send(
    //         fetch_secrets_with_namespace(client.clone(), &namespace, sender,),
    //         &tx,
    //         Some(namespace.clone()),
    //         ObjectType::Secrets,
    //     ),
    // );
    //
    // pods?;
    // deployments?;
    // services?;
    // config_maps?;
    // secrets?;

    Ok(())
}

pub fn load_resources(
    client: Client,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    producer: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<()> {
    tokio::task::spawn(async move {
        // let (nodes, pods, deployments, namespaces, _, services, config_maps, secrets) = tokio::join!(
        //     fetch_and_send(
        //         fetch_nodes(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::Nodes,
        //     ),
        //     fetch_and_send(
        //         fetch_pods(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::Pods,
        //     ),
        //     fetch_and_send(
        //         fetch_deployments(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::Deployments,
        //     ),
        //     fetch_and_send(
        //         fetch_namespaces(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::Namespaces,
        //     ),
        //     fetch_and_send(
        //         fetch_deployments(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::Deployments,
        //     ),
        //     fetch_and_send(
        //         fetch_service_accounts(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::ServiceAccounts,
        //     ),
        //     fetch_and_send(
        //         fetch_config_maps(client.clone(), &producer),
        //         &tx,
        //         None,
        //         ObjectType::ConfigMaps,
        //     ),
        //     fetch_and_send(
        //         fetch_secrets(client, &producer),
        //         &tx,
        //         None,
        //         ObjectType::Secrets,
        //     ),
        // );
        //
        // if let Err(e) = nodes {
        //     eprintln!("Failed to load nodes: {e}");
        // }
        //
        // if let Err(e) = pods {
        //     eprintln!("Failed to load pods: {e}");
        // }
        //
        // if let Err(e) = deployments {
        //     eprintln!("Failed to load deployments: {e}");
        // }
        //
        // if let Err(e) = namespaces {
        //     eprintln!("Failed to load namespaces: {e}");
        // }
        //
        // if let Err(e) = services {
        //     eprintln!("Failed to load services: {e}");
        // }
        //
        // if let Err(e) = config_maps {
        //     eprintln!("Failed to load config maps: {e}");
        // }
        //
        // if let Err(e) = secrets {
        //     eprintln!("Failed to load secrets: {e}");
        // }
    });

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
) -> anyhow::Result<Vec<Node>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Node,
        crate::record_cmds::KubectlResource::Nodes,
        Node
    ))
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
) -> anyhow::Result<Vec<Namespace>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Namespace,
        crate::record_cmds::KubectlResource::Namespaces,
        Namespace
    ))
}

fetch_by_name!(fetch_namespace, fetch_namespaces, Namespace);

pub async fn fetch_pods(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Pod>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Pod,
        crate::record_cmds::KubectlResource::Pods,
        Pod
    ))
}

pub async fn fetch_pods_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Pod>> {
    Ok(fetch_all_namespaced!(
        client,
        k8s_openapi::api::core::v1::Pod,
        Pod,
        tx,
        crate::record_cmds::KubectlResource::Pods,
        namespace
    ))
}

pub async fn fetch_deployments_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Deployment>> {
    Ok(fetch_all_namespaced!(
        client,
        k8s_openapi::api::apps::v1::Deployment,
        Deployment,
        tx,
        crate::record_cmds::KubectlResource::Deployments,
        namespace
    ))
}

pub async fn fetch_services_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ServiceAccount>> {
    Ok(fetch_all_namespaced!(
        client,
        k8s_openapi::api::core::v1::ServiceAccount,
        ServiceAccount,
        tx,
        crate::record_cmds::KubectlResource::ServiceAccounts,
        namespace
    ))
}

pub async fn fetch_config_maps_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ConfigMap>> {
    Ok(fetch_all_namespaced!(
        client,
        k8s_openapi::api::core::v1::ConfigMap,
        ConfigMap,
        tx,
        crate::record_cmds::KubectlResource::ConfigMaps,
        namespace
    ))
}

pub async fn fetch_secrets_with_namespace(
    client: Client,
    namespace: &str,
    tx: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Secret>> {
    Ok(fetch_all_namespaced!(
        client,
        k8s_openapi::api::core::v1::Secret,
        Secret,
        tx,
        crate::record_cmds::KubectlResource::Secrets,
        namespace
    ))
}

pub async fn fetch_deployments(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Deployment>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::Deployment,
        crate::record_cmds::KubectlResource::Deployments,
        Deployment
    ))
}

pub async fn fetch_statefulsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<StatefulSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::StatefulSet,
        crate::record_cmds::KubectlResource::StatefulSets,
        StatefulSet
    ))
}

pub async fn fetch_daemonsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<DaemonSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::DaemonSet,
        crate::record_cmds::KubectlResource::DaemonSets,
        DaemonSet
    ))
}

pub async fn fetch_cronjobs(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<CronJob>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::batch::v1::CronJob,
        crate::record_cmds::KubectlResource::CronJobs,
        CronJob
    ))
}

pub async fn fetch_services(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<NetworkService>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Service,
        crate::record_cmds::KubectlResource::Services,
        NetworkService
    ))
}

pub async fn fetch_ingresses(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Ingress>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::networking::v1::Ingress,
        crate::record_cmds::KubectlResource::Ingresses,
        Ingress
    ))
}

pub async fn fetch_network_policies(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<NetworkPolicy>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        crate::record_cmds::KubectlResource::NetworkPolicies,
        NetworkPolicy
    ))
}

pub async fn fetch_config_maps(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ConfigMap>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::ConfigMap,
        crate::record_cmds::KubectlResource::ConfigMaps,
        ConfigMap
    ))
}

pub async fn fetch_secrets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Secret>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Secret,
        crate::record_cmds::KubectlResource::Secrets,
        Secret
    ))
}

pub async fn fetch_service_accounts(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ServiceAccount>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::ServiceAccount,
        crate::record_cmds::KubectlResource::ServiceAccounts,
        ServiceAccount
    ))
}

pub async fn fetch_persistent_volumes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<PersistentVolume>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolume,
        crate::record_cmds::KubectlResource::PersistentVolumes,
        PersistentVolume
    ))
}

pub async fn fetch_persistent_volume_claims(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<PersistentVolumeClaim>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolumeClaim,
        crate::record_cmds::KubectlResource::PersistentVolumeClaims,
        PersistentVolumeClaim
    ))
}

pub async fn fetch_storage_classes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<StorageClass>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::storage::v1::StorageClass,
        crate::record_cmds::KubectlResource::StorageClasses,
        StorageClass
    ))
}

pub async fn fetch_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<Role>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::Role,
        crate::record_cmds::KubectlResource::Roles,
        Role
    ))
}

pub async fn fetch_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<RoleBinding>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::RoleBinding,
        crate::record_cmds::KubectlResource::RoleBindings,
        RoleBinding
    ))
}

pub async fn fetch_cluster_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ClusterRole>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRole,
        crate::record_cmds::KubectlResource::ClusterRoles,
        ClusterRole
    ))
}

pub async fn fetch_cluster_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ClusterRoleBinding>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRoleBinding,
        crate::record_cmds::KubectlResource::ClusterRoleBindings,
        ClusterRoleBinding
    ))
}

pub async fn fetch_replicasets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<ReplicaSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::ReplicaSet,
        crate::record_cmds::KubectlResource::ReplicaSets,
        ReplicaSet
    ))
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
pub struct ResourceRelationships {
    pub source: ResourceRef,
    pub relationships: Vec<Relationship>,
}

#[derive(Debug, Clone)]
pub struct Relationship {
    pub target: ResourceRef,
    pub kind: RelationKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationKind {
    Contains,
    RunsOn,
    Owns,
    Selects,
    Targets,
    Hosts,
}

async fn collect_pod_relationships(
    client: Client,
    field_selector: &str,
    r_vec: &mut Vec<Relationship>,
) -> anyhow::Result<()> {
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::all(client);
    let params = ListParams::default().fields(field_selector);

    for pod in pods.list(&params).await? {
        let pod_ref = ResourceRef {
            kind: ResourceKind::Pod,
            namespace: pod.metadata.namespace,
            name: pod.metadata.name.unwrap_or_default(),
            uid: Uuid::try_parse(&pod.metadata.uid.unwrap_or_default())?,
        };

        r_vec.push(Relationship {
            target: pod_ref,
            kind: RelationKind::Hosts,
        });
    }

    Ok(())
}

pub async fn fetch_node_relaionships(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    node: &str,
) -> anyhow::Result<ResourceRelationships> {
    let node_uid = fetch_node(client.clone(), sender.clone(), node)
        .await?
        .map(|n| n.name)
        .unwrap_or_default();

    let source_ref = ResourceRef {
        kind: ResourceKind::Node,
        namespace: None,
        name: node.to_string(),
        uid: Uuid::try_parse(&node_uid)?,
    };

    let mut relationships = Vec::new();
    collect_pod_relationships(client, &format!("spec.nodeName={node}"), &mut relationships).await?;

    Ok(ResourceRelationships {
        source: source_ref,
        relationships,
    })
}

pub async fn fetch_resource_ownership(
    client: Client,
    resource_kind: ResourceKind,
    namespace: Option<&str>, // should I just make it &str?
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

pub async fn fetch_namespace_relaionships(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
    namespace: &str,
) -> anyhow::Result<ResourceRelationships> {
    let ns_uid = fetch_namespace(client.clone(), sender.clone(), namespace)
        .await?
        .map(|n| n.uid)
        .unwrap_or_default();

    let source_ref = ResourceRef {
        kind: ResourceKind::Namespace,
        namespace: None,
        name: namespace.to_string(),
        uid: Uuid::try_parse(&ns_uid)?,
    };
    let pods = fetch_pods_with_namespace(client.clone(), namespace, sender.clone()).await?;

    let mut relationships = Vec::new();
    for pod in pods {
        let pod_ref = ResourceRef {
            kind: ResourceKind::Pod,
            namespace: Some(namespace.to_string()),
            name: pod.name,
            uid: Uuid::try_parse(&pod.uid)?,
        };
        relationships.push(Relationship {
            target: pod_ref,
            kind: RelationKind::Contains,
        });
    }

    let replica_sets = fetch_all_namespaced!(
        client,
        k8s_openapi::api::apps::v1::ReplicaSet,
        ReplicaSet,
        sender,
        crate::record_cmds::KubectlResource::ReplicaSets,
        namespace
    );

    for rs in replica_sets {
        let replicaset_ref = ResourceRef {
            kind: ResourceKind::ReplicaSet,
            namespace: Some(namespace.to_string()),
            name: rs.name,
            uid: Uuid::try_parse(&rs.uid)?,
        };
        relationships.push(Relationship {
            target: replicaset_ref,
            kind: RelationKind::Contains,
        });
    }

    Ok(ResourceRelationships {
        source: source_ref,
        relationships,
    })
}

pub async fn fetch_pod_relaionships(
    client: Client,
    pod: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_statefulset_relaionships(
    client: Client,
    statefulset: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_daemonset_relaionships(
    client: Client,
    daemonset: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}
pub async fn fetch_cronjob_relaionships(
    client: Client,
    cronjob: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}
pub async fn fetch_network_services_relaionships(
    client: Client,
    network_service: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_ingress_relaionships(
    client: Client,
    ingress: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}
pub async fn fetch_network_policy_relaionships(
    client: Client,
    network_policy: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}
pub async fn fetch_config_map_relaionships(
    client: Client,
    config_map: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_secret_relaionships(
    client: Client,
    secret: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_service_account_relaionships(
    client: Client,
    service_account: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_persistent_volume_relaionships(
    client: Client,
    persistent_volume: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_persistent_volume_claim_relaionships(
    client: Client,
    persistent_volume_claim: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_storage_class_relaionships(
    client: Client,
    storage_class: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_role_relaionships(
    client: Client,
    role: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_role_binding_relaionships(
    client: Client,
    role_bindings: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_cluster_role_relaionships(
    client: Client,
    cluster_role: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}

pub async fn fetch_cluster_role_binding_relaionships(
    client: Client,
    cluster_role_binding: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
}
