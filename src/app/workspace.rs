#![allow(unused)]

use std::arch::x86_64;

use egui::{Pos2, Stroke, Ui, Vec2};
use egui::{Rect, RichText};

use crate::{
    activity::ResourceRef,
    app::query::ResourceQuery,
    ui::{
        OvTheme,
        logs::{DockLayout, log_tab},
        overview::Overview,
    },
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

#[derive(Debug)]
pub enum DockAction {
    CloseLogs(String),
    CloseTerminal(String),
}

pub enum DockContent {
    Logs,
    Terminal,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DockTab {
    Logs(String),
    Terminal(String),
    Operations,
}

pub struct DockSession {
    pub id: String,
    pub title: String,
    pub kind: String,
}

#[derive(Default)]
pub struct DockPane {
    pub open: bool,
    pub layout: DockLayout,
    pub sessions: Vec<DockSession>,
    pub active: Option<DockTab>,
}

impl DockPane {
    pub fn open_logs(&mut self, id: String, title: String) {
        if !self.sessions.iter().any(|s| s.id == id) {
            self.sessions.push(DockSession {
                id: id.clone(),
                title,
                kind: "logs".into(),
            });
        }

        self.active = Some(DockTab::Logs(id));
        self.open = true;
    }

    pub fn open_terminal(&mut self, id: String, title: String) {
        if !self.sessions.iter().any(|s| s.id == id) {
            self.sessions.push(DockSession {
                id: id.clone(),
                title,
                kind: "shell".into(),
            });
        }

        self.active = Some(DockTab::Terminal(id));
        self.open = true;
    }

    pub fn open_operations(&mut self) {
        self.active = Some(DockTab::Operations);
        self.open = true;
    }

    pub fn close_tab(&mut self, tab: &DockTab) -> Option<DockAction> {
        let action = match tab {
            DockTab::Logs(id) => DockAction::CloseLogs(id.clone()),
            DockTab::Terminal(id) => DockAction::CloseTerminal(id.clone()),
            DockTab::Operations => return None,
        };

        self.sessions.retain(|s| {
            &s.id
                != match tab {
                    DockTab::Logs(id) | DockTab::Terminal(id) => id,
                    DockTab::Operations => unreachable!(),
                }
        });

        if self.active.as_ref() == Some(tab) {
            self.active = self.sessions.last().map(|s| {
                if s.kind == "shell" {
                    DockTab::Terminal(s.id.clone())
                } else {
                    DockTab::Logs(s.id.clone())
                }
            });

            if self.active.is_none() {
                self.open = false;
            }
        }

        Some(action)
    }
}

pub fn dock_tabs(ui: &mut egui::Ui, t: &OvTheme, dock: &mut DockPane) -> Option<DockAction> {
    let mut close = None;
    let mut activate = None;
    let mut hide = false;
    let mut toggle_max = false;

    egui::Frame::NONE.fill(t.card_bg).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        ui.horizontal(|ui| {
            ui.set_height(30.0);

            for session in &dock.sessions {
                let tab = if session.kind == "shell" {
                    DockTab::Terminal(session.id.clone())
                } else {
                    DockTab::Logs(session.id.clone())
                };

                let active = dock.active.as_ref() == Some(&tab);
                let title: String = session.title.chars().take(20).collect();

                let (clicked, closed) = log_tab(
                    ui,
                    t,
                    &format!("{} · {}", session.kind, title),
                    active,
                    true,
                );

                if clicked {
                    activate = Some(tab.clone());
                }

                if closed {
                    close = Some(tab);
                }
            }

            let active = dock.active == Some(DockTab::Operations);
            let (clicked, _) = log_tab(ui, t, "Operations Log", active, false);

            if clicked {
                activate = Some(DockTab::Operations);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.add_space(6.0);

                if ui
                    .add(egui::Button::new(RichText::new("×").color(t.muted)).frame(false))
                    .on_hover_text("Hide")
                    .clicked()
                {
                    hide = true;
                }

                egui::ComboBox::from_id_salt("dock_layout")
                    .width(90.0)
                    .selected_text(RichText::new(dock.layout.label()).monospace().size(10.0))
                    .show_ui(ui, |ui| {
                        for layout in DockLayout::ALL {
                            ui.selectable_value(&mut dock.layout, layout, layout.label());
                        }
                    });

                if ui
                    .add(egui::Button::new(RichText::new("⛶ ").color(t.muted)).frame(false))
                    .on_hover_text("Maximize / restore")
                    .clicked()
                {
                    toggle_max = true;
                }
            });
        });
    });

    if let Some(tab) = activate {
        dock.active = Some(tab);
    }

    let action = close.and_then(|tab| dock.close_tab(&tab));

    if toggle_max {
        dock.layout = if dock.layout == DockLayout::Maximized {
            DockLayout::Bottom
        } else {
            DockLayout::Maximized
        };
    }

    if hide {
        dock.open = false;
    }

    action
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelContent {
    Logs,
    Terminal,
}

pub fn panel(
    ctx: &mut egui::Ui,
    t: &OvTheme,
    dock: &mut DockPane,
    content: impl FnOnce(&mut egui::Ui, &mut DockPane),
) -> Option<DockAction> {
    if !dock.open {
        return None;
    }

    let screen = ctx.content_rect();
    let frame = egui::Frame::NONE
        .fill(t.terminal_bg)
        .stroke(Stroke::new(1.0, t.card_border));

    let mut action = None;
    let layout = dock.layout;

    let render = |ui: &mut egui::Ui| {
        action = dock_tabs(ui, t, dock);
        content(ui, dock);
    };

    match layout {
        DockLayout::Bottom => {
            egui::Panel::bottom("dock_bottom")
                .resizable(true)
                .frame(frame)
                .show(ctx, render);
        }
        DockLayout::Right => {
            egui::Panel::right("dock_right")
                .resizable(true)
                .frame(frame)
                .show(ctx, render);
        }
        DockLayout::Floating => {
            egui::Window::new("dock_floating")
                .resizable(true)
                .default_size(Vec2::new(screen.width() * 0.76, screen.height() * 0.5))
                .frame(frame)
                .show(ctx.ctx(), render);
        }
        DockLayout::Maximized => {
            let rect = Rect::from_min_max(
                Pos2::new(screen.left(), screen.top() + 42.0),
                Pos2::new(screen.right(), screen.bottom() - 30.0),
            );

            egui::Window::new("dock_maximized")
                .title_bar(false)
                .movable(false)
                .resizable(false)
                .fixed_rect(rect)
                .frame(frame)
                .show(ctx.ctx(), render);
        }
    }

    action
}
