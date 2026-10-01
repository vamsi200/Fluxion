#![allow(unused)]

use std::sync::Arc;

use crate::{
    activity::ResourceKind,
    cluster::watch::ResourceEvent,
    model::resource::{Deployment, Namespace, Node, Pod},
    ui::search::{SearchItem, SearchItems},
};

#[derive(Debug, Clone)]
pub struct HistoryQuery {
    pub cluster_id: i64,
    pub from: i64,
    pub to: i64,

    pub kind: Option<ResourceKind>,
    pub uid: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResourceQuery {
    pub namespace: Option<String>,
    pub name: Option<String>,
    pub search_term: Option<String>,
    pub time_at: Option<i64>,
}

// Move this somewhere
#[derive(Debug, Clone)]
pub enum ResourceObject {
    Pod(Pod),
    Node(Node),
    Namespace(Namespace),
    Deployment(Deployment),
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
    /// Retrieve a single resource, checking the LRU cache before SQLite.
    async fn get(&self, key: ResourceKey) -> anyhow::Result<Option<Arc<ResourceObject>>>;

    /// Search all persisted resource metadata through FTS5.
    async fn search(&self, cluster_id: i64, term: &str) -> anyhow::Result<Vec<SearchItem>>;

    /// Retrieve historical resource states/events.
    async fn history(&self, query: HistoryQuery) -> anyhow::Result<Vec<ResourceObject>>;

    /// Get initial command-palette suggestions from memory.
    fn suggestions(&self) -> Vec<SearchItem>;
}

pub struct FluxionStorage {
    lru_cache: moka::future::Cache<String, Arc<ResourceObject>>,
    db_pool: r2d2::Pool<r2d2_sqlite::SqliteConnectionManager>,
}
