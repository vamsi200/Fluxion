#![allow(unused)]
use std::mem::swap;

use Fluxion::{
    activity::{RawLog, ResourceKind, ResourceRef, fetch_all_logs, fetch_logs},
    model::{Namespace, Node},
    query::{
        fetch_cluster_role_bindings, fetch_cronjobs, fetch_daemonsets, fetch_deployments,
        fetch_namespaces, fetch_nodes, fetch_pods, fetch_services, fetch_statefulsets,
    },
    ui::{self, AppState},
};
use egui::TextBuffer;
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ListParams, LogParams, PostParams, ResourceExt},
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
        namespace: String::from("kube-system"),
        name: String::from("coredns-8db54c48d-65kn8"),
        uid: String::new(),
    };

    let client = Client::try_default().await?;
    let mut log_params = LogParams::default();
    log_params.timestamps = true;
    log_params.pretty = true;

    tokio::spawn(async move {
        while let Some(logs) = log_consumer.recv().await {
            println!("{logs:#?}");
        }
    });

    fetch_logs(client, &resource, &log_producer).await?;

    // println!("{:#?}", logs);
    // let namespaces = fetch_namespaces(client.clone()).await?;
    // println!("{:#?}", fetch_deployments(client).await?);

    // for namespace in namespaces {
    //     println!("{:#?}", fetch_pods(client.clone(), &namespace.name).await?);
    // }
    Ok(())
}
