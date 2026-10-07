use egui::{RichText, Sense, Stroke};
use egui_extras::{Column, TableBuilder};

use crate::{
    model::resource::Deployment,
    ui::{
        NamespaceFilter, OvTheme, generic_header,
        namespaces::{NamespaceMetadata, workload_health},
        pods::CollectionActions,
    },
};

pub fn deployments_view(
    ui: &mut egui::Ui,
    t: &OvTheme,
    ns: &str,
    context: &str,
    meta: &NamespaceMetadata,
    deployments: &[Deployment],
    filter: &mut NamespaceFilter,
    selected: Option<&str>,
) -> CollectionActions {
    let mut out = CollectionActions::default();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            out.header = generic_header(
                ui,
                t,
                "Deployments",
                context,
                ns,
                meta,
                filter,
                false,
                false,
            );

            let q = filter.query.to_lowercase();
            let rows: Vec<&Deployment> = deployments
                .iter()
                .filter(|d| {
                    q.is_empty()
                        || [d.name.as_str(), "", ""]
                            .join(" ")
                            .to_lowercase()
                            .contains(&q)
                })
                .collect();

            if !ui.ctx().egui_wants_keyboard_input() && !rows.is_empty() {
                let idx = selected.and_then(|s| rows.iter().position(|d| d.name == s));
                let step = ui.input(|i| {
                    (i.key_pressed(egui::Key::J) as i32) - (i.key_pressed(egui::Key::K) as i32)
                });
                if step != 0 {
                    let next = (idx.map(|i| i as i32).unwrap_or(-1) + step)
                        .clamp(0, rows.len() as i32 - 1) as usize;
                    out.select = Some(rows[next].name.clone());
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
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    ui.visuals_mut().selection.bg_fill = t.raised;
                    ui.visuals_mut().widgets.hovered.bg_fill = t.raised;

                    let header_txt = |s: &str| {
                        RichText::new(s.to_uppercase())
                            .monospace()
                            .size(9.0)
                            .color(t.muted)
                    };

                    TableBuilder::new(ui)
                        .id_salt(("deployments_table", ns))
                        .striped(false)
                        .vscroll(false)
                        .sense(Sense::click())
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::auto().at_least(220.0).resizable(true)) // name
                        .column(Column::auto().at_least(80.0)) // ready
                        .column(Column::auto().at_least(240.0).resizable(true)) // image
                        .column(Column::auto().at_least(50.0)) // age
                        .column(Column::remainder()) // inline action
                        .header(26.0, |mut h| {
                            for c in ["Name", "Ready", "Image", "Age", ""] {
                                h.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(header_txt(c));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(24.0, rows.len(), |mut row| {
                                let d = rows[row.index()];
                                let (h, _, _) = workload_health(d);
                                row.set_selected(selected == Some(d.name.as_str()));

                                row.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(&d.name).monospace().strong().color(t.title),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(format!("● {}", ""))
                                            .monospace()
                                            .size(11.0)
                                            .color(h.color(t)),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new("").monospace().size(11.0).color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&d.age())
                                            .monospace()
                                            .size(11.0)
                                            .color(t.value),
                                    );
                                });
                                row.col(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("yaml ↗").size(9.0).color(t.muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(Stroke::new(1.0, t.card_border)),
                                        )
                                        .clicked()
                                    {
                                        out.select = Some(d.name.clone());
                                        out.yaml = Some(d.name.clone());
                                    }
                                });

                                let r = row.response();
                                if r.double_clicked() {
                                    out.open = Some(d.name.clone());
                                } else if r.clicked() {
                                    out.select = Some(d.name.clone());
                                }
                            });
                        });
                });

            ui.add_space(12.0);
        });

    out
}
