#![allow(unused)]
use std::{
    mem::swap,
    ops::{Deref, Range},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

use Fluxion::{
    CONFIG_PATH, DB_PATH, LOG_BATCH_SIZE, MAX_LOGS_PER_PAGE,
    activity::{CaptureTarget, RawLog, ResourceKind, ResourceRef, fetch_all_logs, fetch_logs},
    api_info,
    app::{
        app::{App, BackendHandle, ClusterConfigInfo, ResourceObject},
        query::{FluxionStorage, LiveLogSession, ResourceKey, ResourceQuery, ResourceStore},
        state::{
            AppEvent::{self},
            BackendCommand, Context, LoadState, ObjectType, SearchTerm,
        },
        terminal::Term,
    },
    cluster::{
        fetch::{
            FetchType, collect_replicaset_targets, connect_to_cluster, fetch_deployments,
            fetch_namespace_relationships, fetch_namespaces, fetch_node_relationships, fetch_nodes,
            fetch_pod_relationships, fetch_pods, fetch_resource_ownership,
        },
        init::{
            DbCommand, LogSession, ObjectStream, get_batches, get_objects_in_batches,
            handle_batches, write_batch, write_live_logs, write_logs,
        },
        search::{OwnerRefData, SearchData, Searchable, index_cmds, search_box_data},
        watch::{ResourceEvent, watch_pods},
    },
    db::{
        logs::create_log_table,
        resources::{clear_session_data, delete_tables, get_stuff, init_db},
    },
    init_dirs,
    model::resource::NamespaceResources,
    record_cmds::KubectlCommand,
    setup::{
        Cluster, construct_config, get_init_config, get_kube_contexts, get_or_create_cluster_id,
        write_init_config,
    },
    ui::{
        logs::{LogLevel, LogLine},
        overview::{Overview, construct_overview_info},
        terminal::{TerminalSession, TerminalType},
    },
};
use chrono::{DateTime, Local};
use eframe::egui_wgpu::capture;
use egui::TextBuffer;
use frizbee::Matcher;
use futures::{StreamExt, TryStreamExt};
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Client,
    api::{Api, ApiResource, ListParams, LogParams, PostParams, ResourceExt},
};
use portable_pty::PtyPair;
use rusqlite::Connection;
use termwiz::escape::{Action, OperatingSystemCommand};
use tokio::{select, sync::Notify};
use uuid::Uuid;
use wezterm_term::Terminal;

async fn spawn_cluster_fetcher(
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    mut rx: tokio::sync::mpsc::Receiver<BackendCommand>,
    kc_tx: tokio::sync::mpsc::Sender<KubectlCommand>,
    search_tx: tokio::sync::mpsc::Sender<SearchTerm>,
    storage: FluxionStorage,
) {
    let mut cluster: Option<Cluster> = None;
    let mut cluster_id_main: Option<i64> = None;
    let mut connection = storage.db_pool.get().unwrap();
    let mut log_pool = storage.db_pool.clone();
    let mut log_task: Option<tokio::task::JoinHandle<()>> = None;

    while let Some(command) = rx.recv().await {
        let mut live_log_session: Option<LiveLogSession> = None;
        log::info!("Received command: {command:?}");

        match command {
            BackendCommand::ConnectCluster => match connect_to_cluster(&tx).await {
                Ok(c) => {
                    cluster = Some(c);
                }
                Err(e) => {
                    let _ = tx
                        .send(AppEvent::ContextConnectionFailed(e.to_string()))
                        .await;
                }
            },

            BackendCommand::LoadResources => {
                if let Some(cluster) = &cluster {
                    let mut stream = get_objects_in_batches(
                        cluster.client.clone(),
                        kc_tx.clone(),
                        FetchType::Fetch,
                    );

                    let config = get_init_config().unwrap();
                    let selected_context = config.config.selected_context.as_ref();
                    assert_ne!(selected_context, None);

                    let cluster_id = if let Some(cluster_id) = cluster_id_main {
                        cluster_id
                    } else {
                        get_or_create_cluster_id(&connection, selected_context.unwrap()).unwrap()
                    };

                    cluster_id_main = Some(cluster_id);
                    tx.send(AppEvent::ContextInfo(Context {
                        context_id: cluster_id,
                        selected_context: selected_context.unwrap().clone(),
                        context_names: config.cluster_name().unwrap_or_default(),
                    }))
                    .await
                    .ok();

                    if let Err(e) = handle_batches(
                        &mut connection,
                        &mut stream,
                        &tx,
                        cluster_id,
                        DbCommand::WriteBatch,
                    )
                    .await
                    {
                        let _ = tx.send(AppEvent::ResourcesFailed(e.to_string())).await;
                        log::info!("failed to start handle_batches");
                    } else {
                        let _ = tx.send(AppEvent::ResourcesLoaded).await;
                    }

                    let items = storage.suggestion().await;

                    if let Err(ref e) = items {
                        log::info!("errored: {e}");
                    }

                    tx.send(AppEvent::SearchItemsAdded(items.unwrap()))
                        .await
                        .ok();
                }
            }

            BackendCommand::WatchResources => {}

            BackendCommand::LoadConfig(config) => match get_kube_contexts(config).await {
                Ok(config) => {
                    let _ = tx.send(AppEvent::ConfigLoaded(config)).await;
                    log::info!("sending DiscoveredConfig..");
                }
                Err(e) => {
                    log::info!("failed here..");
                    let _ = tx.send(AppEvent::ConfigFailed(e.to_string())).await;
                }
            },

            BackendCommand::ReloadConfig => {
                let cluster = match connect_to_cluster(&tx).await {
                    Ok(cluster) => cluster,
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::ContextConnectionFailed(e.to_string()))
                            .await;
                        continue;
                    }
                };

                let mut stream =
                    get_objects_in_batches(cluster.client, kc_tx.clone(), FetchType::Fetch);

                let cluster_id = if let Some(cluster_id) = cluster_id_main {
                    cluster_id
                } else {
                    let config = get_init_config().unwrap();
                    get_or_create_cluster_id(&connection, &config.config.selected_context.unwrap())
                        .unwrap()
                };

                if let Err(e) = handle_batches(
                    &mut connection,
                    &mut stream,
                    &tx,
                    cluster_id,
                    DbCommand::WriteBatch,
                )
                .await
                {
                    let _ = tx.send(AppEvent::ResourcesFailed(e.to_string())).await;
                    log::info!("failed to start handle_batches");
                } else {
                    let _ = tx.send(AppEvent::ResourcesLoaded).await;
                    log::info!("resources loaded..");
                }
            }

            BackendCommand::WithNamespace(namespace) => {
                log::info!("loading data for namespace: {namespace}");

                let cluster = match connect_to_cluster(&tx).await {
                    Ok(cluster) => cluster,
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::ContextConnectionFailed(e.to_string()))
                            .await;
                        continue;
                    }
                };

                let mut stream = get_objects_in_batches(
                    cluster.client,
                    kc_tx.clone(),
                    FetchType::WithNamespaced(namespace),
                );

                let cluster_id = if let Some(cluster_id) = cluster_id_main {
                    cluster_id
                } else {
                    let config = get_init_config().unwrap();
                    get_or_create_cluster_id(&connection, &config.config.selected_context.unwrap())
                        .unwrap()
                };

                if let Err(e) = handle_batches(
                    &mut connection,
                    &mut stream,
                    &tx,
                    cluster_id,
                    DbCommand::WriteBatch,
                )
                .await
                {
                    let _ = tx.send(AppEvent::ResourcesFailed(e.to_string())).await;
                    log::info!("failed to start handle_batches");
                } else {
                    let _ = tx.send(AppEvent::ResourcesLoaded).await;
                    log::info!("resources loaded..");
                }
            }

            BackendCommand::WriteConfig(config) => {
                if let Ok(config) = construct_config(config) {
                    log::info!("writing config..");

                    if write_init_config(&config).is_err() {
                        eprintln!(
                            "failed to write to {}, returning...",
                            CONFIG_PATH.as_path().display()
                        );
                        return;
                    }

                    let _ = tx.send(AppEvent::ConfigWritten).await;
                } else {
                    eprintln!("Failed to construct config, returning...");
                    return;
                }
            }

            BackendCommand::WriteContextInfoToDb(c_info) => {
                for info in c_info {
                    cluster_id_main =
                        Some(get_or_create_cluster_id(&connection, &info.name).unwrap());
                }
            }

            BackendCommand::SearchDaThing(key) => {
                if let Ok(resource) = storage.get(key).await {
                    if let Some(obj) = resource {
                        let _ = tx.send(AppEvent::NavigateToResource(obj)).await;
                    }
                }
            }

            BackendCommand::Search(term) => {
                let _ = search_tx.send(term).await;
            }

            BackendCommand::FetchLogs(resource_ref) => {
                let mut notify = Arc::new(tokio::sync::Notify::new());
                let notify_clone = notify.clone();
                let mut pool = storage.db_pool.clone();

                let capture_target = CaptureTarget::Resource(resource_ref.clone());
                let cpt_clone = capture_target.clone();

                let mut writer_conn = pool.get().unwrap();
                let id = Uuid::new_v4();

                tokio::spawn(async move {
                    let _ = write_live_logs(
                        &mut writer_conn,
                        cluster_id_main.unwrap(),
                        id,
                        &cpt_clone,
                        notify_clone,
                    )
                    .await;
                });

                let source = resource_ref.kind.label().to_string();
                let log_pool = log_pool.clone();
                let tx_clone = tx.clone();

                tokio::task::spawn(async move {
                    let mut ls = LiveLogSession {
                        id,
                        target: capture_target,
                        page_size: MAX_LOGS_PER_PAGE,
                        follow_live: true,
                        current_page: None,
                    };

                    live_log_session = Some(ls);
                    let mut log_lines = Vec::with_capacity(100);

                    let mut cursor: Option<i64> = None;
                    loop {
                        notify.notified().await;
                        if let Some(mut session) = live_log_session.take() {
                            let mut log_page =
                                session.load_page(&log_pool, cursor, 10).await.unwrap();

                            for logs in log_page.logs.as_mut_slice() {
                                log_lines.push(LogLine {
                                    time: logs.timestamp.to_string(),
                                    source: source.clone(),
                                    container: String::new(),
                                    level: LogLevel::Info,
                                    message: std::mem::take(&mut logs.message),
                                });
                            }

                            tx_clone
                                .send(AppEvent::LogLine(std::mem::take(&mut log_lines)))
                                .await;

                            cursor = log_page.next_cursor;
                            session.current_page = Some(log_page);
                        }
                    }
                });
            }

            BackendCommand::LoadOverviewData(kind) => {
                let kinds = if kind == ResourceKind::All {
                    vec![
                        &ResourceKind::Pod,
                        &ResourceKind::Deployment,
                        &ResourceKind::DaemonSet,
                        &ResourceKind::StatefulSet,
                        &ResourceKind::CronJob,
                        &ResourceKind::Namespace,
                    ]
                } else {
                    log::info!("fetching overview for {kind:?}");
                    vec![&kind]
                };

                let config = get_init_config().unwrap();
                let selected_context = config.config.selected_context.as_ref();
                assert_ne!(selected_context, None);

                let cluster_id = if let Some(cluster_id) = cluster_id_main {
                    cluster_id
                } else {
                    get_or_create_cluster_id(&connection, selected_context.unwrap()).unwrap()
                };

                let resource_key = ResourceKey {
                    cluster_id,
                    uid: String::new(),
                };

                let mut overview = Overview::default();
                overview.selected_context = selected_context.unwrap().clone();

                let _ = tx.send(AppEvent::LoadState(LoadState::Loading)).await;

                for kind in kinds {
                    let query = ResourceQuery {
                        kind: kind.clone(),
                        ..Default::default()
                    };

                    let mut page_idx = 0;

                    loop {
                        match storage
                            .get_batch(resource_key.clone(), query.clone(), page_idx)
                            .await
                        {
                            Ok(Some(object)) if object.len() > 0 => {
                                construct_overview_info(&mut overview, &object);

                                // send only first page
                                if page_idx == 0 {
                                    let _ = tx.send(AppEvent::LoadOverviewData(object)).await;
                                }

                                page_idx += 1;
                            }

                            Ok(None) | Ok(Some(_)) => break,

                            Err(err) => {
                                log::error!("Overview query failed for {kind:?}: {err}");
                                break;
                            }
                        }
                    }
                }

                let _ = tx.send(AppEvent::OverviewInfo(overview)).await;
                let _ = tx
                    .send(AppEvent::LoadState(LoadState::Loaded(kind.clone())))
                    .await;
            }

            BackendCommand::CloseLogTab => {
                log::info!("Stopping log session");

                if let Some(task) = log_task.take() {
                    task.abort();
                }
            }

            BackendCommand::CaptureTarget(target) => {
                todo!()
            }
        }
    }

    if let Some(task) = log_task.take() {
        task.abort();
    }

    log::info!("backend command channel closed");
}

async fn search_worker(
    mut rx: tokio::sync::mpsc::Receiver<SearchTerm>,
    storage: FluxionStorage,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
) {
    while let Some(mut term) = rx.recv().await {
        loop {
            match tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
                Ok(Some(next)) => term = next,
                Err(_) => break,
                Ok(None) => break,
            }
        }

        if let Ok(items) = storage.search(term.cluster_id, &term.term).await {
            let _ = tx.send(AppEvent::SearchItemsAdded(items)).await;
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::init();
    // println!("{:?}", storage.search(1, "a2d548cc-").await?);
    // panic!();
    // let needle = "test";
    // let haystacks = ["st", "te", "er", "sdm", "test"];
    //
    // let mut matcher = Matcher::new(needle, &frizbee::Config::default());
    //
    // let matched = matcher.match_list(&haystacks);
    //
    // println!("{:?}", matched);

    // let client = Client::try_default().await?;
    // panic!("{:?}", api_info!(k8s_openapi::api::core::v1::Pod));
    // let (producer, mut consumer) = tokio::sync::mpsc::channel::<KubectlCommand>(1024);
    //
    // //let mut entries = Vec::new();
    //
    // let nodes = fetch_nodes(client.clone(), &producer).await.unwrap();
    // let pods = fetch_pods(client.clone(), &producer).await.unwrap();
    // println!("{:?}", pods[0].uid);
    // let namespaces = fetch_namespaces(client, &producer).await.unwrap();
    // for ns in namespaces {
    //     println!("{:?}", ns.uid);
    // }

    // let references = fetch_resource_ownership(
    //     client.clone(),
    //     ResourceKind::Pod,
    //     Some("kube-system"),
    //     "coredns-8db54c48d-fg845",
    // )
    // .await?;
    //
    // for re in references.unwrap() {}
    // for node in nodes {
    //     entries.push(node.search_data());
    // }
    //
    // for pod in pods {
    //     entries.push(pod.search_data());
    // }
    //
    // for namespace in namespaces {
    //     entries.push(namespace.search_data());
    // }

    // println!("{}", search_object(&entries, "kube-node")?);

    // let pods = fetch_deployments(client, &producer).await.unwrap();
    // for pod in pods {
    //     println!("{:?}", pod.rollout);
    // }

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

    let mut storage = FluxionStorage::new(&*DB_PATH)?;
    // clear_session_data(&mut storage.db_pool.get().unwrap())?;

    create_log_table(&storage.db_pool.get().unwrap())?;
    init_db(storage.db_pool.get()?)?;

    // delete_tables(&mut storage.db_pool.get().unwrap());

    let mut fluxion = App::default();

    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let (index_cmds_tx, mut index_cmds_rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let (db_tx, mut db_rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let (producer, mut consumer) = tokio::sync::mpsc::channel::<KubectlCommand>(1024);
    let (bc_tx, mut bc_rx) = tokio::sync::mpsc::channel::<BackendCommand>(1024);

    let (rtx, mut rrx) = tokio::sync::mpsc::channel::<ResourceEvent>(1024);
    let (search_tx, mut search_rx) = tokio::sync::mpsc::channel::<SearchTerm>(10_000);

    // get_stuff(&DB_PATH)?;
    // init_dirs()?;

    let tx_clone = tx.clone();
    let another_tx_clone = tx_clone.clone();

    let storage_clone = storage.clone();
    tokio::task::spawn(async move {
        spawn_cluster_fetcher(tx, bc_rx, producer, search_tx, storage).await;
    });

    tokio::task::spawn(async move {
        search_worker(search_rx, storage_clone, another_tx_clone).await;
    });

    let backend_handle = BackendHandle {
        commands: bc_tx,
        events: rx,
    };

    tokio::task::spawn(async move {
        while let Some(ev) = rrx.recv().await {
            tx_clone.send(AppEvent::WatchEvents(ev)).await.unwrap();
        }
    });
    let (watch_send, mut watch_recv) = tokio::sync::watch::channel(false);

    tokio::task::spawn(async move {
        watch_pods(Client::try_default().await.unwrap(), rtx, watch_recv).await;
    });

    fluxion.state.backend_handle = Some(backend_handle);
    fluxion.app().await.unwrap();

    // loop {
    //     for _ in 0..16 {
    //         let Ok(actions) = term.reader.try_recv() else {
    //             break;
    //         };
    //
    //         term.terminal.perform_actions(actions);
    //     }
    //     let rows = term.terminal.get_size().rows;
    //     let screen = term.terminal.screen();
    //
    //     let start = screen.phys_row(0);
    //     let lines = screen.lines_in_phys_range(start..start + rows);
    //
    //     let mut text = String::new();
    //
    //     for (i, line) in lines.iter().enumerate() {
    //         text.push_str(line.as_str().as_ref());
    //     }
    //
    //     println!("{text}");
    //     std::thread::sleep(Duration::from_secs(1));
    // }

    // let client = Client::try_default().await?;
    //
    // let resource_ref = ResourceRef {
    //     kind: ResourceKind::Node,
    //     namespace: Some(String::from("kube-system")),
    //     name: String::from("kube-system"),
    //     uid: String::from("c70e53f8-133f-4dfd-aa38-09a34534da66"),
    //     resource_version: Some(String::from("210787")),
    // };
    //
    // println!(
    //     "{:#?}",
    //     fetch_namespace_relationships(client, resource_ref, ResourceKind::Pod).await?
    // );
    //
    // println!(
    //     "{:#?}",
    //     fetch_namespace_relationships(client, resource_ref, ResourceKind::ReplicaSet, None).await?
    // );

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
