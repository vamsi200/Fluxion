#![allow(unused)]
use std::{
    mem::swap,
    ops::Deref,
    sync::{Arc, Condvar, Mutex},
};

use ::Fluxion::state::Msg;
use Fluxion::{
    activity::{RawLog, ResourceKind, ResourceRef, fetch_all_logs, fetch_logs},
    model::{Namespace, Node},
    query::{
        convert_object_info, fetch_cluster_obj, fetch_cluster_role_bindings, fetch_cronjobs,
        fetch_daemonsets, fetch_deployments, fetch_namespace_relaionships, fetch_namespaces,
        fetch_node_relaionships, fetch_nodes, fetch_ns_obj, fetch_pods, fetch_replicasets,
        fetch_services, fetch_spec, fetch_statefulsets,
    },
    record_cmds::{KubectlCommand, KubectlOptions},
    setup::{
        InitConfig, PROJECT_NAME, connect_to_cluster, get_config_dir, get_init_config,
        get_kube_contexts, load_resources, write_init_config,
    },
    state::{ConfigLoadType, ConfigState, ObjectType},
    stream::{ResourceEvent, watch_nodes},
    ui::{self, AppState, ClusterConfigInfo},
};
use chrono::{DateTime, Local};
use eframe::egui_wgpu::capture;
use egui::TextBuffer;
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ApiResource, ListParams, LogParams, PostParams, ResourceExt},
};
use tokio::sync::Notify;
use uuid::Uuid;

pub fn append_suffix(mut s: String, suffix: &str) {
    let mut s = String::from("hi");
    let old = std::mem::take(&mut s);
}

fn spawn_cluster_fetcher(
    do_fetch: Arc<Notify>,
    config_state_tx: tokio::sync::mpsc::Sender<ConfigState>,
    msg_tx: tokio::sync::mpsc::Sender<Msg>,
    producer: tokio::sync::mpsc::Sender<KubectlCommand>,
) {
    tokio::spawn(async move {
        do_fetch.notified().await;
        log::info!("received fetch notify, fetching cluster information..");

        let cluster = connect_to_cluster(&config_state_tx).await.unwrap();
        load_resources(
            cluster.client,
            msg_tx.clone(),
            config_state_tx.clone(),
            producer.clone(),
        )
        .await
        .unwrap();
    });
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::init();

    // println!(
    //     "{:?}",
    //     get_kube_contexts(Fluxion::state::ConfigLoadType::Local).await?
    // );
    //

    // let config = Fluxion::setup::Config {
    //     config: InitConfig::default(),
    // };

    // let config = get_kube_contexts(ConfigLoadType::Local).await?;
    // println!("{config:?}");
    // let mut ac = Fluxion::setup::Config::default();
    //
    // let init_config = get_kube_contexts(ConfigLoadType::Local).await?;
    // ac.config.contexts = init_config.init.context_names;
    //
    // let clusters = ac.clusters().await?;
    // for cluster in clusters {
    //     println!("{}", cluster.context);
    // }

    //let kube_config = kube::Config::from_custom_kubeconfig(kubeconfig, options);

    // write_init_config(&config)?;
    // println!("{:?}", get_init_config()?);

    let mut fluxion = ui::App::default();
    // //

    let (config_tx, mut config_rx) = tokio::sync::mpsc::channel::<ClusterConfigInfo>(1);

    let (msg_p, mut msg_r) = tokio::sync::mpsc::channel::<Msg>(1024);
    let (producer, mut consumer) = tokio::sync::mpsc::channel::<KubectlCommand>(1024);

    let (config_state_tx, mut config_state_rx) = tokio::sync::mpsc::channel::<ConfigState>(1024);

    let notify = Arc::new(Notify::new());
    let n_clone = Arc::clone(&notify);

    spawn_cluster_fetcher(n_clone, config_state_tx, msg_p, producer);
    fluxion.state.msg_recv_channel = Some(msg_r);
    fluxion.state.config_channel = Some(config_tx);
    fluxion.state.config_state_channel = Some(config_state_rx);
    fluxion.state.do_fetch = notify;
    // //
    // let client = Client::try_default().await?;
    //
    // println!("{:#?}", client.list_api_groups().await.unwrap());
    // tokio::task::spawn(async move {
    //     tokio::join!(
    //         fetch_and_send(
    //             fetch_nodes(client.clone(), &producer),
    //             &msg_p,
    //             ObjectType::Nodes,
    //         ),
    //         fetch_and_send(
    //             fetch_pods(client.clone(), &producer),
    //             &msg_p,
    //             ObjectType::Pods,
    //         ),
    //         fetch_and_send(
    //             fetch_deployments(client.clone(), &producer),
    //             &msg_p,
    //             ObjectType::Deployments,
    //         ),
    //         fetch_and_send(
    //             fetch_namespaces(client, &producer),
    //             &msg_p,
    //             ObjectType::Namespaces,
    //         ),
    //     );
    // });
    //

    fluxion.app().await.unwrap();

    // let (log_producer, mut log_consumer) = tokio::sync::mpsc::channel::<Vec<RawLog>>(1024);
    //
    // let resource = ResourceRef {
    //     kind: ResourceKind::Pod,
    //     namespace: Some(String::from("kube-system")),
    //     name: String::from("coredns-8db54c48d-65kn8"),
    //     uid: String::new(),
    // };
    //
    // let mut log_params = LogParams::default();
    // log_params.timestamps = true;
    // log_params.pretty = true;
    //
    //
    // tokio::spawn(async move {
    //     while let Some(cmd) = consumer.recv().await {
    //         println!("{}", cmd.render());
    //         println!("{cmd:#?}");
    //     }
    // });
    //
    // fetch_deployments(client, &producer).await?;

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

    // let (producer, mut consumer) = tokio::sync::mpsc::channel::<ResourceEvent>(1024);
    //
    // let (watch_send, mut watch_recv) = tokio::sync::watch::channel(false);
    //
    // watch_nodes(client, producer, watch_recv).await?;

    // let dt = Local::now();
    // let naive_utc = dt.naive_utc();
    // let offset = dt.offset().clone();

    // let command = KubectlCommand {
    //     id: Uuid::nil(),
    //     timestamp,
    //     verb: Fluxion::record_cmds::KubectlVerb::Get,
    //     name: None,
    //     resource: Fluxion::record_cmds::KubectlResource::Pods,
    //     options: KubectlOptions::default(),
    // };
    //
    // println!("{}", command.render());
    // println!("{:#?}", fetch_replicasets(client).await?);
    // println!("{:#?}", logs);
    // let namespaces = fetch_namespaces(client.clone()).await?;
    // println!("{:#?}", fetch_deployments(client).await?);

    // for namespace in namespaces {
    //     println!("{:#?}", fetch_pods(client.clone(), &namespace.name).await?);
    // }
    Ok(())
}
