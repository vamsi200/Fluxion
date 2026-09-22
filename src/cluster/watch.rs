#![allow(unused)]
use futures::{FutureExt, StreamExt, TryStreamExt};
use kube::{Api, Client, ResourceExt, api::WatchParams};

use crate::{
    impl_watch_template,
    model::resource::{Deployment, Namespace, Node, Pod, ReplicaSet, ServiceAccount},
};

#[derive(Debug, Clone)]
pub enum Resource {
    Pod(Pod),
    Namespace(Namespace),
    Deployment(Deployment),
    ReplicaSet(ReplicaSet),
    Node(Node),
    Service(ServiceAccount),
}

#[derive(Debug, Clone)]
pub enum ResourceEvent {
    Added(Resource),
    Modified(Resource),
    Deleted(Resource),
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
