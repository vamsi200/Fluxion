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
    BATCH_LIST_LIMIT, api_info,
    app::state::ObjectType,
    cluster::fetch::{fetch_namespaces, fetch_nodes, fetch_pods},
    model::resource::Pod,
    paginate,
    record_cmds::KubectlCommand,
};
use anyhow::Result;
use futures::Stream;
use k8s_openapi::{Resource, api::core::v1::PodCondition};
use kube::{Client, api::ListParams};
use rusqlite::{Connection, params};

pub struct ObjectBatch<T> {
    pub objects: Vec<T>,
    pub continue_token: Option<String>,
}

pub struct StreamBatch {
    pub objects: ObjectType,
    pub continue_token: Option<String>,
}

impl From<ObjectBatch<Pod>> for StreamBatch {
    fn from(value: ObjectBatch<Pod>) -> Self {
        todo!()
    }
}

pub struct ObjectStream {
    pub rx: tokio::sync::mpsc::Receiver<anyhow::Result<ObjectType>>,
}

impl Stream for ObjectStream {
    type Item = anyhow::Result<ObjectType>;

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
) -> ObjectStream {
    let (tx, rx) = tokio::sync::mpsc::channel(100);

    tokio::spawn(async move {
        tokio::join!(
            paginate!(client, sender, tx, fetch_pods, ObjectType::Pods),
            paginate!(client, sender, tx, fetch_namespaces, ObjectType::Namespaces),
            paginate!(client, sender, tx, fetch_nodes, ObjectType::Nodes),
        );
    });

    ObjectStream { rx }
}

fn generate_pods(count: usize) -> Vec<Pod> {
    (0..count)
        .map(|i| Pod {
            uid: uuid::Uuid::new_v4().to_string(),
            namespace: format!("namespace-{}", i % 100),
            name: format!("pod-{i}"),
            labels: String::new(),
            status: Some(
                match i % 4 {
                    0 => "Running",
                    1 => "Pending",
                    2 => "Succeeded",
                    _ => "Failed",
                }
                .to_string(),
            ),

            pod_condition: Vec::new(),

            resource_version: None,
            creation_time: None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum DbCommand {
    WriteBatch,
    UpdateBatch,
}

pub fn compress_object<T: serde::Serialize>(data: T) -> anyhow::Result<Vec<u8>> {
    Ok(zstd::encode_all(rmp_serde::to_vec(&data)?.as_slice(), 1)?)
}

pub async fn write_batch(
    stream: &mut ObjectStream,
    connection: &mut Connection,
    cluster_id: i64,
    batch_id: i64,
) -> anyhow::Result<()> {
    while let Some(obj) = stream.rx.recv().await {
        let obj = obj?;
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

        match obj {
            ObjectType::Pods(pods) => {
                let (group_name, version) = api_info!(k8s_openapi::api::core::v1::Pod);
                let kind = "kind"; //change this
                let now = chrono::Utc::now().timestamp();
                let search_text = "";
                for pod in pods.as_slice() {
                    let compressed = compress_object(pod)?;
                    stmt.execute(params![
                        cluster_id,
                        &pod.uid,
                        &group_name,
                        &version,
                        &pod.resource_version,
                        kind,
                        &pod.namespace,
                        &pod.name,
                        now,
                        pod.labels,
                        batch_id,
                        compressed,
                        search_text,
                    ])?;
                }
            }
            ObjectType::Namespaces(ns) => {
                for p in ns.as_slice() {
                    println!("{}", p.name);
                }
            }
            ObjectType::Nodes(ns) => {
                for p in ns.as_slice() {
                    println!("{}", p.name);
                }
            }

            _ => {}
        }

        drop(stmt);
        tx.commit()?;
    }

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
