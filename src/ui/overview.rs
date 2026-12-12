use egui::{RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::{
    app::state::ObjectType,
    cluster::search::Searchable,
    model::resource::{ConfigMap, Deployment, NetworkService, Pod, Secret},
    ui::{
        OvTheme,
        namespaces::{NamespaceMetadata, NamespacePreview, pod_health},
        pods::pods_view,
        search::{ResourceFilters, ResourceSearch},
    },
};

pub trait NeedsAttention {
    fn needs_attention(&self) -> bool;
}

pub fn construct_overview_info(overview: &mut Overview, data: &ObjectType) {
    overview.total_resources += data.len() as u64;

    match data {
        ObjectType::Pods(pods) => {
            overview.need_attention += pods.iter().filter(|x| x.needs_attention()).count() as u32;
            overview.total_pods += pods.len() as u64;
        },

        ObjectType::Namespaces(ns) => {
            overview.total_namespaces += ns.len() as u32;
        },

        ObjectType::Nodes(nodes) => {
            overview.need_attention += nodes.iter().filter(|x| x.needs_attention()).count() as u32;
        },

        _ => {},
    }
}

#[derive(Default, Debug, PartialEq, Clone)]
pub struct Overview {
    pub selected_context: String,
    pub total_resources: u64,
    pub total_pods: u64,
    pub need_attention: u32,
    pub total_namespaces: u32,
}

pub type OverviewPreview<'a> = NamespacePreview<'a>;

impl Overview {
    pub fn overview_ui(&mut self, ui: &mut Ui, t: &OvTheme) -> bool {
        let mut attention_clicked = false;

        let cards = [
            ("Resources", self.total_resources.to_string(), "Current scope"),
            ("Pods", self.total_pods.to_string(), "Across selected namespaces"),
            ("Needs attention", self.need_attention.to_string(), "Warnings and errors"),
            ("Namespaces", self.total_namespaces.to_string(), self.selected_context.as_str()),
        ];

        let gap = 4.0;
        let total_width = ui.available_width().min(600.0);
        let columns = if total_width >= 520.0 {
            4
        } else if total_width >= 240.0 {
            2
        } else {
            1
        };

        let card_width = ((total_width - gap * (columns - 1) as f32) / columns as f32).max(0.0);

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);

            for (chunk_idx, chunk) in cards.chunks(columns).enumerate() {
                ui.horizontal(|ui| {
                    for (local_idx, (label, value, description)) in chunk.iter().enumerate() {
                        let index = chunk_idx * columns + local_idx;
                        let clickable = index == 2;

                        let sense = if clickable {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        };

                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(card_width, 73.0), sense);

                        let hovered = clickable && response.hovered();

                        let border = if hovered { t.muted } else { t.card_border };

                        ui.painter().rect(
                            rect,
                            egui::CornerRadius::same(3),
                            t.card_bg,
                            egui::Stroke::new(1.0, border),
                            egui::StrokeKind::Inside,
                        );

                        let content = rect.shrink2(egui::vec2(8.0, 7.0));
                        let painter =
                            ui.painter().with_clip_rect(content.intersect(ui.clip_rect()));

                        painter.text(
                            content.left_top(),
                            egui::Align2::LEFT_TOP,
                            label,
                            egui::FontId::proportional(11.0),
                            t.muted,
                        );

                        painter.text(
                            content.left_top() + egui::vec2(0.0, 17.0),
                            egui::Align2::LEFT_TOP,
                            value,
                            egui::FontId::monospace(20.0),
                            if index == 2 {
                                t.warn
                            } else if index == 1 {
                                t.ok
                            } else {
                                t.title
                            },
                        );

                        painter.text(
                            content.left_top() + egui::vec2(0.0, 44.0),
                            egui::Align2::LEFT_TOP,
                            description,
                            egui::FontId::proportional(10.0),
                            t.muted,
                        );

                        if clickable {
                            attention_clicked |= response.clicked();

                            response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Show resources needing attention");
                        }
                    }
                });
            }
        });

        attention_clicked
    }
}
