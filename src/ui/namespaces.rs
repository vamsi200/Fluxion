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
    let label = format!("{}/{}", d.deployment_ready.0, d.deployment_ready.1);

    let h = if d.deployment_ready.0 == 0 {
        (Health::Warn, "Scaled to zero", label)
    } else if d.deployment_ready.1 == d.deployment_ready.0 {
        (Health::Ok, "Ready", label)
    } else if d.deployment_ready.1 == 0 {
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
    services: &[ServiceAccount],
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

        collection_table(ui, t, pods, deployments);
    });
}

pub fn collection_table(
    ui: &mut egui::Ui,
    t: &OvTheme,
    pods: &[Pod],
    deployments: &[Deployment],
    // on_nav: &mut dyn FnMut(&str, &str),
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

                let (kind, name, status_text, status_color, age): (
                    &str,
                    &str,
                    String,
                    Color32,
                    &str,
                ) = if idx < deployments.len() {
                    let d = &deployments[idx];
                    let (h, label, frac) = workload_health(d);
                    (
                        "Deployment",
                        &d.name,
                        format!("{label} · {frac}"),
                        h.color(t),
                        &d.creation_time
                            .clone()
                            .map(convert_time)
                            .transpose()
                            .unwrap_or_default()
                            .unwrap_or_default(),
                    )
                } else {
                    let p = &pods[idx - deployments.len()];
                    let (h, label) = pod_health(p);
                    (
                        "Pod",
                        &p.name,
                        label.to_string(),
                        h.color(t),
                        &p.creation_time
                            .clone()
                            .map(convert_time)
                            .transpose()
                            .unwrap_or_default()
                            .unwrap_or_default(),
                    )
                };

                r.col(|ui| {
                    ui.label(RichText::new(kind).color(t.muted).size(12.0));
                });

                r.col(|ui| {
                    ui.label(RichText::new(name).color(t.value).size(12.0));
                });

                r.col(|ui| {
                    ui.label(RichText::new(status_text).color(t.value).size(12.0));
                });

                r.col(|ui| {
                    ui.label(RichText::new(age).color(t.muted).size(12.0));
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
