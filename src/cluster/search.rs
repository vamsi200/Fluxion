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
        Self {
            data: HashMap::new(),
        }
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

impl ToSql for SearchData {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let r = &self.resource;
        let mut parts = vec![format!("{:?}", r.kind), r.name.clone(), r.uid.to_string()];

        parts.extend(r.namespace.iter().cloned());
        parts.extend(r.resource_version.iter().cloned());
        parts.extend(self.terms.iter().cloned());

        Ok(ToSqlOutput::Owned(Value::Text(parts.join(" "))))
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
    client: Client,
    required_data: OwnerRefData,
) -> anyhow::Result<SearchItem> {
    let owner_refs = fetch_resource_ownership(
        client,
        required_data.resource_kind.clone(),
        required_data.namespace.as_ref(),
        &required_data.resource_name,
    )
    .await?;

    let object_name = owner_refs
        .as_ref()
        .and_then(|refs| refs.iter().find(|x| x.controller == Some(true)))
        .map(|owner| owner.name.clone())
        .unwrap_or_else(|| required_data.resource_name.clone());

    Ok(SearchItem {
        type_: required_data.resource_kind,
        uuid: required_data.resource_uid,
        resource_name: required_data.resource_name,
        object_name,
    })
}

pub async fn index_cmds(
    client: Client,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    mut index_cmds_rx: tokio::sync::mpsc::Receiver<AppEvent>,
) -> anyhow::Result<()> {
    let mut search_items = Vec::new();
    let mut search_data = Vec::new();

    while let Some(app_ev) = index_cmds_rx.recv().await {
        match app_ev {
            AppEvent::SearchDataAdded(obj) => {
                for data in &*obj {
                    let namespace = if data.resource.kind.is_cluster_scoped() {
                        data.resource.name.clone()
                    } else {
                        data.resource.namespace.clone().unwrap_or_default()
                    };

                    match data.resource.kind {
                        ResourceKind::Pod | ResourceKind::Namespace | ResourceKind::Node => {
                            let item_data = build_search_item!(
                                client,
                                data.resource.kind.clone(),
                                namespace,
                                data.resource.name.clone(),
                                data.resource.uid.clone()
                            );

                            search_items.push(item_data);
                        }

                        _ => {}
                    }
                }

                search_data.extend(obj);
            }

            _ => {}
        }

        tx.send(AppEvent::SearchItemsAdded(std::mem::take(
            &mut search_items,
        )))
        .await?;

        tx.send(AppEvent::SearchDataAdded(std::mem::take(&mut search_data)))
            .await?;
    }

    Ok(())
}
