use eframe::wgpu::wgc::id;
use egui::{Margin, RichText, Sense, Stroke};
use egui_extras::{Column, TableBuilder};

use crate::{
    activity::ResourceRef,
    cluster::search::Searchable,
    model::resource::Pod,
    ui::{
        HeaderActions, NamespaceFilter, OvTheme, generic_header,
        namespaces::{NamespaceMetadata, pod_health},
    },
};

#[derive(Default)]
pub struct CollectionActions {
    pub header: HeaderActions,
    pub select: Option<String>, // single click: select + open inspector
    pub open: Option<String>,   // double click: open full object view
    pub logs_resource_ref: Option<ResourceRef>, // inline logs part
    pub yaml: Option<String>,   // editable yaml thingy
    pub deselect: bool,
    pub close_log_tab: bool,
}

pub fn pods_view<'a>(
    ui: &mut egui::Ui,
    t: &OvTheme,
    ns: &str,
    context: &str,
    meta: &NamespaceMetadata,
    filter: &mut NamespaceFilter,
    selected_uid: Option<&str>,
    pods: impl Iterator<Item = &'a Pod>,
) -> CollectionActions {
    let mut out = CollectionActions::default();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // out.header = generic_header(ui, t, "Pods", context, ns, meta, filter, false, false);

            let q = filter.query.to_lowercase();

            let rows: Vec<&Pod> = pods
                .filter(|p| {
                    let (_, label) = pod_health(*p);
                    (filter.state == "All states" || label == filter.state)
                        && (q.is_empty()
                            || [p.name.as_str(), label, p.node.as_deref().unwrap_or("")]
                                .join(" ")
                                .to_lowercase()
                                .contains(&q))
                })
                .collect();

            let mut selected_idx: Option<usize> = selected_uid
                .as_deref()
                .and_then(|uid| rows.iter().position(|p| p.uid == uid));

            let mut scroll_to: Option<usize> = None;

            if !ui.ctx().egui_wants_keyboard_input() && !rows.is_empty() {
                let step = ui.input(|i| {
                    (i.key_pressed(egui::Key::J) as i32) - (i.key_pressed(egui::Key::K) as i32)
                });
                if step != 0 {
                    let next = (selected_idx.map(|i| i as i32).unwrap_or(-1) + step)
                        .clamp(0, rows.len() as i32 - 1) as usize;
                    out.select = Some(rows[next].uid.clone());
                    selected_idx = Some(next);
                    scroll_to = Some(next);
                    ui.request_repaint();
                }
            }

            if rows.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(
                            "No matching symbols in scope.\nAdjust filter or namespace selector.",
                        )
                        .monospace()
                        .color(t.muted),
                    );
                });
                return;
            }

            egui::Frame::NONE
                .fill(t.card_bg)
                .stroke(Stroke::new(1.0, t.card_border))
                .corner_radius(2.0)
                .inner_margin(Margin::symmetric(0, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    ui.visuals_mut().selection.bg_fill = t.warn;
                    ui.visuals_mut().widgets.hovered.bg_fill = t.raised;

                    let header_txt = |s: &str| {
                        RichText::new(s.to_uppercase())
                            .monospace()
                            .size(9.0)
                            .color(t.muted)
                    };

                    TableBuilder::new(ui)
                        .id_salt(("pods_table", ns))
                        .striped(false)
                        .vscroll(false)
                        .sense(Sense::click())
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::auto().at_least(220.0).resizable(true)) // name
                        .column(Column::auto().at_least(60.0)) // ready
                        .column(Column::auto().at_least(150.0)) // status
                        .column(Column::auto().at_least(70.0)) // restarts
                        .column(Column::auto().at_least(110.0)) // node
                        .column(Column::auto().at_least(50.0)) // age
                        .column(Column::remainder()) // inline action
                        .header(26.0, |mut h| {
                            for c in ["Name", "Ready", "Status", "Restarts", "Node", "Age", ""] {
                                h.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(header_txt(c));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(24.0, rows.len(), |mut row| {
                                let idx = row.index();
                                let p = rows[idx];
                                let (h, label) = pod_health(p);

                                row.set_selected(selected_idx == Some(idx));

                                row.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(&p.name).monospace().strong().color(t.title),
                                    );
                                });
                                row.col(|ui| {
                                    let ready = if p.is_ready() { "Ready" } else { "NotReady" };
                                    ui.label(
                                        RichText::new(ready).monospace().size(11.0).color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(format!("● {label}"))
                                            .monospace()
                                            .size(11.0)
                                            .color(h.color(t)),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(p.restarts().to_string())
                                            .monospace()
                                            .size(11.0)
                                            .color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(p.node.as_deref().unwrap_or("— "))
                                            .monospace()
                                            .size(11.0)
                                            .color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&p.age())
                                            .monospace()
                                            .size(11.0)
                                            .color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("logs ↗").size(9.0).color(t.muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, t.card_border)),
                                        )
                                        .clicked()
                                    {
                                        out.select = Some(p.uid.clone());
                                        out.logs_resource_ref = Some(p.search_data().resource);
                                    }
                                });

                                let r = row.response();
                                if r.double_clicked() {
                                    out.open = Some(p.name.clone());
                                } else if r.clicked() {
                                    if selected_idx == Some(idx) {
                                        out.deselect = true;
                                    } else {
                                        out.select = Some(p.uid.clone());
                                    }
                                }
                            });
                        });
                });

            ui.add_space(12.0);
        });

    out
}
