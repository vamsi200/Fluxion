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
    BATCH_LIST_LIMIT, MEMORY_BATCH_LIMIT, api_info,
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
use k8s_openapi::{Resource, api::core::v1::PodCondition};
use kube::{Client, api::ListParams};
use rusqlite::{Connection, params};
use serde::de::DeserializeOwned;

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

    tokio::spawn(async move {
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

    ObjectStream { rx }
}

// fn generate_pods(count: usize) -> Vec<Pod> {
//     (0..count)
//         .map(|i| Pod {
//             owner_references: None,
//             uid: uuid::Uuid::new_v4().to_string(),
//             namespace: format!("namespace-{}", i % 100),
//             name: format!("pod-{i}"),
//             labels: String::new(),
//             status: Some(
//                 match i % 4 {
//                     0 => "Running",
//                     1 => "Pending",
//                     2 => "Succeeded",
//                     _ => "Failed",
//                 }
//                 .to_string(),
//             ),
//
//             pod_condition: Vec::new(),
//
//             resource_version: None,
//             creation_time: None,
//         })
//         .collect()
// }

#[derive(Debug, Clone, PartialEq)]
pub enum ResourceUpdate {
    Upsert(ResourceObject),
    Delete(ResourceKey),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DbCommand {
    WriteBatch,
    WriteRelationships,
    UpdateResource(ResourceUpdate),
    WriteHistory,
    DecompressBatch,
}

pub fn compress_object<T: serde::Serialize>(data: T) -> anyhow::Result<Vec<u8>> {
    Ok(zstd::encode_all(
        rmp_serde::to_vec_named(&data)?.as_slice(),
        1,
    )?)
}

pub fn decompress_object<T>(data: &[u8]) -> anyhow::Result<T>
where
    T: DeserializeOwned,
{
    let decompressed = zstd::decode_all(data)?;
    let object = rmp_serde::from_slice::<T>(&decompressed)?;

    Ok(object)
}

pub async fn handle_batches(
    connection: &mut Connection,
    stream: &mut ObjectStream,
    gui_tx: &tokio::sync::mpsc::Sender<AppEvent>,
    cluster_id: i64,
    db_command: DbCommand,
) -> anyhow::Result<()> {
    let mut batch_id = 0;

    while let Some(batch) = stream.rx.recv().await {
        let batch = batch?;

        let batch_len = batch.objects.len() as i64;

        if batch.page_idx < MEMORY_BATCH_LIMIT {
            if let Err(_) = gui_tx
                .send(AppEvent::ObjectLoaded {
                    batch_id,
                    page_idx: batch.page_idx,
                    batch_len,
                    scope: batch.scope.clone(),
                    object: batch.objects.clone(),
                })
                .await
            {
                log::info!("FAILED to send!");
            }
        }

        match db_command {
            DbCommand::WriteBatch => {
                write_batch(connection, batch.objects, cluster_id, batch_id, batch_len)?;
            }
            DbCommand::WriteRelationships => {
                todo!()
            }
            DbCommand::UpdateResource(resource) => {
                todo!()
            }
            _ => {}
        }

        batch_id += 1;
    }

    Ok(())
}

pub fn write_batch(
    connection: &mut Connection,
    objects: ObjectType,
    cluster_id: i64,
    batch_id: i64,
    batch_len: i64,
) -> anyhow::Result<()> {
    let tx = connection.transaction()?;
    let mut stmt = tx.prepare_cached(
        " INSERT INTO resources (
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
                    last_batch_id,
                    data_blob,
                    search_text
                )
                VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                    ?8, ?9, ?9, ?10, ?11, ?12, ?13
                )
                ON CONFLICT(cluster_id, uid) DO UPDATE SET
                    resource_version = excluded.resource_version,
                    namespace        = excluded.namespace,
                    name             = excluded.name,
                    updated_at       = excluded.updated_at,
                    labels_json      = excluded.labels_json,
                    last_batch_id    = excluded.last_batch_id,
                    data_blob        = excluded.data_blob,
                    search_text      = excluded.search_text
           ",
    )?;

    let (group_name, version) = api_info!(k8s_openapi::api::core::v1::Pod);
    let now = chrono::Utc::now().timestamp();

    match objects {
        ObjectType::Pods(pods) => {
            for pod in pods.as_slice() {
                let search_text = pod.search_data();

                let compressed_obj = compress_object(&pod)?;
                stmt.execute(params![
                    cluster_id,
                    &pod.uid,
                    &group_name,
                    &version,
                    &pod.resource_version,
                    search_text.resource.kind,
                    &pod.namespace,
                    &pod.name,
                    now,
                    pod.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }
        ObjectType::Nodes(nodes) => {
            for node in nodes.as_slice() {
                let search_text = node.search_data();
                let compressed_obj = compress_object(&node)?;
                stmt.execute(params![
                    cluster_id,
                    &node.uid,
                    &group_name,
                    &version,
                    &node.resource_version,
                    search_text.resource.kind,
                    "",
                    &node.name,
                    now,
                    node.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }

        ObjectType::Namespaces(ns) => {
            for ns in ns.as_slice() {
                let search_text = ns.search_data();
                let compressed_obj = compress_object(&ns)?;
                stmt.execute(params![
                    cluster_id,
                    &ns.uid,
                    &group_name,
                    &version,
                    &ns.resource_version,
                    search_text.resource.kind,
                    "",
                    &ns.name,
                    now,
                    ns.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }

        ObjectType::Deployments(dps) => {
            log::info!("inserting deployments..");
            for dp in dps.as_slice() {
                let search_text = dp.search_data();
                let compressed_obj = compress_object(&dp)?;
                stmt.execute(params![
                    cluster_id,
                    &dp.uid,
                    &group_name,
                    &version,
                    &dp.resource_version,
                    search_text.resource.kind,
                    dp.namespace,
                    &dp.name,
                    now,
                    dp.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }

        ObjectType::DaemonSets(ds) => {
            log::info!("inserting daemonsets..");
            for ds in ds.as_slice() {
                let search_text = ds.search_data();
                let compressed_obj = compress_object(&ds)?;
                stmt.execute(params![
                    cluster_id,
                    &ds.uid,
                    &group_name,
                    &version,
                    &ds.resource_version,
                    search_text.resource.kind,
                    ds.namespace,
                    &ds.name,
                    now,
                    ds.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }

        ObjectType::StatefulSets(sfs) => {
            log::info!("inserting statefulsets..");
            for sf in sfs.as_slice() {
                let search_text = sf.search_data();
                let compressed_obj = compress_object(&sf)?;
                stmt.execute(params![
                    cluster_id,
                    &sf.uid,
                    &group_name,
                    &version,
                    &sf.resource_version,
                    search_text.resource.kind,
                    sf.namespace,
                    &sf.name,
                    now,
                    sf.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }

        ObjectType::CronJobs(cj) => {
            log::info!("inserting cronjobs..");
            for cj in cj.as_slice() {
                let search_text = cj.search_data();
                let compressed_obj = compress_object(&cj)?;
                stmt.execute(params![
                    cluster_id,
                    &cj.uid,
                    &group_name,
                    &version,
                    &cj.resource_version,
                    search_text.resource.kind,
                    cj.namespace,
                    &cj.name,
                    now,
                    cj.labels,
                    batch_id,
                    compressed_obj,
                    search_text,
                ])?;
            }
        }
        _ => {}
    }

    let now = chrono::Utc::now().timestamp();
    tx.execute(
        "UPDATE ingestion_batches SET completed_at = ?1, item_count = ?2 WHERE batch_id = ?3",
        params![now, batch_len, batch_id],
    )?;

    drop(stmt);
    tx.commit()?;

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
