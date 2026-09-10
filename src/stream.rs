#![allow(unused)]

use futures::{FutureExt, StreamExt, TryStreamExt};
use kube::{Api, Client, ResourceExt, api::WatchParams};

pub async fn watch_nodes(client: Client) -> anyhow::Result<()> {
    let watch_params = WatchParams::default();

    let nodes = Api::<k8s_openapi::api::core::v1::Node>::all(client);
    let mut stream = nodes.watch(&watch_params, "0").await?.boxed();

    while let Some(status) = stream.try_next().await? {
        match status {
            kube::api::WatchEvent::Added(s) => println!("{}", s.name_any()),
            _ => {}
        }
    }

    Ok(())
}
