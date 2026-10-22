use egui::{Align, Align2, Color32, FontId, Layout, Margin, Pos2, RichText, Sense, Stroke, Vec2};

use crate::ui::{OvTheme, namespaces::Health};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Overview,
    Yaml,
    Events,
    Relationships,
    Timeline,
}

impl InspectorTab {
    const ALL: [InspectorTab; 5] = [
        Self::Overview,
        Self::Yaml,
        Self::Events,
        Self::Relationships,
        Self::Timeline,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Yaml => "YAML",
            Self::Events => "Events",
            Self::Relationships => "Relationships",
            Self::Timeline => "Timeline",
        }
    }
}

pub struct RelatedObject {
    pub id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Default)]
pub struct InspectorObject {
    pub id: String,
    pub kind: String, // "Pods", "Deployments", "Services"
    pub ns: String,
    pub name: String,
    pub status: String, // "CrashLoopBackOff", "3/5 ready"
    pub health: Health,
    pub age: String,
    pub ready: Option<String>,
    pub node: Option<String>,
    pub restarts: Option<i32>,
    pub image: Option<String>,
    pub ip: Option<String>,
    pub reason: Option<String>,
    pub related: Vec<RelatedObject>,
}

#[derive(Default)]
pub struct InspectorActions {
    pub close: bool,
    pub toggle_pin: bool,
    pub expand: bool,
    pub logs: bool,
    pub shell: bool,
    pub open_related: Option<String>, // id of the clicked related object
}

fn action_btn(ui: &mut egui::Ui, t: &OvTheme, text: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(text).monospace().size(10.0).color(t.value))
            .fill(t.raised)
            .stroke(Stroke::new(1.0, t.card_border))
            .corner_radius(2.0),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

fn tab_btn(ui: &mut egui::Ui, t: &OvTheme, text: &str, active: bool) -> bool {
    let color = if active { t.accent } else { t.muted };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(10.0), color);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 18.0, 32.0), Sense::click());
    if resp.hovered() && !active {
        ui.painter().rect_filled(rect, 0.0, t.raised);
    }
    ui.painter().galley(
        Pos2::new(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    if active {
        let bar = egui::Rect::from_min_size(
            Pos2::new(rect.left(), rect.bottom() - 2.0),
            Vec2::new(rect.width(), 2.0),
        );
        ui.painter().rect_filled(bar, 0.0, t.accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn h3(ui: &mut egui::Ui, t: &OvTheme, text: &str) {
    ui.add_space(18.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .monospace()
            .size(9.0)
            .strong()
            .color(t.muted),
    );
    ui.add_space(3.0);
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, t.card_border),
    );
    ui.add_space(8.0);
}

fn kv(ui: &mut egui::Ui, t: &OvTheme, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).monospace().size(11.0).color(t.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(v).monospace().size(11.0).color(t.value));
        });
    });
    ui.add_space(5.0);
}

fn notice(ui: &mut egui::Ui, t: &OvTheme, text: &str, with_logs_link: bool) -> bool {
    let mut logs = false;
    egui::Frame::NONE
        .fill(t.warn.gamma_multiply(0.08))
        .stroke(Stroke::new(1.0, t.warn.gamma_multiply(0.45)))
        .corner_radius(2.0)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).monospace().size(11.0).color(t.warn));
            if with_logs_link {
                ui.add_space(4.0);
                if ui
                    .add(
                        egui::Label::new(
                            RichText::new("Inspect log stream →")
                                .size(10.0)
                                .color(t.accent),
                        )
                        .sense(Sense::click()),
                    )
                    .clicked()
                {
                    logs = true;
                }
            }
        });
    ui.add_space(12.0);
    logs
}

fn relation_btn(ui: &mut egui::Ui, t: &OvTheme, r: &RelatedObject) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, t.raised);
    }
    ui.painter().rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, t.card_border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 10.0, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        &r.name,
        FontId::monospace(11.0),
        t.accent,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 11.0),
        Align2::LEFT_CENTER,
        &r.kind,
        FontId::monospace(9.0),
        t.muted,
    );
    ui.add_space(6.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn inspector_panel(
    ctx: &mut egui::Ui,
    t: &OvTheme,
    open: &mut bool,
    tab: &mut InspectorTab,
    obj: Option<&InspectorObject>,
    pinned: bool,
) -> InspectorActions {
    let mut a = InspectorActions::default();
    let Some(obj) = obj else { return a };
    if !*open {
        return a;
    }

    let screen_w = ctx.content_rect().width();
    let can_log = matches!(
        obj.kind.as_str(),
        "Pod" | "Deployment" | "StatefulSet" | "DaemonSet"
    );
    let is_pod = obj.kind == "Pod";
    let can_port = matches!(obj.kind.as_str(), "Pod" | "Service");

    egui::Panel::right("inspector")
        .resizable(true)
        .size_range(340.0..=screen_w * 0.55)
        .frame(
            egui::Frame::NONE
                .fill(t.card_bg)
                .stroke(Stroke::new(1.0, t.card_border)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

            // header
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(18, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("{} // {}", obj.kind, obj.ns))
                                    .monospace()
                                    .size(9.0)
                                    .color(t.muted),
                            );
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&obj.name)
                                        .monospace()
                                        .size(13.0)
                                        .strong()
                                        .color(t.title),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if action_btn(ui, t, "×") {
                                a.close = true;
                            }
                            if action_btn(ui, t, if pinned { "◆" } else { "◇" }) {
                                a.toggle_pin = true;
                            }
                        });
                    });
                });
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, t.card_border),
            );

            // action row
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                        if can_log && action_btn(ui, t, "Logs") {
                            a.logs = true;
                        }
                        if is_pod {
                            if action_btn(ui, t, "Shell") {
                                a.shell = true;
                            }
                        }
                        if can_port {
                            let _ = action_btn(ui, t, "Port-Forward"); // TODO
                        }
                        let _ = action_btn(ui, t, "YAML"); // TODO
                        if action_btn(ui, t, "Expand ↗") {
                            a.expand = true;
                        }
                        if is_pod {
                            let _ = action_btn(ui, t, "Attach Debugger"); // TODO
                        }
                    });
                });
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, t.card_border),
            );

            // tabs
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(8.0);
                for tb in InspectorTab::ALL {
                    if tab_btn(ui, t, tb.label(), *tab == tb) {
                        *tab = tb;
                    }
                }
            });
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                Stroke::new(1.0, t.card_border),
            );

            // detail
            egui::ScrollArea::vertical()
                .id_salt("inspector_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(18, 18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            match *tab {
                                InspectorTab::Overview => {
                                    if let Some(reason) = &obj.reason {
                                        if notice(ui, t, reason, is_pod) {
                                            a.logs = true;
                                        }
                                    }
                                    h3(ui, t, "Properties");
                                    kv(ui, t, "Kind", &obj.kind);
                                    kv(ui, t, "Namespace", &obj.ns);
                                    kv(ui, t, "Status", &obj.status);
                                    kv(ui, t, "Age", &obj.age);
                                    if let Some(v) = &obj.ready {
                                        kv(ui, t, "Ready", v);
                                    }
                                    if let Some(v) = &obj.node {
                                        kv(ui, t, "Node", v);
                                    }
                                    if let Some(v) = obj.restarts {
                                        kv(ui, t, "Restarts", &v.to_string());
                                    }
                                    if let Some(v) = &obj.image {
                                        kv(ui, t, "Image", v);
                                    }
                                    if let Some(v) = &obj.ip {
                                        kv(ui, t, "Cluster IP", v);
                                    }

                                    if !obj.related.is_empty() {
                                        h3(ui, t, "Dependencies");
                                        for r in obj.related.iter().take(5) {
                                            if relation_btn(ui, t, r) {
                                                a.open_related = Some(r.id.clone());
                                            }
                                        }
                                    }
                                }
                                InspectorTab::Yaml => {
                                    ui.label(
                                        RichText::new("YAML view not implemented yet.")
                                            .monospace()
                                            .color(t.muted),
                                    );
                                }
                                InspectorTab::Events => match &obj.reason {
                                    Some(r) => {
                                        notice(ui, t, &format!("FAULT · {r}"), false);
                                    }
                                    None => {
                                        ui.label(
                                            RichText::new(
                                                "No fault traces recorded in current buffer.",
                                            )
                                            .monospace()
                                            .color(t.muted),
                                        );
                                    }
                                },
                                InspectorTab::Relationships => {
                                    h3(ui, t, "Linked References");
                                    if obj.related.is_empty() {
                                        ui.label(
                                            RichText::new("No direct references mapped.")
                                                .monospace()
                                                .color(t.muted),
                                        );
                                    }
                                    for r in &obj.related {
                                        if relation_btn(ui, t, r) {
                                            a.open_related = Some(r.id.clone());
                                        }
                                    }
                                }
                                InspectorTab::Timeline => {
                                    h3(ui, t, "Execution Trace · Log");
                                    kv(
                                        ui,
                                        t,
                                        &format!("T - {}", obj.age),
                                        "Symbol allocated / bound",
                                    );
                                    if let Some(r) = &obj.reason {
                                        kv(ui, t, "T - 2m", r);
                                    }
                                    kv(ui, t, "State Snapshot", &obj.status);
                                }
                            }
                        });
                });
        });

    if a.close {
        *open = false;
    }
    a
}
