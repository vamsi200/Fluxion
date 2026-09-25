use egui::RichText;

use crate::ui::{Button, colors};

#[derive(Clone)]
pub struct ErrorInfo {
    pub title: String,
    pub message: String,
    pub severity: Severity,
    pub actions: Vec<ErrorAction>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Severity {
    Warning,
    Error,
    Fatal,
}

#[derive(Clone)]
pub struct ErrorAction {
    pub label: String,
    pub id: &'static str,
}

impl ErrorInfo {
    pub fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            severity: Severity::Error,
            actions: vec![],
        }
    }

    pub fn severity(mut self, s: Severity) -> Self {
        self.severity = s;
        self
    }

    pub fn action(mut self, label: impl Into<String>, id: &'static str) -> Self {
        self.actions.push(ErrorAction {
            label: label.into(),
            id,
        });
        self
    }
}

pub fn error_panel(ui: &mut egui::Ui, err: &ErrorInfo, width: f32) -> Option<&'static str> {
    let mut clicked: Option<&'static str> = None;

    const BTN_W: f32 = 120.0;
    const BTN_H: f32 = 30.0;
    const SPACING: f32 = 10.0;

    egui::Frame::NONE
        .fill(colors::BG_1)
        .stroke(egui::Stroke::new(1.0, colors::LINE))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(width);

            ui.add_space(6.0);
            ui.label(
                RichText::new(&err.title)
                    .size(14.0)
                    .strong()
                    .color(colors::FG),
            );

            if !err.message.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&err.message).size(12.0).color(colors::FG_1));
            }

            if !err.actions.is_empty() {
                ui.add_space(12.0);

                let n = err.actions.len() as f32;
                let row_w = n * BTN_W + (n - 1.0).max(0.0) * SPACING;
                let offset = ((width - row_w) / 2.0).max(0.0);

                ui.horizontal(|ui| {
                    ui.add_space(offset);

                    let last = err.actions.len().saturating_sub(1);
                    for (i, action) in err.actions.iter().enumerate() {
                        if ui
                            .add_sized([BTN_W, BTN_H], Button::new(&action.label))
                            .clicked()
                        {
                            clicked = Some(action.id);
                        }
                        if i != last {
                            ui.add_space(SPACING);
                        }
                    }
                });
            }
        });

    clicked
}
