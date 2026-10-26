#![allow(unused)]
use std::sync::Arc;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Panel, Pos2, RichText, Sense,
    Shape, Stroke, TextFormat, Ui, Vec2, text::LayoutJob,
};
use tokio::sync::Notify;

use crate::{
    app::{
        app::{AppState, ClusterConfigInfo},
        state::{AppEvent, BackendCommand},
    },
    model::resource::*,
    setup::{ContextInfo, SetupView},
    ui::{namespaces::NamespaceMetadata, themes::FluxionTheme},
};

pub mod cmd_palette;
pub mod daemonsets;
pub mod deployments;
pub mod history_and_retention;
pub mod inspection;
pub mod logs;
pub mod namespaces;
pub mod nodes;
pub mod overview;
pub mod pods;
pub mod search;
pub mod terminal;
pub mod themes;
pub mod ui_error;

pub mod colors {
    use eframe::egui::Color32;
    pub const BG: Color32 = Color32::from_rgb(0x09, 0x09, 0x0b);
    pub const YELLOW: Color32 = Color32::from_rgb(0xea, 0xb, 0x00);
    pub const BG_1: Color32 = Color32::from_rgb(0x0c, 0x0c, 0x0f);
    pub const LINE: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x23);
    pub const LINE_2: Color32 = Color32::from_rgb(0x27, 0x27, 0x2a);
    pub const FG: Color32 = Color32::from_rgb(0xfa, 0xfa, 0xfa);
    pub const FG_1: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xaa);
    pub const FG_2: Color32 = Color32::from_rgb(0x71, 0x71, 0x7a);
    pub const FG_3: Color32 = Color32::from_rgb(0x52, 0x52, 0x5b);
    pub const ACCENT: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd8);
    pub const GREEN: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
    pub const GREEN_BG: Color32 = Color32::from_rgb(0x0f, 0x1e, 0x14);
    pub const RED: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
}

pub enum TableMode {
    Preview { limit: usize },
    Full,
}

pub struct Button<'a> {
    text: &'a str,
    enabled: bool,
    min_width: f32,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            enabled: true,
            min_width: 0.0,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
}

impl<'a> egui::Widget for Button<'a> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let font = egui::FontId::monospace(11.5);
        let text_size = ui
            .painter()
            .layout_no_wrap(self.text.to_string(), font.clone(), colors::BG)
            .size();

        let padding = egui::vec2(16.0, 8.0);
        let size = egui::vec2(
            (text_size.x + padding.x * 2.0).max(self.min_width),
            text_size.y + padding.y * 2.0,
        );

        let sense = if self.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);

        if ui.is_rect_visible(rect) {
            let bg = if !self.enabled {
                colors::BG_1
            } else if response.is_pointer_button_down_on() {
                colors::FG_2
            } else if response.hovered() {
                colors::FG_1
            } else {
                colors::FG
            };

            let text_color = if self.enabled {
                colors::BG
            } else {
                colors::FG_3
            };

            ui.painter().rect_filled(rect, 3, bg);
            ui.painter().rect_stroke(
                rect,
                3,
                egui::Stroke::new(1.0, colors::LINE_2),
                egui::StrokeKind::Inside,
            );

            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                self.text,
                font,
                text_color,
            );
        }

        response
    }
}

#[derive(PartialEq, Clone, Copy, Default, Debug)]
pub enum View {
    #[default]
    Overview,
    Nodes,
    Namespaces,
    Pods,
    Deployments,
}

impl View {
    pub fn is_namespaced(&self) -> bool {
        !matches!(self, View::Nodes)
    }
}

#[derive(Default)]
pub struct ViewState {
    pub ns_query: String,
    pub view: View,
    pub selected_node: Option<String>,
    pub prefetched_namespace: Option<String>,
    pub selected_namespace: Option<String>,
    pub selected_pod: Option<String>,
}

pub struct Theme {
    pub bg: Color32,
    pub group_label: Color32,
    pub item_fg: Color32,
    pub item_hover: Color32,
    pub item_active: Color32,
    pub active_fg: Color32,
    pub badge_bg: Color32,
    pub badge_fg: Color32,
    pub ico: Color32,
    pub border: Color32,

    pub panel: Color32,
    pub raised: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: Color32::from_rgb(0x1a, 0x1d, 0x23),
            group_label: Color32::from_rgb(0x8a, 0x93, 0xa5),
            item_fg: Color32::from_rgb(0xd4, 0xd8, 0xe0),
            item_hover: Color32::from_rgb(0x25, 0x2a, 0x33),
            item_active: Color32::from_rgb(0x2d, 0x4a, 0x7a),
            active_fg: Color32::from_rgb(0xff, 0xff, 0xff),
            badge_bg: Color32::from_rgb(0x2a, 0x30, 0x3b),
            badge_fg: Color32::from_rgb(0x9a, 0xa4, 0xb4),
            ico: Color32::from_rgb(0x7c, 0x88, 0x9c),
            border: Color32::from_rgb(0x25, 0x2a, 0x33),

            panel: Color32::from_rgb(0x1f, 0x23, 0x2a),
            raised: Color32::from_rgb(0x25, 0x2a, 0x33),
            ok: Color32::from_rgb(0x4a, 0xde, 0x80),
            warn: Color32::from_rgb(0xfb, 0xbf, 0x24),
            err: Color32::from_rgb(0xf8, 0x71, 0x71),
        }
    }
}

#[derive(Default)]
pub struct GroupOpen {
    nodes: bool,
    namespaces: bool,
    pods: bool,
}

fn group(
    ui: &mut egui::Ui,
    open: &mut bool,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);

    let arrow = if *open { "▼" } else { "▶" };
    let resp = ui
        .horizontal(|ui| {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{arrow} {}", label.to_uppercase()))
                        .monospace()
                        .color(colors::FG_3)
                        .size(10.0),
                )
                .sense(Sense::click())
                .selectable(false),
            )
        })
        .inner;

    if resp.clicked() {
        *open = !*open;
    }

    if *open {
        ui.indent(label, |ui| {
            add_contents(ui);
        });
    }
}

#[derive(Debug, Clone, Copy)]
struct ItemResponse {
    hovered: bool,
    clicked: bool,
}

pub struct NavResponse {
    pub hovered: bool,
    pub clicked: bool,
}

fn nav_item(
    ui: &mut egui::Ui,
    t: &OvTheme,
    label: &str,
    count: Option<usize>,
    active: bool,
) -> NavResponse {
    let size = Vec2::new(ui.available_width(), 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    if active {
        ui.painter().rect_filled(rect, 0.0, t.raised);
        let bar = egui::Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height()));
        ui.painter().rect_filled(bar, 0.0, t.card_border);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, t.raised);
    }

    let fg = if active { t.title } else { t.value };
    ui.painter().text(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::monospace(11.0),
        fg,
    );

    if let Some(n) = count {
        ui.painter().text(
            Pos2::new(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            format!("[{n}]"),
            FontId::monospace(9.0),
            t.muted,
        );
    }

    resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    NavResponse {
        hovered: resp.hovered(),
        clicked: resp.clicked(),
    }
}

fn section_label(ui: &mut egui::Ui, t: &OvTheme, text: &str) {
    ui.add_space(8.0);
    let y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    ui.painter().extend(Shape::dashed_line(
        &[Pos2::new(x.min, y), Pos2::new(x.max, y)],
        Stroke::new(1.0, t.card_border),
        3.0,
        3.0,
    ));
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(text.to_uppercase())
                .monospace()
                .size(9.0)
                .color(t.muted),
        );
    });
    ui.add_space(4.0);
}

pub fn sidebar(ui: &mut egui::Ui, t: &OvTheme, state: &mut AppState, open: &mut GroupOpen) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;

            let nodes_active = state.view_state.view == View::Nodes;
            let overview_active = state.view_state.view == View::Overview;

            if nav_item(ui, t, "Overview", None, overview_active).clicked {
                state.view_state.view = View::Overview;
            }

            if nav_item(ui, t, "Nodes", None, nodes_active).clicked {
                state.view_state.view = View::Nodes;
            }

            section_label(ui, t, "Namespaces");

            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.view_state.ns_query)
                        .hint_text("Filter ns…")
                        .font(egui::TextStyle::Monospace)
                        .desired_width(ui.available_width() - 6.0),
                );
            });
            ui.add_space(4.0);

            let q = state.view_state.ns_query.to_lowercase();
            let ns_scoped = state.view_state.view.is_namespaced();

            egui::ScrollArea::vertical()
                .id_salt("ns_list")
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if nav_item(ui, t, "All Namespaces", None, true).clicked {}

                    for n in state.data.namespace_data.values().flat_map(|x| x.iter()) {
                        if !q.is_empty() && !n.name.to_lowercase().contains(&q) {
                            continue;
                        }

                        let act = match state.view_state.selected_namespace.as_ref() {
                            Some(name) => &n.name == name && ns_scoped,
                            None => false,
                        };

                        let name = n.name.clone();
                        let response = nav_item(ui, t, &name, None, act);

                        if response.hovered
                            && state.view_state.prefetched_namespace.as_deref()
                                != Some(name.as_str())
                        {
                            state.view_state.prefetched_namespace = Some(name.clone());
                            let _ = state
                                .backend_handle
                                .as_ref()
                                .unwrap()
                                .commands
                                .try_send(BackendCommand::WithNamespace(name.clone()));
                        }

                        if response.clicked {
                            state.view_state.selected_namespace = Some(name.clone());
                            state.view_state.view = View::Namespaces;
                        }
                    }
                });

            section_label(ui, t, "Resources");
            let pods_active = state.view_state.view == View::Pods;
            if nav_item(ui, t, "Pods", None, pods_active).clicked {
                state.view_state.view = View::Pods;
            }

            let deployment_active = state.view_state.view == View::Deployments;
            if nav_item(ui, t, "Deployments", None, deployment_active).clicked {
                state.view_state.view = View::Deployments;
            }
        });
}

fn item(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    badge: Option<usize>,
    active: bool,
) -> ItemResponse {
    let fg = if active { colors::FG } else { colors::FG_1 };

    let desired = Vec2::new(ui.available_width(), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    if active {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
        let rail = egui::Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height()));
        ui.painter().rect_filled(rail, 0, colors::ACCENT);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0, colors::BG_1);
    }

    // icon
    let icon_pos = rect.left_center() + Vec2::new(18.0, 0.0);
    ui.painter().text(
        icon_pos,
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::monospace(11.0),
        if active { colors::ACCENT } else { colors::FG_3 },
    );

    // label
    let text_pos = rect.left_center() + Vec2::new(34.0, 0.0);
    ui.painter().text(
        text_pos,
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::monospace(12.5),
        fg,
    );

    if let Some(n) = badge {
        let txt = n.to_string();
        let badge_size = Vec2::new(26.0, 16.0);
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(
                rect.right() - badge_size.x - 8.0,
                rect.center().y - badge_size.y / 2.0,
            ),
            badge_size,
        );
        ui.painter().rect_filled(badge_rect, 2, colors::BG_1);
        ui.painter().rect_stroke(
            badge_rect,
            2,
            egui::Stroke::new(1.0, colors::LINE_2),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            txt,
            egui::FontId::monospace(10.0),
            colors::FG_2,
        );
    }

    ItemResponse {
        hovered: resp.hovered(),
        clicked: resp.clicked(),
    }
}

pub struct OvTheme {
    pub card_bg: Color32,
    pub card_border: Color32,
    pub title: Color32,
    pub key: Color32,
    pub value: Color32,
    pub muted: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub raised: Color32,
    pub accent: Color32,
    pub selection: Color32,
    pub terminal_bg: Color32,
}

impl Default for OvTheme {
    fn default() -> Self {
        Self {
            card_bg: Color32::from_rgb(0x1f, 0x23, 0x2a),
            card_border: Color32::from_rgb(0x2c, 0x32, 0x3d),
            title: Color32::from_rgb(0xe6, 0xea, 0xf0),
            key: Color32::from_rgb(0x8a, 0x93, 0xa5),
            value: Color32::from_rgb(0xd4, 0xd8, 0xe0),
            muted: Color32::from_rgb(0x6b, 0x74, 0x84),
            ok: Color32::from_rgb(0x6c, 0xc9, 0x7a),
            warn: Color32::from_rgb(0xe0, 0xa4, 0x5c),
            err: Color32::from_rgb(0xe0, 0x6c, 0x6c),
            raised: Color32::from_rgb(0x25, 0x2a, 0x33),
            accent: Color32::from_rgb(0x61, 0xaf, 0xef),
            selection: Color32::from_rgb(0x24, 0x34, 0x4d),
            terminal_bg: Color32::from_rgb(0x16, 0x19, 0x1e),
        }
    }
}

fn card<R>(
    ui: &mut egui::Ui,
    t: &OvTheme,
    title: &str,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::frame::Frame::NONE
        .fill(t.card_bg)
        .stroke(Stroke::new(1.0, t.card_border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(280.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).color(t.title).size(13.0).strong());
                ui.add_space(8.0);

                ui.spacing_mut().item_spacing.y = 4.0;
                body(ui)
            })
            .inner
        })
        .inner
}

fn row(ui: &mut egui::Ui, t: &OvTheme, k: &str, v: &str, v_color: Color32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(110.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(RichText::new(k).color(t.key).size(12.0));
            },
        );
        ui.label(RichText::new(v).color(v_color).size(12.0));
    });
}

fn s<'a>(val: &'a Option<String>) -> &'a str {
    val.as_deref().unwrap_or("-")
}

fn s_vec<'a>(val: &'a Option<Vec<String>>) -> &'a [String] {
    val.as_deref().unwrap_or_default()
}

pub struct NamespaceFilter {
    pub query: String,
    pub kind: String,
    pub state: String,
}

impl Default for NamespaceFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            kind: String::from("All"),
            state: String::from("All states"),
        }
    }
}

#[derive(Default)]
pub struct HeaderActions {
    pub back: bool,
    pub forward: bool,
    pub toggle_inspector: bool,
    pub reset: bool,
}

const KINDS: &[&str] = &[
    "All",
    "Pods",
    "Deployments",
    "StatefulSets",
    "DaemonSets",
    "Jobs",
    "CronJobs",
    "Services",
    "Ingresses",
    "ConfigMaps",
    "Secrets",
    "PVCs",
    "NetworkPolicies",
];
const STATES: &[&str] = &[
    "All states",
    "Running",
    "Pending",
    "CrashLoopBackOff",
    "Completed",
];

pub fn bordered_button(ui: &mut egui::Ui, t: &OvTheme, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).monospace().size(11.0).color(t.value))
            .fill(t.card_bg)
            .stroke(Stroke::new(1.0, t.card_border))
            .corner_radius(2.0),
    )
    .clicked()
}

pub fn generic_header(
    ui: &mut egui::Ui,
    t: &OvTheme,
    title: &str,
    context: &str,
    ns: &str,
    meta: &NamespaceMetadata,
    filter: &mut NamespaceFilter,
    can_back: bool,
    can_forward: bool,
) -> HeaderActions {
    let mut actions = HeaderActions::default();
    let symbols = meta.pods + meta.deployments + meta.services + meta.configmaps + meta.secrets;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
        ui.label(
            RichText::new(ns)
                .monospace()
                .size(15.0)
                .strong()
                .color(t.title),
        );

        egui::Frame::NONE
            .stroke(Stroke::new(1.0, t.card_border))
            .corner_radius(2.0)
            .inner_margin(Margin::symmetric(5, 2))
            .show(ui, |ui| {
                ui.label(RichText::new("ACTIVE").monospace().size(9.0).color(t.ok));
            });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            if bordered_button(ui, t, "[INS]", true) {
                actions.toggle_inspector = true;
            }
            if bordered_button(ui, t, ">>", can_forward) {
                actions.forward = true;
            }
            if bordered_button(ui, t, "<<", can_back) {
                actions.back = true;
            }
        });
    });

    ui.add_space(6.0);

    ui.label(
        RichText::new(format!(
            "{context} / {ns} · symbols: {symbols} · pods: {}",
            meta.pods
        ))
        .monospace()
        .size(10.0)
        .color(t.muted),
    );

    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

        ui.add(
            egui::TextEdit::singleline(&mut filter.query)
                .hint_text("Filter memory/objects… [/]")
                .font(egui::TextStyle::Monospace)
                .desired_width(280.0),
        );

        egui::ComboBox::from_id_salt(("ns_kind_filter", ns))
            .selected_text(&filter.kind)
            .show_ui(ui, |ui| {
                for k in KINDS {
                    ui.selectable_value(&mut filter.kind, k.to_string(), *k);
                }
            });

        egui::ComboBox::from_id_salt(("ns_state_filter", ns))
            .selected_text(&filter.state)
            .show_ui(ui, |ui| {
                for s in STATES {
                    ui.selectable_value(&mut filter.state, s.to_string(), *s);
                }
            });

        if bordered_button(ui, t, "Reset", true) {
            filter.query.clear();
            filter.kind = "All".into();
            filter.state = "All states".into();
            actions.reset = true;
        }
    });

    ui.add_space(14.0);
    actions
}

#[derive(Default)]
pub struct TopBarActions {
    pub context_changed: bool,
    pub namespace_changed: bool,
    pub history: bool,
    pub layout: bool,
    pub command: bool,
    pub palette: bool,
}

fn top_button(ui: &mut egui::Ui, t: &OvTheme, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).monospace().size(10.0).color(t.value))
            .fill(t.card_bg)
            .stroke(Stroke::new(1.0, t.card_border))
            .corner_radius(2.0)
            .min_size(Vec2::new(0.0, 27.0)),
    )
}

fn scope_select(
    ui: &mut egui::Ui,
    t: &OvTheme,
    label: &str,
    salt: &str,
    selected: &mut String,
    options: &[String],
) -> bool {
    let mut changed = false;
    ui.label(RichText::new(label).monospace().size(11.0).color(t.muted));
    egui::ComboBox::from_id_salt(salt)
        .selected_text(RichText::new(selected.as_str()).monospace().size(11.0))
        .show_ui(ui, |ui| {
            for o in options {
                if ui.selectable_value(selected, o.clone(), o).changed() {
                    changed = true;
                }
            }
        });
    changed
}

pub fn top_bar(
    ctx: &mut egui::Ui,
    t: &OvTheme,
    context: &mut String,
    contexts: &[String],
    history_active: bool,
) -> TopBarActions {
    let mut actions = TopBarActions::default();

    egui::Panel::top("top_bar")
        .exact_size(42.0)
        .frame(
            egui::Frame::NONE
                .fill(t.card_bg)
                .inner_margin(Margin::symmetric(12, 7)),
        )
        .show(ctx, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(
                r.x_range(),
                r.bottom() + 7.0,
                Stroke::new(1.0, t.card_border),
            );

            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);

                ui.label(
                    RichText::new("fluxion")
                        .monospace()
                        .size(14.0)
                        .strong()
                        .color(t.title),
                );

                ui.add_space(6.0);

                actions.context_changed = scope_select(ui, t, "ctx", "top_ctx", context, contexts);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);

                    if top_button(ui, t, "[Ctrl+K] Cmd palette").clicked() {
                        actions.palette = true;
                    }
                    ui.add_space(6.0);
                    if top_button(ui, t, ": Command").clicked() {
                        actions.command = true;
                    }
                    if top_button(ui, t, "Layout").clicked() {
                        actions.layout = true;
                    }
                    let hist = if history_active {
                        "Historical"
                    } else {
                        "History"
                    };
                    let resp = ui.add(
                        egui::Button::new(
                            RichText::new(hist)
                                .monospace()
                                .size(10.0)
                                .color(if history_active { t.warn } else { t.value }),
                        )
                        .fill(t.card_bg)
                        .stroke(Stroke::new(
                            1.0,
                            if history_active {
                                t.warn
                            } else {
                                t.card_border
                            },
                        ))
                        .corner_radius(2.0)
                        .min_size(Vec2::new(0.0, 27.0)),
                    );
                    if resp.clicked() {
                        actions.history = true;
                    }
                });
            });
        });

    // Ctrl/Cmd+K shortcut
    if ctx.input_mut(|i| {
        i.consume_shortcut(&egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND,
            egui::Key::K,
        ))
    }) {
        actions.palette = true;
    }

    actions
}
