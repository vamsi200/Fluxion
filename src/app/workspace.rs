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
        }
        self.active = Some(id);
    }

    pub fn tab_ui(&mut self, ui: &mut Ui, t: &OvTheme) {
        ui.vertical(|ui| {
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

pub struct DockPane {
    pub open: bool,
    pub layout: DockLayout,
    pub sessions: Vec<DockSession>,
    pub active: Option<DockTab>,
    bottom_height: f32,
    right_width: Option<f32>,
    restore_layout: DockLayout,
    resize_origin: Option<(f32, f32)>,
}

impl Default for DockPane {
    fn default() -> Self {
        Self {
            open: false,
            layout: DockLayout::Bottom,
            sessions: Vec::new(),
            active: None,
            bottom_height: 300.0,
            right_width: None,
            restore_layout: DockLayout::Bottom,
            resize_origin: None,
        }
    }
}

impl DockPane {
    pub fn set_layout(&mut self, layout: DockLayout) {
        if layout == DockLayout::Maximized && self.layout != DockLayout::Maximized {
            self.restore_layout = self.layout;
        }
        if self.layout != layout {
            self.resize_origin = None;
        }
        self.layout = layout;
    }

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

        let closing_id = match tab {
            DockTab::Logs(id) | DockTab::Terminal(id) => id,
            DockTab::Operations => unreachable!(),
        };

        let index = self
            .sessions
            .iter()
            .position(|session| &session.id == closing_id)?;

        self.sessions.retain(|s| {
            &s.id
                != match tab {
                    DockTab::Logs(id) | DockTab::Terminal(id) => id,
                    DockTab::Operations => unreachable!(),
                }
        });

        if self.active.as_ref() == Some(tab) {
            self.active = self
                .sessions
                .get(index.min(self.sessions.len().saturating_sub(1)))
                .map(|s| {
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

pub fn dock_tabs(ui: &mut Ui, t: &OvTheme, dock: &mut DockPane) -> Option<DockAction> {
    let mut close = None;
    let mut activate = None;
    let mut hide = false;
    let mut next_layout = dock.layout;
    let mut toggle_max = false;

    // Reserve the complete header. Scrolling tabs can never push out the controls.
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width().max(1.0), 40.0));
    ui.painter().rect_filled(rect, 0.0, t.card_bg);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, t.card_border),
    );

    let controls_width = 184.0_f32.min(rect.width());
    let split = rect.right() - controls_width;
    let tabs = Rect::from_min_max(rect.min, egui::pos2(split.max(rect.left()), rect.bottom()));
    let controls = Rect::from_min_max(egui::pos2(split, rect.top()), rect.max);

    crate::ui::layout::region(ui, "dock_tab_list", tabs, |ui| {
        if tabs.width() < 1.0 {
            return;
        }
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::horizontal()
            .id_salt("dock_tab_strip")
            .max_width(tabs.width())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for session in &dock.sessions {
                        let tab = if session.kind == "shell" {
                            DockTab::Terminal(session.id.clone())
                        } else {
                            DockTab::Logs(session.id.clone())
                        };
                        let active = dock.active.as_ref() == Some(&tab);
                        let title = crate::ui::layout::short_label(&session.title, 28);
                        let (clicked, closed) = ui
                            .push_id(&session.id, |ui| {
                                log_tab(
                                    ui,
                                    t,
                                    &format!("{} · {}", session.kind, title),
                                    active,
                                    true,
                                )
                            })
                            .inner;
                        if clicked {
                            activate = Some(tab.clone());
                        }
                        if closed {
                            close = Some(tab);
                        }
                    }
                    let (clicked, _) = log_tab(
                        ui,
                        t,
                        "Operations Log",
                        dock.active == Some(DockTab::Operations),
                        false,
                    );
                    if clicked {
                        activate = Some(DockTab::Operations);
                    }
                });
            });
    });

    crate::ui::layout::region(ui, "dock_controls", controls, |ui| {
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("dock_layout")
                .width(88.0)
                .selected_text(RichText::new(next_layout.label()).size(10.0))
                .show_ui(ui, |ui| {
                    for layout in DockLayout::ALL {
                        ui.selectable_value(&mut next_layout, layout, layout.label());
                    }
                });
            if ui
                .add_sized([28.0, 28.0], egui::Button::new("⛶"))
                .on_hover_text("Maximize / restore")
                .clicked()
            {
                toggle_max = true;
            }
            if ui
                .add_sized([28.0, 28.0], egui::Button::new("×"))
                .on_hover_text("Hide dock")
                .clicked()
            {
                hide = true;
            }
        });
    });

    if let Some(tab) = activate {
        dock.active = Some(tab);
    }

    let action = close.and_then(|tab| dock.close_tab(&tab));
    if toggle_max {
        next_layout = if dock.layout == DockLayout::Maximized {
            dock.restore_layout
        } else {
            DockLayout::Maximized
        };
    }

    dock.set_layout(next_layout);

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

    let screen = ctx.available_rect_before_wrap();
    let frame = egui::Frame::NONE
        .fill(t.terminal_bg)
        .stroke(Stroke::new(1.0, t.card_border));

    let mut action = None;
    let layout = dock.layout;
    let viewport = ctx.ctx().content_rect();
    let height =
        crate::ui::layout::bounded_extent(dock.bottom_height, screen.height(), 180.0, 0.75);
    let width = crate::ui::layout::bounded_extent(
        dock.right_width.unwrap_or(screen.width() * 0.48),
        screen.width(),
        320.0,
        0.75,
    );

    // Only the resize handle updates the saved extent. Allocate exactly the
    // remaining rect and clip child layout; log content cannot change panel size.
    let render = |ui: &mut egui::Ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        if matches!(layout, DockLayout::Bottom | DockLayout::Right) {
            let rect = ui.available_rect_before_wrap();
            let bottom = layout == DockLayout::Bottom;
            let grip = Rect::from_min_size(
                rect.min,
                if bottom {
                    egui::vec2(rect.width(), 7.0)
                } else {
                    egui::vec2(7.0, rect.height())
                },
            );

            let response = ui
                .interact(
                    grip,
                    ui.make_persistent_id("dock_resize_grip"),
                    egui::Sense::click_and_drag(),
                )
                .on_hover_cursor(if bottom {
                    egui::CursorIcon::ResizeVertical
                } else {
                    egui::CursorIcon::ResizeHorizontal
                });

            if response.double_clicked() {
                if bottom {
                    dock.bottom_height = 300.0;
                } else {
                    dock.right_width = None;
                }
                dock.resize_origin = None;
                ui.ctx().request_repaint();
            }

            if response.drag_started() {
                if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                    dock.resize_origin = Some((
                        if bottom { pos.y } else { pos.x },
                        if bottom { height } else { width },
                    ));
                }
            }

            if response.dragged() {
                if let (Some((start, extent)), Some(pos)) =
                    (dock.resize_origin, ui.input(|i| i.pointer.interact_pos()))
                {
                    let coordinate = if bottom { pos.y } else { pos.x };
                    let requested = extent + start - coordinate;
                    if bottom {
                        dock.bottom_height = crate::ui::layout::bounded_extent(
                            requested,
                            screen.height(),
                            180.0,
                            0.75,
                        );
                    } else {
                        dock.right_width = Some(crate::ui::layout::bounded_extent(
                            requested,
                            screen.width(),
                            320.0,
                            0.75,
                        ));
                    }
                    ui.ctx().request_repaint();
                }
            } else if response.drag_stopped() {
                dock.resize_origin = None;
            }
            if response.hovered() || response.dragged() {
                ui.painter().rect_filled(grip, 0.0, t.accent);
            } else if bottom {
                ui.painter()
                    .hline(grip.x_range(), grip.top(), Stroke::new(1.0, t.card_border));
            } else {
                ui.painter()
                    .vline(grip.left(), grip.y_range(), Stroke::new(1.0, t.card_border));
            }
        }
        let (_, mut rect) =
            ui.allocate_space(ui.available_size().max(Vec2::ZERO).min(viewport.size()));
        if layout == DockLayout::Bottom {
            rect.min.y = (rect.min.y + 7.0).min(rect.max.y);
        }
        if layout == DockLayout::Right {
            rect.min.x = (rect.min.x + 7.0).min(rect.max.x);
        }
        crate::ui::layout::region(ui, "dock_contents", rect, |ui| {
            action = dock_tabs(ui, t, dock);
            if dock.open && ui.available_height() > 12.0 {
                let key = dock.active.clone();
                let (_, content_rect) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
                crate::ui::layout::region(ui, ("dock_session_content", key), content_rect, |ui| {
                    content(ui, dock)
                });
            }
        });
    };

    match layout {
        DockLayout::Bottom => {
            egui::Panel::bottom("dock_bottom")
                .exact_size(height)
                .resizable(false)
                .frame(frame)
                .show(ctx, render);
        }
        DockLayout::Right => {
            egui::Panel::right("dock_right")
                .exact_size(width)
                .resizable(false)
                .frame(frame)
                .show(ctx, render);
        }
        DockLayout::Floating => {
            egui::Window::new("Logs and sessions")
                .id(egui::Id::new("dock_floating"))
                .resizable(true)
                .default_size(Vec2::new(viewport.width() * 0.76, viewport.height() * 0.5))
                .min_size([
                    320.0_f32.min(viewport.width() * 0.9),
                    180.0_f32.min(viewport.height() * 0.9),
                ])
                .max_size(viewport.size() * 0.95)
                .frame(frame)
                .show(ctx.ctx(), render);
        }
        DockLayout::Maximized => {
            egui::Window::new("dock_maximized")
                .title_bar(false)
                .movable(false)
                .resizable(false)
                .fixed_rect(Rect::from_min_max(
                    Pos2::new(viewport.left(), viewport.top() + 48.0),
                    Pos2::new(
                        viewport.right(),
                        (viewport.bottom() - 30.0).max(viewport.top() + 48.0),
                    ),
                ))
                .frame(frame)
                .show(ctx.ctx(), render);
        }
    }
    action
}
