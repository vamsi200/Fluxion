#![allow(unused)]

use std::collections::HashMap;

use crate::{
    activity::{ResourceKind, ResourceRef},
    app::state::AppEvent,
    build_search_item,
    cluster::fetch::fetch_resource_ownership,
    model::resource::Pod,
    ui::cmd_palette::SearchItem,
};
use frizbee::{Config, Matcher, iter::FuzzyMatchExt};
use k8s_openapi::serde_json;
use kube::Client;
use rusqlite::{
    ToSql,
    types::{ToSqlOutput, Value},
};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchIndex {
    pub data: HashMap<String, SearchData>,
}

impl Default for SearchIndex {
    fn default() -> Self {
        Self { data: HashMap::new() }
    }
}

impl SearchIndex {
    pub fn insert(&mut self, data: SearchData) {
        self.data.insert(data.resource.uid.clone(), data);
    }

    pub fn get(&self, uid: &str) -> Option<&SearchData> {
        self.data.get(uid)
    }
}

pub trait Searchable {
    fn search_data(&self) -> SearchData;
}

// when the objects len is large aka if a context's no.of objects are huge, then write to disk
pub trait SearchStore {
    fn insert(&mut self, data: SearchData);
    fn insert_bulk(&mut self, data: Vec<SearchData>);
    fn remove(&mut self, resource: &ResourceRef);
    fn search(&self, query: &str) -> Vec<&SearchData>;
}

pub type SearchId = u32;
pub type ContextId = u32;
pub type KindId = u32;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchData {
    pub resource: ResourceRef,
    pub terms: Vec<String>,
}

impl SearchData {
    pub fn into_search_item(self) -> SearchItem {
        let r = self.resource;
        SearchItem::new(r.kind, r.uid, r.name, r.namespace)
    }

    pub fn search_item(&self) -> SearchItem {
        let r = &self.resource;
        SearchItem::new(r.kind.clone(), r.uid.clone(), r.name.clone(), r.namespace.clone())
    }

    pub fn index_text(&self) -> String {
        let r = &self.resource;
        let mut parts = vec![r.kind.as_str(), r.name.as_str(), r.uid.as_str()];
        parts.extend(r.namespace.as_deref());
        parts.extend(self.terms.iter().map(String::as_str));
        parts.join(" ")
    }
}

impl ToSql for SearchData {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let mut text = self.index_text();
        if let Some(version) = &self.resource.resource_version {
            text.push(' ');
            text.push_str(version);
        }
        Ok(ToSqlOutput::Owned(Value::Text(text)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OwnerRefData {
    pub resource_kind: ResourceKind,
    pub namespace: String,
    pub resource_name: String,
    pub resource_uid: String,
}

pub async fn search_box_data(
    _client: Client,
    required_data: OwnerRefData,
) -> anyhow::Result<SearchItem> {
    // Identity and scope are already known. A per-resource API request is unnecessary.
    Ok(SearchItem::new(
        required_data.resource_kind,
        required_data.resource_uid,
        required_data.resource_name,
        Some(required_data.namespace),
    ))
}

pub async fn index_cmds(
    _client: Client,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    mut index_cmds_rx: tokio::sync::mpsc::Receiver<AppEvent>,
) -> anyhow::Result<()> {
    while let Some(app_ev) = index_cmds_rx.recv().await {
        if let AppEvent::SearchDataAdded(data) = app_ev {
            let items = data.iter().map(SearchData::search_item).collect();
            tx.send(AppEvent::SearchItemsAdded(items)).await?;
            tx.send(AppEvent::SearchDataAdded(data)).await?;
        }
    }
    Ok(())
}
