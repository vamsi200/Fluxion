#![allow(unused)]
use std::mem::swap;

use Fluxion::{
    query::{
        fetch_cronjobs, fetch_daemonsets, fetch_deployments, fetch_namespaces, fetch_nodes,
        fetch_pods, fetch_statefulsets,
    },
    ui::{self, AppState},
};
use egui::TextBuffer;
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ListParams, PostParams, ResourceExt},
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

    let client = Client::try_default().await?;
    println!("{:#?}", fetch_cronjobs(client).await?);
    // println!("{:#?}", fetch_nodes(client).await?);
    // let namespaces = fetch_namespaces(client.clone()).await?;
    // println!("{:#?}", fetch_deployments(client).await?);

    // for namespace in namespaces {
    //     println!("{:#?}", fetch_pods(client.clone(), &namespace.name).await?);
    // }
    Ok(())
}
