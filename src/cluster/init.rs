// Fetch a paginated batch from Kubernetes.
// Parse resources.
// Persist the entire batch in one SQLite transaction.
// - serialize
// - compress using zstd
// - INSERT/UPSERT
// Update the bounded in-memory working set.
// Send relevant resources to:
// - GUI
// - search/indexer
// Fetch the next Kubernetes page.

#![allow(unused)]
use std::{
    sync::Arc,
    time::{Instant, UNIX_EPOCH},
};

use crate::{
    BATCH_LIST_LIMIT, MEMORY_BATCH_LIMIT,
    activity::{
        CaptureTarget, ContainerTarget, RawLog, ResourceRef, capture_container_logs,
        resolve_capture_targets,
    },
    api_info,
    app::{
        app::ResourceObject,
        query::ResourceKey,
        state::{AppEvent, ObjectType, ResourceScope},
    },
    cluster::{
        fetch::{
            FetchType, fetch_cronjobs, fetch_daemonsets, fetch_deployments,
            fetch_deployments_with_namespace, fetch_namespaces, fetch_nodes, fetch_pods,
            fetch_pods_with_namespace, fetch_services, fetch_services_with_namespace,
            fetch_statefulsets,
        },
        search::Searchable,
    },
    model::resource::Pod,
    paginate,
    record_cmds::KubectlCommand,
};
use anyhow::Result;
use futures::Stream;
use k8s_openapi::{Resource, api::core::v1::PodCondition, serde_json};
use kube::{Client, api::ListParams};
use rusqlite::{Connection, params};
use serde::de::DeserializeOwned;
use tokio::sync::Notify;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ResourceBatch {
    pub objects: ObjectType,
    pub page_idx: i64,
    pub scope: ResourceScope,
}

#[derive(Debug, Clone)]
pub struct ObjectBatch<T> {
    pub objects: Vec<T>,
    pub continue_token: Option<String>,
}

pub struct ObjectStream {
    pub rx: tokio::sync::mpsc::Receiver<anyhow::Result<ResourceBatch>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ObjectStream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Stream for ObjectStream {
    type Item = anyhow::Result<ResourceBatch>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.get_mut().rx.poll_recv(cx)
    }
}

pub fn get_objects_in_batches(
    client: Client,
    sender: tokio::sync::mpsc::Sender<KubectlCommand>,
    fetch_type: FetchType,
) -> ObjectStream {
    let (tx, rx) = tokio::sync::mpsc::channel(10_000);

    let task = tokio::spawn(async move {
        tokio::join!(
            paginate!(
                client,
                sender,
                tx,
                fetch_pods,
                [fetch_pods_with_namespace],
                ObjectType::Pods,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_namespaces,
                [],
                ObjectType::Namespaces,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_nodes,
                [],
                ObjectType::Nodes,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_deployments,
                [fetch_deployments_with_namespace],
                ObjectType::Deployments,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_daemonsets,
                [],
                ObjectType::DaemonSets,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_statefulsets,
                [],
                ObjectType::StatefulSets,
                fetch_type
            ),
            paginate!(
                client,
                sender,
                tx,
                fetch_cronjobs,
                [],
                ObjectType::CronJobs,
                fetch_type
            )
        );
    });

    ObjectStream { rx, task }
}

pub fn compress_object<T: serde::Serialize>(data: T) -> anyhow::Result<Vec<u8>> {
    Ok(zstd::encode_all(
        rmp_serde::to_vec_named(&data)?.as_slice(),
        1,
    )?)
}

pub fn decompress_object<T>(data: &[u8]) -> anyhow::Result<T>
where
    T: DeserializeOwned + std::fmt::Debug,
{
    let decompressed = zstd::decode_all(data)?;
    let object = rmp_serde::from_slice::<T>(&decompressed)?;

    Ok(object)
}

#[derive(Debug)]
pub struct CapturedLogBatch {
    pub target: ContainerTarget,
    pub logs: Vec<RawLog>,
}

pub async fn write_live_logs(
    client: Client,
    connection: &mut Connection,
    cluster_id: i64,
    session_id: Uuid,
    target: &CaptureTarget,
    notify: Arc<tokio::sync::Notify>,
    gui: tokio::sync::mpsc::Sender<AppEvent>,
) -> anyhow::Result<()> {
    let targets = resolve_capture_targets(&client, target, cluster_id).await?;
    anyhow::ensure!(
        !targets.is_empty(),
        "No eligible containers found for live logs"
    );
    let (log_channel_tx, mut log_channel_rx) = tokio::sync::mpsc::channel::<CapturedLogBatch>(1024);

    let mut captures = tokio::task::JoinSet::new();
    for target in targets {
        let client = client.clone();
        let tx = log_channel_tx.clone();

        let gui = gui.clone();
        captures.spawn(async move {
            if let Err(err) = capture_container_logs(&client, &target, &tx).await {
                let _ = gui
                    .send(AppEvent::BackendError(format!(
                        "Log stream {}/{}: {err}",
                        target.pod_name, target.container_name
                    )))
                    .await;
            }
        });
    }

    drop(log_channel_tx);

    let session_id = session_id.to_string();
    println!("inserted session_id: {session_id}");
    while let Some(captured) = log_channel_rx.recv().await {
        let tx = connection.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO live_logs (
                session_id,
                pod_uid,
                pod_name,
                container_name,
                timestamp,
                message
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;

            for log in captured.logs {
                let message = compress_object(&log)?;

                let s = stmt.execute(params![
                    session_id,
                    captured.target.pod_uid,
                    captured.target.pod_name,
                    captured.target.container_name,
                    log.timestamp,
                    message,
                ])?;
            }
        }

        // Temporary viewing cache: keep at most the most recent 50,000 lines per session.
        tx.execute("DELETE FROM live_logs WHERE session_id = ?1 AND id < (SELECT id FROM live_logs WHERE session_id = ?1 ORDER BY id DESC LIMIT 1 OFFSET 49999)",
            [&session_id])?;
        tx.commit()?;
        log::info!("committed..");
        notify.notify_one();
    }
    Ok(())
}

pub fn write_batch(
    connection: &mut Connection,
    objects: ObjectType,
    cluster_id: i64,
) -> anyhow::Result<()> {
    let tx = connection.transaction()?;
    write_batch_inner(&tx, objects, cluster_id)?;
    tx.commit()?;
    Ok(())
}

// Apply an observed watch delta atomically with its historical revision.
pub fn write_observed(
    connection: &mut Connection,
    objects: ObjectType,
    cluster_id: i64,
    source: &str,
) -> anyhow::Result<()> {
    let tx = connection.transaction()?;
    write_batch_inner(&tx, objects.clone(), cluster_id)?;
    crate::db::history::record_objects(
        &tx,
        cluster_id,
        &objects,
        source,
        crate::db::history::now(),
    )?;
    tx.commit()?;
    Ok(())
}
pub fn delete_observed(
    connection: &mut Connection,
    cluster_id: i64,
    uid: &str,
) -> anyhow::Result<()> {
    let tx = connection.transaction()?;
    if crate::db::history::enabled(&tx, cluster_id)? {
        crate::db::history::tombstone(&tx, cluster_id, uid, "deleted", crate::db::history::now())?;
    }
    tx.execute(
        "DELETE FROM resources WHERE cluster_id=?1 AND uid=?2",
        params![cluster_id, uid],
    )?;
    tx.commit()?;
    Ok(())
}

// Replace a kind only after the complete LIST was received and decoded.
pub fn replace_snapshot(
    connection: &mut Connection,
    objects: ObjectType,
    cluster_id: i64,
    kind: &crate::activity::ResourceKind,
) -> anyhow::Result<()> {
    let tx = connection.transaction()?;
    tx.execute(
        "DELETE FROM resources WHERE cluster_id = ?1 AND kind = ?2",
        rusqlite::params![cluster_id, kind],
    )?;

    write_batch_inner(&tx, objects.clone(), cluster_id)?;
    let at = crate::db::history::now();

    crate::db::history::record_objects(&tx, cluster_id, &objects, "snapshot", at)?;
    crate::db::history::reconcile_missing(&tx, cluster_id, kind, at)?;
    tx.commit()?;
    Ok(())
}

fn write_batch_inner(tx: &Connection, objects: ObjectType, cluster_id: i64) -> anyhow::Result<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO resources (
            cluster_id,
            uid,
            group_name,
            version,
            resource_version,
            kind,
            namespace,
            name,
            created_at,
            updated_at,
            labels_json,
            data_blob,
            search_text
        )
        VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7,
            ?8, ?9, ?9, ?10, ?11, ?12
        )
        ON CONFLICT(cluster_id, uid) DO UPDATE SET
            group_name       = excluded.group_name,
            version          = excluded.version,
            resource_version = excluded.resource_version,
            kind             = excluded.kind,
            namespace        = excluded.namespace,
            name             = excluded.name,
            updated_at       = excluded.updated_at,
            labels_json      = excluded.labels_json,
            data_blob        = excluded.data_blob,
            search_text      = excluded.search_text",
    )?;

    let now = chrono::Utc::now().timestamp();
    let mut metadata = tx.prepare_cached("UPDATE resources SET object_created_at = ?1, pod_status = ?2 WHERE cluster_id = ?3 AND uid = ?4")?;

    match objects {
        ObjectType::Extra(items) => {
            for item in items.iter() {
                let ar = crate::cluster::operations::descriptor(&item.kind)?;
                stmt.execute(params![
                    cluster_id,
                    &item.uid,
                    &ar.group,
                    &ar.version,
                    &item.resource_version,
                    &item.kind,
                    &item.namespace,
                    &item.name,
                    now,
                    "{}",
                    compress_object(item)?,
                    format!(
                        "{} {} {}",
                        item.name,
                        item.summary,
                        item.details
                            .iter()
                            .map(|(_, v)| v.as_str())
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                ])?;
                metadata.execute(params![
                    item.creation_time.as_ref().map(|t| t.0.as_second()),
                    None::<&str>,
                    cluster_id,
                    &item.uid
                ])?;
            }
        }

        ObjectType::Pods(pods) => {
            let (group_name, version) = api_info!(k8s_openapi::api::core::v1::Pod);

            for pod in pods.as_slice() {
                let search_data = pod.search_data();
                let compressed_obj = compress_object(pod)?;

                stmt.execute(params![
                    cluster_id,
                    &pod.uid,
                    &group_name,
                    &version,
                    &pod.resource_version,
                    search_data.resource.kind,
                    &pod.namespace,
                    &pod.name,
                    now,
                    &pod.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = pod.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![
                    created,
                    pod.status.as_deref(),
                    cluster_id,
                    &pod.uid
                ])?;
            }
        }

        ObjectType::Nodes(nodes) => {
            let (group_name, version) = api_info!(k8s_openapi::api::core::v1::Node);

            for node in nodes.as_slice() {
                let search_data = node.search_data();
                let compressed_obj = compress_object(node)?;

                stmt.execute(params![
                    cluster_id,
                    &node.uid,
                    &group_name,
                    &version,
                    &node.resource_version,
                    search_data.resource.kind,
                    None::<&str>,
                    &node.name,
                    now,
                    &node.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = node.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &node.uid])?;
            }
        }

        ObjectType::Namespaces(namespaces) => {
            let (group_name, version) = api_info!(k8s_openapi::api::core::v1::Namespace);

            for ns in namespaces.as_slice() {
                let search_data = ns.search_data();
                let compressed_obj = compress_object(ns)?;

                stmt.execute(params![
                    cluster_id,
                    &ns.uid,
                    &group_name,
                    &version,
                    &ns.resource_version,
                    search_data.resource.kind,
                    None::<&str>,
                    &ns.name,
                    now,
                    &ns.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = ns.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &ns.uid])?;
            }
        }

        ObjectType::Deployments(deployments) => {
            let (group_name, version) = api_info!(k8s_openapi::api::apps::v1::Deployment);
            log::info!("inserting deployments..");

            for dp in deployments.as_slice() {
                let search_data = dp.search_data();
                let compressed_obj = compress_object(dp)?;

                stmt.execute(params![
                    cluster_id,
                    &dp.uid,
                    &group_name,
                    &version,
                    &dp.resource_version,
                    search_data.resource.kind,
                    &dp.namespace,
                    &dp.name,
                    now,
                    &dp.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = dp.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &dp.uid])?;
            }
        }

        ObjectType::DaemonSets(daemonsets) => {
            let (group_name, version) = api_info!(k8s_openapi::api::apps::v1::DaemonSet);
            log::info!("inserting daemonsets..");

            for ds in daemonsets.as_slice() {
                let search_data = ds.search_data();
                let compressed_obj = compress_object(ds)?;

                stmt.execute(params![
                    cluster_id,
                    &ds.uid,
                    &group_name,
                    &version,
                    &ds.resource_version,
                    search_data.resource.kind,
                    &ds.namespace,
                    &ds.name,
                    now,
                    &ds.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = ds.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &ds.uid])?;
            }
        }

        ObjectType::StatefulSets(statefulsets) => {
            let (group_name, version) = api_info!(k8s_openapi::api::apps::v1::StatefulSet);
            log::info!("inserting statefulsets..");

            for sf in statefulsets.as_slice() {
                let search_data = sf.search_data();
                let compressed_obj = compress_object(sf)?;

                stmt.execute(params![
                    cluster_id,
                    &sf.uid,
                    &group_name,
                    &version,
                    &sf.resource_version,
                    search_data.resource.kind,
                    &sf.namespace,
                    &sf.name,
                    now,
                    &sf.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = sf.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &sf.uid])?;
            }
        }

        ObjectType::CronJobs(cronjobs) => {
            let (group_name, version) = api_info!(k8s_openapi::api::batch::v1::CronJob);
            log::info!("inserting cronjobs..");

            for cj in cronjobs.as_slice() {
                let search_data = cj.search_data();
                let compressed_obj = compress_object(cj)?;

                stmt.execute(params![
                    cluster_id,
                    &cj.uid,
                    &group_name,
                    &version,
                    &cj.resource_version,
                    search_data.resource.kind,
                    &cj.namespace,
                    &cj.name,
                    now,
                    &cj.labels,
                    compressed_obj,
                    search_data.terms.join(" "),
                ])?;
                let created = cj.creation_time.as_ref().map(|time| time.0.as_second());
                metadata.execute(params![created, None::<&str>, cluster_id, &cj.uid])?;
            }
        }

        _ => {}
    }

    drop(metadata);
    drop(stmt);

    Ok(())
}

pub fn get_batches(connection: &mut Connection) -> anyhow::Result<()> {
    let mut statement = connection.prepare("SELECT * from resources")?;

    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        println!("{:#?}", row);
    }

    Ok(())
}
