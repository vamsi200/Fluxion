use egui::{Response, RichText, Style};

pub const TOOLTIP_DELAY: f32 = 0.65;
pub const TOOLTIP_GRACE: f32 = 0.75;

pub fn configure(style: &mut Style) {
    style.interaction.tooltip_delay = TOOLTIP_DELAY;
    style.interaction.tooltip_grace_time = TOOLTIP_GRACE;
    style.interaction.show_tooltips_only_when_still = true;
    style.animation_time = super::motion::STATE_SECONDS;
}

// Keep shortcut hints and consequences together in the native tooltip.
pub fn hint(response: Response, title: &str, shortcut: Option<&str>, detail: &str) -> Response {
    if shortcut.is_none() && detail.is_empty() {
        return response;
    }

    response.on_hover_ui(|ui| {
        ui.set_max_width(280.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong());
            if let Some(shortcut) = shortcut {
                ui.label(RichText::new(shortcut).monospace().weak());
            }
        });
        if !detail.is_empty() {
            ui.label(RichText::new(detail).small());
        }
    })
}
