#![allow(unused)]

use std::collections::HashMap;

use crate::{
    activity::{ResourceKind, ResourceRef},
    model::resource::Pod,
};
use frizbee::{Config, Matcher, iter::FuzzyMatchExt};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchIndex {
    pub data: HashMap<Uuid, SearchData>,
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
        self.data.insert(data.resource.uid, data);
    }

    pub fn get(&self, uid: &Uuid) -> Option<&SearchData> {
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

#[derive(Debug, Clone, PartialEq)]
pub struct SearchData {
    pub resource: ResourceRef,
    pub terms: Vec<String>,
}

pub fn search_object(haystack: &[SearchData], search: &str) -> anyhow::Result<Uuid> {
    let mut matcher = Matcher::new(search, &Config::default());

    let mut best: Option<(usize, u16)> = None;

    for (index, entry) in haystack.iter().enumerate() {
        let score = matcher
            .match_list(&entry.terms)
            .iter()
            .map(|x| x.score)
            .max();

        if let Some(score) = score {
            if best.is_none_or(|(_, best_score)| score > best_score) {
                best = Some((index, score));
            }
        }
    }

    let (index, _) = best.ok_or_else(|| anyhow::anyhow!("no match"))?;

    Ok(haystack[index].resource.uid)
}
