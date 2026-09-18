#![allow(unused)]

use eframe::NativeOptions;
use egui::{Color32, RichText, Sense, Vec2};

use crate::{
    model::{Namespace, Node},
    state::{Msg, ObjectType},
};

#[derive(PartialEq, Clone, Copy, Default)]
pub enum View {
    #[default]
    Overview,
    Nodes,
    Namespaces,
    Pods,
}

#[derive(Default)]
pub struct ViewState {
    pub view: View,
    pub selected_node: Option<String>,
    pub selected_namespace: Option<String>,
    pub selected_pod: Option<String>,
}

#[derive(Default)]
pub struct Data {
    pub node_data: Option<Vec<Node>>,
    pub namespace_data: Option<Vec<Namespace>>,
    pub error: Option<String>,
    pub loading: bool,
}

pub struct AppState {
    pub data: Data,
    pub view_state: ViewState,
}

impl AppState {}

impl Default for AppState {
    fn default() -> Self {
        Self {
            data: Data {
                node_data: None,
                namespace_data: None,
                error: None,
                loading: true,
            },
            view_state: ViewState::default(),
        }
    }
}

pub struct Theme {
    bg: Color32,
    group_label: Color32,
    item_fg: Color32,
    item_hover: Color32,
    item_active: Color32,
    active_fg: Color32,
    badge_bg: Color32,
    badge_fg: Color32,
    ico: Color32,
    border: Color32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: Color32::from_rgb(0x1a, 0x1d, 0x23),
            group_label: Color32::from_rgb(0x8a, 0x93, 0xa5),
            item_fg: Color32::from_rgb(0xd4, 0xd8, 0xe0),
            item_hover: Color32::from_rgb(0x25, 0x2a, 0x33),
            item_active: Color32::from_rgb(0x2d, 0x4a, 0x7a),
            active_fg: Color32::from_rgb(0xff, 0xff, 0xff),
            badge_bg: Color32::from_rgb(0x2a, 0x30, 0x3b),
            badge_fg: Color32::from_rgb(0x9a, 0xa4, 0xb4),
            ico: Color32::from_rgb(0x7c, 0x88, 0x9c),
            border: Color32::from_rgb(0x25, 0x2a, 0x33),
        }
    }
}

#[derive(Default)]
pub struct GroupOpen {
    nodes: bool,
    namespaces: bool,
}

impl GroupOpen {
    fn all_open() -> Self {
        Self {
            nodes: false,
            namespaces: false,
        }
    }
}

fn group(
    ui: &mut egui::Ui,
    t: &Theme,
    open: &mut bool,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);

    let arrow = if *open { "▼" } else { "▶" };
    let label_resp = ui
        .horizontal(|ui| {
            ui.add_space(6.0);
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(format!("{arrow}  {label}"))
                        .color(t.group_label)
                        .size(11.0)
                        .strong(),
                )
                .sense(Sense::click())
                .selectable(false),
            );
            if resp.clicked() {
                *open = !*open;
            }
        })
        .response;

    if *open {
        ui.indent(label, |ui| {
            add_contents(ui);
        });
    }
    let _ = label_resp;
}

pub fn sidebar(ui: &mut egui::Ui, state: &mut AppState, open: &mut GroupOpen, t: &Theme) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().indent = 14.0;

            group(ui, t, &mut open.nodes, "Nodes", |ui| {
                let ns_active = state.view_state.view == View::Nodes;
                if let Some(nodes) = &state.data.node_data {
                    for n in nodes {
                        let act = if let Some(name) = state.view_state.selected_node.as_ref() {
                            &n.name == name && ns_active
                        } else {
                            false
                        };

                        let name = n.name.clone();

                        item(ui, t, "📁", &name, None, act, || {
                            state.view_state.selected_node = Some(name.clone());
                            state.view_state.view = View::Nodes;
                        });
                    }
                }
            });

            group(ui, t, &mut open.namespaces, "Namespaces", |ui| {
                let ns_active = state.view_state.view == View::Namespaces;
                if let Some(namespaces) = &state.data.namespace_data {
                    for n in namespaces {
                        let act = if let Some(name) = state.view_state.selected_namespace.as_ref() {
                            &n.name == name && ns_active
                        } else {
                            false
                        };

                        let name = n.name.clone();

                        item(ui, t, "📁", &name, None, act, || {
                            state.view_state.selected_namespace = Some(name.clone());
                            state.view_state.view = View::Namespaces;
                        });
                    }
                }
            });
        });
}

fn item(
    ui: &mut egui::Ui,
    t: &Theme,
    icon: &str,
    label: &str,
    badge: Option<usize>,
    active: bool,
    on_click: impl FnOnce(),
) {
    let bg = if active {
        t.item_active
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active { t.active_fg } else { t.item_fg };

    let desired = Vec2::new(ui.available_width(), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    if resp.hovered() && !active {
        ui.painter().rect_filled(rect, 4.0, t.item_hover);
    }
    if active {
        ui.painter().rect_filled(rect, 4.0, bg);
    }

    // icon
    let icon_pos = rect.left_center() + Vec2::new(18.0, 0.0);
    ui.painter().text(
        icon_pos,
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(13.0),
        if active { t.active_fg } else { t.ico },
    );

    // label
    let text_pos = rect.left_center() + Vec2::new(34.0, 0.0);
    ui.painter().text(
        text_pos,
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        fg,
    );

    // badge
    if let Some(n) = badge {
        let txt = n.to_string();
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 34.0, rect.center().y - 9.0),
            Vec2::new(28.0, 18.0),
        );
        ui.painter().rect_filled(badge_rect, 9.0, t.badge_bg);
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            txt,
            egui::FontId::proportional(11.0),
            t.badge_fg,
        );
    }

    if resp.clicked() {
        on_click();
    }
}

pub struct App {
    pub state: AppState,
    pub open: GroupOpen,
    pub theme: Theme,
}

impl Default for App {
    fn default() -> Self {
        Self {
            state: AppState::default(),
            open: GroupOpen::default(),
            theme: Theme::default(),
        }
    }
}

impl App {
    pub fn app(mut self, mut msg: tokio::sync::mpsc::Receiver<Msg>) -> eframe::Result<()> {
        let options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };

        eframe::run_ui_native("App", options, move |ctx, _frame| {
            while let Ok(msg) = msg.try_recv() {
                match msg {
                    Msg::ObjectLoaded(obj) => match obj {
                        ObjectType::Nodes(nodes) => {
                            self.state.data.node_data = Some(nodes);
                            self.state.data.loading = false;
                            self.state.data.error = None;
                        }
                        ObjectType::Namespaces(namespaces) => {
                            self.state.data.namespace_data = Some(namespaces);
                            self.state.data.loading = false;
                            self.state.data.error = None;
                        }
                        _ => {}
                    },
                    Msg::ObjectFailed(err) => {
                        self.state.data.error = Some(err);
                        self.state.data.loading = false;
                    }
                }
            }

            if self.state.data.loading {
                ctx.request_repaint();
            }

            egui::containers::panel::Panel::left("left")
                .resizable(true)
                .default_size(240.0)
                .show(ctx, |ui| {
                    sidebar(ui, &mut self.state, &mut self.open, &self.theme);
                });
        })
    }
}
