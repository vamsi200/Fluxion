#![allow(unused)]

use std::arch::x86_64;

use egui::Ui;

use crate::{
    activity::ResourceRef,
    app::query::ResourceQuery,
    ui::{OvTheme, overview::Overview},
};
pub type TabId = u64;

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
        page_size: usize,
    },
    // Separate Tab for when clicking on a particular resource
    Resource {
        resource: ResourceRef,
        section: ResourceSection,
    },
}

impl Default for TabView {
    fn default() -> Self {
        TabView::Overview { namespace: None }
    }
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

pub struct Workspace {
    pub overview: Overview,
    pub tabs: Vec<WorkspaceTab>,
    pub active: Option<TabId>,
    pub next_id: TabId,
}

impl Workspace {
    pub fn new() -> Workspace {
        Self {
            overview: Overview::default(),
            tabs: vec![],
            active: None,
            next_id: 0,
        }
    }

    pub fn open_tab(&mut self, id: TabId, cluster_id: i64, title: String, view: TabView) {
        if !self.tabs.iter().any(|x| x.id == id) {
            self.tabs.push(WorkspaceTab {
                id,
                cluster_id,
                title,
                view,
            });

            self.active = Some(id);
        }
    }

    pub fn tab_ui(&mut self, ui: &mut Ui, t: &OvTheme) {
        ui.vertical(|ui| {
            if self.tabs.is_empty() {
                for tab in &self.tabs {
                    if ui
                        .selectable_label(self.active == Some(tab.id), &tab.title)
                        .clicked()
                    {
                        self.active = Some(tab.id);
                    }
                }

                match self.active {
                    None => {
                        self.overview.overview_ui(ui, &t);
                    }
                    Some(active) => {
                        let Some(tab) = &self.tabs.iter().find(|x| x.id == active) else {
                            return;
                        };
                        match &tab.view {
                            TabView::Overview { namespace } => {
                                self.overview.overview_ui(ui, &t);
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
    }
}
