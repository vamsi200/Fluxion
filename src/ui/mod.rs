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

pub mod capture;
pub mod cmd_palette;
pub mod collection;
pub mod components;
pub mod copy_picker;
pub mod daemonsets;
pub mod deployments;
pub mod history_and_retention;
pub mod history_browser;
pub mod icons;
pub mod inspection;
pub mod interaction;
pub mod layout;
pub mod logs;
pub mod motion;
pub mod namespaces;
pub mod nodes;
pub mod overview;
pub mod pods;
pub mod search;
pub mod terminal;
pub mod themes;
pub mod ui_error;
pub mod yaml_view;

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
        Self { text, enabled: true, min_width: 0.0 }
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

#[derive(PartialEq, Eq, Hash, Clone, Copy, Default, Debug)]
pub enum View {
    #[default]
    Overview,
    Nodes,
    Namespaces,
    Pods,
    Deployments,
    StatefulSets,
    DaemonSets,
    CronJobs,
    Jobs,
    ReplicaSets,
    Services,
    Ingresses,
    NetworkPolicies,
    ConfigMaps,
    Secrets,
    PersistentVolumeClaims,
    ServiceAccounts,
    PersistentVolumes,
    StorageClasses,
    Roles,
    RoleBindings,
    ClusterRoles,
    ClusterRoleBindings,
}

impl View {
    pub fn is_namespaced(&self) -> bool {
        !matches!(
            self,
            View::Nodes
                | View::Namespaces
                | View::PersistentVolumes
                | View::StorageClasses
                | View::ClusterRoles
                | View::ClusterRoleBindings
        )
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
    let size = Vec2::new(ui.available_width().max(1.0), 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());

    if active {
        ui.painter().rect_filled(rect, 2.0, t.selection);
        let bar = egui::Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height()));
        ui.painter().rect_filled(bar, 0.0, t.accent);
    } else {
        let fill = motion::hover(&resp, Color32::TRANSPARENT, t.raised);
        ui.painter().rect_filled(rect, 2.0, fill);
    }

    components::focus_ring(ui, t, &resp);

    let fg = if active { t.title } else { t.value };
    let count_color = if active { t.secondary() } else { t.muted };
    let count_galley = count
        .map(|n| ui.painter().layout_no_wrap(n.to_string(), FontId::monospace(11.0), count_color));

    let count_width = count_galley.as_ref().map_or(0.0, |g| g.size().x + 18.0);
    let text_rect = egui::Rect::from_min_max(
        rect.min,
        egui::pos2((rect.right() - count_width.max(8.0)).max(rect.left()), rect.bottom()),
    );

    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);

    if let Some(icon) = icons::navigation(label) {
        icons::paint(
            ui.painter(),
            icon,
            Pos2::new(rect.left() + 15.0, rect.center().y),
            14.0,
            if active { t.accent } else { t.muted },
        );
    }

    let label_x = rect.left() + 32.0;
    let clipped = galley.size().x > (text_rect.right() - label_x).max(0.0);
    ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
        Pos2::new(label_x, rect.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );

    if let Some(galley) = count_galley {
        let pos = Pos2::new(
            rect.right() - 8.0 - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(
            pos,
            galley,
            count_color,
        );
    }

    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            label,
        )
    });

    let hover = resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    if clipped {
        hover.on_hover_text(label);
    }

    NavResponse {
        hovered: resp.hovered(),
        clicked: resp.clicked(),
    }
}

fn section_label(ui: &mut egui::Ui, t: &OvTheme, text: &str) {
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(text.to_uppercase()).size(10.0).strong().color(t.muted));
    });

    ui.add_space(2.0);
}

pub fn sidebar_visible(ui: &egui::Ui) -> bool {
    ui.ctx().data(|data| {
        data.get_temp::<bool>(egui::Id::new("fluxion_sidebar_visible")).unwrap_or(true)
    })
}

fn set_sidebar_visible(ui: &egui::Ui, visible: bool) {
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::new("fluxion_sidebar_visible"), visible);
    });
    ui.ctx().request_repaint();
}

pub fn sidebar(
    ui: &mut egui::Ui,
    t: &OvTheme,
    state: &mut AppState,
    _open: &mut GroupOpen,
    catalog: &collection::Catalog,
) {
    use crate::activity::ResourceKind as K;
    let (_, header_rect) = ui.allocate_space(egui::vec2(ui.available_width(), 28.0));

    layout::region(ui, "sidebar_header", header_rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("CLUSTER EXPLORER").size(10.0).strong().color(t.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::icon_button(ui, t, icons::Icon::Menu, "Hide cluster explorer", 28.0)
                    .clicked()
                {
                    set_sidebar_visible(ui, false);
                }
            });
        });
    });

    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("resource_navigation")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (label, view, count) in [
                ("Overview", View::Overview, None),
                ("Nodes", View::Nodes, Some(catalog.count(&K::Node, None))),
                ("Namespace objects", View::Namespaces, Some(catalog.count(&K::Namespace, None))),
            ] {
                if nav_item(ui, t, label, count, state.view_state.view == view).clicked {
                    state.view_state.view = view;
                }
            }
            ui.add_space(7.0);
            ui.separator();
            for (group, items) in [
                (
                    "Workloads",
                    &[
                        K::Pod,
                        K::Deployment,
                        K::StatefulSet,
                        K::DaemonSet,
                        K::ReplicaSet,
                        K::Job,
                        K::CronJob,
                    ][..],
                ),
                ("Network", &[K::Service, K::Ingress, K::NetworkPolicy][..]),
                ("Configuration", &[K::ConfigMap, K::Secret][..]),
                ("Storage", &[K::PersistentVolumeClaim, K::PersistentVolume, K::StorageClass][..]),
                (
                    "Access",
                    &[
                        K::ServiceAccount,
                        K::Role,
                        K::RoleBinding,
                        K::ClusterRole,
                        K::ClusterRoleBinding,
                    ][..],
                ),
            ] {
                ui.add_space(6.0);
                components::disclosure(ui, t, ("sidebar_group", group), group, true, |ui| {
                    for k in items {
                        let view = collection::kind_view(k);
                        let count =
                            catalog.count(k, state.view_state.selected_namespace.as_deref());
                        if nav_item(
                            ui,
                            t,
                            collection::kind_label(k),
                            Some(count),
                            state.view_state.view == view,
                        )
                        .clicked
                        {
                            state.view_state.view = view;
                        }
                    }
                });
            }

            ui.add_space(7.0);
            ui.separator();

            let watchpoints_label = format!("Watchpoints ({})", state.watchpoints.len());
            components::disclosure(ui, t, "sidebar_watchpoints", &watchpoints_label, true, |ui| {
                if state.watchpoints.is_empty() {
                    ui.label(
                        RichText::new("Pin resources from the inspector.")
                            .size(10.0)
                            .color(t.muted),
                    );
                }
                let mut remove = None;
                let mut pins: Vec<_> = state.watchpoints.iter().collect();
                pins.sort_by(|(a, ap), (b, bp)| (&ap.name, *a).cmp(&(&bp.name, *b)));
                for (uid, pin) in pins {
                    ui.push_id(uid, |ui| {
                        ui.horizontal(|ui| {
                            let present = pin.present && catalog.get(uid).is_some();
                            let suffix = if !present {
                                "Absent".to_owned()
                            } else if pin.changes > 0 {
                                pin.changes.to_string()
                            } else {
                                String::new()
                            };

                            let width = (ui.available_width() - 30.0).max(1.0);
                            let response = ui.add_enabled(
                                present,
                                egui::Button::new("").min_size(Vec2::new(width, 26.0)).frame(false),
                            );

                            let rect = response.rect;
                            let color = if !present {
                                t.muted
                            } else if pin.changes > 0 {
                                t.warn
                            } else {
                                t.value
                            };

                            let painter =
                                ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

                            components::watchpoint_icon(
                                &painter,
                                egui::pos2(rect.left() + 11.0, rect.center().y),
                                color,
                                pin.changes > 0,
                            );

                            let name = painter.layout_no_wrap(
                                pin.name.clone(),
                                FontId::proportional(12.0),
                                color,
                            );

                            let name_left = rect.left() + 23.0;
                            let tail = painter.layout_no_wrap(
                                suffix.clone(),
                                FontId::monospace(11.0),
                                color,
                            );

                            let name_right = (rect.right()
                                - 7.0
                                - if suffix.is_empty() {
                                    0.0
                                } else {
                                    tail.size().x + 8.0
                                })
                            .max(name_left);

                            let text_rect = egui::Rect::from_min_max(
                                egui::pos2(name_left, rect.top()),
                                egui::pos2(name_right, rect.bottom()),
                            );

                            let clipped = name.size().x > text_rect.width();
                            let name_y = rect.center().y - name.size().y * 0.5;
                            painter.with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
                                egui::pos2(name_left, name_y),
                                name,
                                color,
                            );

                            if !suffix.is_empty() {
                                painter.galley(
                                    egui::pos2(
                                        rect.right() - 7.0 - tail.size().x,
                                        rect.center().y - tail.size().y * 0.5,
                                    ),
                                    tail,
                                    color,
                                );
                            }

                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    present,
                                    &pin.name,
                                )
                            });

                            components::focus_ring(ui, t, &response);
                            if response.clicked() {
                                state.watchpoint_jump = Some(uid.clone());
                            }

                            if present {
                                components::copy_menu(&response, "Copy resource name", &pin.name);
                            }

                            if !present {
                                response.on_disabled_hover_text(format!(
                                    "{}\nResource is no longer observed",
                                    pin.name
                                ));
                            } else if pin.changes > 0 {
                                response.on_hover_text(format!(
                                    "{}\n{} observed changes; click to inspect and acknowledge",
                                    pin.name, pin.changes
                                ));
                            } else if clipped {
                                response.on_hover_text(&pin.name);
                            }
                            if components::close_button(ui, t, 24.0, "Remove watchpoint").clicked()
                            {
                                remove = Some(uid.clone());
                            }
                        });
                    });
                }

                if let Some(uid) = remove {
                    state.watchpoints.remove(&uid);
                }
            });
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
            egui::pos2(rect.right() - badge_size.x - 8.0, rect.center().y - badge_size.y / 2.0),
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
    pub bg: Color32,
    pub secondary_color: Color32,
    pub link_color: Color32,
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
        Self::black()
    }
}

impl OvTheme {
    pub fn black() -> Self {
        Self {
            bg: Color32::from_rgb(0x14, 0x17, 0x1d),
            secondary_color: Color32::from_rgb(0xc4, 0xa1, 0xea),
            link_color: Color32::from_rgb(0x8a, 0xc6, 0xdf),
            card_bg: Color32::from_rgb(0x1c, 0x20, 0x28),
            card_border: Color32::from_rgb(0x35, 0x3e, 0x4c),
            title: Color32::from_rgb(0xd7, 0xdc, 0xe7),
            key: Color32::from_rgb(0x89, 0x96, 0xa9),
            value: Color32::from_rgb(0xd7, 0xdc, 0xe7),
            muted: Color32::from_rgb(0x89, 0x96, 0xa9),
            ok: Color32::from_rgb(0x4a, 0xde, 0x80),
            warn: Color32::from_rgb(0xfb, 0xbf, 0x24),
            err: Color32::from_rgb(0xf8, 0x71, 0x71),
            raised: Color32::from_rgb(0x29, 0x2f, 0x3a),
            accent: Color32::from_rgb(0x7f, 0xa8, 0xf5),
            selection: Color32::from_rgb(0x30, 0x3e, 0x59),
            terminal_bg: Color32::from_rgb(0x10, 0x13, 0x19),
        }
    }

    pub fn background(&self) -> Color32 {
        self.bg
    }

    pub fn secondary(&self) -> Color32 {
        self.secondary_color
    }

    pub fn link(&self) -> Color32 {
        self.link_color
    }

    pub fn gruvbox() -> Self {
        let c = |r, g, b| Color32::from_rgb(r, g, b);
        Self {
            bg: c(0x1d, 0x20, 0x21),
            secondary_color: c(0xd3, 0x86, 0x9b),
            link_color: c(0x8e, 0xc0, 0x7c),
            card_bg: c(0x28, 0x28, 0x28),
            card_border: c(0x50, 0x49, 0x45),
            title: c(0xeb, 0xdb, 0xb2),
            key: c(0xa8, 0x99, 0x84),
            value: c(0xeb, 0xdb, 0xb2),
            muted: c(0xa8, 0x99, 0x84),
            ok: c(0xb8, 0xbb, 0x26),
            warn: c(0xfa, 0xbd, 0x2f),
            err: c(0xfb, 0x49, 0x34),
            raised: c(0x35, 0x33, 0x30),
            accent: c(0xfa, 0xbd, 0x2f),
            selection: c(0x45, 0x3c, 0x2b),
            terminal_bg: c(0x16, 0x18, 0x19),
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
    pub sort: crate::app::query::ResourceSort,
}

impl Default for NamespaceFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            kind: String::from("All"),
            state: String::from("All states"),
            sort: crate::app::query::ResourceSort::NameAsc,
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

const STATES: &[&str] = &["All states", "Running", "Pending", "CrashLoopBackOff", "Completed"];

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
    use crate::app::query::ResourceSort;
    let mut actions = HeaderActions::default();
    ui.add_space(18.0);

    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(23.0).strong().color(t.title));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if bordered_button(ui, t, "Inspector", true) {
                actions.toggle_inspector = true;
            }
            if can_forward && bordered_button(ui, t, "→", true) {
                actions.forward = true;
            }
            if can_back && bordered_button(ui, t, "←", true) {
                actions.back = true;
            }
        });
    });

    ui.label(
        RichText::new(format!("{context} / {}", if ns.is_empty() { "All namespaces" } else { ns }))
            .size(11.0)
            .color(t.muted),
    );

    ui.add_space(7.0);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 148.0).max(80.0);
        let search = ui.add_sized(
            [width, 32.0],
            egui::TextEdit::singleline(&mut filter.query)
                .hint_text("Search resources… / ")
                .margin(Margin::symmetric(10, 7)),
        );
        if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Slash)) {
            search.request_focus();
        }
        components::combo(("resource_sort", title, ns))
            .width(132.0)
            .selected_text(filter.sort.to_string().trim())
            .show_ui(ui, |ui| {
                for sort in [
                    ResourceSort::NameAsc,
                    ResourceSort::NameDesc,
                    ResourceSort::AgeAsc,
                    ResourceSort::AgeDesc,
                ] {
                    let label = sort.to_string();
                    ui.selectable_value(&mut filter.sort, sort, label.trim());
                }
            });
    });

    ui.add_space(3.0);
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if title == "Overview" || title == "Namespace" {
            ui.vertical(|ui| {
                ui.label(RichText::new("Kind").size(10.0).color(t.muted));
                components::combo(("ns_kind_filter", ns))
                    .width(120.0)
                    .selected_text(&filter.kind)
                    .show_ui(ui, |ui| {
                        for k in ["All", "Pods", "Deployments"] {
                            ui.selectable_value(&mut filter.kind, k.to_owned(), k);
                        }
                    });
            });
        }
        ui.vertical(|ui| {
            ui.label(RichText::new("State").size(10.0).color(t.muted));
            components::combo(("ns_state_filter", title, ns))
                .width(132.0)
                .selected_text(&filter.state)
                .show_ui(ui, |ui| {
                    for state in [
                        "All states",
                        "Needs attention",
                        "Running",
                        "Pending",
                        "Failed",
                        "Succeeded",
                    ] {
                        ui.selectable_value(&mut filter.state, state.to_owned(), state);
                    }
                });
        });
        ui.vertical(|ui| {
            ui.label("");
            if bordered_button(ui, t, "Reset", true) {
                *filter = NamespaceFilter::default();
                actions.reset = true;
            }
        });
    });
    ui.add_space(5.0);
    actions
}

#[derive(Default)]
pub struct TopBarActions {
    pub context_changed: bool,
    pub refresh_contexts: bool,
    pub namespace_changed: bool,
    pub namespace_picker_active: bool,
    pub history: bool,
    pub capture: bool,
    pub layout: bool,
    pub command: bool,
    pub palette: bool,
    pub change_source: bool,
    pub toggle_theme: bool,
}

fn top_button(ui: &mut egui::Ui, _t: &OvTheme, text: &str) -> egui::Response {
    components::action(ui, text, 30.0)
}

fn scope_select(
    ui: &mut egui::Ui,
    t: &OvTheme,
    label: &str,
    salt: &str,
    selected: &mut String,
    options: &[String],
    width: f32,
    show_label: bool,
) -> bool {
    let mut changed = false;
    if show_label {
        ui.label(RichText::new(label.to_uppercase()).size(11.0).color(t.muted));
    }
    components::combo(salt)
        .width(width)
        .selected_text(
            RichText::new(crate::ui::layout::short_label(selected, (width / 7.0) as usize))
                .size(12.0),
        )
        .show_ui(ui, |ui| {
            ui.set_min_width(240.0);
            for o in options {
                if ui.selectable_value(selected, o.clone(), o).changed() {
                    changed = true;
                    ui.close();
                }
            }
        });
    changed
}

/// Global namespace scope. The popup owns its search and keyboard cursor,
/// only committing an option changes the application's shared ViewState.
fn namespace_select(
    ui: &mut Ui,
    t: &OvTheme,
    view: &mut ViewState,
    names: &[String],
    width: f32,
    show_label: bool,
) -> (bool, bool) {
    if show_label {
        ui.label(RichText::new("NS").size(11.0).color(t.muted));
    }
    let id = ui.make_persistent_id("top_namespace_picker_state");
    let was_open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let mut cursor = ui.ctx().data(|d| d.get_temp::<usize>(id.with("cursor"))).unwrap_or(0);
    let mut changed = false;
    let selected = view.selected_namespace.clone();
    let label = selected.as_deref().unwrap_or("All namespaces");

    let response = components::combo("top_namespace")
        .width(width)
        .height(400.0)
        .truncate()
        .selected_text(RichText::new(label).size(12.0))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(260.0);
            if !was_open {
                view.ns_query.clear();
                cursor = selected
                    .as_ref()
                    .and_then(|ns| names.iter().position(|n| n == ns))
                    .map_or(0, |i| i + 1);
            }

            // Consume navigation keys before TextEdit handles Enter (otherwise it would surrender focus) or moves its caret on arrow presses.

            let search_id = ui.make_persistent_id("namespace_search");
            let (down, up, enter) = if ui.memory(|memory| memory.has_focus(search_id)) {
                ui.input_mut(|input| {
                    (
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                    )
                })
            } else {
                (false, false, false)
            };

            let search = ui.add(
                egui::TextEdit::singleline(&mut view.ns_query)
                    .id(search_id)
                    .hint_text("Find namespace…")
                    .desired_width(ui.available_width()),
            );

            if !was_open {
                search.request_focus();
            }

            let query = view.ns_query.trim().to_ascii_lowercase();
            let matches: Vec<&String> = names.iter().filter(|name| name.contains(&query)).collect();

            if search.changed() {
                cursor = if !matches.is_empty() && !query.is_empty() {
                    1
                } else {
                    0
                };
            }

            cursor = cursor.min(matches.len());
            let mut moved = !was_open || search.changed();
            let mut commit = None;
            if down {
                cursor = (cursor + 1).min(matches.len());
                moved = true;
            }
            if up {
                cursor = cursor.saturating_sub(1);
                moved = true;
            }

            // A failed search must not silently switch to all namespaces.
            if enter && (query.is_empty() || !matches.is_empty()) {
                commit = Some(cursor);
            }

            ui.add_space(4.0);
            let all_label = RichText::new("All namespaces");
            let all_label = if selected.is_none() {
                all_label.strong()
            } else {
                all_label
            };

            if ui.selectable_label(cursor == 0, all_label).clicked() {
                commit = Some(0);
            }

            ui.separator();
            ui.label(
                RichText::new(format!("NAMESPACES  ·  {} / {}", matches.len(), names.len()))
                    .size(10.0)
                    .color(t.muted),
            );

            egui::ScrollArea::vertical()
                .id_salt("namespace_results")
                .max_height(240.0)
                .show(ui, |ui| {
                    if matches.is_empty() {
                        ui.label(RichText::new("No matching namespaces").color(t.muted));
                    }
                    for (i, name) in matches.iter().enumerate() {
                        let index = i + 1;
                        let active = selected.as_ref() == Some(*name);
                        let preview = layout::short_label(name, 34);
                        let text = RichText::new(&preview);
                        let text = if active { text.strong() } else { text };
                        let response = ui.selectable_label(cursor == index, text);
                        if preview != name.as_str() {
                            response.clone().on_hover_text(name.as_str());
                        }
                        if moved && cursor == index {
                            response.scroll_to_me(Some(Align::Center));
                        }
                        if response.clicked() {
                            commit = Some(index);
                        }
                    }
                });

            ui.separator();
            ui.label(
                RichText::new("Up/Down: navigate   Enter: select   Esc: close")
                    .size(10.0)
                    .color(t.muted),
            );

            if let Some(index) = commit {
                let next = if index == 0 {
                    None
                } else {
                    matches.get(index - 1).map(|name| (**name).clone())
                };
                changed = next != view.selected_namespace;
                view.selected_namespace = next;
                ui.close();
            }
        });

    let open = response.inner.is_some();
    ui.ctx().data_mut(|d| {
        d.insert_temp(id, open);
        d.insert_temp(id.with("cursor"), cursor);
    });

    response.response.on_hover_text(format!("Namespace scope: {label}"));
    (changed, open || was_open)
}

pub fn top_bar(
    ctx: &mut egui::Ui,
    t: &OvTheme,
    context: &mut String,
    contexts: &[String],
    view: &mut ViewState,
    namespaces: &[String],
    history_active: bool,
) -> TopBarActions {
    let mut actions = TopBarActions::default();

    let compact = ctx.available_width() < if sidebar_visible(ctx) { 620.0 } else { 660.0 };
    egui::Panel::top("top_bar")
        .exact_size(if compact { 82.0 } else { 48.0 })
        .frame(egui::Frame::NONE.fill(t.card_bg).inner_margin(Margin::symmetric(16, 0)))
        .show(ctx, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, t.card_border));

            let mut scopes = |ui: &mut Ui, actions: &mut TopBarActions| {
                let available = ui.available_width();
                let wide = !compact && available >= 660.0;
                let labels = (compact && available >= 340.0) || wide;
                let context_width = if compact {
                    ((available - if labels { 72.0 } else { 20.0 }) * 0.42).clamp(50.0, 136.0)
                } else if wide {
                    136.0
                } else {
                    104.0
                };

                let namespace_width = if compact {
                    ((available - if labels { 72.0 } else { 20.0 }) * 0.55).clamp(75.0, 210.0)
                } else if wide {
                    184.0
                } else {
                    136.0
                };

                actions.context_changed =
                    scope_select(ui, t, "ctx", "top_ctx", context, contexts, context_width, labels);
                let (changed, active) =
                    namespace_select(ui, t, view, namespaces, namespace_width, labels);
                actions.namespace_changed = changed;
                actions.namespace_picker_active = active;
            };

            let (_, top_row) = ui
                .allocate_space(Vec2::new(ui.available_width(), if compact { 40.0 } else { 48.0 }));

            layout::region(ui, "top_primary", top_row, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);

                    if !sidebar_visible(ui)
                        && components::icon_button(
                            ui,
                            t,
                            icons::Icon::Menu,
                            "Show cluster explorer",
                            28.0,
                        )
                        .clicked()
                    {
                        set_sidebar_visible(ui, true);
                    }

                    if ui.available_width() > 420.0 {
                        ui.label(RichText::new("F/").size(17.0).strong().color(t.accent));
                    }
                    ui.label(RichText::new("Fluxion").size(16.0).strong().color(t.title));

                    ui.add_space(6.0);

                    if !compact {
                        scopes(ui, &mut actions);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);

                        if top_button(
                            ui,
                            t,
                            if ui.available_width() < 360.0 {
                                if cfg!(target_os = "macos") {
                                    "Cmd K"
                                } else {
                                    "Ctrl K"
                                }
                            } else if cfg!(target_os = "macos") {
                                "Search resources & actions   Cmd K"
                            } else {
                                "Search resources & actions   Ctrl K"
                            },
                        )
                        .on_hover_text(if cfg!(target_os = "macos") {
                            "Command palette (Cmd + K)"
                        } else {
                            "Command palette (Ctrl + K)"
                        })
                        .clicked()
                        {
                            actions.palette = true;
                        }

                        ui.add_space(6.0);

                        components::menu_button(ui, "Settings", |ui| {
                            components::menu_layout(ui);
                            if components::menu_action(
                                ui,
                                RichText::new("Switch theme (Black / Gruvbox)"),
                            )
                            .clicked()
                            {
                                actions.toggle_theme = true;
                                ui.close();
                            }

                            if components::menu_action(ui, RichText::new("History & retention"))
                                .clicked()
                            {
                                actions.history = true;
                                ui.close();
                            }

                            if components::menu_action(
                                ui,
                                RichText::new("Capture targets & raw logs"),
                            )
                            .clicked()
                            {
                                actions.capture = true;
                                ui.close();
                            }

                            if components::menu_action(ui, RichText::new("Change log layout"))
                                .clicked()
                            {
                                actions.layout = true;
                                ui.close();
                            }

                            if components::menu_action(ui, RichText::new("Operations log"))
                                .clicked()
                            {
                                actions.command = true;
                                ui.close();
                            }

                            ui.separator();

                            if components::menu_action(ui, RichText::new("Change config source"))
                                .clicked()
                            {
                                actions.change_source = true;
                                ui.close();
                            }
                        });
                    });
                })
            });

            if compact {
                let row = egui::Rect::from_min_max(
                    egui::pos2(top_row.left(), top_row.bottom()),
                    egui::pos2(top_row.right(), r.bottom()),
                );
                layout::region(ui, "top_scopes", row, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        scopes(ui, &mut actions);
                    })
                });
            }
        });

    // Ctrl/Cmd+K shortcut
    if ctx.input_mut(|i| {
        i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::K))
    }) {
        actions.palette = true;
    }

    actions
}
