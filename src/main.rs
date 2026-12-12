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
        init::write_live_logs,
        search::{OwnerRefData, SearchData, Searchable, index_cmds, search_box_data},
        watch::{ResourceEvent, WATCH_COUNT, WatchMessage, WatchSupervisor, WatchUpdate},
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
        logs::{LogLevel, LogLine, PageActions},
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

// Preserve the active context even if the source was temporarily removed or edited.
fn context_names_for(active: &str) -> Vec<String> {
    let mut names = match get_init_config() {
        Ok(config) => match config.cluster_name() {
            Ok(names) => names,
            Err(error) => {
                log::warn!("Unable to refresh context names: {error:#}");
                config.config.contexts
            },
        },
        Err(error) => {
            log::warn!("Unable to read saved configuration: {error:#}");
            Vec::new()
        },
    };
    if !names.iter().any(|name| name == active) {
        names.push(active.to_owned());
    }
    names.sort();
    names.dedup();
    names
}

struct LiveTask(tokio::task::JoinHandle<()>);
impl Drop for LiveTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn stop_forward(task: &mut Option<LiveTask>) {
    if let Some(mut task) = task.take() {
        task.0.abort();
        let _ = (&mut task.0).await;
    }
}

async fn stop_live_logs(
    reader: &mut Option<LiveTask>,
    writer: &mut Option<LiveTask>,
    session: &mut Option<LiveLogSession>,
    connection: &mut Connection,
) -> anyhow::Result<()> {
    for task in [reader, writer] {
        if let Some(mut task) = task.take() {
            task.0.abort();
            let _ = (&mut task.0).await;
        }
    }
    if let Some(session) = session.take() {
        connection
            .execute("DELETE FROM live_logs WHERE session_id = ?1", [session.id.to_string()])?;
    }
    Ok(())
}

fn record_history_activity(
    db: &Connection,
    cluster: i64,
    category: &str,
    kind: Option<&ResourceKind>,
    detail: &str,
    tx: &tokio::sync::mpsc::Sender<AppEvent>,
) {
    // Synchronous SQLite write, never hold a shared connection across an await.
    let result = Fluxion::db::history::activity(db, cluster, category, kind, detail);
    if let Err(error) = result {
        let _ = tx.try_send(AppEvent::BackendError(format!("Activity write failed: {error}")));
    }
}

fn record_operation(
    db: &Connection,
    cluster: i64,
    resource: &ResourceRef,
    detail: &str,
    tx: &tokio::sync::mpsc::Sender<AppEvent>,
) {
    if let Err(error) = Fluxion::db::history::operation(db, cluster, resource, detail) {
        let _ = tx.try_send(AppEvent::BackendError(format!("Activity write failed: {error}")));
    }
}

fn record_request(tx: &tokio::sync::mpsc::Sender<AppEvent>, resource: &ResourceRef, verb: &str) {
    let command = format!(
        "{verb} {} {}/{}",
        resource.kind.as_str(),
        resource.namespace.as_deref().unwrap_or("cluster"),
        resource.name
    );
    let _ = tx.try_send(AppEvent::CommandRecorded {
        time: chrono::Utc::now().to_rfc3339(),
        command,
    });
}

async fn spawn_cluster_fetcher(
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    mut rx: tokio::sync::mpsc::Receiver<BackendCommand>,
    storage: FluxionStorage,
) {
    let mut cluster: Option<Cluster> = None;
    let mut cluster_id_main: Option<i64> = None;
    let mut connection = match storage.db_pool.get() {
        Ok(connection) => connection,
        Err(error) => {
            let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
            return;
        },
    };

    let log_pool = storage.db_pool.clone();
    let mut log_writer_task: Option<LiveTask> = None;
    let mut forward_task: Option<LiveTask> = None;
    let mut log_reader_task: Option<LiveTask> = None;

    let mut live_log_session: Option<LiveLogSession> = None;
    let mut cursor: Option<i64> = None;
    let mut source: Option<String> = None;
    let mut page_cursors: Vec<Option<i64>> = vec![None];
    let mut page_index = 0usize;
    let follow_live = Arc::new(std::sync::atomic::AtomicBool::new(true));

    let (watch_tx, mut watch_rx) = tokio::sync::mpsc::channel::<WatchMessage>(256);
    let mut supervisor: Option<WatchSupervisor> = None;
    let mut capture_supervisor = Fluxion::cluster::capture::Supervisor::default();
    let mut capture_config: Option<Fluxion::db::capture::Config> = None;
    let mut capture_pods_changed = false;
    let mut generation = 0u64;
    let mut snapshots = std::collections::HashMap::<ResourceKind, ObjectType>::new();
    let mut health = std::collections::HashMap::<ResourceKind, Result<(), String>>::new();
    let mut dirty = std::collections::HashSet::<ResourceKind>::new();
    let mut publish = tokio::time::interval(Duration::from_millis(250));
    publish.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut initial_ready = false;
    let mut last_status = String::new();
    let mut retention = tokio::time::interval(Duration::from_secs(3600));
    retention.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        let command = tokio::select! {
                    command = rx.recv() => match command {
                        Some(command) => command,
                        None => break
                    },
                    _ = retention.tick() => {
                        if let Err(error) = Fluxion::db::history::prune(&mut connection, Fluxion::db::history::now()) {
                            let _ = tx.send(AppEvent::BackendError(format!("History retention failed: {error}"))).await;
                        }
                        if let Err(error) = Fluxion::db::capture::prune(&mut connection) {
                            let _ = tx.send(AppEvent::BackendError(format!("Raw-log retention failed: {error}"))).await;
                        }
                        continue;
                    }

                    Some(message) = watch_rx.recv() => {
                        if message.generation != generation {
                            continue;
                        }

                        let Some(cluster_id) = cluster_id_main else {
                            continue;
                        };

                        let kind = message.kind;
                        let result = match message.update {
        WatchUpdate::Snapshot(object) => {
            let started = std::time::Instant::now();

            Fluxion::cluster::init::replace_snapshot(
                &mut connection,
                object.clone(),
                cluster_id,
                &kind,
            )
            .map(|()| {
                eprintln!(
                    "[startup] {:?}: persistence took {:?}",
                    kind,
                    started.elapsed(),
                );

                snapshots.insert(kind.clone(), object);
                dirty.insert(kind.clone());
                health.remove(&kind);
            })
        }
                            update @ (WatchUpdate::Added(_) | WatchUpdate::Modified(_)) => {
                                let (object,
                                    source) = match update {
                                    WatchUpdate::Added(o) => (o,
                                        "added"),
                                    WatchUpdate::Modified(o) => (o,
                                        "modified"),
                                    _ => unreachable!()
                                };
                                Fluxion::cluster::init::write_observed(&mut connection, object.clone(), cluster_id, source).map(|()| {
                                    if let Some(snapshot) = snapshots.get_mut(&kind) {
                                        snapshot.merge(object);
                                        dirty.insert(kind.clone());
                                    }
                            }) },
                            WatchUpdate::Delete(uid) => Fluxion::cluster::init::delete_observed(&mut connection, cluster_id, &uid).map(|_| {
                                if let Some(snapshot) = snapshots.get_mut(&kind) {
                                    snapshot.remove_uid(&uid);
                                    dirty.insert(kind.clone());
                                }
                            }),
                            WatchUpdate::Unavailable(error) => {
                                if !matches!(health.get(&kind), Some(Err(_))) {
                                    record_history_activity(&connection,
                                        cluster_id,
                                        "watch_gap",
                                        Some(&kind),
                                        "Watch interrupted; intermediate changes may be missing",
                                        &tx);
                                }
                                health.insert(kind.clone(), Err(error)); Ok(())
                            },
                            WatchUpdate::Watching => {
                                if snapshots.contains_key(&kind) && !matches!(health.get(&kind), Some(Ok(()))) {
                                    record_history_activity(&connection, cluster_id, "watch_ready", Some(&kind), "LIST reconciled and watch opened", &tx);
                                    health.insert(kind.clone(), Ok(()));
                                }
                                Ok(())
                            },
                            WatchUpdate::Request(command) => {
                                let _ = tx.send(AppEvent::CommandRecorded {
                                    time: chrono::Utc::now().to_rfc3339(),
                                    command
                                }).await;
                                continue;
                            }
                        };

                        if result.is_ok() && kind == ResourceKind::Pod && dirty.contains(&kind) {
                            capture_pods_changed = true;
                        }

                        if let Err(error) = result {
                            health.insert(kind.clone(), Err(format!("Cache write failed: {error}")));
                            record_history_activity(&connection, cluster_id, "watch_gap", None, "Cache write failed; resynchronizing all watches", &tx);

                            // A dropped database delta invalidates subsequent resource versions.
                            // Restart all watches so their next complete LIST repairs the cache.
                            stop_forward(&mut forward_task).await;
                            capture_supervisor.stop().await;

                            if let Some(old) = supervisor.take() {
                                old.stop().await;
                            }

                            if let Err(cleanup) = stop_live_logs(&mut log_reader_task,
                                &mut log_writer_task,
                                &mut live_log_session,
                                &mut connection).await {
                                log::error!("Log cleanup failed: {cleanup}");
                            }

                            generation += 1;
                            snapshots.clear();
                            health.clear();
                            dirty.clear();
                            initial_ready = false;
                            last_status.clear();

                            // Current-state cache only. Historical tables are not touched.
                            if let Err(clear_error) = connection.execute("DELETE FROM resources WHERE cluster_id = ?1",
                                [cluster_id]) {
                                log::error!("Cache reset failed: {clear_error}");
                            }

                            let _ = tx.send(AppEvent::LiveReset {
                                generation,
                                request: None
                            }).await;

                            let _ = tx.send(AppEvent::ConnectionStatus {
                                generation,
                                status: format!("Resynchronizing: {error}")
                            }).await;

                            tokio::time::sleep(Duration::from_secs(1)).await;

                            if let Some(active) = &cluster {
                                let context_names = context_names_for(&active.context);
                                let _ = tx.send(AppEvent::ContextInfo(Context {
                                    context_id: cluster_id,
                                    selected_context: active.context.clone(),
                                    context_names
                                })).await;
                                supervisor = Some(WatchSupervisor::start(active.client.clone(), generation, watch_tx.clone()));
                            }
                        }

                        storage.lru_cache.invalidate_all();
                        continue;
                    }

                    _ = publish.tick() => {
                        if forward_task.as_ref().is_some_and(|task|task.0.is_finished()) {
                            stop_forward(&mut forward_task).await;
                            let _ = tx.send(AppEvent::ForwardStatus {
                                generation,
                                endpoint: None
                            }).await;
                        }

                        if supervisor.is_none() {
                            continue;
                        }

                        if let (Some(id), Some(active), Some(config)) = (cluster_id_main, cluster.as_ref(), capture_config.as_mut()) {
                            if let Some(ObjectType::Pods(pods)) = snapshots.get(&ResourceKind::Pod) {
                                if matches!(health.get(&ResourceKind::Pod), Some(Ok(()))) {
                                    if capture_pods_changed {
                                        capture_pods_changed = false;
                                        if !config.manual.is_empty() {
                                            match Fluxion::db::capture::remove_absent(&mut connection,
                                                id,
                                                pods).and_then(|()|Fluxion::db::capture::config(&connection,
                                                id)) {
                                                Ok(updated)=> {
                                                    *config = updated;
                                                },
                                                Err(error)=> {
                                                    capture_pods_changed = true;
                                                    let _ = tx.try_send(AppEvent::BackendError(format!("Capture target reconciliation failed: {error}")));
                                                }
                                            }
                                        }
                                    }
                                    capture_supervisor.tick(&active.client, id, pods.clone(), config, &log_pool).await;
                                } else {
                                    capture_supervisor.stop().await;
                                }
                            } else {
                                capture_supervisor.stop().await;
                            }
                        }

                        for kind in dirty.drain() {
                            if let Some(object) = snapshots.get(&kind) {
                                if tx.send(AppEvent::LiveSnapshot {
                                    generation,
                                    kind,
                                    object: object.clone()
                                }).await.is_err() {
                                    return;
                                }
                            }
                        }

                        let mut failures: Vec<_> = health.iter().filter_map(|(kind,
                            result)| result.as_ref().err().map(|error| format!("{kind:?}: {error}"))).collect();

                        failures.sort();

                        let status = if !failures.is_empty() {
                            format!("Degraded / retrying: {}", failures.join("; "))
                        }
                        else if health.len() < WATCH_COUNT {
                            format!("Synchronizing {}/{}", health.len(), WATCH_COUNT)
                        }
                        else {
                            "Connected".to_string()
                        };

                        if status != last_status {
                            last_status = status.clone();
                            let _ = tx.send(AppEvent::ConnectionStatus {
                                generation,
                                status
                            }).await;
                        }

                        if !initial_ready && health.len() == WATCH_COUNT {
                            initial_ready = true;
                            let _ = tx.send(AppEvent::ResourcesLoaded).await;
                        }

                        continue;
                    }
                };

        match command {
            BackendCommand::RefreshContexts => {
                if let (Some(active), Some(context_id)) = (&cluster, cluster_id_main) {
                    match get_init_config().and_then(|config| config.cluster_name()) {
                        Ok(mut context_names) => {
                            if !context_names.contains(&active.context) {
                                context_names.push(active.context.clone());
                                context_names.sort();
                            }
                            let _ = tx
                                .send(AppEvent::ContextInfo(Context {
                                    context_id,
                                    selected_context: active.context.clone(),
                                    context_names,
                                }))
                                .await;
                        },
                        Err(error) => {
                            let _ = tx
                                .send(AppEvent::BackendError(format!(
                                    "Unable to refresh contexts: {error:#}"
                                )))
                                .await;
                        },
                    }
                }
            },
            BackendCommand::ConnectCluster if supervisor.is_some() => {
                let _ = tx.send(AppEvent::ContextConnected).await;
            },
            BackendCommand::ConnectCluster => {
                match tokio::time::timeout(Duration::from_secs(15), connect_to_cluster(&tx)).await {
                    Ok(Ok(c)) => {
                        cluster = Some(c);
                    },
                    Ok(Err(e)) => {
                        let _ = tx.send(AppEvent::ContextConnectionFailed(format!("{e:#}"))).await;
                    },
                    Err(_) => {
                        let _ = tx
                            .send(AppEvent::ContextConnectionFailed("Connection timed out".into()))
                            .await;
                    },
                }
            },
            command @ (BackendCommand::LoadResources
            | BackendCommand::ReloadConfig
            | BackendCommand::SwitchContext { .. }
            | BackendCommand::Disconnect { .. }
            | BackendCommand::WatchResources) => {
                if matches!(&command, BackendCommand::WatchResources) && supervisor.is_some() {
                    continue;
                }

                let disconnect = matches!(&command, BackendCommand::Disconnect { .. });
                let switch = match &command {
                    BackendCommand::SwitchContext { name, .. } => Some(name.clone()),
                    _ => None,
                };

                let request = match &command {
                    BackendCommand::SwitchContext { request, .. }
                    | BackendCommand::Disconnect { request } => Some(request.clone()),
                    _ => None,
                };

                if let Some(id) = cluster_id_main {
                    record_history_activity(
                        &connection,
                        id,
                        "session_end",
                        None,
                        "Context stopped or reloaded",
                        &tx,
                    );
                }

                // Cancel and join old producers before publishing the new generation.
                stop_forward(&mut forward_task).await;
                capture_supervisor.stop().await;
                capture_config = None;
                capture_pods_changed = false;

                if let Some(old) = supervisor.take() {
                    old.stop().await;
                }

                let _ = stop_live_logs(
                    &mut log_reader_task,
                    &mut log_writer_task,
                    &mut live_log_session,
                    &mut connection,
                )
                .await;

                page_cursors = vec![None];
                page_index = 0;
                follow_live.store(true, std::sync::atomic::Ordering::Relaxed);
                generation += 1;
                snapshots.clear();
                health.clear();
                dirty.clear();
                initial_ready = false;
                last_status.clear();
                storage.lru_cache.invalidate_all();
                cluster_id_main = None;

                let _ = tx.send(AppEvent::LiveReset { generation, request }).await;

                if disconnect {
                    cluster = None;
                    continue;
                }

                let status = switch
                    .as_ref()
                    .map_or_else(|| "Connecting".into(), |name| format!("Connecting to {name}"));

                let _ = tx.send(AppEvent::ConnectionStatus { generation, status }).await;

                if let Some(name) = switch.as_ref() {
                    let result = async {
                        let mut config = get_init_config()?;

                        let context_names = config.cluster_name()?;
                        anyhow::ensure!(context_names.contains(name), "Unknown context: {name}");

                        config.config.contexts = context_names;
                        config.config.selected_context = Some(name.clone());
                        let candidate = config.selected_cluster().await?;
                        candidate.client.apiserver_version().await?;
                        write_init_config(&config)?;
                        Ok::<_, anyhow::Error>(candidate)
                    };

                    match tokio::time::timeout(Duration::from_secs(15), result).await {
                        Ok(Ok(candidate)) => cluster = Some(candidate),
                        failure => {
                            let error = match failure {
                                Ok(Err(error)) => format!("{error:#}"),
                                _ => "Connection timed out".into(),
                            };
                            let _ = tx
                                .send(AppEvent::BackendError(format!(
                                    "Context switch failed: {error}"
                                )))
                                .await;
                            // Preserve the previous client and resynchronize it below.
                        },
                    }
                } else if matches!(&command, BackendCommand::ReloadConfig) || cluster.is_none() {
                    cluster = None;
                    match tokio::time::timeout(Duration::from_secs(15), connect_to_cluster(&tx))
                        .await
                    {
                        Ok(Ok(c)) => cluster = Some(c),
                        failure => {
                            let error = match failure {
                                Ok(Err(error)) => format!("{error:#}"),
                                _ => "Connection timed out".into(),
                            };
                            let _ = tx
                                .send(AppEvent::ConnectionStatus {
                                    generation,
                                    status: format!("Failed: {error}"),
                                })
                                .await;
                            let _ = tx.send(AppEvent::ContextConnectionFailed(error)).await;
                            continue;
                        },
                    }
                }

                let Some(active) = &cluster else {
                    let _ = tx
                        .send(AppEvent::ConnectionStatus {
                            generation,
                            status: "Failed: no active context".into(),
                        })
                        .await;
                    continue;
                };

                let identity = tokio::time::timeout(
                    Duration::from_secs(10),
                    Api::<k8s_openapi::api::core::v1::Namespace>::all(active.client.clone())
                        .get("kube-system"),
                )
                .await;

                let identity = match identity {
                    Ok(Ok(ns)) => ns.metadata.uid.filter(|uid| !uid.is_empty()),
                    _ => None,
                };

                let cluster_id_result = match identity {
                    Some(uid) => {
                        Fluxion::db::history::register(&mut connection, &active.context, &uid)
                    },
                    None => {
                        let _ = tx.send(AppEvent::BackendError("History disabled: cannot verify kube-system namespace UID. Live browsing remains available.".into())).await;
                        get_or_create_cluster_id(&connection, &active.context).map_err(anyhow::Error::from).and_then(|id| {
                            anyhow::ensure!(!Fluxion::db::history::enabled(&connection,
                                id)?,
                                "Unverified context collides with a registered historical cluster");
                            Ok(id)
                        })
                    },
                };

                let cluster_id = match cluster_id_result {
                    Ok(id) => id,
                    Err(error) => {
                        let _ = tx.send(AppEvent::ResourcesFailed(error.to_string())).await;
                        continue;
                    },
                };

                // Never expose stale persisted current-state data during initial synchronization.
                if let Err(error) =
                    connection.execute("DELETE FROM resources WHERE cluster_id = ?1", [cluster_id])
                {
                    let _ = tx.send(AppEvent::ResourcesFailed(error.to_string())).await;
                    continue;
                }

                cluster_id_main = Some(cluster_id);

                match Fluxion::db::history::enabled(&connection, cluster_id) {
                    Ok(true) => match Fluxion::db::capture::config(&connection, cluster_id) {
                        Ok(config) => capture_config = Some(config),
                        Err(error) => {
                            let _ = tx
                                .send(AppEvent::BackendError(format!(
                                    "Capture settings unavailable: {error}"
                                )))
                                .await;
                        },
                    },
                    Ok(false) => {},
                    Err(error) => {
                        let _ = tx
                            .send(AppEvent::BackendError(format!(
                                "Capture identity check failed: {error}"
                            )))
                            .await;
                    },
                }

                record_history_activity(
                    &connection,
                    cluster_id,
                    "session_start",
                    None,
                    "Observation started; earlier changes may not have been observed",
                    &tx,
                );

                let context_names = context_names_for(&active.context);
                let _ = tx
                    .send(AppEvent::ContextInfo(Context {
                        context_id: cluster_id,
                        selected_context: active.context.clone(),
                        context_names,
                    }))
                    .await;

                supervisor = Some(WatchSupervisor::start(
                    active.client.clone(),
                    generation,
                    watch_tx.clone(),
                ));
            },
            BackendCommand::LoadConfig(config) => match get_kube_contexts(config).await {
                Ok(config) => {
                    let _ = tx.send(AppEvent::ConfigLoaded(config)).await;
                },
                Err(e) => {
                    let _ = tx.send(AppEvent::ConfigFailed(format!("{e:#}"))).await;
                },
            },
            BackendCommand::WriteConfig(config) => match construct_config(config) {
                Ok(config) => {
                    log::info!("Writing config");

                    if let Err(e) = write_init_config(&config) {
                        log::error!(
                            "Failed to write config to {}: {e}",
                            CONFIG_PATH.as_path().display()
                        );
                        let _ = tx.send(AppEvent::ConfigFailed(format!("{e:#}"))).await;
                        continue;
                    }

                    let _ = tx.send(AppEvent::ConfigWritten).await;
                },
                Err(e) => {
                    let _ = tx.send(AppEvent::ConfigFailed(format!("{e:#}"))).await;
                },
            },

            BackendCommand::WriteContextInfoToDb(c_info) => {
                for info in c_info {
                    match get_or_create_cluster_id(&connection, &info.name) {
                        Ok(_id) => {
                            // Discovering contexts must not change the active cluster ID.
                        },
                        Err(e) => {
                            log::error!("Failed to write context {}: {e}", info.name);
                        },
                    }
                }
            },

            BackendCommand::Capture {
                cluster: requested,
                generation: requested_generation,
                action,
                reply,
            } => {
                use Fluxion::db::capture::{self, Action, Response, View};
                let result = async {
                    anyhow::ensure!(
                        Some(requested) == cluster_id_main && requested_generation == generation,
                        "Context changed"
                    );
                    let available = Fluxion::db::history::enabled(&connection, requested)?;
                    let synchronized = matches!(health.get(&ResourceKind::Pod), Some(Ok(())));
                    let pods = match snapshots.get(&ResourceKind::Pod) {
                        Some(ObjectType::Pods(pods)) => pods.as_slice(),
                        _ => &[],
                    };

                    let choices = Fluxion::cluster::capture::pod_choices(pods);
                    let workloads = Fluxion::cluster::capture::workloads(&snapshots);

                    match action {
                        Action::View => {
                            let config = if available {
                                capture::config(&connection, requested)?
                            } else {
                                capture::Config {
                                    policy: capture::policy(&connection)?,
                                    ..Default::default()
                                }
                            };

                            let (bytes, lines) = if available {
                                capture::stats(&connection, requested)?
                            } else {
                                (0, 0)
                            };

                            Ok(Response::View(View {
                                available,
                                synchronized,
                                config,
                                pods: choices,
                                workloads,
                                streams: capture_supervisor.status(),
                                matches: capture_supervisor.matches.clone(),
                                discovery_error: capture_supervisor.error.clone(),
                                bytes,
                                lines,
                            }))
                        },
                        Action::Logs(query) => {
                            Ok(Response::Logs(capture::query(&connection, requested, &query)?))
                        },
                        action => {
                            anyhow::ensure!(
                                available,
                                "Capture requires a verified cluster identity"
                            );

                            match &action {
                                Action::Manual { targets, start: true } => {
                                    anyhow::ensure!(
                                        synchronized && capture::policy(&connection)?.enabled,
                                        "Capture disabled or Pods not synchronized"
                                    );
                                    anyhow::ensure!(
                                        !targets.is_empty()
                                            && targets
                                                .iter()
                                                .all(|t| choices.iter().any(|p| p.uid == t.uid
                                                    && p.containers.contains(&t.container))),
                                        "One or more selected containers are no longer present"
                                    );
                                },
                                Action::AddRule(resource) => {
                                    anyhow::ensure!(
                                        synchronized
                                            && workloads.iter().any(|r| r.uid == resource.uid
                                                && r.kind == resource.kind
                                                && r.namespace == resource.namespace
                                                && r.name == resource.name),
                                        "Workload no longer present"
                                    );
                                },
                                Action::ToggleRule { enabled: true, .. } => {
                                    anyhow::ensure!(
                                        capture::policy(&connection)?.enabled,
                                        "Enable raw-log collection policy first"
                                    );
                                },
                                _ => {},
                            }

                            // Flush old streams before changing consent.
                            capture_supervisor.prepare_change(&action).await;
                            capture_config = None;

                            let mutation = (|| -> anyhow::Result<String> {
                                Ok(match action {
                                    Action::Manual { targets, start } => {
                                        capture::manual(
                                            &mut connection,
                                            requested,
                                            &targets,
                                            start,
                                        )?;
                                        format!(
                                            "{} manual capture for {} containers",
                                            if start { "Enabled" } else { "Stopped" },
                                            targets.len()
                                        )
                                    },
                                    Action::AddRule(resource) => {
                                        capture::add_rule(&connection, requested, &resource)?;
                                        format!(
                                            "Created paused capture rule for {} {}/{}",
                                            resource.kind.as_str(),
                                            resource.namespace.as_deref().unwrap_or(""),
                                            resource.name
                                        )
                                    },
                                    Action::ToggleRule { id, enabled } => {
                                        capture::toggle_rule(&connection, requested, id, enabled)?;
                                        format!(
                                            "Capture rule {id} {}",
                                            if enabled { "enabled" } else { "paused" }
                                        )
                                    },
                                    Action::DeleteRule(id) => {
                                        capture::delete_rule(&connection, requested, id)?;
                                        format!("Capture rule {id} deleted")
                                    },
                                    Action::Policy(policy) => {
                                        capture::save_policy(&mut connection, policy)?;
                                        "Updated raw-log capture and retention policy".into()
                                    },
                                    _ => unreachable!(),
                                })
                            })();

                            match capture::config(&connection, requested) {
                                Ok(c) => capture_config = Some(c),
                                Err(e) => {
                                    capture_supervisor.stop().await;
                                    return Err(e);
                                },
                            }

                            let detail = mutation?;
                            record_history_activity(
                                &connection,
                                requested,
                                "capture_config",
                                None,
                                &detail,
                                &tx,
                            );
                            Ok(Response::Saved)
                        },
                    }
                }
                .await
                .map_err(|e: anyhow::Error| e.to_string());
                let _ = reply.send(result);
            },
            BackendCommand::HistoryQuery { query, reply } => {
                let result = if Some(query.cluster) == cluster_id_main {
                    Fluxion::db::history::query(&connection, &query).map_err(|e| e.to_string())
                } else {
                    Err("Context changed".into())
                };
                let _ = reply.send(result);
            },
            BackendCommand::HistoryDetail { cluster, event, reply } => {
                let result = if Some(cluster) == cluster_id_main {
                    Fluxion::db::history::detail(&connection, cluster, event)
                        .map_err(|e| e.to_string())
                } else {
                    Err("Context changed".into())
                };
                let _ = reply.send(result);
            },
            BackendCommand::HistoryPolicy { policy, reply } => {
                let result = Fluxion::db::history::save_and_prune(
                    &mut connection,
                    policy,
                    Fluxion::db::history::now(),
                )
                .map_err(|e| e.to_string());
                let _ = reply.send(result);
            },
            BackendCommand::SearchDaThing(key) => {
                if Some(key.cluster_id) != cluster_id_main {
                    continue;
                }
                match storage.get(key).await {
                    Ok(Some(resource)) => {
                        let _ = tx.send(AppEvent::NavigateToResource(resource)).await;
                    },
                    Ok(None) => {
                        let _ = tx
                            .send(AppEvent::BackendError(
                                "Resource no longer available in current cache".into(),
                            ))
                            .await;
                    },
                    Err(error) => {
                        let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                    },
                }
            },

            BackendCommand::Search(term) => {
                if Some(term.cluster_id) != cluster_id_main {
                    continue;
                }
                match storage.search(term.cluster_id, &term.term).await {
                    Ok(items) => {
                        let _ = tx
                            .send(AppEvent::SearchResults { generation, term: term.term, items })
                            .await;
                    },
                    Err(error) => {
                        let _ = tx
                            .send(AppEvent::BackendError(format!("Search failed: {error}")))
                            .await;
                    },
                }
            },

            BackendCommand::FetchResourceYaml { resource, generation: requested } => {
                if requested != generation {
                    continue;
                }

                record_request(&tx, &resource, "GET YAML");

                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();
                    tokio::time::timeout(
                        Duration::from_secs(15),
                        Fluxion::cluster::operations::yaml(client, &resource),
                    )
                    .await?
                }
                .await;
                if let Some(id) = cluster_id_main {
                    record_operation(
                        &connection,
                        id,
                        &resource,
                        if result.is_ok() {
                            "Resource YAML fetched"
                        } else {
                            "Resource YAML fetch failed"
                        },
                        &tx,
                    );
                }

                match result {
                    Ok(yaml) => {
                        let _ = tx
                            .send(AppEvent::ResourceYaml { uid: resource.uid, generation, yaml })
                            .await;
                    },
                    Err(error) => {
                        let _ = tx
                            .send(AppEvent::BackendError(format!("YAML fetch failed: {error}")))
                            .await;
                    },
                }
            },
            BackendCommand::ReplaceResourceYaml {
                resource,
                generation: requested,
                original,
                edited,
            } => {
                if requested != generation {
                    continue;
                }

                record_request(&tx, &resource, "PUT YAML (dry-run then guarded replacement)");

                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();
                    tokio::time::timeout(
                        Duration::from_secs(30),
                        Fluxion::cluster::operations::replace_yaml(
                            client, &resource, &original, &edited,
                        ),
                    )
                    .await?
                }
                .await;

                if let Some(id) = cluster_id_main {
                    record_operation(
                        &connection,
                        id,
                        &resource,
                        if result.is_ok() {
                            "YAML replacement succeeded"
                        } else {
                            "YAML replacement failed or outcome unknown"
                        },
                        &tx,
                    );
                }

                let _ = tx.send(AppEvent::ManifestResult {
                    uid: resource.uid,
                    generation,
                    result: result.map_err(|error| format!(
                        "YAML replacement failed or outcome unknown; refresh before retrying: {error}"
                    )),
                }).await;
            },
            BackendCommand::FetchResourceEvents { resource, generation: requested } => {
                if requested != generation {
                    continue;
                }

                record_request(&tx, &resource, "LIST Events by involvedObject.uid");

                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();
                    tokio::time::timeout(
                        Duration::from_secs(15),
                        Fluxion::cluster::operations::events(client, &resource),
                    )
                    .await?
                }
                .await
                .map_err(|e| e.to_string());

                let _ = tx
                    .send(AppEvent::ResourceEvents { uid: resource.uid, generation, result })
                    .await;
            },
            BackendCommand::StartForward {
                resource,
                generation: requested,
                local,
                remote,
            } => {
                if requested != generation {
                    continue;
                }

                if forward_task.is_some() {
                    let _ = tx
                        .send(AppEvent::BackendError(
                            "Stop the current port-forward before starting another".into(),
                        ))
                        .await;
                    continue;
                }

                record_request(&tx, &resource, "PORTFORWARD listener");

                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();
                    Fluxion::cluster::operations::forward_listener(
                        client,
                        resource.clone(),
                        local,
                        remote,
                        tx.clone(),
                    )
                    .await
                }
                .await;

                match result {
                    Ok((port, task)) => {
                        forward_task = Some(LiveTask(task));
                        let endpoint = format!(
                            "127.0.0.1:{port} → {}/{}:{remote}",
                            resource.namespace.as_deref().unwrap_or(""),
                            resource.name
                        );
                        if let Some(id) = cluster_id_main {
                            record_operation(
                                &connection,
                                id,
                                &resource,
                                &format!("Port-forward listener opened: {endpoint}"),
                                &tx,
                            );
                        }
                        let _ = tx
                            .send(AppEvent::ForwardStatus { generation, endpoint: Some(endpoint) })
                            .await;
                    },
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::BackendError(format!("Port-forward failed: {e}")))
                            .await;
                    },
                }
            },
            BackendCommand::StopForward { generation: requested } => {
                if requested != generation {
                    continue;
                }

                stop_forward(&mut forward_task).await;

                if let Some(id) = cluster_id_main {
                    record_history_activity(
                        &connection,
                        id,
                        "operation",
                        None,
                        "Port-forward listener stopped",
                        &tx,
                    );
                }

                let _ = tx.send(AppEvent::ForwardStatus { generation, endpoint: None }).await;
            },
            BackendCommand::QuickAction { resource, generation: requested, action } => {
                if requested != generation {
                    continue;
                }

                record_request(
                    &tx,
                    &resource,
                    match action {
                        Fluxion::cluster::operations::QuickAction::Restart => {
                            "PATCH rollout restart (dry-run then guarded patch)"
                        },
                        Fluxion::cluster::operations::QuickAction::Delete => {
                            "DELETE (UID and version preconditions)"
                        },
                    },
                );

                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();
                    tokio::time::timeout(
                        Duration::from_secs(25),
                        Fluxion::cluster::operations::quick_action(client, &resource, action),
                    )
                    .await?
                }
                .await;

                if let Some(id) = cluster_id_main {
                    record_operation(
                        &connection,
                        id,
                        &resource,
                        &format!(
                            "{} request {}",
                            action.label(),
                            if result.is_ok() {
                                "accepted"
                            } else {
                                "failed or outcome unknown"
                            }
                        ),
                        &tx,
                    );
                }

                match result {
                    Ok(()) => {
                        let _ = tx.send(AppEvent::OperationNotice {
                            generation,
                            message: format!("{} request accepted for {}. Watch for actual resource changes.",
                                action.label(),
                                resource.name)
                        }).await;
                    },
                    Err(e) => {
                        let _ = tx
                            .send(AppEvent::BackendError(format!(
                                "{} request failed or outcome unknown: {e}",
                                action.label()
                            )))
                            .await;
                    },
                }
            },
            BackendCommand::OpenPodShell { resource, container, reply } => {
                record_request(&tx, &resource, "EXEC /bin/sh");
                let result = async {
                    let client = cluster
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("No active cluster"))?
                        .client
                        .clone();

                    let ns = resource
                        .namespace
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("Missing namespace"))?;

                    let pods: Api<Pod> = Api::namespaced(client, ns);
                    let pod =
                        tokio::time::timeout(Duration::from_secs(15), pods.get(&resource.name))
                            .await??;

                    anyhow::ensure!(
                        pod.metadata.uid.as_deref() == Some(resource.uid.as_str()),
                        "Pod was replaced; refresh the resource list"
                    );

                    let params = kube::api::AttachParams::interactive_tty().container(&container);
                    Ok::<_, anyhow::Error>(
                        tokio::time::timeout(
                            Duration::from_secs(15),
                            pods.exec(&resource.name, ["/bin/sh"], &params),
                        )
                        .await??,
                    )
                }
                .await
                .map_err(|error| error.to_string());

                if let Some(id) = cluster_id_main {
                    record_operation(
                        &connection,
                        id,
                        &resource,
                        if result.is_ok() {
                            "Pod shell attached"
                        } else {
                            "Pod shell attachment failed"
                        },
                        &tx,
                    );
                }

                if let Err(Ok(mut process)) = reply.send(result) {
                    process.abort();
                }
            },
            BackendCommand::FetchLogs(resource_ref) => {
                record_request(&tx, &resource_ref, "GET live logs");
                if let Err(error) = stop_live_logs(
                    &mut log_reader_task,
                    &mut log_writer_task,
                    &mut live_log_session,
                    &mut connection,
                )
                .await
                {
                    let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                }

                page_cursors = vec![None];
                page_index = 0;
                follow_live.store(true, std::sync::atomic::Ordering::Relaxed);
                cursor = None;
                source = None;

                let Some(cluster_id) = cluster_id_main else {
                    let _ = tx
                        .send(AppEvent::BackendError(
                            "Cannot fetch logs: no active cluster ID".into(),
                        ))
                        .await;
                    continue;
                };

                let Some(client) = cluster.as_ref().map(|cluster| cluster.client.clone()) else {
                    let _ = tx
                        .send(AppEvent::BackendError("No connected Kubernetes client".into()))
                        .await;
                    continue;
                };

                let valid = async {
                    let namespace = resource_ref
                        .namespace
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("Missing pod namespace"))?;
                    anyhow::ensure!(
                        resource_ref.kind == ResourceKind::Pod,
                        "Only pod logs are supported"
                    );
                    let api: Api<Pod> = Api::namespaced(client.clone(), namespace);
                    let pod =
                        tokio::time::timeout(Duration::from_secs(15), api.get(&resource_ref.name))
                            .await??;
                    anyhow::ensure!(
                        pod.metadata.uid.as_deref() == Some(resource_ref.uid.as_str()),
                        "Pod was replaced; refresh the resource list"
                    );
                    Ok::<_, anyhow::Error>(())
                }
                .await;

                if let Err(error) = valid {
                    record_operation(
                        &connection,
                        cluster_id,
                        &resource_ref,
                        "Live pod logs request failed validation",
                        &tx,
                    );
                    let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                    continue;
                }
                record_operation(
                    &connection,
                    cluster_id,
                    &resource_ref,
                    "Live pod logs requested (not historical capture)",
                    &tx,
                );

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

                let mut writer_conn = match storage.db_pool.get() {
                    Ok(conn) => conn,
                    Err(error) => {
                        let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                        continue;
                    },
                };

                let writer_tx = tx.clone();

                log_writer_task = Some(LiveTask(tokio::spawn(async move {
                    if let Err(e) = write_live_logs(
                        client,
                        &mut writer_conn,
                        cluster_id,
                        session_id,
                        &target,
                        writer_notify,
                        writer_tx.clone(),
                    )
                    .await
                    {
                        let _ = writer_tx
                            .send(AppEvent::BackendError(format!("Live log writer failed: {e}")))
                            .await;
                    }
                })));

                let reader_uid = resource_ref.uid.clone();
                let reader_session = LiveLogSession {
                    id: session_id,
                    target: CaptureTarget::Resource(resource_ref),
                    page_size: MAX_LOGS_PER_PAGE,
                    follow_live: false,
                    current_page: None,
                };

                let reader_pool = log_pool.clone();
                let reader_tx = tx.clone();
                let reader_follow = follow_live.clone();

                log_reader_task = Some(LiveTask(tokio::spawn(async move {
                    loop {
                        reader_notify.notified().await;

                        if !reader_follow.load(std::sync::atomic::Ordering::Relaxed) {
                            continue;
                        }

                        match reader_session.load_page(&reader_pool, None, MAX_LOGS_PER_PAGE).await
                        {
                            Ok(page) => {
                                let next_cursor = page.next_cursor;
                                let lines = page.logs.into_iter().map(LogLine::from_live).collect();
                                if reader_follow.load(std::sync::atomic::Ordering::Relaxed)
                                    && reader_tx
                                        .send(AppEvent::LogLine {
                                            uid: reader_uid.clone(),
                                            lines,
                                            next_cursor,
                                        })
                                        .await
                                        .is_err()
                                {
                                    break;
                                }
                            },
                            Err(error) => {
                                let _ = reader_tx
                                    .send(AppEvent::BackendError(format!(
                                        "Failed to read live logs: {error}"
                                    )))
                                    .await;
                                break;
                            },
                        }
                    }
                })));

                log::info!("Started live log session");
            },

            BackendCommand::CloseLogTab => {
                log::info!("Stopping log session");

                if let Err(error) = stop_live_logs(
                    &mut log_reader_task,
                    &mut log_writer_task,
                    &mut live_log_session,
                    &mut connection,
                )
                .await
                {
                    let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                }

                page_cursors = vec![None];
                page_index = 0;
                follow_live.store(true, std::sync::atomic::Ordering::Relaxed);
                cursor = None;
                source = None;
            },

            BackendCommand::LoadPage(action) => {
                let Some(session) = live_log_session.as_ref() else {
                    continue;
                };
                let CaptureTarget::Resource(resource) = &session.target else {
                    continue;
                };
                let uid = resource.uid.clone();

                // A forward request carries the cursor of the page the user
                // actually saw. Reject duplicate or stale navigation requests rather than skipping a page.
                let (desired, next) = match action {
                    PageActions::LoadNextPage { index, cursor }
                        if usize::from(index) == page_index + 1 =>
                    {
                        (usize::from(index), Some(cursor))
                    },
                    PageActions::LoadPrevPage(index)
                        if page_index > 0 && usize::from(index) == page_index - 1 =>
                    {
                        (usize::from(index), None)
                    },
                    _ => continue,
                };

                follow_live.store(false, std::sync::atomic::Ordering::Relaxed);
                let page_cursor = next.or_else(|| page_cursors.get(desired).copied().flatten());
                let result = session.load_page(&log_pool, page_cursor, MAX_LOGS_PER_PAGE).await;
                let result = result.map(|page| (page, desired));

                match result {
                    Ok((page, index)) => {
                        if let Some(cursor) = next {
                            page_cursors.truncate(index);
                            page_cursors.push(Some(cursor));
                        }
                        page_index = index;
                        let _ = tx
                            .send(AppEvent::LogPage {
                                uid,
                                index: index as u16,
                                next_cursor: page.next_cursor,
                                lines: page.logs.into_iter().map(LogLine::from_live).collect(),
                            })
                            .await;
                    },
                    Err(error) => {
                        let _ = tx.send(AppEvent::BackendError(error.to_string())).await;
                    },
                }
                follow_live.store(page_index == 0, std::sync::atomic::Ordering::Relaxed);
            },
        }
    }

    stop_forward(&mut forward_task).await;
    capture_supervisor.stop().await;

    if let Some(id) = cluster_id_main {
        record_history_activity(&connection, id, "session_end", None, "Fluxion closed", &tx);
    }

    if let Some(old) = supervisor.take() {
        old.stop().await;
    }

    if let Err(error) = stop_live_logs(
        &mut log_reader_task,
        &mut log_writer_task,
        &mut live_log_session,
        &mut connection,
    )
    .await
    {
        log::error!("Log cleanup failed: {error}");
    }

    log::info!("Backend command channel closed");
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::init();
    init_dirs()?;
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

    {
        let connection = storage.db_pool.get()?;
        create_log_table(&connection)?;
    }
    init_db(storage.db_pool.get()?)?;
    {
        let db = storage.db_pool.get()?;
        Fluxion::db::capture::init(&db)?;
    }

    // delete_tables(&mut storage.db_pool.get().unwrap());

    let mut fluxion = App::default();

    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(1024);
    let (bc_tx, bc_rx) = tokio::sync::mpsc::channel::<BackendCommand>(1024);
    let cleanup_pool = storage.db_pool.clone();
    let backend_task = tokio::task::spawn(async move {
        spawn_cluster_fetcher(tx, bc_rx, storage).await;
    });
    let backend_handle = BackendHandle { commands: bc_tx, events: rx };

    fluxion.state.backend_handle = Some(backend_handle);
    let result = fluxion.app().await;
    let mut backend_task = backend_task;
    if tokio::time::timeout(Duration::from_secs(3), &mut backend_task).await.is_err() {
        backend_task.abort();
        let _ = backend_task.await;
    }
    let cleanup = cleanup_pool.get()?.execute("DELETE FROM live_logs", []);
    cleanup?;
    result.map_err(|error| anyhow::anyhow!(error.to_string()))?;

    Ok(())
}
