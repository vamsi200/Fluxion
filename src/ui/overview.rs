use egui::Ui;

use crate::{
    app::state::ObjectType,
    model::resource::{Deployment, Pod},
    ui::OvTheme,
};

pub struct Overview {
    pub selected_context: String,
    pub total_resources: u64,
    pub total_pods: u64,
    pub need_attention: u32,
    pub total_namespaces: u32,
}

impl Overview {
    pub fn new() -> Self {
        Self {
            selected_context: String::new(),
            total_resources: 0,
            total_pods: 0,
            need_attention: 0,
            total_namespaces: 0,
        }
    }

    pub fn overview_ui(&self, ui: &mut Ui, t: &OvTheme) -> bool {
        let mut attention_clicked = false;

        let cards = [
            (
                "Resources",
                self.total_resources.to_string(),
                "Current scope",
            ),
            (
                "Pods",
                self.total_pods.to_string(),
                "Across selected namespaces",
            ),
            (
                "Needs attention",
                self.need_attention.to_string(),
                "Warnings and errors",
            ),
            (
                "Namespaces",
                self.total_namespaces.to_string(),
                self.selected_context.as_str(),
            ),
        ];

        let gap = 4.0;
        let total_width = ui.available_width().min(600.0);
        let card_width = ((total_width - gap * 3.0) / 4.0).max(0.0);

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            ui.horizontal(|ui| {
                for (index, (label, value, description)) in cards.iter().enumerate() {
                    let clickable = index == 2;

                    let sense = if clickable {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };

                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(card_width, 76.0), sense);

                    let hovered = clickable && response.hovered();

                    let border = if hovered {
                        t.muted
                    } else {
                        t.muted.gamma_multiply(0.35)
                    };

                    ui.painter().rect(
                        rect,
                        egui::CornerRadius::same(3),
                        t.terminal_bg,
                        egui::Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );

                    let content = rect.shrink2(egui::vec2(8.0, 7.0));
                    let painter = ui
                        .painter()
                        .with_clip_rect(content.intersect(ui.clip_rect()));

                    painter.text(
                        content.left_top(),
                        egui::Align2::LEFT_TOP,
                        label,
                        egui::FontId::proportional(10.0),
                        t.muted,
                    );

                    painter.text(
                        content.left_top() + egui::vec2(0.0, 17.0),
                        egui::Align2::LEFT_TOP,
                        value,
                        egui::FontId::monospace(22.0),
                        t.title,
                    );

                    painter.text(
                        content.left_top() + egui::vec2(0.0, 47.0),
                        egui::Align2::LEFT_TOP,
                        description,
                        egui::FontId::proportional(9.0),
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
        });

        attention_clicked
    }
}
