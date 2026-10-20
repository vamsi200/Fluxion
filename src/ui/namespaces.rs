use std::{
    collections::HashMap,
    default,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};

use eframe::{Frame, NativeOptions};
use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use tokio::sync::{Notify, mpsc::error::TryRecvError};

use crate::{PREVIEW_LIMIT, cluster::fetch::convert_time, ui::*};

#[derive(PartialEq, Clone, Copy, Default)]
pub enum Health {
    #[default]
    Ok,
    Warn,
    Err,
}

impl Health {
    pub fn color(self, t: &OvTheme) -> Color32 {
        match self {
            Health::Ok => t.ok,
            Health::Warn => t.warn,
            Health::Err => Color32::from_rgb(0xe0, 0x5c, 0x5c),
        }
    }
}

pub fn pod_health(p: &Pod) -> (Health, &'static str) {
    if let Some(status) = p.status.as_ref() {
        match status.as_ref() {
            "Running" if p.is_ready() => (Health::Ok, "Running"),
            "Running" => (Health::Warn, "Running (not ready)"),
            "Succeeded" => (Health::Ok, "Succeeded"),
            "Pending" => (Health::Warn, "Pending"),
            "Failed" => (Health::Err, "Failed"),
            _ => (Health::Warn, "Unknown"),
        }
    } else {
        (Health::Warn, "Unknown")
    }
}

pub fn workload_health(d: &Deployment) -> (Health, &'static str, String) {
    let label = format!("{}/{}", d.replica_status.ready, d.replica_status.desired);

    let h = if d.replica_status.ready == 0 {
        (Health::Warn, "Scaled to zero", label)
    } else if d.replica_status.desired == d.replica_status.ready {
        (Health::Ok, "Ready", label)
    } else if d.replica_status.desired == 0 {
        (Health::Err, "Down", label)
    } else {
        (Health::Warn, "Degraded", label)
    };
    h
}

fn pod_rows(pods: &[Pod], t: &OvTheme) -> Vec<Row> {
    pods.iter()
        .map(|p| {
            let (h, label) = pod_health(p);
            let ready = if p.is_ready() { "Ready" } else { "NotReady" };
            Row {
                name: p.name.clone(),
                cells: vec![
                    Cell::plain(ready),
                    Cell::health(label, h.color(t)),
                    Cell::plain(p.restarts().to_string()),
                    Cell::plain(p.node.clone().unwrap_or_else(|| "— ".into())),
                    Cell::plain(p.age().clone()),
                ],
            }
        })
        .collect()
}

fn deployment_rows(deps: &[Deployment], t: &OvTheme) -> Vec<Row> {
    deps.iter()
        .map(|d| {
            let (h, _, _) = workload_health(d);
            Row {
                name: d.name.clone(),
                cells: vec![
                    // Cell::health(d.ready.clone(), h.color(t)),
                    Cell::plain(d.images.get(0).unwrap_or(&String::new())),
                    Cell::plain(d.age().clone()),
                ],
            }
        })
        .collect()
}

fn service_rows(svcs: &[NetworkService]) -> Vec<Row> {
    svcs.iter()
        .map(|s| Row {
            name: s.name.clone(),
            cells: vec![
                Cell::plain(s._type.clone()),
                Cell::plain(s.cluster_ip.clone()),
                Cell::plain(s.ports.clone()),
                Cell::plain(s.age().clone()),
            ],
        })
        .collect()
}

fn configmap_rows(cms: &[ConfigMap]) -> Vec<Row> {
    cms.iter()
        .map(|c| Row {
            name: c.name.clone(),
            cells: vec![
                Cell::plain(format!("{} keys", c.keys)),
                Cell::plain(c.age().clone()),
            ],
        })
        .collect()
}

fn secret_rows(secrets: &[Secret]) -> Vec<Row> {
    secrets
        .iter()
        .map(|s| Row {
            name: s.name.clone(),
            cells: vec![
                Cell::plain(s._type.clone()),
                Cell::plain(format!("{} keys", s.keys)),
                Cell::plain(s.age().clone()),
            ],
        })
        .collect()
}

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

pub fn resource_tables_ui(
    ui: &mut egui::Ui,
    ns_name: &str,
    context: &str,
    meta: &NamespaceMetadata,
    preview: &NamespacePreview,
    filter: &mut NamespaceFilter,
    t: &OvTheme,
    // on_nav: &mut dyn FnMut(&str, &str),
) -> HeaderActions {
    let mut actions = HeaderActions::default();

    egui::ScrollArea::vertical().show(ui, |ui| {
        // actions = generic_header(
        //     ui,
        //     t,
        //     "Namespace",
        //     context,
        //     &ns.name,
        //     meta,
        //     filter,
        //     false,
        //     false,
        // );

        if meta.pods > 0 {
            boxed_table(
                ui,
                t,
                "Pods",
                meta.pods,
                &["Name", "Ready", "Status", "Restarts", "Node", "Age"],
                pod_rows(preview.pods, t),
                ("pods", ns_name),
            );
        }
        if meta.deployments > 0 {
            boxed_table(
                ui,
                t,
                "Deployments",
                meta.deployments,
                &["Name", "Ready", "Image", "Age"],
                deployment_rows(preview.deployments, t),
                ("deployments", ns_name),
            );
        }
        if meta.services > 0 {
            boxed_table(
                ui,
                t,
                "Services",
                meta.services,
                &["Name", "Type", "Cluster IP", "Ports", "Age"],
                service_rows(preview.services),
                ("services", ns_name),
            );
        }
        if meta.configmaps > 0 {
            boxed_table(
                ui,
                t,
                "ConfigMaps",
                meta.configmaps,
                &["Name", "Data", "Age"],
                configmap_rows(preview.configmaps),
                ("configmaps", ns_name),
            );
        }
        if meta.secrets > 0 {
            boxed_table(
                ui,
                t,
                "Secrets",
                meta.secrets,
                &["Name", "Type", "Data", "Age"],
                secret_rows(preview.secrets),
                ("secrets", ns_name),
            );
        }
    });

    actions
}

struct ResRow<'a> {
    kind: &'static str,
    name: &'a str,
    status: String,
    color: Color32,
    age: String,
    nav_key: &'static str,
}

fn section(
    ui: &mut egui::Ui,
    t: &OvTheme,
    title: &str,
    count: usize,
    body: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).color(t.title).size(13.0).strong());
        ui.label(RichText::new(count.to_string()).color(t.key).size(11.0));
    });
    ui.add_space(6.0);
    body(ui);
    ui.add_space(18.0);
}

fn res_table(
    ui: &mut egui::Ui,
    t: &OvTheme,
    rows: &[ResRow],
    show_kind: bool,
    id: &'static str,
    // on_nav: &mut dyn FnMut(&str, &str),
) {
    if rows.is_empty() {
        ui.label(RichText::new("none").color(t.muted).size(12.0));
        return;
    }

    TableBuilder::new(ui)
        .id_salt(id)
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(100.0))
        .column(Column::remainder())
        .column(Column::exact(200.0))
        .column(Column::exact(80.0))
        .header(24.0, |mut header| {
            header.col(|ui| {
                if show_kind {
                    ui.label(RichText::new("kind").color(t.key).size(11.0).strong());
                }
            });
            header.col(|ui| {
                ui.label(RichText::new("name").color(t.key).size(11.0).strong());
            });
            header.col(|ui| {
                ui.label(RichText::new("status").color(t.key).size(11.0).strong()); // change this
            });
            header.col(|ui| {
                ui.label(RichText::new("age").color(t.key).size(11.0).strong());
            });
        })
        .body(|body| {
            body.rows(24.0, rows.len(), |mut r| {
                let row = &rows[r.index()];

                r.col(|ui| {
                    if show_kind {
                        ui.label(RichText::new(row.kind).color(t.muted).size(12.0));
                    }
                });
                r.col(|ui| {
                    ui.label(RichText::new(row.name).color(t.value).size(12.0));
                });
                r.col(|ui| {
                    ui.label(RichText::new(&row.status).color(row.color).size(12.0));
                });
                r.col(|ui| {
                    ui.label(RichText::new(row.age.clone()).color(t.muted).size(12.0));
                });

                // if r.response().clicked() {
                //     on_nav(row.nav_key, &row.name);
                // }
            });
        });
}

fn build_workload_rows<'a>(
    deployments: &'a [&Deployment],
    pods: &'a [&Pod],
    t: &'a OvTheme,
) -> Vec<ResRow<'a>> {
    let mut rows = Vec::with_capacity(deployments.len() + pods.len());

    for d in deployments {
        let (h, label, frac) = workload_health(d);
        rows.push(ResRow {
            kind: "Deployment",
            name: &d.name,
            status: format!("{label} · {frac}"),
            color: h.color(t),
            age: d.age(),
            nav_key: "deployments",
        });
    }

    for p in pods {
        let (h, label) = pod_health(p);
        rows.push(ResRow {
            kind: "Pod",
            name: &p.name,
            status: label.to_string(),
            color: h.color(t),
            age: p.age(),
            nav_key: "pods",
        });
    }

    rows
}

fn build_service_rows<'a>(services: &'a [&NetworkService], t: &'a OvTheme) -> Vec<ResRow<'a>> {
    services
        .iter()
        .map(|s| ResRow {
            kind: "Service",
            name: &s.name,
            status: s._type.clone(),
            color: t.value,
            age: s.age(),
            nav_key: "services",
        })
        .collect()
}

fn build_config_rows<'a>(
    configmaps: &'a [&ConfigMap],
    secrets: &'a [&Secret],
    t: &'a OvTheme,
) -> Vec<ResRow<'a>> {
    let mut rows = Vec::with_capacity(configmaps.len() + secrets.len());

    for c in configmaps {
        rows.push(ResRow {
            kind: "ConfigMap",
            name: &c.name,
            status: format!("{} keys", c.keys),
            color: t.value,
            age: c.age(),
            nav_key: "configmaps",
        });
    }

    for s in secrets {
        rows.push(ResRow {
            kind: "Secret",
            name: &s.name,
            status: s._type.clone(),
            color: t.value,
            age: s.age(),
            nav_key: "secrets",
        });
    }

    rows
}

#[derive(Default, Debug, PartialEq)]
pub struct NamespaceMetadata {
    pub pods: usize,
    pub deployments: usize,
    pub services: usize,
    pub configmaps: usize,
    pub secrets: usize,
    pub running: usize,
    pub failing: usize,
    pub degraded: usize,
}

#[derive(Default, Debug, PartialEq)]
pub struct NamespacePreview<'a> {
    pub pods: &'a [Pod],
    pub deployments: &'a [Deployment],
    pub services: &'a [NetworkService],
    pub configmaps: &'a [ConfigMap],
    pub secrets: &'a [Secret],
}

fn preview_slice<T>(batches: &HashMap<i64, Arc<Vec<T>>>) -> &[T] {
    batches
        .iter()
        .filter(|(_, batch)| !batch.is_empty())
        .min_by_key(|(id, _)| **id)
        .map(|(_, batch)| &batch[..batch.len().min(PREVIEW_LIMIT)])
        .unwrap_or(&[])
}

pub fn make_namespace_data(
    resources: &NamespaceResources,
) -> anyhow::Result<(NamespaceMetadata, NamespacePreview<'_>)> {
    let mut failing = 0;
    let mut running = 0;
    let mut degraded = 0;

    for pod in resources.pods.values().flat_map(|b| b.iter()) {
        match pod_health(pod).0 {
            Health::Err => failing += 1,
            Health::Ok => running += 1,
            _ => {}
        }
    }

    for dep in resources.deployments.values().flat_map(|b| b.iter()) {
        if workload_health(dep).0 != Health::Ok {
            degraded += 1;
        }
    }

    let meta = NamespaceMetadata {
        pods: resources.pods.values().map(|b| b.len()).sum(),
        deployments: resources.deployments.values().map(|b| b.len()).sum(),
        services: resources.network_services.values().map(|b| b.len()).sum(),
        configmaps: resources.configmaps.values().map(|b| b.len()).sum(),
        secrets: resources.secrets.values().map(|b| b.len()).sum(),
        running,
        failing,
        degraded,
    };

    let ns_prev = NamespacePreview {
        pods: preview_slice(&resources.pods),
        deployments: preview_slice(&resources.deployments),
        services: preview_slice(&resources.network_services),
        configmaps: preview_slice(&resources.configmaps),
        secrets: preview_slice(&resources.secrets),
    };

    Ok((meta, ns_prev))
}

struct Cell {
    text: String,
    color: Option<Color32>,
    dot: bool,
}

impl Cell {
    fn plain(s: impl Into<String>) -> Self {
        Self {
            text: s.into(),
            color: None,
            dot: false,
        }
    }
    fn health(s: impl Into<String>, c: Color32) -> Self {
        Self {
            text: s.into(),
            color: Some(c),
            dot: true,
        }
    }
}

struct Row {
    name: String,
    cells: Vec<Cell>,
}

fn boxed_table(
    ui: &mut egui::Ui,
    t: &OvTheme,
    kind: &str,
    total: usize,
    headers: &[&str],
    rows: Vec<Row>,
    salt: impl std::hash::Hash + core::fmt::Debug,
    // on_nav: &mut dyn FnMut(&str, &str),
) {
    let base = ui.make_persistent_id(salt);

    egui::Frame::NONE
        .stroke(Stroke::new(1.0, t.card_border))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);

            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                base.with("collapse"),
                true,
            );

            // header strip
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let open = state.is_open();
                    let r = ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if open { "[-] " } else { "[+] " })
                                .monospace()
                                .size(10.0)
                                .color(t.muted),
                        );
                        ui.label(RichText::new(kind).monospace().strong().color(t.title));
                        ui.label(
                            RichText::new(format!(" [{total}]"))
                                .monospace()
                                .size(9.0)
                                .color(t.muted),
                        );
                        ui.add_space((ui.available_width() - 90.0).max(0.0));
                        if bordered_button(ui, t, "View all → ", true) {
                            // on_nav(kind, "");
                        }
                    });
                    if r.response.interact(Sense::click()).clicked() {
                        state.toggle(ui);
                    }
                });

            state.show_body_unindented(ui, |ui| {
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, t.card_border),
                );

                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt(base.with("scroll"))
                            .show(ui, |ui| {
                                egui::Grid::new(base.with("grid"))
                                    .num_columns(headers.len())
                                    .spacing([28.0, 7.0])
                                    .show(ui, |ui| {
                                        for h in headers {
                                            ui.label(
                                                RichText::new(h.to_uppercase())
                                                    .monospace()
                                                    .size(9.0)
                                                    .color(t.muted),
                                            );
                                        }
                                        ui.end_row();

                                        for row in &rows {
                                            let name = ui.add(
                                                egui::Label::new(
                                                    RichText::new(&row.name)
                                                        .monospace()
                                                        .strong()
                                                        .color(t.title),
                                                )
                                                .sense(Sense::click()),
                                            );
                                            if name.clicked() {
                                                // on_nav(kind, &row.name);
                                            }
                                            name.on_hover_cursor(egui::CursorIcon::PointingHand);

                                            for c in &row.cells {
                                                let col = c.color.unwrap_or(t.value);
                                                let txt = if c.dot {
                                                    format!("● {}", c.text)
                                                } else {
                                                    c.text.clone()
                                                };
                                                ui.label(
                                                    RichText::new(txt)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(col),
                                                );
                                            }
                                            ui.end_row();
                                        }
                                    });

                                if total > rows.len() {
                                    ui.add_space(6.0);
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "+ {} more entries → ",
                                                    total - rows.len()
                                                ))
                                                .size(10.0)
                                                .color(t.muted),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        // on_nav(kind, "");
                                    }
                                }
                            });
                    });
            });

            state.store(ui.ctx());
        });

    ui.add_space(12.0);
}
