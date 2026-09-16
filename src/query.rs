// This file should be fetching the things and make relationships

#![allow(unused)]
use anyhow::Error;
use chrono::{Local, Timelike, Utc};
use k8s_openapi::{
    Resource,
    api::{core::v1::PodCondition, networking::v1::Ingress},
    apimachinery::pkg::apis::meta::v1::Time,
    jiff::{self, Span, Timestamp, ToSpan},
    serde::de::DeserializeOwned,
};
use kube::{Api, Client, api::ListParams, core::Duration};

use crate::model::{
    ClusterRoleBindings, ClusterRoles, ConfigMaps, CronJob, DaemonSet, Deployments, Ingresses,
    Namespace, NetworkPolicies, NetworkServices, Node, PersistentVolumeClaims, PersistentVolumes,
    Pod, RoleBindings, Roles, Secrets, ServiceAccounts, StatefulSet, StorageClasses,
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

pub async fn fetch_nodes(client: Client) -> anyhow::Result<Vec<Node>> {
    Ok(fetch_all!(client, k8s_openapi::api::core::v1::Node, Node))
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
