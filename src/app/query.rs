#![allow(unused)]
use std::{collections::BTreeMap, sync::Arc};

use crate::{
    ROWS_PER_PAGE, SEARCH_RESULT_LIMIT,
    activity::{CaptureTarget, RawLog, ResourceKind},
    app::{app::ResourceObject, state::ObjectType},
    build_search_item,
    cluster::{
        init::decompress_object,
        search::{OwnerRefData, Searchable, search_box_data},
        watch::ResourceEvent,
    },
    collect_objects,
    db::resources,
    model::resource::{CronJob, DaemonSet, Deployment, Namespace, Node, Pod, StatefulSet},
    ui::cmd_palette::{SearchItem, SearchItems},
};

use kube::Client;
use r2d2::{Pool, PooledConnection};
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{
    Connection, fallible_streaming_iterator::FallibleStreamingIterator, params, types::Value,
};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct HistoryQuery {
    pub cluster_id: i64,
    pub from: i64,
    pub to: i64,

    pub kind: Option<ResourceKind>,
    pub uid: Option<String>,
}

// Should be like this:
// ResourceQuery
//    kind       = Pod
//    namespace  = default
//    filter     = Pending
//    sort       = NameAsc
//    limit      = 100
#[derive(Debug, Clone, Default)]
pub struct ResourceQuery {
    pub kind: ResourceKind,
    pub namespace: Option<String>,
    pub name: Option<String>,
    pub filter: ResourceFilter,
    pub sort: ResourceSort,
    pub search_term: Option<String>,
    pub time_at: Option<i64>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, Default)]
pub enum ResourceFilter {
    #[default]
    None,
    //PodStatus(PodStatus),
    Label {
        key: String,
        val: Option<String>,
    },
    Running,
    Pending,
    CrashLoopBackOff,
    NeedsAttention,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, Default)]
pub enum ResourceSort {
    #[default]
    Relevance,
    NameAsc,
    NameDesc,
    AgeAsc,
    AgeDesc,
}

impl std::fmt::Display for ResourceSort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let out = match self {
            ResourceSort::Relevance => "Relevance",
            ResourceSort::NameAsc => "Name A -> Z",
            ResourceSort::NameDesc => "Name Z -> A",
            ResourceSort::AgeAsc => "Age <",
            ResourceSort::AgeDesc => "Age >",
        };

        writeln!(f, "{}", out)
    }
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct ResourceKey {
    pub cluster_id: i64,
    pub uid: String,
}

fn fts_literal(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

fn fts_prefix(term: &str) -> String {
    format!("{}*", fts_literal(term))
}

// load SearchItems from the initial thread.
// Maybe in the future add recently searched, frequently accessed, etc..
// this is the flow, after typing something in command palette:
// "nginx" > FTS5 MATCH > SearchItem { cluster_id, uid, kind, name...}
//  user selects
//  get(cluster_id, uid) > Moka
//    - hit  = ResourceObject
//    - miss = SQLite blob > Zstd > RMP > ResourceObject

use std::future::Future;

pub trait ResourceStore: Send + Sync {
    fn get(
        &self,
        key: ResourceKey,
    ) -> impl Future<Output = anyhow::Result<Option<Arc<ResourceObject>>>> + Send;

    fn search(
        &self,
        cluster_id: i64,
        term: &str,
    ) -> impl Future<Output = anyhow::Result<Vec<SearchItem>>> + Send;

    fn history(
        &self,
        query: HistoryQuery,
    ) -> impl Future<Output = anyhow::Result<Vec<ResourceObject>>> + Send;

    fn get_batch(
        &self,
        key: ResourceKey,
        query: ResourceQuery,
        page_idx: i64,
    ) -> impl Future<Output = anyhow::Result<Option<ObjectType>>> + Send;

    fn locate(
        &self,
        cluster_id: i64,
        query: ResourceQuery,
        uid: &str,
    ) -> impl Future<Output = anyhow::Result<Option<usize>>> + Send;

    fn suggestion(
        &self,
        cluster_id: i64,
    ) -> impl Future<Output = anyhow::Result<Vec<SearchItem>>> + Send;
}

fn decompress_resource(kind: ResourceKind, blob: &[u8]) -> anyhow::Result<ResourceObject> {
    Ok(match kind {
        ResourceKind::Pod => ResourceObject::Pod(decompress_object::<Pod>(blob)?),
        ResourceKind::Node => ResourceObject::Node(decompress_object::<Node>(blob)?),
        ResourceKind::Namespace => ResourceObject::Namespace(decompress_object::<Namespace>(blob)?),
        ResourceKind::Deployment => {
            ResourceObject::Deployment(decompress_object::<Deployment>(blob)?)
        }
        ResourceKind::DaemonSet => ResourceObject::DaemonSet(decompress_object::<DaemonSet>(blob)?),
        ResourceKind::StatefulSet => {
            ResourceObject::StatefulSet(decompress_object::<StatefulSet>(blob)?)
        }
        ResourceKind::CronJob => ResourceObject::CronJob(decompress_object::<CronJob>(blob)?),
        ResourceKind::Job
        | ResourceKind::ReplicaSet
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::ServiceAccount
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::Role
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRole
        | ResourceKind::ClusterRoleBinding => ResourceObject::Extra(decompress_object::<
            crate::model::extra::ExtraResource,
        >(blob)?),
        other => {
            return anyhow::bail!("Unsupported resource kind: {:?}", other); // return error properly.
        }
    })
}

#[derive(Clone)]
pub struct FluxionStorage {
    pub lru_cache: moka::future::Cache<ResourceKey, Arc<ResourceObject>>,
    pub db_pool: r2d2::Pool<r2d2_sqlite::SqliteConnectionManager>,
}

impl FluxionStorage {
    pub fn new(db_path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let manager = r2d2_sqlite::SqliteConnectionManager::file(db_path);

        let db_pool = r2d2::Pool::builder().max_size(4).build(manager)?;

        Ok(Self {
            lru_cache: moka::future::Cache::builder().max_capacity(1_000).build(),
            db_pool,
        })
    }
}

impl ResourceStore for FluxionStorage {
    async fn get(&self, key: ResourceKey) -> anyhow::Result<Option<Arc<ResourceObject>>> {
        if let Some(resource_obj) = self.lru_cache.get(&key).await {
            return Ok(Some(resource_obj));
        }

        let pool = self.db_pool.clone();
        let cluster_id = key.cluster_id.clone();
        let uid = key.uid.clone();

        let res = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<ResourceObject>> {
            let conn = pool.get()?;
            let mut stmt = conn.prepare_cached(
                "SELECT kind, data_blob FROM resources
                 WHERE cluster_id = ?1 AND uid = ?2",
            )?;
            let mut rows = stmt.query(params![cluster_id, uid])?;

            let Some(row) = rows.next()? else {
                return Ok(None);
            };

            let kind: ResourceKind = row.get(0)?;
            let blob: Vec<u8> = row.get(1)?;
            let obj = decompress_resource(kind, &blob)?;
            Ok(Some(obj))
        })
        .await??;

        let res = res.map(Arc::new);

        if let Some(obj) = &res {
            self.lru_cache.insert(key, Arc::clone(obj)).await;
        }

        Ok(res)
    }

    async fn search(&self, cluster_id: i64, term: &str) -> anyhow::Result<Vec<SearchItem>> {
        let pool = self.db_pool.clone();
        let term = fts_prefix(term);

        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<SearchItem>> {
            let conn = pool.get()?;

            let mut stmt = conn.prepare_cached(
                "SELECT r.kind, r.uid, r.name, r.namespace
             FROM fts_resources
             JOIN resources AS r ON r.rowid = fts_resources.rowid
             WHERE fts_resources MATCH ?1
               AND r.cluster_id = ?2
             ORDER BY fts_resources.rank
             LIMIT ?3",
            )?;

            let mut rows = stmt.query(params![term, cluster_id, SEARCH_RESULT_LIMIT])?;
            let mut search_items = Vec::new();

            while let Some(row) = rows.next()? {
                let kind: ResourceKind = row.get(0)?;
                let uid: String = row.get(1)?;
                let name: String = row.get(2)?;
                let namespace: Option<String> = row.get(3)?;

                search_items.push(SearchItem {
                    type_: kind,
                    uuid: uid,
                    resource_name: name.clone(),
                    object_name: namespace.unwrap_or(name),
                });
            }

            Ok(search_items)
        })
        .await?
    }

    async fn history(&self, query: HistoryQuery) -> anyhow::Result<Vec<ResourceObject>> {
        let pool = self.db_pool.clone();
        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<ResourceObject>> {
            let conn = pool.get()?;
            anyhow::ensure!(crate::db::history::enabled(&conn, query.cluster_id)?, "History unavailable for this cluster");
            let floor = crate::db::history::floor(&conn, crate::db::history::Mode::Revisions)?;

            // HistoryQuery uses Unix seconds, persisted observation times use milliseconds.
            let from = query.from.checked_mul(1000).ok_or_else(|| anyhow::anyhow!("Invalid start time"))?;
            let to = query.to.checked_mul(1000).and_then(|v|v.checked_add(999)).ok_or_else(|| anyhow::anyhow!("Invalid end time"))?;

            anyhow::ensure!(from <= to && from >= floor, "Invalid or expired history range");

            let mut stmt = conn.prepare("SELECT kind,data_blob FROM resource_history WHERE cluster_id=?1 AND observed_at BETWEEN ?2 AND ?3 AND (?4 IS NULL OR kind=?4) AND (?5 IS NULL OR uid=?5) AND event_type NOT IN ('deleted','missing') ORDER BY observed_at,event_id LIMIT 1001")?;
            let mut rows = stmt.query(params![query.cluster_id, from, to, query.kind, query.uid])?;
            let mut result = Vec::new();

            while let Some(row) = rows.next()? {
                anyhow::ensure!(result.len()<1000, "History range exceeds 1000 revisions; narrow the query");
                let kind: ResourceKind = row.get(0)?;
                let blob: Vec<u8>=row.get(1)?;
                result.push(decompress_resource(kind, &blob)?);
            }

            Ok(result)
        }).await?
    }

    async fn get_batch(
        &self,
        key: ResourceKey,
        query: ResourceQuery,
        page_idx: i64,
    ) -> anyhow::Result<Option<ObjectType>> {
        let pool = self.db_pool.clone();
        let built = build_resource_query(&key, &query, page_idx, ROWS_PER_PAGE)?;

        let objects = tokio::task::spawn_blocking(move || -> anyhow::Result<ObjectType> {
            let conn = pool.get()?;
            let mut stmt = conn.prepare_cached(&built.sql)?;
            let mut rows = stmt.query(rusqlite::params_from_iter(built.params.iter()))?;

            let objects = match query.kind {
                ResourceKind::Pod => collect_objects!(
                    rows,
                    ResourceKind::Pod,
                    ResourceObject::Pod,
                    ObjectType::Pods
                ),

                ResourceKind::Node => collect_objects!(
                    rows,
                    ResourceKind::Node,
                    ResourceObject::Node,
                    ObjectType::Nodes
                ),

                ResourceKind::Namespace => collect_objects!(
                    rows,
                    ResourceKind::Namespace,
                    ResourceObject::Namespace,
                    ObjectType::Namespaces
                ),

                ResourceKind::Deployment => collect_objects!(
                    rows,
                    ResourceKind::Deployment,
                    ResourceObject::Deployment,
                    ObjectType::Deployments
                ),

                ResourceKind::StatefulSet => collect_objects!(
                    rows,
                    ResourceKind::StatefulSet,
                    ResourceObject::StatefulSet,
                    ObjectType::StatefulSets
                ),

                ResourceKind::DaemonSet => collect_objects!(
                    rows,
                    ResourceKind::DaemonSet,
                    ResourceObject::DaemonSet,
                    ObjectType::DaemonSets
                ),
                ResourceKind::CronJob => collect_objects!(
                    rows,
                    ResourceKind::CronJob,
                    ResourceObject::CronJob,
                    ObjectType::CronJobs
                ),
                kind @ (ResourceKind::Job
                | ResourceKind::ReplicaSet
                | ResourceKind::Service
                | ResourceKind::Ingress
                | ResourceKind::NetworkPolicy
                | ResourceKind::ConfigMap
                | ResourceKind::Secret
                | ResourceKind::PersistentVolumeClaim
                | ResourceKind::ServiceAccount
                | ResourceKind::PersistentVolume
                | ResourceKind::StorageClass
                | ResourceKind::Role
                | ResourceKind::RoleBinding
                | ResourceKind::ClusterRole
                | ResourceKind::ClusterRoleBinding) => {
                    collect_objects!(rows, kind, ResourceObject::Extra, ObjectType::Extra)
                }
                _ => {
                    return anyhow::bail!("invalid resource kind: {:?}", query.kind);
                }
            };

            Ok(objects)
        })
        .await?;

        Ok(Some(objects?))
    }

    async fn suggestion(&self, cluster_id: i64) -> anyhow::Result<Vec<SearchItem>> {
        let pool = self.db_pool.clone();

        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<SearchItem>> {
            let conn = pool.get()?;
            let mut stmt =
                conn.prepare_cached("SELECT kind, data_blob FROM resources WHERE cluster_id = ?1")?;

            let mut rows = stmt.query([cluster_id])?;
            let mut search_items = Vec::new();

            while let Some(row) = rows.next()? {
                let kind: ResourceKind = row.get(0)?;
                let blob: Vec<u8> = row.get(1)?;
                let obj = decompress_resource(kind, &blob)?;

                if let Some(item) = obj.search_item() {
                    search_items.push(item);
                }
            }

            Ok(search_items)
        })
        .await?
    }

    async fn locate(
        &self,
        cluster_id: i64,
        query: ResourceQuery,
        uid: &str,
    ) -> anyhow::Result<Option<usize>> {
        anyhow::ensure!(
            query.time_at.is_none(),
            "Historical observations use the history query API"
        );

        let key = ResourceKey {
            cluster_id,
            uid: uid.to_owned(),
        };

        let PreparedResourceQuery {
            sql: where_clause,
            mut params,
        } = build_where(&key, &query);

        let order = resource_order(&query.sort);
        let sql = format!(
            "SELECT position FROM (SELECT resources.uid, ROW_NUMBER() OVER ({order}) - 1 AS position FROM resources {where_clause}) WHERE uid = ?"
        );

        params.push(Value::Text(key.uid));
        let pool = self.db_pool.clone();
        tokio::task::spawn_blocking(move || -> anyhow::Result<Option<usize>> {
            use rusqlite::OptionalExtension;
            let conn = pool.get()?;
            let position: Option<i64> = conn
                .query_row(&sql, rusqlite::params_from_iter(params.iter()), |row| {
                    row.get(0)
                })
                .optional()?;
            position
                .map(|index| usize::try_from(index / ROWS_PER_PAGE).map_err(anyhow::Error::from))
                .transpose()
        })
        .await?
    }
}

#[derive(Debug, Clone)]
pub struct ResourceTableState {
    pub query: ResourceQuery,
    pub current_page: usize,
    pub pages: BTreeMap<usize, ObjectType>,
    pub selected_uid: Option<String>,
}

pub struct PreparedResourceQuery {
    pub sql: String,
    pub params: Vec<Value>,
}

fn build_where(key: &ResourceKey, query: &ResourceQuery) -> PreparedResourceQuery {
    let mut sql = String::from("WHERE resources.cluster_id = ?");
    let mut params = vec![Value::Integer(key.cluster_id)];

    if query.kind != ResourceKind::All {
        sql.push_str(" AND resources.kind = ?");
        params.push(Value::Text(query.kind.as_str().to_string()));
    }

    // None means all namespaces.
    if let Some(namespace) = &query.namespace {
        sql.push_str(" AND resources.namespace = ?");
        params.push(Value::Text(namespace.clone()));
    }

    if let Some(search) = query
        .search_term
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sql.push_str(
            " AND resources.rowid IN (
                SELECT rowid
                FROM fts_resources
                WHERE fts_resources MATCH ?
            )",
        );

        params.push(Value::from(fts_prefix(search)));
    }

    if let Some(name) = &query.name {
        sql.push_str(" AND resources.name = ?");
        params.push(Value::Text(name.clone()));
    }
    match &query.filter {
        ResourceFilter::Running | ResourceFilter::Pending | ResourceFilter::CrashLoopBackOff => {
            let status = match &query.filter {
                ResourceFilter::Running => "Running",
                ResourceFilter::Pending => "Pending",
                _ => "CrashLoopBackOff"
            };
            sql.push_str(" AND resources.pod_status = ?");
            params.push(Value::Text(status.into()));
        }
        ResourceFilter::NeedsAttention => sql.push_str(" AND resources.kind = 'Pod' AND (resources.pod_status IS NULL OR resources.pod_status <> 'Running')"),
        ResourceFilter::Label { key, val } => {
            sql.push_str(" AND EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(resources.labels_json) THEN resources.labels_json ELSE '{}' END) WHERE key = ?");
            params.push(Value::Text(key.clone()));
            if let Some(value) = val {
                sql.push_str(" AND value = ?");
                params.push(Value::Text(value.clone()));
            }
            sql.push(')');
        }
        ResourceFilter::None => {}
    }
    PreparedResourceQuery { sql, params }
}

fn resource_order(sort: &ResourceSort) -> &'static str {
    match sort {
        ResourceSort::NameAsc => "ORDER BY resources.name ASC, resources.uid ASC",
        ResourceSort::NameDesc => "ORDER BY resources.name DESC, resources.uid DESC",
        ResourceSort::AgeAsc => {
            "ORDER BY resources.object_created_at IS NULL, resources.object_created_at DESC, resources.uid ASC"
        }
        ResourceSort::AgeDesc => {
            "ORDER BY resources.object_created_at IS NULL, resources.object_created_at ASC, resources.uid ASC"
        }
        _ => "ORDER BY resources.name ASC, resources.uid ASC",
    }
}

pub fn build_resource_query(
    key: &ResourceKey,
    query: &ResourceQuery,
    page_idx: i64,
    page_size: i64,
) -> anyhow::Result<PreparedResourceQuery> {
    anyhow::ensure!(
        page_idx >= 0 && page_size > 0,
        "Invalid pagination parameters"
    );

    anyhow::ensure!(
        query.time_at.is_none(),
        "Historical observations use the history query API"
    );

    let offset = page_idx
        .checked_mul(page_size)
        .ok_or_else(|| anyhow::anyhow!("Page offset overflow"))?;

    let PreparedResourceQuery {
        sql: where_clause,
        mut params,
    } = build_where(key, query);

    let mut sql = format!("SELECT resources.data_blob FROM resources {where_clause}");

    sql.push(' ');
    sql.push_str(resource_order(&query.sort));

    sql.push_str(" LIMIT ? OFFSET ?");

    params.push(Value::Integer(page_size));
    params.push(Value::Integer(offset));

    Ok(PreparedResourceQuery { sql, params })
}

pub struct LogsCommitted {
    pub session_id: Uuid,
    pub latest_log_id: i64,
    pub line_count: usize,
}

#[derive(Debug)]
pub struct LiveLogSession {
    pub id: Uuid,
    pub target: CaptureTarget,
    pub page_size: usize,
    pub follow_live: bool,
    pub current_page: Option<LogPage>,
}

pub enum LiveLogEvent {
    InitialFetchComplete {
        session_id: Uuid,
    },
    LogsCommitted {
        session_id: Uuid,
        latest_log_id: i64,
        line_count: usize,
    },
    Error {
        session_id: Uuid,
        message: String,
    },
}

#[derive(Debug)]
pub struct LiveLogRow {
    pub log: RawLog,
    pub pod_name: String,
    pub container: String,
}

#[derive(Debug)]
pub struct LogPage {
    pub logs: Vec<LiveLogRow>,
    pub next_cursor: Option<i64>,
    pub previous_cursor: Option<i64>,
}

impl LiveLogSession {
    pub async fn load_page(
        &self,
        pool: &Pool<SqliteConnectionManager>,
        cursor: Option<i64>,
        limit: usize,
    ) -> anyhow::Result<LogPage> {
        let read_connection = pool.get()?;
        let mut stmt = read_connection.prepare_cached(
            "SELECT id, message, COALESCE(pod_name, pod_uid), container_name
                    FROM live_logs
                    WHERE session_id = ?1
                    AND (?2 IS NULL OR id < ?2)
                    ORDER BY id DESC
                    LIMIT ?3",
        )?;

        let rows = stmt.query_map(
            params![self.id.to_string(), cursor, (limit + 1) as i64],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )?;

        let mut logs: Vec<(i64, LiveLogRow)> = Vec::new();

        for row in rows {
            let (id, data, pod_name, container) = row?;
            let log: RawLog = decompress_object(&data)?;
            logs.push((
                id,
                LiveLogRow {
                    log,
                    pod_name,
                    container,
                },
            ));
        }

        let has_more = logs.len() > limit;
        logs.truncate(limit);

        let next_cursor = if has_more {
            logs.last().map(|(id, _)| *id)
        } else {
            None
        };

        let logs = logs.into_iter().map(|(_, row)| row).collect();

        Ok(LogPage {
            previous_cursor: cursor,
            next_cursor,
            logs,
        })
    }
}
