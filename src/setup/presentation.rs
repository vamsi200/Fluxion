use crate::ui::{OvTheme, components};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Configuration,
    Context,
    Workspace,
}

pub(super) fn page(
    ui: &mut Ui,
    t: &OvTheme,
    step: Step,
    title: &str,
    description: &str,
    body: impl FnOnce(&mut Ui),
) {
    egui::Panel::top("setup_top_bar")
        .exact_size(48.0)
        .frame(Frame::NONE.fill(t.card_bg).inner_margin(Margin::symmetric(16, 0)))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.card_border));
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new("F/").size(17.0).strong().color(t.accent));
                ui.label(RichText::new("Fluxion").size(16.0).strong().color(t.title));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Connection setup").size(12.0).color(t.muted));
                });
            });
        });

    let wide = ui.available_width() >= 760.0;

    if wide {
        egui::Panel::left("setup_steps")
            .exact_size(216.0)
            .resizable(false)
            .frame(Frame::NONE.fill(t.card_bg).inner_margin(Margin::same(16)))
            .show(ui, |ui| {
                ui.label(RichText::new("GET STARTED").size(11.0).color(t.muted));
                ui.add_space(12.0);
                for (item, label) in [
                    (Step::Configuration, "1  Configuration"),
                    (Step::Context, "2  Context"),
                    (Step::Workspace, "3  Workspace"),
                ] {
                    let active = item == step;
                    Frame::NONE
                        .fill(if active { t.selection } else { t.card_bg })
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(label).size(13.0).color(if active {
                                t.title
                            } else {
                                t.muted
                            }));
                        });
                }
            });
    }

    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(t.bg).inner_margin(Margin::same(24)))
        .show(ui, |ui| {
            let height = ui.available_height().max(1.0);
            egui::ScrollArea::vertical()
                .id_salt("setup_page")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let width = ui.available_width().min(1060.0).max(1.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing.y = 10.0;
                            if !wide {
                                ui.label(
                                    RichText::new(match step {
                                        Step::Configuration => "1 / Configuration",
                                        Step::Context => "2 / Context",
                                        Step::Workspace => "3 / Workspace",
                                    })
                                    .size(11.0)
                                    .color(t.muted),
                                );
                            }
                            ui.label(RichText::new(title).size(23.0).strong().color(t.title));
                            ui.label(RichText::new(description).size(13.0).color(t.muted));
                            ui.add_space(12.0);
                            body(ui);
                        },
                    );
                });
        });
}

pub(super) fn card(ui: &mut Ui, t: &OvTheme, body: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(t.card_bg)
        .stroke(Stroke::new(1.0, t.card_border))
        .corner_radius(4)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

pub(super) fn choice(
    ui: &mut Ui,
    t: &OvTheme,
    title: &str,
    detail: &str,
    selected: bool,
    detail_color: egui::Color32,
) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let text_width = (width - 48.0).max(1.0);
    let accessible_name = title;
    let title = ui.painter().layout(
        title.to_owned(),
        egui::FontId::proportional(14.0),
        t.title,
        text_width,
    );
    let detail = ui.painter().layout(
        detail.to_owned(),
        egui::FontId::proportional(12.0),
        detail_color,
        text_width,
    );

    let height = (title.size().y + detail.size().y + 23.0).max(54.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    painter.rect_filled(
        rect,
        3.0,
        if selected {
            t.selection
        } else {
            crate::ui::motion::hover(&response, t.bg, t.raised)
        },
    );

    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, if selected { t.accent } else { t.card_border }),
        egui::StrokeKind::Inside,
    );

    let center = rect.left_center() + egui::vec2(19.0, 0.0);
    painter.circle_stroke(center, 6.0, Stroke::new(1.3, if selected { t.accent } else { t.muted }));

    if selected {
        painter.circle_filled(center, 3.0, t.accent);
    }

    let text_start = rect.left_top() + egui::vec2(34.0, 10.0);
    let detail_start = text_start + egui::vec2(0.0, title.size().y + 3.0);
    painter.galley(text_start, title, t.title);
    painter.galley(detail_start, detail, detail_color);

    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible_name));

    components::focus_ring(ui, t, &response);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn primary(ui: &mut Ui, t: &OvTheme, label: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new((egui::Atom::grow(), RichText::new(label).strong(), egui::Atom::grow()))
            .gap(0.0)
            .fill(t.selection)
            .stroke(Stroke::new(1.0, t.accent))
            .min_size(egui::vec2(112.0, components::CONTROL_HEIGHT)),
    )
    .clicked()
}

pub(super) fn error_details(ui: &mut Ui, t: &OvTheme, message: &str) {
    if message.is_empty() {
        return;
    }
    egui::CollapsingHeader::new("Technical details")
        .id_salt("setup_error_details")
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("setup_error_scroll")
                .max_height(160.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(message).monospace().size(12.0).color(t.muted),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
            components::copy_button(ui, "setup_error", "Copy details", message);
        });
}
