// This file should be fetching the things and make relationships

#![allow(unused)]
use crate::activity::ResourceKind;
use anyhow::Error;
use chrono::{Local, Timelike, Utc};
use k8s_openapi::{
    ClusterResourceScope, NamespaceResourceScope, Resource,
    api::{core::v1::PodCondition, networking::v1::Ingress},
    apimachinery::pkg::apis::meta::v1::Time,
    jiff::{self, Span, Timestamp, ToSpan},
    serde::{self, de::DeserializeOwned},
};
use kube::{
    Api, Client,
    api::{ApiResource, DynamicObject, ListParams},
    core::Duration,
};
use std::ops::Deref;

use crate::{
    activity::ResourceRef,
    model::{
        ClusterRoleBindings, ClusterRoles, ConfigMaps, CronJob, DaemonSet, Deployments, Ingresses,
        Namespace, NetworkPolicies, NetworkServices, Node, PersistentVolumeClaims,
        PersistentVolumes, Pod, RoleBindings, Roles, Secrets, ServiceAccounts, StatefulSet,
        StorageClasses,
    },
};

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

pub async fn fetch_node(client: Client, node: &str) -> anyhow::Result<Option<Node>> {
    let nodes = fetch_nodes(client).await?;
    Ok(nodes.iter().filter(|x| &x.name == node).next().cloned())
}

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

pub async fn fetch_deployments(client: Client) -> anyhow::Result<Vec<Deployments>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::apps::v1::Deployment,
        Deployments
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

pub async fn fetch_services(client: Client) -> anyhow::Result<Vec<NetworkServices>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::Service,
        NetworkServices
    ))
}

pub async fn fetch_ingresses(client: Client) -> anyhow::Result<Vec<Ingresses>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::networking::v1::Ingress,
        Ingresses
    ))
}

pub async fn fetch_network_policies(client: Client) -> anyhow::Result<Vec<NetworkPolicies>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        NetworkPolicies
    ))
}

pub async fn fetch_config_maps(client: Client) -> anyhow::Result<Vec<ConfigMaps>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::ConfigMap,
        ConfigMaps
    ))
}

pub async fn fetch_secrets(client: Client) -> anyhow::Result<Vec<Secrets>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::Secret,
        Secrets
    ))
}

pub async fn fetch_service_accounts(client: Client) -> anyhow::Result<Vec<ServiceAccounts>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::ServiceAccount,
        ServiceAccounts
    ))
}

pub async fn fetch_persistent_volumes(client: Client) -> anyhow::Result<Vec<PersistentVolumes>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::core::v1::PersistentVolume,
        PersistentVolumes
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

pub async fn fetch_storage_classes(client: Client) -> anyhow::Result<Vec<StorageClasses>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::storage::v1::StorageClass,
        StorageClasses
    ))
}

pub async fn fetch_roles(client: Client) -> anyhow::Result<Vec<Roles>> {
    Ok(fetch_all!(client, k8s_openapi::api::rbac::v1::Role, Roles))
}

pub async fn fetch_role_bindings(client: Client) -> anyhow::Result<Vec<RoleBindings>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::RoleBinding,
        RoleBindings
    ))
}

pub async fn fetch_cluster_roles(client: Client) -> anyhow::Result<Vec<ClusterRoles>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::ClusterRole,
        ClusterRoles
    ))
}

pub async fn fetch_cluster_role_bindings(
    client: Client,
) -> anyhow::Result<Vec<ClusterRoleBindings>> {
    Ok(fetch_all!(
        client,
        k8s_openapi::api::rbac::v1::ClusterRoleBinding,
        ClusterRoleBindings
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
pub struct Relationship {
    pub source: ResourceRef,
    pub target: ResourceRef,
    pub kind: RelationKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationKind {
    RunsOn,
    Owns,
    Selects,
    Targets,
    Hosts,
}

pub async fn fetch_node_relaionships(
    client: Client,
    node: &str,
) -> anyhow::Result<Vec<Relationship>> {
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::all(client.clone());
    let params = ListParams::default().fields(&format!("spec.nodeName={node}"));
    let node_info = fetch_node(client, node).await?;
    let node_uid = if let Some(ni) = node_info {
        ni.name
    } else {
        String::new()
    };

    let node_ref = ResourceRef {
        kind: ResourceKind::Node,
        namespace: String::new(),
        name: node.to_string(),
        uid: node_uid,
    };

    let mut relationships = Vec::new();
    for pod in pods.list(&params).await? {
        let pod_ref = ResourceRef {
            kind: ResourceKind::Pod,
            namespace: pod.metadata.namespace.clone().unwrap_or_default(),
            name: pod.metadata.name.clone().unwrap_or_default(),
            uid: pod.metadata.uid.clone().unwrap_or_default(),
        };

        relationships.push(Relationship {
            source: node_ref.clone(),
            target: pod_ref,
            kind: RelationKind::Hosts,
        });
    }

    Ok(relationships)
}

pub async fn fetch_namespace_relaionships(
    client: Client,
    namespace: &str,
) -> anyhow::Result<Vec<Relationship>> {
    todo!()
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
