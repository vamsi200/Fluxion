#![allow(unused)]

use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};

use eframe::{Frame, NativeOptions};
use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use tokio::sync::{Notify, mpsc::error::TryRecvError};

use crate::{
    model::{ConfigMap, Deployment, Namespace, Node, NodeStatus, Pod, Secret, ServiceAccount},
    query::convert_time,
    setup::{
        CONFIG_DIR, Config, DiscoveredConfig, InitConfig, build_init_config, connect_to_cluster,
        construct_config, get_init_config, get_kube_contexts, load_resources, write_init_config,
    },
    state::{ConfigLoadType, ConfigState, Msg, ObjectType},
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

#[derive(PartialEq, Clone, Copy, Default)]
pub enum SetupView {
    #[default]
    Boot,
    ConfigSource,
    ContextSelection,
    Main,
}

#[derive(Default)]
pub struct AppState {
    pub data: Data,
    pub msg: Option<Msg>,
    pub view_state: ViewState,
    pub setup_view: SetupView,
    pub config_state_channel: Option<tokio::sync::mpsc::Receiver<ConfigState>>,
    pub config_channel: Option<tokio::sync::mpsc::Sender<ClusterConfigInfo>>,
    pub msg_recv_channel: Option<tokio::sync::mpsc::Receiver<Msg>>,
    pub do_fetch: Arc<Notify>,
}

impl AppState {}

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
    open: &mut bool,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);

    let arrow = if *open { "▼" } else { "▶" };
    let resp = ui
        .horizontal(|ui| {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{arrow} {}", label.to_uppercase()))
                        .monospace()
                        .color(colors::FG_3)
                        .size(10.0),
                )
                .sense(Sense::click())
                .selectable(false),
            )
        })
        .inner;

    if resp.clicked() {
        *open = !*open;
    }

    if *open {
        ui.indent(label, |ui| {
            add_contents(ui);
        });
    }
}

pub fn sidebar(ui: &mut egui::Ui, state: &mut AppState, open: &mut GroupOpen) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().indent = 14.0;

            let nodes_active = state.view_state.view == View::Nodes;
            let resp = ui
                .horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new("NODES")
                                .monospace()
                                .color(if nodes_active {
                                    colors::FG
                                } else {
                                    colors::FG_3
                                })
                                .size(10.0),
                        )
                        .sense(Sense::click())
                        .selectable(false),
                    )
                })
                .inner;

            if resp.clicked() {
                state.view_state.view = View::Nodes;
            }

            group(ui, &mut open.namespaces, "Namespaces", |ui| {
                let ns_active = state.view_state.view == View::Namespaces;
                if let Some(namespaces) = &state.data.namespace_data {
                    for n in namespaces {
                        let act = if let Some(name) = state.view_state.selected_namespace.as_ref() {
                            &n.name == name && ns_active
                        } else {
                            false
                        };

                        let name = n.name.clone();

                        item(ui, "▪", &name, None, act, || {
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
    icon: &str,
    label: &str,
    badge: Option<usize>,
    active: bool,
    on_click: impl FnOnce(),
) {
    let fg = if active { colors::FG } else { colors::FG_1 };

    let desired = Vec2::new(ui.available_width(), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    if active {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
        let rail = egui::Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height()));
        ui.painter().rect_filled(rail, 0, colors::ACCENT);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
    }

    // icon
    let icon_pos = rect.left_center() + Vec2::new(18.0, 0.0);
    ui.painter().text(
        icon_pos,
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::monospace(11.0),
        if active { colors::ACCENT } else { colors::FG_3 },
    );

    // label
    let text_pos = rect.left_center() + Vec2::new(34.0, 0.0);
    ui.painter().text(
        text_pos,
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::monospace(12.5),
        fg,
    );

    if let Some(n) = badge {
        let txt = n.to_string();
        let badge_size = Vec2::new(26.0, 16.0);
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(
                rect.right() - badge_size.x - 8.0,
                rect.center().y - badge_size.y / 2.0,
            ),
            badge_size,
        );
        ui.painter().rect_filled(badge_rect, 2, colors::BG_1);
        ui.painter().rect_stroke(
            badge_rect,
            2,
            egui::Stroke::new(1.0, colors::LINE_2),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            txt,
            egui::FontId::monospace(10.0),
            colors::FG_2,
        );
    }

    if resp.clicked() {
        on_click();
    }
}

pub struct OvTheme {
    pub card_bg: Color32,
    pub card_border: Color32,
    pub title: Color32,
    pub key: Color32,
    pub value: Color32,
    pub muted: Color32,
    pub ok: Color32,
    pub warn: Color32,
}

impl Default for OvTheme {
    fn default() -> Self {
        Self {
            card_bg: Color32::from_rgb(0x1f, 0x23, 0x2a),
            card_border: Color32::from_rgb(0x2c, 0x32, 0x3d),
            title: Color32::from_rgb(0xe6, 0xea, 0xf0),
            key: Color32::from_rgb(0x8a, 0x93, 0xa5),
            value: Color32::from_rgb(0xd4, 0xd8, 0xe0),
            muted: Color32::from_rgb(0x6b, 0x74, 0x84),
            ok: Color32::from_rgb(0x6c, 0xc9, 0x7a),
            warn: Color32::from_rgb(0xe0, 0xa4, 0x5c),
        }
    }
}

fn card<R>(
    ui: &mut egui::Ui,
    t: &OvTheme,
    title: &str,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::frame::Frame::NONE
        .fill(t.card_bg)
        .stroke(Stroke::new(1.0, t.card_border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(280.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).color(t.title).size(13.0).strong());
                ui.add_space(8.0);

                ui.spacing_mut().item_spacing.y = 4.0;
                body(ui)
            })
            .inner
        })
        .inner
}

fn row(ui: &mut egui::Ui, t: &OvTheme, k: &str, v: &str, v_color: Color32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(110.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(RichText::new(k).color(t.key).size(12.0));
            },
        );
        ui.label(RichText::new(v).color(v_color).size(12.0));
    });
}

fn s<'a>(val: &'a Option<String>) -> &'a str {
    val.as_deref().unwrap_or("-")
}

fn s_vec<'a>(val: &'a Option<Vec<String>>) -> &'a [String] {
    val.as_deref().unwrap_or_default()
}

pub fn node_overview(ui: &mut egui::Ui, n: &Node, t: &OvTheme) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);

            let roles = s_vec(&n.roles);

            card(ui, t, "Node", |ui| {
                row(ui, t, "roles", &roles.join(", "), t.value);
                row(ui, t, "kubernetes", s(&n.version), t.value);
                row(ui, t, "OS", &n.sys_info.as_ref().unwrap().os, t.muted);
                row(ui, t, "arch", &n.sys_info.as_ref().unwrap().arch, t.value);
                row(
                    ui,
                    t,
                    "internal IP",
                    &n.internal_ip.as_ref().unwrap().join(", "),
                    t.value,
                );
                // row(ui, t, "unschedulable", &n., t.value);
            });

            // card(ui, t, "Capacity / Allocatable", |ui| {
            //     row(
            //         ui,
            //         t,
            //         "cpu",
            //         &format!("{} / {}", n.cpu.cap, n.cpu.alloc),
            //         t.value,
            //     );
            //     row(
            //         ui,
            //         t,
            //         "memory",
            //         &format!("{} / {}", n.memory.cap, n.memory.alloc),
            //         t.value,
            //     );
            //     row(
            //         ui,
            //         t,
            //         "pods",
            //         &format!("{} / {}", n.pods.cap, n.pods.alloc),
            //         t.value,
            //     );
            // });

            // card(ui, t, "Conditions", |ui| {
            //     if n.conditions.is_empty() {
            //         row(ui, t, "", "none", t.muted);
            //     } else {
            //         for c in &n.conditions {
            //             let color = if c.status == "True" { t.ok } else { t.muted };
            //             row(ui, t, &c.type_, &c.status, color);
            //         }
            //     }
            // });
            //
            // card(ui, t, "Taints", |ui| {
            //     if n.taints.is_empty() {
            //         row(ui, t, "", "none", t.muted);
            //     } else {
            //         for tt in &n.taints {
            //             let v = format!("{}:{}", tt.value, tt.effect);
            //             row(ui, t, &tt.key, &v, t.warn);
            //         }
            //     }
            // });
        });
    });
}

#[derive(PartialEq, Clone, Copy)]
pub enum Health {
    Ok,
    Warn,
    Err,
}

impl Health {
    fn color(self, t: &OvTheme) -> Color32 {
        match self {
            Health::Ok => t.ok,
            Health::Warn => t.warn,
            Health::Err => Color32::from_rgb(0xe0, 0x5c, 0x5c),
        }
    }
}

// fn pod_health(p: &Pod) -> (Health, &'static str) {
//     match p.pod_condition.as_str() {
//         "Running" if p.ready => (Health::Ok, "Running"),
//         "Running" => (Health::Warn, "Running (not ready)"),
//         "Succeeded" => (Health::Ok, "Succeeded"),
//         "Pending" => (Health::Warn, "Pending"),
//         "Failed" => (Health::Err, "Failed"),
//         _ => (Health::Warn, "Unknown"),
//     }
// }

fn view_head(ui: &mut egui::Ui, t: &OvTheme, kind: &str, name: &str, chip: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(kind).color(t.muted).size(11.0).strong());
        ui.label(RichText::new(name).color(t.title).size(16.0).strong());

        if let Some(text) = chip {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let bg = t.card_bg;
                egui::frame::Frame::NONE
                    .fill(bg)
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).color(t.key).size(11.0));
                    });
            });
        }
    });
    ui.add_space(12.0);
}

pub fn namespace_view(
    ui: &mut egui::Ui,
    ns: &Namespace,
    pods: &[Pod],
    deployments: &[Deployment],
    services: &[ServiceAccount],
    configmaps: &[ConfigMap],
    secrets: &[Secret],
    t: &OvTheme,
    on_nav: &mut dyn FnMut(&str, &str), // (kind, name) for row clicks
) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        view_head(ui, t, "namespace", &ns.name, Some(&format!("age 0")));

        let failing = pods.iter().filter(|p| true).count();
        let running = pods.iter().filter(|p| false).count();
        let degraded = deployments.iter().filter(|d| false).count();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);

            card(ui, t, "Summary", |ui| {
                row(ui, t, "pods", &pods.len().to_string(), t.value);
                row(
                    ui,
                    t,
                    "deployments",
                    &deployments.len().to_string(),
                    t.value,
                );
                row(ui, t, "services", &services.len().to_string(), t.value);
                row(ui, t, "configmaps", &configmaps.len().to_string(), t.value);
                row(ui, t, "secrets", &secrets.len().to_string(), t.value);
            });

            card(ui, t, "Health", |ui| {
                row(ui, t, "pods running", &running.to_string(), t.ok);
                let fail_color = if failing > 0 {
                    Health::Err.color(t)
                } else {
                    t.muted
                };
                row(ui, t, "pods failing", &failing.to_string(), fail_color);
                let deg_color = if degraded > 0 {
                    Health::Err.color(t)
                } else {
                    t.muted
                };
                row(
                    ui,
                    t,
                    "workloads degraded",
                    &degraded.to_string(),
                    deg_color,
                );
            });
        });

        ui.add_space(16.0);

        collection_table(ui, t, pods, deployments, on_nav);
    });
}

fn collection_table(
    ui: &mut egui::Ui,
    t: &OvTheme,
    pods: &[Pod],
    deployments: &[Deployment],
    on_nav: &mut dyn FnMut(&str, &str),
) {
    let total = pods.len() + deployments.len();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("resources in this namespace")
                .color(t.muted)
                .size(12.0),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{} objects", total))
                    .color(t.key)
                    .size(12.0),
            );
        });
    });
    ui.add_space(6.0);

    if total == 0 {
        ui.label(RichText::new("no resources").color(t.muted).size(12.0));
        return;
    }

    TableBuilder::new(ui)
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(100.0)) // kind
        .column(Column::remainder()) // name
        .column(Column::exact(180.0)) // status
        .column(Column::exact(80.0)) // age
        .header(24.0, |mut header| {
            for label in ["kind", "name", "status", "age"] {
                header.col(|ui| {
                    ui.label(RichText::new(label).color(t.key).size(11.0).strong());
                });
            }
        })
        .body(|body| {
            body.rows(24.0, total, |mut r| {
                let idx = r.index();

                // let (kind, name, status_text, status_color, age): (
                //     &str,
                //     &str,
                //     String,
                //     Color32,
                //     &str,
                // ) = if idx < deployments.len() {
                //     let d = &deployments[idx];
                //     // let (h, label, frac) = workload_health(d);
                //     (
                //         "Deployment",
                //         &d.name,
                //         format!("{label} · {frac}"),
                //         h.color(t),
                //         &d.age,
                //     )
                // } else {
                //     let p = &pods[idx - deployments.len()];
                //     let (h, label) = pod_health(p);
                //     ("Pod", &p.name, label.to_string(), h.color(t), &p.age)
                // };

                r.col(|ui| {
                    ui.label(RichText::new("").color(t.muted).size(12.0));
                });
                r.col(|ui| {
                    ui.label(RichText::new("").color(t.value).size(12.0));
                });

                let resp = r.response();
                // if resp.clicked() {
                //     let kind_key = if kind == "Deployment" {
                //         "deployments"
                //     } else {
                //         "pods"
                //     };
                //     on_nav(kind_key, name);
                // }
            });
        });
}

#[derive(Debug, Clone)]
pub enum ContextSelectionResult {
    Continue { context_index: usize },
    Back,
}

struct ContextSelectionApp {
    selected: usize,
    result: Option<ContextSelectionResult>,
}

impl ContextSelectionApp {
    fn new() -> Self {
        Self {
            selected: 0,
            result: None,
        }
    }

    fn machine_path(config: &DiscoveredConfig) -> String {
        if config.init.config_paths.is_empty() {
            "~/.kube/config".to_string()
        } else {
            config.init.config_paths.join(", ")
        }
    }

    fn pill(
        ui: &mut egui::Ui,
        text: &str,
        fg: egui::Color32,
        bg: egui::Color32,
        border: egui::Color32,
    ) {
        egui::Frame::NONE
            .fill(bg)
            .stroke(egui::Stroke::new(1.0, border))
            .inner_margin(egui::Margin::symmetric(7, 1))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(text)
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(fg),
                );
            });
    }

    fn context_row(&mut self, ui: &mut egui::Ui, config: &InitConfig, index: usize) {
        let selected = self.selected == index;
        let name = &config.context_names[index];
        let version = config.versions.get(index).cloned().unwrap_or_default();

        egui::Frame::NONE
            .fill(if selected { colors::BG_1 } else { colors::BG })
            .stroke(egui::Stroke::new(1.0, colors::LINE))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                let row_resp = ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(2.0, 26.0), egui::Sense::hover());
                    if selected {
                        ui.painter().rect_filled(rect, 0.0, colors::ACCENT);
                    }
                    ui.add_space(12.0);

                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(name).monospace().color(if selected {
                            colors::FG
                        } else {
                            colors::FG_1
                        }));
                        ui.label(
                            egui::RichText::new(format!("Kubernetes {version}"))
                                .monospace()
                                .size(11.0)
                                .color(colors::FG_3),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if selected {
                            Self::pill(
                                ui,
                                "selected",
                                colors::GREEN,
                                colors::GREEN_BG,
                                egui::Color32::from_rgb(0x34, 0x46, 0x2f),
                            );
                        }
                    });
                });

                if ui
                    .interact(
                        row_resp.response.rect,
                        ui.id().with(("ctx-row", index)),
                        egui::Sense::click(),
                    )
                    .clicked()
                {
                    self.selected = index;
                }
            });
    }

    fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors::BG).inner_margin(egui::Margin::symmetric(60, 40)))
            .show(ctx, |ui| {

                let discovered_config = match &app_state.msg
                {
                    Some(msg) => match msg {
                        Msg::ConfigLoaded(config) => config,
                        Msg::ConfigFailed(failed) => {
                        ui.add_space(6.0);
                        if ui
                            .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(colors::FG_2)).sense(egui::Sense::click()))
                            .clicked()
                        {
                            self.result = Some(ContextSelectionResult::Back);
                            app_state.setup_view = SetupView::ConfigSource;
                        }
                        ui.label(egui::RichText::new(failed).color(colors::FG_1));
                        return;
                        }
                        _ => return
                    },
                    None => {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("Reading kubeconfig...").color(colors::FG_1));
                        // ctx.request_repaint();
                        return;
                    }
                };

                // brand
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◆").color(colors::ACCENT));
                    ui.label(egui::RichText::new("fluxion").strong().color(colors::FG));
                });
                ui.add_space(14.0);

                // back link
                if ui
                    .add(egui::Label::new(egui::RichText::new("←  change source").monospace().size(11.0).color(colors::FG_2)).sense(egui::Sense::click()))
                    .clicked()
                {
                    self.result = Some(ContextSelectionResult::Back);
                    app_state.setup_view = SetupView::ConfigSource;
                }
                ui.add_space(14.0);

                // intro
                ui.label(egui::RichText::new("Start exploring").size(20.0).strong().color(colors::FG));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Fluxion read the kubeconfig below. Nothing is registered or connected to a Fluxion server.",
                    )
                    .color(colors::FG_1),
                );
                ui.add_space(20.0);

                // machine card
                egui::Frame::NONE
                    .fill(colors::BG_1)
                    .stroke(egui::Stroke::new(1.0, colors::LINE))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .stroke(egui::Stroke::new(1.0, colors::LINE_2))
                                .inner_margin(egui::Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("▣").monospace().color(colors::FG_2));
                                });
                            ui.add_space(12.0);

                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("This machine").color(colors::FG));
                                ui.label(egui::RichText::new(Self::machine_path(&discovered_config)).monospace().size(11.0).color(colors::FG_3));
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                Self::pill(ui, "local", colors::FG_2, colors::BG_1, colors::LINE_2);
                            });
                        });
                    });

                ui.add_space(20.0);

                // contexts
                ui.label(egui::RichText::new("CONTEXTS").size(10.0).color(colors::FG_3));
                ui.add_space(6.0);

                for i in 0..discovered_config.init.context_names.len() {
                    self.context_row(ui, &discovered_config.init, i);
                }

                ui.add_space(20.0);

                // footer
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} contexts found", discovered_config.init.context_names.len()))
                            .monospace()
                            .size(11.0)
                            .color(colors::FG_2),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new("Continue")).clicked(){
                            if let Ok(config) = construct_config(discovered_config.clone(), discovered_config.init.context_names.get(self.selected).unwrap()) {
                                log::info!("writing config..");
                                if write_init_config(&config).is_err() {
                                    eprintln!("failed to write to {}, returning...", CONFIG_DIR.as_path().display());
                                    return;
                                }
                                app_state.do_fetch.notify_one();
                                log::info!("notified..");
                                app_state.setup_view = SetupView::Main;

                            } else {
                                eprintln!("Failed to construct config, returning...");
                                return;
                            }

                            // ctx.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Copy)]
pub enum SelectedLogType {
    Local,
    LoadFromEnv,
    LoadFromFile,
    LoadFromYaml,
}

struct ConfigSourceApp {
    selected: SelectedLogType,
    file_path: String,
    yaml_content: String,
    result: Option<ConfigLoadType>,
}

mod colors {
    use eframe::egui::Color32;
    pub const BG: Color32 = Color32::from_rgb(0x09, 0x09, 0x0b);
    pub const BG_1: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x0f);
    pub const LINE: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x23);
    pub const LINE_2: Color32 = Color32::from_rgb(0x27, 0x27, 0x2a);
    pub const FG: Color32 = Color32::from_rgb(0xfa, 0xfa, 0xfa);
    pub const FG_1: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xaa);
    pub const FG_2: Color32 = Color32::from_rgb(0x71, 0x71, 0x7a);
    pub const FG_3: Color32 = Color32::from_rgb(0x52, 0x52, 0x5b);
    pub const ACCENT: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd8);
    pub const GREEN: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
    pub const GREEN_BG: Color32 = Color32::from_rgb(0x0f, 0x1e, 0x14);
    pub const RED: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
}

impl ConfigSourceApp {
    fn new(result: Option<ConfigLoadType>) -> Self {
        Self {
            selected: SelectedLogType::Local,
            file_path: String::new(),
            yaml_content: String::new(),
            result,
        }
    }

    fn is_valid(&self) -> bool {
        match self.selected {
            SelectedLogType::Local | SelectedLogType::LoadFromEnv => true,
            SelectedLogType::LoadFromFile => !self.file_path.trim().is_empty(),
            SelectedLogType::LoadFromYaml => !self.yaml_content.trim().is_empty(),
        }
    }

    fn build(&self) -> ConfigLoadType {
        match self.selected {
            SelectedLogType::Local => ConfigLoadType::Local,
            SelectedLogType::LoadFromEnv => ConfigLoadType::LoadFromEnv,
            SelectedLogType::LoadFromFile => {
                ConfigLoadType::LoadFromFile(self.file_path.trim().to_string())
            }
            SelectedLogType::LoadFromYaml => {
                ConfigLoadType::LoadFromYaml(self.yaml_content.trim().to_string())
            }
        }
    }

    fn status_text(&self) -> String {
        match self.selected {
            SelectedLogType::Local => "Reading from this machine's default kubeconfig".into(),
            SelectedLogType::LoadFromEnv => "Reading from the path in $KUBECONFIG".into(),
            SelectedLogType::LoadFromFile => {
                if self.file_path.trim().is_empty() {
                    "Enter a file path to continue".into()
                } else {
                    self.file_path.trim().to_string()
                }
            }
            SelectedLogType::LoadFromYaml => {
                if self.yaml_content.trim().is_empty() {
                    "Paste kubeconfig YAML to continue".into()
                } else {
                    format!("Inline YAML · {} chars", self.yaml_content.trim().len())
                }
            }
        }
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        variant: SelectedLogType,
        icon: &str,
        name: &str,
        desc: &str,
    ) {
        let selected = self.selected == variant;
        let width = ui.available_width();

        let mut height = 52.0;

        if selected {
            match variant {
                SelectedLogType::LoadFromFile => {
                    height += 6.0 + 24.0;
                }
                SelectedLogType::LoadFromYaml => {
                    height += 6.0 + 80.0;
                }
                _ => {}
            }
        }

        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());

        ui.painter()
            .rect_filled(rect, 0.0, if selected { colors::BG_1 } else { colors::BG });

        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, colors::LINE),
            egui::StrokeKind::Inside,
        );

        let inner_rect = rect.shrink2(egui::vec2(14.0, 10.0));

        ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
            ui.horizontal(|ui| {
                let (indicator_rect, _) =
                    ui.allocate_exact_size(egui::vec2(2.0, 30.0), egui::Sense::hover());

                if selected {
                    ui.painter()
                        .rect_filled(indicator_rect, 0.0, colors::ACCENT);
                }

                ui.add_space(10.0);

                egui::Frame::NONE
                    .stroke(egui::Stroke::new(1.0, colors::LINE_2))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(icon).monospace().color(if selected {
                            colors::ACCENT
                        } else {
                            colors::FG_2
                        }));
                    });

                ui.add_space(10.0);

                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(name).monospace().color(if selected {
                        colors::FG
                    } else {
                        colors::FG_1
                    }));

                    ui.label(egui::RichText::new(desc).size(11.0).color(colors::FG_3));
                });
            });

            if selected {
                ui.add_space(6.0);

                match variant {
                    SelectedLogType::LoadFromFile => {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.file_path)
                                .hint_text("/home/vamsi/.kube/staging.yaml")
                                .desired_width(ui.available_width()),
                        );
                    }

                    SelectedLogType::LoadFromYaml => {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.yaml_content)
                                .hint_text("apiVersion: v1\nkind: Config\n...")
                                .desired_rows(4)
                                .desired_width(ui.available_width()),
                        );
                    }

                    _ => {}
                }
            }
        });

        let response = ui.interact(
            rect,
            ui.id().with(("config-row", name)),
            egui::Sense::click(),
        );

        if response.clicked() {
            self.selected = variant;
        }

        ui.add_space(6.0);
    }

    fn update(&mut self, ctx: &mut Ui, app_state: &mut AppState) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(colors::BG)
                    .inner_margin(egui::Margin::symmetric(60, 40)),
            )
            .show(ctx, |ui| {
                let content_width = 520.0_f32.min(ui.available_width());
                ui.allocate_ui_with_layout(
                    egui::vec2(content_width, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("FLUXION")
                                    .strong()
                                    .size(12.0)
                                    .color(colors::FG),
                            );

                            ui.add_space(10.0);

                            ui.label(RichText::new("SETUP").size(10.0).color(colors::FG_1));
                        });

                        ui.allocate_ui_with_layout(
                            egui::vec2(content_width, ui.available_height()),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.add_space(28.0);

                                ui.label(
                                    RichText::new("Load configuration")
                                        .size(20.0)
                                        .strong()
                                        .color(colors::FG),
                                );

                                ui.add_space(5.0);

                                ui.label(
                                    RichText::new(
                                        "Choose where Fluxion should read your kubeconfig from.",
                                    )
                                    .size(12.0)
                                    .color(colors::FG_1),
                                );

                                ui.add_space(24.0);

                                ui.label(
                                    RichText::new("SOURCE")
                                        .size(10.0)
                                        .strong()
                                        .color(colors::FG_3),
                                );

                                ui.add_space(7.0);

                                self.row(
                                    ui,
                                    SelectedLogType::Local,
                                    "▣",
                                    "Local",
                                    "Default kubeconfig on this machine",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromEnv,
                                    "$",
                                    "Environment",
                                    "Read the path from $KUBECONFIG",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromFile,
                                    "▤",
                                    "File path",
                                    "Point to a specific kubeconfig file",
                                );

                                self.row(
                                    ui,
                                    SelectedLogType::LoadFromYaml,
                                    "{ }",
                                    "Inline YAML",
                                    "Paste kubeconfig contents directly",
                                );

                                ui.add_space(18.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.status_text())
                                            .monospace()
                                            .size(11.0)
                                            .color(colors::FG_2),
                                    );

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let valid = self.is_valid();

                                            if ui
                                                .add_enabled(valid, Button::new("Continue"))
                                                .clicked()
                                            {
                                                self.result = Some(self.build());
                                                app_state.setup_view = SetupView::ContextSelection;
                                            }
                                        },
                                    );
                                });
                            },
                        );
                    },
                );
            });
    }
}

pub struct Button<'a> {
    text: &'a str,
    enabled: bool,
    min_width: f32,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            enabled: true,
            min_width: 0.0,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
}

impl<'a> egui::Widget for Button<'a> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let font = egui::FontId::monospace(11.5);
        let text_size = ui
            .painter()
            .layout_no_wrap(self.text.to_string(), font.clone(), colors::BG)
            .size();

        let padding = egui::vec2(16.0, 8.0);
        let size = egui::vec2(
            (text_size.x + padding.x * 2.0).max(self.min_width),
            text_size.y + padding.y * 2.0,
        );

        let sense = if self.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);

        if ui.is_rect_visible(rect) {
            let bg = if !self.enabled {
                colors::BG_1
            } else if response.is_pointer_button_down_on() {
                colors::FG_2
            } else if response.hovered() {
                colors::FG_1
            } else {
                colors::FG
            };

            let text_color = if self.enabled {
                colors::BG
            } else {
                colors::FG_3
            };

            ui.painter().rect_filled(rect, 3, bg);
            ui.painter().rect_stroke(
                rect,
                3,
                egui::Stroke::new(1.0, colors::LINE_2),
                egui::StrokeKind::Inside,
            );

            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                self.text,
                font,
                text_color,
            );
        }

        response
    }
}

#[derive(Clone, PartialEq)]
enum LineState {
    Pending,
    Ok,
    Fail,
}

#[derive(Clone, Copy, PartialEq)]
enum BootStep {
    Kubeconfig,
    Cluster,
    Resources,
    Done,
}

pub struct BootApp {
    step: BootStep,
    step_rendered: bool,

    kubeconfig_state: LineState,
    cluster_state: LineState,
    resources_state: LineState,

    config: Option<Config>,
    done_at: Option<Instant>,
    start: Instant,

    result: Option<Config>,
}

impl BootApp {
    pub fn new(result: Option<Config>) -> Self {
        Self {
            step: BootStep::Kubeconfig,
            step_rendered: false,
            kubeconfig_state: LineState::Pending,
            cluster_state: LineState::Pending,
            resources_state: LineState::Pending,
            config: None,
            done_at: None,
            start: Instant::now(),
            result,
        }
    }

    fn status(&self) -> (&'static str, egui::Color32, bool) {
        match self.step {
            BootStep::Kubeconfig => {
                if self.kubeconfig_state == LineState::Fail {
                    ("Failed to load kubeconfig", colors::RED, true)
                } else {
                    ("Loading kubeconfig", colors::FG_1, false)
                }
            }
            BootStep::Cluster => {
                if self.cluster_state == LineState::Fail {
                    ("Failed to connect to cluster", colors::RED, true)
                } else {
                    ("Connecting to cluster", colors::FG_1, false)
                }
            }
            BootStep::Resources => {
                if self.resources_state == LineState::Fail {
                    ("Failed to load resources", colors::RED, true)
                } else {
                    ("Loading resources", colors::FG_1, false)
                }
            }
            BootStep::Done => ("Ready", colors::FG_3, false),
        }
    }

    fn progress(&self) -> f32 {
        let completed = [
            self.kubeconfig_state == LineState::Ok,
            self.cluster_state == LineState::Ok,
            self.resources_state == LineState::Ok,
        ]
        .into_iter()
        .filter(|ok| *ok)
        .count();

        completed as f32 / 3.0
    }

    fn update(&mut self, ctx: &mut egui::Ui, app_state: &mut AppState) {
        let mut configure_clicked = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(colors::BG)
                    .inner_margin(egui::Margin::symmetric(28, 22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("FLUXION")
                            .strong()
                            .size(12.0)
                            .color(colors::FG),
                    );

                    ui.add_space(10.0);

                    ui.label(RichText::new("SETUP").size(10.0).color(colors::FG_1));
                });

                ui.add_space(20.0);

                let content_w = 380.0_f32.min(ui.available_width());
                let content_h = 180.0;

                ui.add_space(((ui.available_height() - content_h) / 2.0).max(0.0));

                ui.vertical_centered(|ui| {
                    ui.set_width(content_w);

                    if self.kubeconfig_state == LineState::Fail {
                        ui.label(
                            RichText::new("No cluster configured")
                                .size(17.0)
                                .strong()
                                .color(colors::FG),
                        );

                        ui.add_space(8.0);

                        ui.label(
                            RichText::new("Fluxion needs a kubeconfig to connect to your cluster.")
                                .size(12.5)
                                .color(colors::FG_1),
                        );

                        ui.add_space(18.0);

                        if ui
                            .add_sized([110.0, 34.0], Button::new("Configure"))
                            .clicked()
                        {
                            configure_clicked = true;
                        }
                    } else {
                        let (status_text, status_color, failed) = self.status();
                        let progress = self.progress().clamp(0.0, 1.0);

                        ui.label(
                            RichText::new(status_text)
                                .size(14.0)
                                .strong()
                                .color(status_color),
                        );

                        ui.add_space(10.0);

                        let bar_h = 4.0;

                        let (bar_rect, _) = ui.allocate_exact_size(
                            egui::vec2(content_w, bar_h),
                            egui::Sense::hover(),
                        );

                        ui.painter().rect_filled(bar_rect, 2.0, colors::BG_1);

                        let fill_w = bar_rect.width() * progress;

                        if fill_w > 0.0 {
                            let fill_rect =
                                egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_h));

                            ui.painter().rect_filled(
                                fill_rect,
                                2.0,
                                if failed { colors::RED } else { colors::FG },
                            );
                        }
                    }
                });
            });

        if configure_clicked {
            app_state.setup_view = SetupView::ConfigSource;
        }

        match self.step {
            BootStep::Kubeconfig => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    ctx.request_repaint();
                } else {
                    match get_init_config() {
                        Ok(config) => {
                            self.kubeconfig_state = LineState::Ok;
                            self.config = Some(config);
                            self.step = BootStep::Cluster;
                            self.step_rendered = false;
                        }
                        Err(_e) => {
                            self.kubeconfig_state = LineState::Fail;
                        }
                    }
                }
            }

            BootStep::Cluster => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    ctx.request_repaint();
                } else {
                    app_state.do_fetch.notify_one();

                    let _config = self
                        .config
                        .as_ref()
                        .expect("kubeconfig step must succeed first");

                    match app_state.config_state_channel.as_mut().unwrap().try_recv() {
                        Ok(state) => {
                            if state == ConfigState::ClusterFound {
                                self.cluster_state = LineState::Ok;
                                self.step = BootStep::Resources;
                                self.step_rendered = false;
                            }
                        }

                        Err(TryRecvError::Empty) => {
                            ctx.request_repaint();
                            return;
                        }

                        Err(TryRecvError::Disconnected) => {
                            self.cluster_state = LineState::Fail;
                        }
                    }
                }
            }

            BootStep::Resources => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    ctx.request_repaint();
                } else {
                    let _config = self
                        .config
                        .as_ref()
                        .expect("kubeconfig step must succeed first");

                    match app_state.config_state_channel.as_mut().unwrap().try_recv() {
                        Ok(ConfigState::LoadedClusterResources) => {
                            self.resources_state = LineState::Ok;
                            self.step = BootStep::Done;
                            self.done_at = Some(Instant::now());
                        }

                        Ok(_) => {}

                        Err(TryRecvError::Empty) => {
                            ctx.request_repaint();
                            return;
                        }

                        Err(TryRecvError::Disconnected) => {
                            self.resources_state = LineState::Fail;
                        }
                    }
                }
            }

            BootStep::Done => {
                ctx.request_repaint();

                if self.done_at.unwrap().elapsed() >= Duration::from_millis(400) {
                    self.result = self.config.take();
                    app_state.setup_view = SetupView::Main;
                }
            }
        }
    }
}

const PAD: f32 = 14.0;
const NAME_W: f32 = 190.0;
const STATUS_W: f32 = 80.0;
const ROLES_W: f32 = 150.0;
const VERSION_W: f32 = 90.0;
const CPU_W: f32 = 50.0;
const MEM_W: f32 = 70.0;

struct NodeRow<'a> {
    name: &'a str,
    status: &'a str,
    roles: &'a [String],
    version: &'a str,
    cpu: &'a str,
    memory: &'a str,
    age: &'a str,
}

fn pill(
    ui: &mut egui::Ui,
    pos: egui::Pos2,
    text: &str,
    fg: egui::Color32,
    bg: egui::Color32,
    border: egui::Color32,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::monospace(10.5), fg);
    let size = galley.size() + Vec2::new(14.0, 4.0);
    let rect = egui::Rect::from_min_size(pos, size);

    ui.painter().rect_filled(rect, 2, bg);
    ui.painter().rect_stroke(
        rect,
        2,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(10.5),
        fg,
    );
}

fn header_row(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, colors::BG_1);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, colors::LINE_2),
    );

    let cols: [(&str, f32); 7] = [
        ("NAME", 0.0),
        ("STATUS", NAME_W),
        ("ROLES", NAME_W + STATUS_W),
        ("VERSION", NAME_W + STATUS_W + ROLES_W),
        ("CPU", NAME_W + STATUS_W + ROLES_W + VERSION_W),
        ("MEMORY", NAME_W + STATUS_W + ROLES_W + VERSION_W + CPU_W),
        (
            "AGE",
            NAME_W + STATUS_W + ROLES_W + VERSION_W + CPU_W + MEM_W,
        ),
    ];

    for (label, x_off) in cols {
        ui.painter().text(
            rect.left_center() + Vec2::new(PAD + x_off, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::monospace(10.0),
            colors::FG_3,
        );
    }
}

fn data_row(ui: &mut egui::Ui, row: &NodeRow, selected: bool, on_click: impl FnOnce()) {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());

    if selected {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
    }
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(1.0, colors::LINE),
    );

    let y = rect.left_center();
    let text = |ui: &mut egui::Ui, s: &str, x_off: f32, color: egui::Color32| {
        ui.painter().text(
            y + Vec2::new(PAD + x_off, 0.0),
            egui::Align2::LEFT_CENTER,
            s,
            egui::FontId::monospace(12.0),
            color,
        );
    };

    text(ui, row.name, 0.0, colors::FG);

    let (status_fg, status_bg, status_border) = if row.status == "Ready" {
        (
            colors::GREEN,
            colors::GREEN_BG,
            egui::Color32::from_rgb(0x34, 0x46, 0x2f),
        )
    } else {
        (
            colors::RED,
            colors::RED, // change this
            egui::Color32::from_rgb(0x4a, 0x2c, 0x28),
        )
    };
    pill(
        ui,
        y + Vec2::new(PAD + NAME_W, -9.0),
        row.status,
        status_fg,
        status_bg,
        status_border,
    );

    text(ui, &row.roles.join(", "), NAME_W + STATUS_W, colors::FG_1);
    text(ui, row.version, NAME_W + STATUS_W + ROLES_W, colors::FG_1);
    text(
        ui,
        &row.cpu.to_string(),
        NAME_W + STATUS_W + ROLES_W + VERSION_W,
        colors::FG_1,
    );
    text(
        ui,
        row.memory,
        NAME_W + STATUS_W + ROLES_W + VERSION_W + CPU_W,
        colors::FG_1,
    );
    text(
        ui,
        row.age,
        NAME_W + STATUS_W + ROLES_W + VERSION_W + CPU_W + MEM_W,
        colors::FG_3,
    );

    if resp.clicked() {
        on_click();
    }
}

pub fn nodes_collection(ui: &mut egui::Ui, state: &mut AppState) {
    let nodes = state.data.node_data.clone().unwrap_or_default();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Nodes")
                .monospace()
                .size(15.0)
                .strong()
                .color(colors::FG),
        );
        ui.add_space(10.0);
        let scope_pos = ui.cursor().left_top();
        pill(
            ui,
            scope_pos,
            "all namespaces",
            colors::FG_2,
            colors::BG_1,
            colors::LINE_2,
        );
        ui.add_space(120.0);
    });

    ui.add_space(10.0);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} objects", nodes.len()))
                .monospace()
                .size(11.0)
                .color(colors::FG_1),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("click any row to investigate")
                    .monospace()
                    .size(11.0)
                    .color(colors::FG_3),
            );
        });
    });

    ui.add_space(10.0);

    header_row(ui);

    for n in nodes {
        let row = NodeRow {
            name: &n.name,
            status: n.status.as_ref(),
            roles: &n.roles.unwrap_or_default(),
            version: &n.version.unwrap_or_default(),
            cpu: &n.cpu.unwrap_or_default(),
            memory: &n.memory.unwrap_or_default(),
            age: &n
                .creation_time
                .map(convert_time)
                .transpose()
                .unwrap()
                .unwrap(),
        };

        let selected = state.view_state.selected_node.as_deref() == Some(n.name.as_str());

        data_row(ui, &row, selected, || {
            state.view_state.selected_node = Some(n.name.clone());
            // TODO: switch state.view_state.view
        });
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

fn spawn_config_worker(
    mut rx: tokio::sync::mpsc::Receiver<ConfigLoadType>,
    tx: tokio::sync::mpsc::Sender<Msg>,
) {
    tokio::spawn(async move {
        while let Some(config_type) = rx.recv().await {
            match get_kube_contexts(config_type).await {
                Ok(config) => {
                    let _ = tx.send(Msg::ConfigLoaded(config)).await;
                }
                Err(e) => {
                    let _ = tx.send(Msg::ConfigFailed(e.to_string())).await;
                }
            }
        }
    });
}

#[derive(Debug)]
pub struct ClusterConfigInfo {
    pub context: String,
    pub config: Config,
}

impl App {
    pub async fn app(mut self) -> eframe::Result<()> {
        let options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };

        let (config_load_type_tx, mut config_load_type_rx) =
            tokio::sync::mpsc::channel::<ConfigLoadType>(1);

        let (result_tx, mut result_rx) = tokio::sync::mpsc::channel::<Msg>(1);

        spawn_config_worker(config_load_type_rx, result_tx);

        let mut result = None;
        let mut config_source_app = ConfigSourceApp::new(result.clone());
        let mut context_selection_app = ContextSelectionApp::new();

        let mut get_config_result = None;
        let mut boot_app = BootApp::new(get_config_result);

        eframe::run_ui_native("App", options, move |ctx, _frame| {
            while let Ok(msg) = result_rx.try_recv() {
                match msg {
                    Msg::ConfigLoaded(config) => {
                        self.state.msg = Some(Msg::ConfigLoaded(config));
                    }
                    Msg::ConfigFailed(failed_msg) => {
                        self.state.msg = Some(Msg::ConfigFailed(failed_msg));
                    }

                    _ => {}
                }
                self.state.setup_view = SetupView::ContextSelection;
            }

            while let Ok(msg) = self.state.msg_recv_channel.as_mut().unwrap().try_recv() {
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
                    _ => {}
                }
            }

            match self.state.setup_view {
                SetupView::Boot => {
                    boot_app.update(ctx, &mut self.state);
                }
                SetupView::ConfigSource => {
                    config_source_app.update(ctx, &mut self.state);
                    if let Some(config_type) = config_source_app.result.take() {
                        let _ = config_load_type_tx.try_send(config_type);
                        self.state.msg = None;
                    }
                }
                SetupView::ContextSelection => {
                    context_selection_app.update(ctx, &mut self.state);
                }
                SetupView::Main => {
                    egui::containers::panel::Panel::left("left")
                        .frame(egui::Frame::NONE.fill(colors::BG))
                        .resizable(true)
                        .default_size(240.0)
                        .show(ctx, |ui| {
                            sidebar(ui, &mut self.state, &mut self.open);
                        });

                    let central_panel = egui::containers::panel::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(colors::BG));

                    if self.state.view_state.view == View::Nodes {
                        central_panel.show(ctx, |ui| {
                            nodes_collection(ui, &mut self.state);
                            // if let Some(nodes) = &self.state.data.node_data {
                            //     for node in nodes {
                            //         node_overview(ui, node, &OvTheme::default());
                            //     }
                        });
                    }
                    // if self.state.view_state.selected_namespace.is_some() {
                    //     central_panel.show(ctx, |ui| {
                    //         if let Some(namespaces) = &self.state.data.namespace_data {
                    //             for namespace in namespaces {
                    //                 namespace_view(ui, namespace, &OvTheme::default());
                    //             }
                    //         }
                    //     });
                    // }
                }
                _ => ctx.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }
            ctx.request_repaint();
        })
    }
}
