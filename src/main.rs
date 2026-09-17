#![allow(unused)]
use std::mem::swap;

use Fluxion::{
    activity::{RawLog, ResourceKind, ResourceRef, fetch_all_logs, fetch_logs},
    model::{Namespace, Node},
    query::{
        convert_object_info, fetch_cluster_obj, fetch_cluster_role_bindings, fetch_cronjobs,
        fetch_daemonsets, fetch_deployments, fetch_namespace_relaionships, fetch_namespaces,
        fetch_node_relaionships, fetch_nodes, fetch_ns_obj, fetch_pods, fetch_replicasets,
        fetch_services, fetch_spec, fetch_statefulsets,
    },
    stream::{ResourceEvent, watch_nodes},
    ui::{self, AppState},
};
use egui::TextBuffer;
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ApiResource, ListParams, LogParams, PostParams, ResourceExt},
};

pub fn append_suffix(mut s: String, suffix: &str) {
    let mut s = String::from("hi");
    let old = std::mem::take(&mut s);
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // let app_state = AppState { node: None };
    //
    // AppState::app();

    let (log_producer, mut log_consumer) = tokio::sync::mpsc::channel::<Vec<RawLog>>(1024);

    let resource = ResourceRef {
        kind: ResourceKind::Pod,
        namespace: Some(String::from("kube-system")),
        name: String::from("coredns-8db54c48d-65kn8"),
        uid: String::new(),
    };

    let client = Client::try_default().await?;
    let mut log_params = LogParams::default();
    log_params.timestamps = true;
    log_params.pretty = true;

    // tokio::spawn(async move {
    //     while let Some(logs) = log_consumer.recv().await {
    //         println!("{logs:#?}");
    //     }
    // });
    //
    // fetch_logs(client, &resource, &log_producer).await?;

    // let cmap = fetch_ns_obj::<k8s_openapi::api::core::v1::ConfigMap>(
    //     client,
    //     "kube-system",
    //     "kube-root-ca.crt",
    // )
    // .await?;

    // let node =
    //     fetch_cluster_obj::<k8s_openapi::api::core::v1::Node>(client, "k3d-fluxion-server-0")
    //         .await?;
    //
    // println!("{}", convert_object_info(node).unwrap());

    // println!(
    //     "{:#?}",
    //     fetch_namespace_relaionships(client, "kube-system").await?
    // );

    let (producer, mut consumer) = tokio::sync::mpsc::channel::<ResourceEvent>(1024);

    let (watch_send, mut watch_recv) = tokio::sync::watch::channel(false);

    watch_nodes(client, producer, watch_recv).await?;

    // println!("{:#?}", fetch_replicasets(client).await?);
    // println!("{:#?}", logs);
    // let namespaces = fetch_namespaces(client.clone()).await?;
    // println!("{:#?}", fetch_deployments(client).await?);

    // for namespace in namespaces {
    //     println!("{:#?}", fetch_pods(client.clone(), &namespace.name).await?);
    // }
    Ok(())
}
