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
