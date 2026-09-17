#![allow(unused)]

use std::boxed;

use futures::{FutureExt, StreamExt, TryStreamExt};
use kube::{Api, Client, ResourceExt, api::WatchParams};

use crate::model::*;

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

macro_rules! impl_watch_template {
    ($client:expr, $sender:expr, $exit:expr, $api_type:ty, $resource_name:ident) => {{
        let watch_params = WatchParams::default();
        let api = Api::<$api_type>::all($client);
        let mut stream = api.watch(&watch_params, "0").await?.boxed();

        loop {
            tokio::select! {
                _ = $exit.changed() => break,
                Some(status) = stream.next() => {
                    match status {
                        Ok(kube::api::WatchEvent::Added(s)) => {
                            $sender.send(ResourceEvent::Added(Resource::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Modified(s)) => {
                            $sender.send(ResourceEvent::Modified(Resource::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Deleted(s)) => {
                            $sender.send(ResourceEvent::Deleted(Resource::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Error(e)) => {
                            eprintln!("watch error: {e:?}");
                        }
                        Err(e) => {
                            eprintln!("stream error: {e:?}");
                            break; // or propagate
                        }

                        _ => {continue}
                    }
                }
            }
        }
    }};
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
