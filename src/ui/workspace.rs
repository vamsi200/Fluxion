use crate::{activity::ResourceRef, app::query::ResourceQuery};

pub type TabId = u64;

pub struct Workspace {
    pub tabs: Vec<WorkspaceTab>,
    pub active: Option<TabId>,
    pub next_id: TabId,
}

pub struct WorkspaceTab {
    pub id: TabId,
    pub title: String,
    pub cluster_id: i64,
    pub view: TabView,
}

pub enum TabView {
    Overview {
        namespace: Option<String>,
    },
    Collection {
        query: ResourceQuery,
        page: usize,
    },
    // Separate Tab for when clicking on a particular resource
    Resource {
        resource: ResourceRef,
        section: ResourceSection,
    },
}

#[derive(Debug, PartialEq)]
pub enum ResourceSection {
    Overview,
    YAML,
    Events,
    Relationships,
    Timeline,
    Logs,
}
