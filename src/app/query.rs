#![allow(unused)]
use std::sync::Arc;

use crate::{
    SEARCH_RESULT_LIMIT,
    activity::ResourceKind,
    app::{app::ResourceObject, state::ObjectType},
    build_search_item,
    cluster::{
        init::decompress_object,
        search::{OwnerRefData, Searchable, search_box_data},
        watch::ResourceEvent,
    },
    db::resources,
    model::resource::{Deployment, Namespace, Node, Pod},
    ui::search::{SearchItem, SearchItems},
};

use kube::Client;
use rusqlite::{Connection, params};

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
#[derive(Debug, Clone)]
pub struct ResourceQuery {
    pub kind: Option<ResourceKind>,
    pub namespace: Option<String>,
    pub name: Option<String>,
    pub filter: ResourceFilter,
    pub sort: ResourceSort,
    pub search_term: Option<String>,
    pub time_at: Option<i64>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum ResourceFilter {
    None,
    //PodStatus(PodStatus),
    Label { key: String, val: Option<String> },
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum ResourceSort {
    Relevance,
    NameAsc,
    NameDesc,
    AgeAsc,
    AgeDesc,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct ResourceKey {
    pub cluster_id: i64,
    pub uid: String,
}

// Before typing, load SearchItems using suggestions(), fetched from the LRU cache.
// Maybe in the future add recently searched, frequently accessed, etc..
// this is the flow, after typing something in command palette:
// "nginx" > FTS5 MATCH > SearchItem { cluster_id, uid, kind, name...}
//  user selects
//  get(cluster_id, uid) > Moka
//    - hit  = ResourceObject
//    - miss = SQLite blob > Zstd > RMP > ResourceObject

trait ResourceStore: Send + Sync {
    /// Retrieve a single resource, checking the LRU cache before SQLite. (for CmdPallete)
    async fn get(&self, key: ResourceKey) -> anyhow::Result<Option<Arc<ResourceObject>>>;

    /// Search all persisted resource metadata through FTS5.
    async fn search(&self, cluster_id: i64, term: &str) -> anyhow::Result<Vec<SearchItem>>;

    /// Retrieve historical resource states/events.
    async fn history(&self, query: HistoryQuery) -> anyhow::Result<Vec<ResourceObject>>;

    /// Get initial command-palette suggestions from memory.
    fn suggestions(&self) -> Vec<SearchItem>;

    /// Retrieve a complete persisted batch/page for collection views.
    async fn get_batch(
        &self,
        cluster_id: i64,
        batch_id: i64,
        query: ResourceQuery,
    ) -> anyhow::Result<Option<ObjectType>>;
}

pub struct FluxionStorage {
    pub lru_cache: moka::future::Cache<ResourceKey, Arc<ResourceObject>>,
    pub db_pool: r2d2::Pool<r2d2_sqlite::SqliteConnectionManager>,
    pub in_memory_batches: Vec<ObjectType>,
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
            let obj = match kind {
                ResourceKind::Pod => ResourceObject::Pod(decompress_object::<Pod>(&blob)?),
                _ => anyhow::bail!("Unsupported resource kind: {:?}", kind),
            };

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
        let term = term.to_owned();

        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<SearchItem>> {
            let conn = pool.get()?;
            let mut stmt = conn.prepare_cached(
                "SELECT r.kind, r.data_blob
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
                let blob: Vec<u8> = row.get(1)?;

                let obj = match kind {
                    ResourceKind::Pod => ResourceObject::Pod(decompress_object::<Pod>(&blob)?),
                    _ => anyhow::bail!("Unsupported resource kind: {:?}", kind),
                };

                if let Some(item) = obj.search_item() {
                    search_items.push(item);
                }
            }

            Ok(search_items)
        })
        .await?
    }

    async fn history(&self, query: HistoryQuery) -> anyhow::Result<Vec<ResourceObject>> {
        todo!()
    }

    fn suggestions(&self) -> Vec<SearchItem> {
        self.in_memory_batches
            .iter()
            .flat_map(|x| x.search_items())
            .collect()
    }

    async fn get_batch(
        &self,
        cluster_id: i64,
        batch_id: i64,
        query: ResourceQuery,
    ) -> anyhow::Result<Option<ObjectType>> {
        todo!()
    }
}
