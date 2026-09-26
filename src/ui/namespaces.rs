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

use crate::{cluster::fetch::convert_time, ui::*};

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

fn pod_health(p: &Pod) -> (Health, &'static str) {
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

fn workload_health(d: &Deployment) -> (Health, &'static str, String) {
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
    services: &[NetworkService],
    configmaps: &[ConfigMap],
    secrets: &[Secret],
    t: &OvTheme,
    // on_nav: &mut dyn FnMut(&str, &str), // (kind, name) for row clicks
) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        view_head(ui, t, "namespace", &ns.name, Some(&format!("age 0")));

        let failing = pods
            .iter()
            .filter(|p| pod_health(p).0 == Health::Err)
            .count();
        let running = pods
            .iter()
            .filter(|p| pod_health(p).0 == Health::Ok)
            .count();
        let degraded = deployments
            .iter()
            .filter(|d| workload_health(d).0 != Health::Ok)
            .count();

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

        collection_table(ui, t, deployments, pods, services, configmaps, secrets);
    });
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
    deployments: &'a [Deployment],
    pods: &'a [Pod],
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

fn build_service_rows<'a>(services: &'a [NetworkService], t: &'a OvTheme) -> Vec<ResRow<'a>> {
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
    configmaps: &'a [ConfigMap],
    secrets: &'a [Secret],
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

pub fn grouped_resources<'a>(
    ui: &mut egui::Ui,
    t: &'a OvTheme,
    deployments: &'a [Deployment],
    pods: &'a [Pod],
    services: &'a [NetworkService],
    configmaps: &'a [ConfigMap],
    secrets: &'a [Secret],
) {
    let workload_rows = build_workload_rows(deployments, pods, t);
    let service_rows = build_service_rows(services, t);
    let config_rows = build_config_rows(configmaps, secrets, t);

    section(ui, t, "Workloads", workload_rows.len(), |ui| {
        res_table(ui, t, &workload_rows, true, "workloads");
    });

    section(ui, t, "Networking", service_rows.len(), |ui| {
        res_table(ui, t, &service_rows, false, "networking");
    });

    section(ui, t, "Configuration", config_rows.len(), |ui| {
        res_table(ui, t, &config_rows, true, "configuration");
    });
}

fn collection_table(
    ui: &mut egui::Ui,
    t: &OvTheme,
    deployments: &[Deployment],
    pods: &[Pod],
    services: &[NetworkService],
    configmaps: &[ConfigMap],
    secrets: &[Secret],
    // on_nav: &mut dyn FnMut(&str, &str),
) {
    let workload_rows = build_workload_rows(deployments, pods, t);
    let service_rows = build_service_rows(services, t);
    let config_rows = build_config_rows(configmaps, secrets, t);

    let total = workload_rows.len() + service_rows.len() + config_rows.len();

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

    section(ui, t, "Workloads", workload_rows.len(), |ui| {
        res_table(ui, t, &workload_rows, true, "table_workload");
    });

    section(ui, t, "Networking", service_rows.len(), |ui| {
        res_table(ui, t, &service_rows, false, "table_networking");
    });

    section(ui, t, "Configuration", config_rows.len(), |ui| {
        res_table(ui, t, &config_rows, true, "table_config");
    });
}
