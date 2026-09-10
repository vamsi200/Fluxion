#![allow(unused)]
use Fluxion::query::{fetch_deployments, fetch_namespaces, fetch_nodes, fetch_pods};
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ListParams, PostParams, ResourceExt},
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::try_default().await?;
    // println!("{:#?}", fetch_nodes(client).await?);
    // let namespaces = fetch_namespaces(client.clone()).await?;
    println!("{:#?}", fetch_deployments(client).await?);

    // for namespace in namespaces {
    //     println!("{:#?}", fetch_pods(client.clone(), &namespace.name).await?);
    // }
    Ok(())
}
