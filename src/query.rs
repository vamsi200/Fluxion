// This file should be fetching the things and make relationships

#![allow(unused)]
use crate::record_cmds::KubectlResource::{self, *};
use crate::state::Msg;
use crate::{activity::ResourceKind, record_cmds::KubectlCommand};
use crate::{
    cluster_owner, fetch_all, fetch_all_namespaced, fetch_by_name, impl_has_spec, namespaced_owner,
};
use anyhow::Error;
use chrono::{DateTime, Local, Timelike, Utc};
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

use crate::activity::ResourceRef;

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
) -> anyhow::Result<Vec<crate::model::Node>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Node,
        KubectlResource::Nodes,
        crate::model::Node
    ))
}

type CmdSender = tokio::sync::mpsc::Sender<KubectlCommand>;

fetch_by_name!(fetch_node, fetch_nodes, crate::model::Node);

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

pub async fn fetch_namespaces(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Namespace>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Namespace,
        KubectlResource::Namespaces,
        crate::model::Namespace
    ))
}

fetch_by_name!(fetch_namespace, fetch_namespaces, crate::model::Namespace);

pub async fn fetch_pods(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Pod>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Pod,
        KubectlResource::Pods,
        crate::model::Pod
    ))
}

pub async fn fetch_pods_with_namespace(
    client: Client,
    namespace: &str,
) -> anyhow::Result<Vec<crate::model::Pod>> {
    //TODO: add cmd here
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let list = pods.list(&ListParams::default()).await?;

    Ok(list
        .into_iter()
        .map(|v| v.try_into())
        .collect::<anyhow::Result<Vec<crate::model::Pod>, _>>()?)
}

pub async fn fetch_deployments(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Deployment>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::Deployment,
        KubectlResource::Deployments,
        crate::model::Deployment
    ))
}

pub async fn fetch_statefulsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::StatefulSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::StatefulSet,
        KubectlResource::StatefulSets,
        crate::model::StatefulSet
    ))
}

pub async fn fetch_daemonsets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::DaemonSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::DaemonSet,
        KubectlResource::DaemonSets,
        crate::model::DaemonSet
    ))
}

pub async fn fetch_cronjobs(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::CronJob>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::batch::v1::CronJob,
        KubectlResource::CronJobs,
        crate::model::CronJob
    ))
}

pub async fn fetch_services(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::NetworkService>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Service,
        KubectlResource::Services,
        crate::model::NetworkService
    ))
}

pub async fn fetch_ingresses(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Ingress>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::networking::v1::Ingress,
        KubectlResource::Ingresses,
        crate::model::Ingress
    ))
}

pub async fn fetch_network_policies(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::NetworkPolicy>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        KubectlResource::NetworkPolicies,
        crate::model::NetworkPolicy
    ))
}

pub async fn fetch_config_maps(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::ConfigMap>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::ConfigMap,
        KubectlResource::ConfigMaps,
        crate::model::ConfigMap
    ))
}

pub async fn fetch_secrets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Secret>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::Secret,
        KubectlResource::Secrets,
        crate::model::Secret
    ))
}

pub async fn fetch_service_accounts(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::ServiceAccount>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::ServiceAccount,
        KubectlResource::ServiceAccounts,
        crate::model::ServiceAccount
    ))
}

pub async fn fetch_persistent_volumes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::PersistentVolume>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolume,
        KubectlResource::PersistentVolumes,
        crate::model::PersistentVolume
    ))
}

pub async fn fetch_persistent_volume_claims(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::PersistentVolumeClaim>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::core::v1::PersistentVolumeClaim,
        KubectlResource::PersistentVolumeClaims,
        crate::model::PersistentVolumeClaim
    ))
}

pub async fn fetch_storage_classes(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::StorageClass>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::storage::v1::StorageClass,
        KubectlResource::StorageClasses,
        crate::model::StorageClass
    ))
}

pub async fn fetch_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::Role>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::Role,
        KubectlResource::Roles,
        crate::model::Role
    ))
}

pub async fn fetch_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::RoleBinding>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::RoleBinding,
        KubectlResource::RoleBindings,
        crate::model::RoleBinding
    ))
}

pub async fn fetch_cluster_roles(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::ClusterRole>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRole,
        KubectlResource::ClusterRoles,
        crate::model::ClusterRole
    ))
}

pub async fn fetch_cluster_role_bindings(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::ClusterRoleBinding>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::rbac::v1::ClusterRoleBinding,
        KubectlResource::ClusterRoleBindings,
        crate::model::ClusterRoleBinding
    ))
}

pub async fn fetch_replicasets(
    client: Client,
    sender: &tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<Vec<crate::model::ReplicaSet>> {
    Ok(fetch_all!(
        client,
        sender,
        k8s_openapi::api::apps::v1::ReplicaSet,
        KubectlResource::ReplicaSets,
        crate::model::ReplicaSet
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
        uid: node_uid,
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
        crate::model::ReplicaSet,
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
