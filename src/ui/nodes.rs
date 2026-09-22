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

use crate::{cluster::fetch::convert_time, model::resource::Node, ui::*};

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
