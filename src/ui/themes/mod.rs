use chrono::RoundingError;
use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Vec2,
    Visuals,
    epaint::Shadow,
    style::{Selection, WidgetVisuals, Widgets},
};

#[derive(Clone, Copy, Debug)]
pub struct FluxionTheme {
    pub bg: Color32,
    pub bg_raised: Color32,
    pub bg_sunk: Color32,
    pub line: Color32,
    pub line_dim: Color32,
    pub fg: Color32,
    pub fg_dim: Color32,
    pub fg_faint: Color32,
    pub red: Color32,
    pub red_dim: Color32,
    pub red_border: Color32,
    pub green: Color32,
    pub green_dim: Color32,
    pub yellow: Color32,
    pub yellow_dim: Color32,
    pub yellow_border: Color32,
    pub blue: Color32,
    pub blue_dim: Color32,
    pub overlay_backdrop: Color32,
}

impl Default for FluxionTheme {
    fn default() -> Self {
        Self {
            bg: Color32::from_rgb(0x18, 0x18, 0x18),
            bg_raised: Color32::from_rgb(0x1F, 0x1F, 0x1E),
            bg_sunk: Color32::from_rgb(0x14, 0x14, 0x13),
            line: Color32::from_rgb(0x3A, 0x3A, 0x38),
            line_dim: Color32::from_rgb(0x28, 0x28, 0x26),
            fg: Color32::from_rgb(0xE4, 0xE4, 0xEF),
            fg_dim: Color32::from_rgb(0x96, 0x98, 0x96),
            fg_faint: Color32::from_rgb(0x5F, 0x5F, 0x5C),
            red: Color32::from_rgb(0xF4, 0x38, 0x41),
            red_dim: Color32::from_rgb(0x3A, 0x16, 0x16),
            red_border: Color32::from_rgb(0x4A, 0x1F, 0x1F),
            green: Color32::from_rgb(0x73, 0xC9, 0x36),
            green_dim: Color32::from_rgb(0x1C, 0x27, 0x12),
            yellow: Color32::from_rgb(0xFF, 0xDD, 0x33),
            yellow_dim: Color32::from_rgb(0x33, 0x2C, 0x0E),
            yellow_border: Color32::from_rgb(0x4A, 0x3F, 0x1F),
            blue: Color32::from_rgb(0x96, 0xA6, 0xC8),
            blue_dim: Color32::from_rgb(0x1C, 0x22, 0x30),
            overlay_backdrop: Color32::from_rgba_premultiplied(10, 10, 9, 180),
        }
    }
}

pub fn apply_fluxion_theme(ctx: &egui::Context, theme: &FluxionTheme) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    // Map container & window backgrounds
    visuals.panel_fill = theme.bg_raised;
    visuals.window_fill = theme.bg_raised;
    visuals.extreme_bg_color = theme.bg_sunk; // TextEdit, logs, code viewports

    // Text & Selection
    visuals.override_text_color = Some(theme.fg);
    visuals.selection.bg_fill = theme.blue_dim;
    visuals.selection.stroke = Stroke::new(1.0, theme.blue);

    // Strict zero-rounding for debugger look
    let sharp = CornerRadius::ZERO;
    visuals.window_corner_radius = sharp;

    // Widget interaction states
    visuals.widgets.noninteractive.bg_fill = theme.bg_raised;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme.line_dim);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, theme.fg_dim);
    visuals.widgets.noninteractive.corner_radius = sharp;

    visuals.widgets.inactive.bg_fill = theme.bg_raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.line);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, theme.fg_dim);
    visuals.widgets.inactive.corner_radius = sharp;

    visuals.widgets.hovered.bg_fill = theme.bg_sunk;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.fg_dim);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, theme.fg);
    visuals.widgets.hovered.corner_radius = sharp;

    visuals.widgets.active.bg_fill = theme.bg_sunk;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme.yellow);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, theme.yellow);
    visuals.widgets.active.corner_radius = sharp;

    visuals.widgets.open = visuals.widgets.active;

    // Borders & Dropshadow
    visuals.window_stroke = Stroke::new(1.0, theme.line);
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(160),
    };

    // Monospace typography
    style.text_styles = [
        (TextStyle::Heading, FontId::new(13.0, FontFamily::Monospace)),
        (TextStyle::Body, FontId::new(11.5, FontFamily::Monospace)),
        (TextStyle::Monospace, FontId::new(11.0, FontFamily::Monospace)),
        (TextStyle::Button, FontId::new(10.5, FontFamily::Monospace)),
        (TextStyle::Small, FontId::new(9.5, FontFamily::Monospace)),
    ]
    .into();

    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.visuals = visuals;
    ctx.set_global_style(style);
}

pub fn workspace_style(t: &crate::ui::OvTheme) -> Style {
    let mut style = Style::default();
    let mut v = Visuals::dark();
    v.panel_fill = t.card_bg;
    v.window_fill = t.card_bg;
    v.extreme_bg_color = t.background();
    v.faint_bg_color = t.raised;
    v.override_text_color = None;
    v.selection.bg_fill = t.selection;
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.window_corner_radius = CornerRadius::same(4);
    v.window_stroke = Stroke::new(1.0, t.card_border);

    for (w, fill, border) in [
        (&mut v.widgets.noninteractive, t.card_bg, t.card_border),
        (&mut v.widgets.inactive, t.card_bg, t.card_border),
        (&mut v.widgets.hovered, t.raised, t.muted),
        (&mut v.widgets.active, t.selection, t.accent),
        (&mut v.widgets.open, t.raised, t.accent),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, border);
        w.fg_stroke = Stroke::new(1.0, t.value);
        w.corner_radius = CornerRadius::same(2);
        w.expansion = 0.0;
    }

    style.visuals = v;
    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(23.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(12.0)),
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();

    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.button_padding = Vec2::new(super::components::GAP, 4.0);
    style.spacing.interact_size = Vec2::new(40.0, super::components::CONTROL_HEIGHT);
    style.spacing.window_margin = Margin::same(super::components::SECTION_PADDING);
    super::interaction::configure(&mut style);
    style
}
