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

    let log_pool = storage.db_pool.clone();
    let mut log_writer_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut log_reader_task: Option<tokio::task::JoinHandle<()>> = None;

    let mut live_log_session: Option<LiveLogSession> = None;
    let mut cursor: Option<i64> = None;
    let mut source: Option<String> = None;

    while let Some(command) = rx.recv().await {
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

                        log::error!("Failed to handle resource batches: {e}");
                    } else {
                        let _ = tx.send(AppEvent::ResourcesLoaded).await;
                    }

                    match storage.suggestion().await {
                        Ok(items) => {
                            let _ = tx.send(AppEvent::SearchItemsAdded(items)).await;
                        }
                        Err(e) => {
                            log::error!("Failed to load suggestions: {e}");
                        }
                    }
                }
            }

            BackendCommand::WatchResources => {}

            BackendCommand::LoadConfig(config) => match get_kube_contexts(config).await {
                Ok(config) => {
                    let _ = tx.send(AppEvent::ConfigLoaded(config)).await;

                    log::info!("Sending discovered config");
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::ConfigFailed(e.to_string())).await;

                    log::error!("Failed to load config: {e}");
                }
            },

            BackendCommand::ReloadConfig => {
                let connected_cluster = match connect_to_cluster(&tx).await {
                    Ok(cluster) => cluster,
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::ContextConnectionFailed(e.to_string()))
                            .await;
                        continue;
                    }
                };

                let mut stream = get_objects_in_batches(
                    connected_cluster.client,
                    kc_tx.clone(),
                    FetchType::Fetch,
                );

                let cluster_id = if let Some(cluster_id) = cluster_id_main {
                    cluster_id
                } else {
                    let config = get_init_config().unwrap();

                    get_or_create_cluster_id(&connection, &config.config.selected_context.unwrap())
                        .unwrap()
                };

                cluster_id_main = Some(cluster_id);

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

                    log::error!("Failed to reload resources: {e}");
                } else {
                    let _ = tx.send(AppEvent::ResourcesLoaded).await;
                    log::info!("Resources loaded");
                }
            }

            BackendCommand::WithNamespace(namespace) => {
                log::info!("Loading data for namespace: {namespace}");

                let connected_cluster = match connect_to_cluster(&tx).await {
                    Ok(cluster) => cluster,
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::ContextConnectionFailed(e.to_string()))
                            .await;
                        continue;
                    }
                };

                let mut stream = get_objects_in_batches(
                    connected_cluster.client,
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

                cluster_id_main = Some(cluster_id);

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

                    log::error!("Failed to load namespace resources: {e}");
                } else {
                    let _ = tx.send(AppEvent::ResourcesLoaded).await;
                }
            }

            BackendCommand::WriteConfig(config) => match construct_config(config) {
                Ok(config) => {
                    log::info!("Writing config");

                    if let Err(e) = write_init_config(&config) {
                        log::error!(
                            "Failed to write config to {}: {e}",
                            CONFIG_PATH.as_path().display()
                        );
                        continue;
                    }

                    let _ = tx.send(AppEvent::ConfigWritten).await;
                }
                Err(e) => {
                    log::error!("Failed to construct config: {e}");
                }
            },

            BackendCommand::WriteContextInfoToDb(c_info) => {
                for info in c_info {
                    match get_or_create_cluster_id(&connection, &info.name) {
                        Ok(id) => {
                            cluster_id_main = Some(id);
                        }
                        Err(e) => {
                            log::error!("Failed to write context {}: {e}", info.name);
                        }
                    }
                }
            }

            BackendCommand::SearchDaThing(key) => {
                if let Ok(Some(resource)) = storage.get(key).await {
                    let _ = tx.send(AppEvent::NavigateToResource(resource)).await;
                }
            }

            BackendCommand::Search(term) => {
                let _ = search_tx.send(term).await;
            }

            BackendCommand::FetchLogs(resource_ref) => {
                if let Some(task) = log_reader_task.take() {
                    task.abort();
                }

                if let Some(task) = log_writer_task.take() {
                    task.abort();
                }

                live_log_session = None;
                cursor = None;
                source = None;

                let Some(cluster_id) = cluster_id_main else {
                    log::error!("Cannot fetch logs: no active cluster ID");
                    continue;
                };

                let target = CaptureTarget::Resource(resource_ref.clone());
                let session_id = Uuid::new_v4();

                let log_source = resource_ref.kind.label().to_string();

                let notify = Arc::new(tokio::sync::Notify::new());

                let writer_notify = notify.clone();
                let reader_notify = notify.clone();

                live_log_session = Some(LiveLogSession {
                    id: session_id.clone(),
                    target: target.clone(),
                    page_size: MAX_LOGS_PER_PAGE,
                    follow_live: true,
                    current_page: None,
                });

                source = Some(log_source.clone());

                let mut writer_conn = storage.db_pool.get().unwrap();

                log_writer_task = Some(tokio::spawn(async move {
                    if let Err(e) = write_live_logs(
                        &mut writer_conn,
                        cluster_id,
                        session_id,
                        &target,
                        writer_notify,
                    )
                    .await
                    {
                        log::error!("Live log writer failed: {e}");
                    }
                }));

                let reader_session = LiveLogSession {
                    id: session_id,
                    target: CaptureTarget::Resource(resource_ref),
                    page_size: MAX_LOGS_PER_PAGE,
                    follow_live: true,
                    current_page: None,
                };

                let reader_pool = log_pool.clone();
                let reader_tx = tx.clone();

                log_reader_task = Some(tokio::spawn(async move {
                    let mut reader_cursor: Option<i64> = None;

                    loop {
                        reader_notify.notified().await;

                        let page = match reader_session
                            .load_page(&reader_pool, reader_cursor, MAX_LOGS_PER_PAGE)
                            .await
                        {
                            Ok(page) => page,
                            Err(e) => {
                                log::error!("Failed to read live log page: {e}");
                                break;
                            }
                        };

                        let next_cursor = page.next_cursor;

                        let lines: Vec<LogLine> = page
                            .logs
                            .into_iter()
                            .map(|entry| LogLine {
                                time: entry.timestamp.to_string(),
                                source: log_source.clone(),
                                container: String::new(),
                                level: LogLevel::Info,
                                message: entry.message,
                            })
                            .collect();

                        if let Some(next) = next_cursor {
                            reader_cursor = Some(next);
                        }

                        if lines.is_empty() {
                            continue;
                        }

                        if reader_tx.send(AppEvent::LogLine(lines)).await.is_err() {
                            log::warn!("Log event receiver closed");
                            break;
                        }
                    }
                }));

                log::info!("Started live log session");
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
                    log::info!("Fetching overview for {kind:?}");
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

                for resource_kind in kinds {
                    let query = ResourceQuery {
                        kind: resource_kind.clone(),
                        ..Default::default()
                    };

                    let mut page_idx = 0;

                    loop {
                        match storage
                            .get_batch(resource_key.clone(), query.clone(), page_idx)
                            .await
                        {
                            Ok(Some(objects)) if !objects.is_empty() => {
                                construct_overview_info(&mut overview, &objects);

                                // Send only the first page.
                                if page_idx == 0 {
                                    let _ = tx.send(AppEvent::LoadOverviewData(objects)).await;
                                }

                                page_idx += 1;
                            }

                            Ok(None) | Ok(Some(_)) => {
                                break;
                            }

                            Err(err) => {
                                log::error!(
                                    "Overview query failed for \
                                     {resource_kind:?}: {err}"
                                );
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

                if let Some(task) = log_reader_task.take() {
                    task.abort();
                }

                if let Some(task) = log_writer_task.take() {
                    task.abort();
                }

                live_log_session = None;
                cursor = None;
                source = None;
            }

            BackendCommand::LoadPage(_action) => {
                let Some(session) = live_log_session.as_mut() else {
                    log::warn!("Cannot load log page: no active session");
                    continue;
                };

                let Some(log_source) = source.as_ref() else {
                    log::warn!("Cannot load log page: missing source");
                    continue;
                };

                let page = match session
                    .load_page(&log_pool, cursor, MAX_LOGS_PER_PAGE)
                    .await
                {
                    Ok(page) => page,
                    Err(e) => {
                        log::error!("Failed to load log page: {e}");
                        continue;
                    }
                };

                let lines: Vec<LogLine> = page
                    .logs
                    .iter()
                    .map(|entry| LogLine {
                        time: entry.timestamp.to_string(),
                        source: log_source.clone(),
                        container: String::new(),
                        level: LogLevel::Info,
                        message: entry.message.clone(),
                    })
                    .collect();

                cursor = page.next_cursor;
                session.current_page = Some(page);

                if tx.send(AppEvent::LogLine(lines)).await.is_err() {
                    log::warn!("Failed to send log page to UI");
                }
            }
        }
    }

    if let Some(task) = log_reader_task.take() {
        task.abort();
    }

    if let Some(task) = log_writer_task.take() {
        task.abort();
    }

    log::info!("Backend command channel closed");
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
