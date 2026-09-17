// This file should be fetching the things and make relationships

#![allow(unused)]
use crate::activity::ResourceKind;
use anyhow::Error;
use chrono::{Local, Timelike, Utc};
use k8s_openapi::{
    ClusterResourceScope, NamespaceResourceScope, Resource,
    api::{core::v1::PodCondition, networking::v1::Ingress},
    apimachinery::pkg::apis::meta::v1::{OwnerReference, Time},
    jiff::{self, Span, Timestamp, ToSpan},
    serde::{self, de::DeserializeOwned},
};
use kube::{
    Api, Client,
    api::{ApiResource, DynamicObject, ListParams},
    core::Duration,
};
use std::ops::Deref;

use crate::{activity::ResourceRef, model::*};

#[macro_export]
macro_rules! fetch_all {
    ($client:expr, $k8s:ty, $out:ty) => {{
        let api = kube::Api::<$k8s>::all($client);
        let list = api.list(&kube::api::ListParams::default()).await?;
        list.into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?
    }};
}

#[macro_export]
macro_rules! fetch_all_namespaced {
    ($client:expr, $k8s:ty, $out:ty, $ns:expr) => {{
        let api = kube::Api::<$k8s>::namespaced($client, $ns);
        let list = api.list(&kube::api::ListParams::default()).await?;
        list.into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?
    }};
}

#[macro_export]
macro_rules! fetch_names {
    ($client:expr, $ty:ty, $ns:expr) => {{
        let items: Vec<$ty> = $crate::fetch_all_namespaced!($client, $ty, $ty, $ns);
        Ok::<Vec<String>, anyhow::Error>(items.into_iter().map(|x| x.name_any()).collect())
    }};
}

pub trait HasSpec {
    type Spec;
    fn spec(&self) -> Option<&Self::Spec>;
    fn spec_mut(&mut self) -> Option<&mut Self::Spec>;
}

macro_rules! impl_has_spec {
    ($ty:ty, $spec:ty) => {
        impl HasSpec for $ty {
            type Spec = $spec;
            fn spec(&self) -> Option<&Self::Spec> {
                self.spec.as_ref()
            }
            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                self.spec.as_mut()
            }
        }
    };
    (required $ty:ty, $spec:ty) => {
        impl HasSpec for $ty {
            type Spec = $spec;
            fn spec(&self) -> Option<&Self::Spec> {
                Some(&self.spec)
            }
            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                Some(&mut self.spec)
            }
        }
    };

    (direct $ty:ty) => {
        impl HasSpec for $ty {
            type Spec = Self;

            fn spec(&self) -> Option<&Self::Spec> {
                Some(self)
            }

            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                Some(self)
            }
        }
    };
}

macro_rules! fetch_by_name {
    ($fn_name:ident, $fetch_fn:ident, $type:ty) => {
        pub async fn $fn_name(client: Client, node: &str) -> anyhow::Result<Option<$type>> {
            let nodes = $fetch_fn(client).await?;
            Ok(nodes.iter().find(|x| &x.name == node).cloned())
        }
    };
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

pub async fn fetch_nodes(client: Client) -> anyhow::Result<Vec<Node>> {
    Ok(fetch_all!(client, k8s_openapi::api::core::v1::Node, Node))
}

fetch_by_name!(fetch_node, fetch_nodes, Node);

pub fn convert_time(time: Time) -> anyhow::Result<String> {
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

pub async fn fetch_namespaces(client: Client) -> anyhow::Result<Vec<Namespace>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::Namespace,
        Namespace
    ))
}

fetch_by_name!(fetch_namespace, fetch_namespaces, Namespace);

pub async fn fetch_pods(client: Client) -> anyhow::Result<Vec<Pod>> {
    Ok(fetch_all!(client, k8s_openapi::api::core::v1::Pod, Pod))
}

pub async fn fetch_pods_with_namespace(
    client: Client,
    namespace: &str,
) -> anyhow::Result<Vec<Pod>> {
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let list = pods.list(&ListParams::default()).await?;

    Ok(list
        .into_iter()
        .map(|v| v.try_into())
        .collect::<anyhow::Result<Vec<Pod>, _>>()?)
}

pub async fn fetch_deployments(client: Client) -> anyhow::Result<Vec<Deployment>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::apps::v1::Deployment,
        Deployment
    ))
}

pub async fn fetch_statefulsets(client: Client) -> anyhow::Result<Vec<StatefulSet>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::apps::v1::StatefulSet,
        StatefulSet
    ))
}

pub async fn fetch_daemonsets(client: Client) -> anyhow::Result<Vec<DaemonSet>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::apps::v1::DaemonSet,
        DaemonSet
    ))
}

pub async fn fetch_cronjobs(client: Client) -> anyhow::Result<Vec<CronJob>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::batch::v1::CronJob,
        CronJob
    ))
}

pub async fn fetch_services(client: Client) -> anyhow::Result<Vec<NetworkService>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::Service,
        NetworkService
    ))
}

pub async fn fetch_ingresses(client: Client) -> anyhow::Result<Vec<Ingress>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::networking::v1::Ingress,
        Ingress
    ))
}

pub async fn fetch_network_policies(client: Client) -> anyhow::Result<Vec<NetworkPolicy>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        NetworkPolicy
    ))
}

pub async fn fetch_config_maps(client: Client) -> anyhow::Result<Vec<ConfigMap>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::ConfigMap,
        ConfigMap
    ))
}

pub async fn fetch_secrets(client: Client) -> anyhow::Result<Vec<Secret>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::Secret,
        Secret
    ))
}

pub async fn fetch_service_accounts(client: Client) -> anyhow::Result<Vec<ServiceAccount>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::ServiceAccount,
        ServiceAccount
    ))
}

pub async fn fetch_persistent_volumes(client: Client) -> anyhow::Result<Vec<PersistentVolume>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::PersistentVolume,
        PersistentVolume
    ))
}

pub async fn fetch_persistent_volume_claims(
    client: Client,
) -> anyhow::Result<Vec<PersistentVolumeClaims>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::PersistentVolumeClaim,
        PersistentVolumeClaims
    ))
}

pub async fn fetch_storage_classes(client: Client) -> anyhow::Result<Vec<StorageClass>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::storage::v1::StorageClass,
        StorageClass
    ))
}

pub async fn fetch_roles(client: Client) -> anyhow::Result<Vec<Role>> {
    Ok(fetch_all!(client, k8s_openapi::api::rbac::v1::Role, Role))
}

pub async fn fetch_role_bindings(client: Client) -> anyhow::Result<Vec<RoleBindings>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::RoleBinding,
        RoleBindings
    ))
}

pub async fn fetch_cluster_roles(client: Client) -> anyhow::Result<Vec<ClusterRole>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::ClusterRole,
        ClusterRole
    ))
}

pub async fn fetch_cluster_role_bindings(
    client: Client,
) -> anyhow::Result<Vec<ClusterRoleBinding>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::ClusterRoleBinding,
        ClusterRoleBinding
    ))
}

pub async fn fetch_replicasets(client: Client) -> anyhow::Result<Vec<ReplicaSet>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::apps::v1::ReplicaSet,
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
            uid: pod.metadata.uid.unwrap_or_default(),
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
    node: &str,
) -> anyhow::Result<ResourceRelationships> {
    let node_uid = fetch_node(client.clone(), node)
        .await?
        .map(|n| n.name)
        .unwrap_or_default();

    let source_ref = ResourceRef {
        kind: ResourceKind::Node,
        namespace: None,
        name: node.to_string(),
        uid: node_uid,
    };

    let mut relationships = Vec::new();
    collect_pod_relationships(client, &format!("spec.nodeName={node}"), &mut relationships).await?;

    Ok(ResourceRelationships {
        source: source_ref,
        relationships,
    })
}

macro_rules! cluster_owner {
    ($client:expr, $ns:expr, $type:ty) => {{
        fetch_cluster_obj::<$type>($client, $ns.unwrap())
            .await?
            .metadata
            .owner_references
    }};
}

macro_rules! namespaced_owner {
    ($client:expr, $ns:expr, $name:expr, $type:ty) => {{
        fetch_ns_obj::<$type>($client, $ns.unwrap(), $name)
            .await?
            .metadata
            .owner_references
    }};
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
    namespace: &str,
) -> anyhow::Result<ResourceRelationships> {
    let ns_uid = fetch_namespace(client.clone(), namespace)
        .await?
        .map(|n| n.uid)
        .unwrap_or_default();

    let source_ref = ResourceRef {
        kind: ResourceKind::Namespace,
        namespace: None,
        name: namespace.to_string(),
        uid: ns_uid,
    };
    let pods = fetch_pods_with_namespace(client.clone(), namespace).await?;

    let mut relationships = Vec::new();
    for pod in pods {
        let pod_ref = ResourceRef {
            kind: ResourceKind::Pod,
            namespace: Some(namespace.to_string()),
            name: pod.name,
            uid: pod.uid,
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
        namespace
    );

    for rs in replica_sets {
        let replicaset_ref = ResourceRef {
            kind: ResourceKind::ReplicaSet,
            namespace: Some(namespace.to_string()),
            name: rs.name,
            uid: rs.uid,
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
