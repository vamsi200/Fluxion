#![allow(unused)]
use futures::{FutureExt, StreamExt, TryStreamExt};
use kube::{Api, Client, ResourceExt, api::WatchParams};

use crate::{
    app::app::ResourceObject,
    impl_watch_template,
    model::resource::{Deployment, Namespace, Node, Pod, ReplicaSet, ServiceAccount},
};

#[derive(Debug, Clone, PartialEq)]
pub enum ResourceEvent {
    Added(ResourceObject),
    Modified(ResourceObject),
    Deleted(ResourceObject),
}

pub async fn watch_nodes(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(client, sender, exit, k8s_openapi::api::core::v1::Node, Node);
    Ok(())
}

pub async fn watch_pods(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(client, sender, exit, k8s_openapi::api::core::v1::Pod, Pod);
    Ok(())
}

pub async fn watch_namespaces(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::core::v1::Namespace,
        Namespace
    );
    Ok(())
}

pub async fn watch_statefulsets(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::apps::v1::StatefulSet,
        StatefulSet
    );
    Ok(())
}

pub async fn watch_daemonsets(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::apps::v1::DaemonSet,
        DaemonSet
    );
    Ok(())
}

pub async fn watch_cronjobs(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::batch::v1::CronJob,
        CronJob
    );
    Ok(())
}

pub async fn watch_services(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::core::v1::Service,
        Service
    );
    Ok(())
}

pub async fn watch_ingress(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::networking::v1::Ingress,
        Ingress
    );
    Ok(())
}

pub async fn watch_configmaps(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::core::v1::ConfigMap,
        ConfigMap
    );
    Ok(())
}

pub async fn watch_secrets(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::core::v1::Secret,
        Secret
    );
    Ok(())
}

pub async fn watch_networkpolicies(
    client: Client,
    sender: tokio::sync::mpsc::Sender<ResourceEvent>,
    mut exit: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    impl_watch_template!(
        client,
        sender,
        exit,
        k8s_openapi::api::networking::v1::NetworkPolicy,
        NetworkPolicy
    );
    Ok(())
}
