use crate::ui::{OvTheme, namespaces::Health};
use egui::{Align, Align2, Color32, FontId, Layout, Margin, Pos2, RichText, Sense, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Overview,
    Yaml,
    Events,
    Relationships,
    Timeline,
    Security,
    Resources,
}

impl InspectorTab {
    const ALL: [InspectorTab; 7] = [
        Self::Overview,
        Self::Yaml,
        Self::Events,
        Self::Relationships,
        Self::Resources,
        Self::Security,
        Self::Timeline,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Yaml => "YAML",
            Self::Events => "Events",
            Self::Relationships => "Relationships",
            Self::Timeline => "Timeline",
            Self::Security => "Security",
            Self::Resources => "Resources",
        }
    }
}

#[derive(Clone)]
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
    pub yaml: Option<String>,
    pub neutral: bool,
    pub properties: Vec<(String, String)>,
    pub events: Option<Result<Vec<crate::cluster::operations::EventRow>, String>>,
    pub pinned: bool,
    pub security: Option<Vec<(String, String)>>,
}

#[derive(Default)]
pub struct InspectorActions {
    pub close: bool,
    pub toggle_pin: bool,
    pub expand: bool,
    pub logs: bool,
    pub capture: bool,
    pub shell: bool,
    pub port_forward: bool,
    pub quick_action: Option<crate::cluster::operations::QuickAction>,
    pub fetch_yaml: bool,
    pub edit_yaml: bool,
    pub fetch_events: bool,
    pub history: bool,
    pub open_related: Option<String>, // id of the clicked related object
}

#[derive(Clone, Copy)]
enum ToolbarCommand {
    Logs,
    Shell,
    PortForward,
    Capture,
    Quick(crate::cluster::operations::QuickAction),
}

fn tab_btn(ui: &mut egui::Ui, t: &OvTheme, text: &str, active: bool) -> bool {
    let key = if text == "YAML" {
        Some("Shift+Y")
    } else {
        None
    };
    crate::ui::layout::tab_with_key(ui, t, text, active, key).clicked()
}

fn section_heading(ui: &mut egui::Ui, t: &OvTheme, text: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .monospace()
            .size(11.0)
            .strong()
            .color(t.muted),
    );
    ui.add_space(3.0);
}

fn h3(ui: &mut egui::Ui, t: &OvTheme, text: &str) {
    section_heading(ui, t, text);
    ui.painter()
        .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.card_border));
    ui.add_space(4.0);
}

fn section_card(ui: &mut egui::Ui, t: &OvTheme, text: &str, content: impl FnOnce(&mut egui::Ui)) {
    section_heading(ui, t, text);
    egui::Frame::NONE
        .fill(t.background())
        .stroke(Stroke::new(1.0, t.card_border))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            content(ui);
        });
}

fn kv(ui: &mut egui::Ui, t: &OvTheme, key: &str, value: &str) {
    kv_with_color(ui, t, key, value, t.value);
}

fn kv_with_color(ui: &mut egui::Ui, t: &OvTheme, key: &str, value: &str, color: Color32) {
    kv_row(ui, t, key, value, color, true);
}

fn boxed_kv(ui: &mut egui::Ui, t: &OvTheme, key: &str, value: &str) {
    kv_row(ui, t, key, value, t.value, false);
}

fn kv_row(ui: &mut egui::Ui, t: &OvTheme, key: &str, value: &str, color: Color32, separator: bool) {
    let width = ui.available_width().max(1.0);
    let key_width = (width * 0.46).clamp(1.0, 220.0);
    let gap = 12.0;
    let value_width = (width - key_width - gap).max(1.0);

    let key_galley =
        ui.painter()
            .layout(key.to_owned(), FontId::proportional(12.0), t.muted, key_width);

    let value_galley =
        ui.painter()
            .layout(value.to_owned(), FontId::monospace(12.0), color, value_width);

    let height = (key_galley.size().y.max(value_galley.size().y) + 12.0).max(29.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

    painter.galley(rect.left_top() + Vec2::new(0.0, 6.0), key_galley, t.muted);
    painter.galley(rect.left_top() + Vec2::new(key_width + gap, 6.0), value_galley, color);

    if separator {
        painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.card_border));
    }

    super::components::copy_menu(&response, &format!("Copy {key}"), value);
}

fn is_resource_quantity(key: &str) -> bool {
    ["CPU requests", "CPU limits", "memory requests", "memory limits"]
        .iter()
        .any(|suffix| key.ends_with(*suffix))
}

fn condition_color(t: &OvTheme, kind: &str, status: &str) -> Color32 {
    match (kind, status) {
        (
            "Ready"
            | "ContainersReady"
            | "Initialized"
            | "PodScheduled"
            | "PodReadyToStartContainers",
            "True",
        ) => t.ok,
        (
            "Ready"
            | "ContainersReady"
            | "Initialized"
            | "PodScheduled"
            | "PodReadyToStartContainers",
            "False",
        ) => t.warn,
        ("DiskPressure" | "MemoryPressure" | "PIDPressure" | "NetworkUnavailable", "True") => {
            t.warn
        },
        ("DiskPressure" | "MemoryPressure" | "PIDPressure" | "NetworkUnavailable", "False") => t.ok,
        (_, "Unknown") => t.muted,
        _ => t.value,
    }
}

fn metadata_card(ui: &mut egui::Ui, t: &OvTheme, key: &str, value: &str) {
    section_card(ui, t, key, |ui| {
        if key == "Labels" {
            if let Ok(labels) = k8s_openapi::serde_json::from_str::<
                std::collections::BTreeMap<String, String>,
            >(value)
            {
                for (name, value) in labels {
                    boxed_kv(ui, t, &name, &value);
                }
                return;
            }
        } else if key == "Conditions" {
            if let Ok(conditions) =
                k8s_openapi::serde_json::from_str::<Vec<crate::model::resource::Condition>>(value)
            {
                for condition in conditions {
                    let color = condition_color(t, &condition.type_, &condition.status);
                    kv_row(ui, t, &condition.type_, &condition.status, color, false);
                }
                return;
            }
        }
        ui.add(egui::Label::new(RichText::new(value).monospace().size(11.0).color(t.value)).wrap());
    });
}

fn notice(ui: &mut egui::Ui, t: &OvTheme, heading: &str, text: &str, with_logs_link: bool) -> bool {
    let mut logs = false;
    egui::Frame::NONE
        .fill(t.background())
        .stroke(Stroke::new(1.0, t.warn))
        .corner_radius(2.0)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(heading).size(13.0).strong().color(t.warn));
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(t.value)).wrap());
            if with_logs_link {
                ui.add_space(4.0);
                if ui
                    .add(
                        egui::Label::new(
                            RichText::new("Inspect log stream").size(10.0).color(t.accent),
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

fn event_card(ui: &mut egui::Ui, t: &OvTheme, event: &crate::cluster::operations::EventRow) {
    let (severity, color) = match event.severity.to_ascii_lowercase().as_str() {
        "warning" => ("Warning", t.warn),
        "normal" => ("Normal", t.link()),
        "error" => ("Error", t.err),
        _ => ("Unknown", t.muted),
    };
    let reason = if event.reason.is_empty() {
        "Event"
    } else {
        event.reason.as_str()
    };
    let reason_color = if matches!(severity, "Warning" | "Error") {
        color
    } else {
        t.title
    };

    egui::Frame::NONE
        .fill(t.background())
        .stroke(Stroke::new(1.0, t.card_border))
        .corner_radius(4.0)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.0));
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(reason).size(14.0).strong().color(reason_color));
                super::components::event_severity(ui, severity, color);
                if event.count > 1 {
                    ui.label(
                        RichText::new(format!("{} occurrences", event.count))
                            .size(11.0)
                            .color(t.muted),
                    );
                }
            });
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(RichText::new(&event.message).size(13.0).color(t.value))
                    .wrap()
                    .selectable(true),
            );
            if !event.time.is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Observed: {}", event.time))
                            .size(11.0)
                            .color(t.muted),
                    )
                    .wrap(),
                );
            }
        });
}

fn relation_btn(ui: &mut egui::Ui, t: &OvTheme, r: &RelatedObject) -> bool {
    relation_row(ui, t, r, true)
}

fn relation_row(ui: &mut egui::Ui, t: &OvTheme, r: &RelatedObject, framed: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 2.0, t.raised);
    }
    if framed {
        ui.painter().rect_stroke(
            rect,
            2.0,
            Stroke::new(1.0, t.card_border),
            egui::StrokeKind::Inside,
        );
    }

    // Use the same native icons as the resource navigation. Relationship
    // descriptions may append a qualifier after the Kubernetes kind.
    use super::icons::{self, Icon};
    let kind = r.kind.split('·').next().unwrap_or("").trim();
    let icon = match kind {
        "Namespace" | "Namespaces" => Icon::Grid,
        "Node" | "Nodes" | "DaemonSet" | "DaemonSets" => Icon::Server,
        "Pod" | "Pods" => Icon::Box,
        "Deployment" | "Deployments" | "StatefulSet" | "StatefulSets" | "ReplicaSet"
        | "ReplicaSets" => Icon::Layers,
        "Job" | "Jobs" => Icon::Check,
        "CronJob" | "CronJobs" => Icon::Clock,
        "Service" | "Services" | "Ingress" | "Ingresses" => Icon::Network,
        "NetworkPolicy" | "NetworkPolicies" | "Role" | "Roles" | "ClusterRole"
        | "Cluster roles" => Icon::Shield,
        "ConfigMap" | "ConfigMaps" | "StorageClass" | "Storage classes" => Icon::File,
        "Secret" | "Secrets" => Icon::Key,
        "PersistentVolume" | "Persistent volumes" | "PersistentVolumeClaim" | "PVCs" => Icon::Drive,
        "ServiceAccount" | "Service accounts" => Icon::User,
        _ => Icon::Link,
    };

    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    icons::paint(&painter, icon, Pos2::new(rect.left() + 9.0, rect.center().y), 14.0, t.muted);

    ui.painter().with_clip_rect(rect.shrink(6.0).intersect(ui.clip_rect())).text(
        Pos2::new(rect.left() + 32.0, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        &r.name,
        FontId::monospace(11.0),
        t.accent,
    );

    ui.painter().with_clip_rect(rect.shrink(6.0).intersect(ui.clip_rect())).text(
        Pos2::new(rect.left() + 32.0, rect.bottom() - 11.0),
        Align2::LEFT_CENTER,
        &r.kind,
        FontId::monospace(9.0),
        t.muted,
    );

    if framed {
        ui.add_space(6.0);
    }

    resp.context_menu(|ui| {
        for (label, value) in [("Copy name", &r.name), ("Copy UID", &r.id)] {
            if ui.button(label).clicked() {
                ui.ctx().copy_text(value.clone());
                ui.close();
            }
        }
    });

    resp.on_hover_text(&r.name)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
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

    let screen_w = ctx.available_width().max(1.0);

    egui::Panel::right("inspector_refined")
        .resizable(true)
        .default_size(440.0_f32.min((screen_w * 0.32).max(160.0)))
        .size_range(300.0_f32.min((screen_w * 0.55).max(160.0))..=(screen_w * 0.55).max(160.0))
        .frame(egui::Frame::NONE.fill(t.card_bg).stroke(Stroke::new(1.0, t.card_border)))
        .show(ctx, |ui| {
            let (_, rect) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
            a = crate::ui::layout::region(ui, "inspector_contents", rect, |ui| {
                render_details(ui, t, tab, obj, false)
            });
        });

    if a.close {
        *open = false;
    }

    a
}

// Shared layout for the side inspector and expanded workspace tab.
pub fn render_details(
    ui: &mut egui::Ui,
    t: &OvTheme,
    tab: &mut InspectorTab,
    obj: &InspectorObject,
    expanded: bool,
) -> InspectorActions {
    let mut a = InspectorActions::default();
    let is_pod = obj.kind == "Pod";
    if !is_pod && *tab == InspectorTab::Security {
        *tab = InspectorTab::Overview;
    }

    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

    // header
    egui::Frame::NONE.inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let control_count = if expanded { 3.0 } else { 4.0 };
            let controls_width =
                control_count * (super::components::ICON_SIZE + ui.spacing().item_spacing.x);
            let title_width = (ui.available_width() - controls_width).max(1.0);
            let (_, rect) = ui.allocate_space(Vec2::new(title_width, 44.0));
            crate::ui::layout::region(ui, "inspector_heading", rect, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{} / {}", obj.kind, obj.ns))
                            .size(11.0)
                            .color(t.muted),
                    )
                    .truncate(),
                );
                let name_response = ui.add(
                    egui::Label::new(
                        RichText::new(&obj.name).monospace().size(14.0).strong().color(t.title),
                    )
                    .truncate()
                    .sense(Sense::click()),
                );
                super::components::copy_menu(&name_response, "Copy name", &obj.name);
                name_response.on_hover_text(&obj.name);
            });

            super::components::copy_icon(ui, t, "inspector_name", "Copy resource name", &obj.name);
            let pin = ui.add_sized([super::components::ICON_SIZE; 2], egui::Button::new(""));

            super::components::watchpoint_icon(
                ui.painter(),
                pin.rect.center(),
                if obj.pinned { t.accent } else { t.muted },
                obj.pinned,
            );

            let progress = ui.ctx().animate_bool_with_time(
                pin.id.with("pin_state"),
                obj.pinned,
                super::motion::STATE_SECONDS,
            );

            let width = 14.0 * progress;
            if width > 0.0 {
                let center = pin.rect.center().x;
                ui.painter().hline(
                    egui::Rangef::new(center - width / 2.0, center + width / 2.0),
                    pin.rect.bottom() - 3.0,
                    Stroke::new(1.0, t.accent),
                );
            }

            if super::interaction::hint(
                pin,
                if obj.pinned {
                    "Unpin watchpoint"
                } else {
                    "Pin watchpoint"
                },
                None,
                "Keep this resource accessible in the explorer.",
            )
            .clicked()
            {
                a.toggle_pin = true;
            }

            if !expanded
                && super::components::icon_button(
                    ui,
                    t,
                    super::icons::Icon::Expand,
                    "Open in workspace tab",
                    super::components::ICON_SIZE,
                )
                .clicked()
            {
                a.expand = true;
            }
            if super::components::close_button(ui, t, 28.0, "Close inspector").clicked() {
                a.close = true;
            }
        });
    });

    ui.painter()
        .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.card_border));

    // Show only applicable operations; reserve overflow space only if needed.
    use super::components::ToolbarAction;
    use crate::cluster::operations::QuickAction;
    let mut actions = Vec::with_capacity(6);

    if is_pod {
        actions.extend([
            ToolbarAction {
                value: ToolbarCommand::Logs,
                label: "Logs",
                shortcut: Some("l"),
                primary: true,
                destructive: false,
                detail: "View live output without enabling historical capture.",
            },
            ToolbarAction {
                value: ToolbarCommand::Shell,
                label: "Shell",
                shortcut: Some("s"),
                primary: false,
                destructive: false,
                detail: "Open an interactive shell in this Pod.",
            },
            ToolbarAction {
                value: ToolbarCommand::PortForward,
                label: "Port-forward",
                shortcut: None,
                primary: false,
                destructive: false,
                detail: "Forward a local port to this Pod.",
            },
            ToolbarAction {
                value: ToolbarCommand::Capture,
                label: "Capture…",
                shortcut: None,
                primary: false,
                destructive: false,
                detail: "Choose which containers to retain logs from.",
            },
        ]);
    }

    for action in [QuickAction::Restart, QuickAction::Delete] {
        if action.allowed(&obj.kind) {
            actions.push(ToolbarAction {
                value: ToolbarCommand::Quick(action),
                label: action.label(),
                shortcut: None,
                primary: false,
                destructive: action == QuickAction::Delete,
                detail: "Requires confirmation before changing the resource.",
            });
        }
    }

    if !actions.is_empty() {
        egui::Frame::NONE.inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match super::components::adaptive_toolbar(ui, t, &actions) {
                Some(ToolbarCommand::Logs) => a.logs = true,
                Some(ToolbarCommand::Shell) => a.shell = true,
                Some(ToolbarCommand::PortForward) => a.port_forward = true,
                Some(ToolbarCommand::Capture) => a.capture = true,
                Some(ToolbarCommand::Quick(action)) => a.quick_action = Some(action),
                None => {},
            }
        });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, t.card_border),
        );
    }

    crate::ui::layout::browser_tabs(ui, t, "inspector_tabs", |ui| {
        for tb in InspectorTab::ALL {
            if tb == InspectorTab::Security && !is_pod {
                continue;
            }
            if tab_btn(ui, t, tb.label(), *tab == tb) {
                *tab = tb;
                if tb == InspectorTab::Events {
                    a.fetch_events = true;
                }
                if tb == InspectorTab::Yaml && obj.yaml.is_none() && obj.kind != "Secret" {
                    a.fetch_yaml = true;
                }
            }
        }
    });

    // Keep manifest and event controls accessible while reading long content.
    if matches!(*tab, InspectorTab::Yaml | InspectorTab::Events) {
        egui::Frame::NONE.inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| match *tab {
                InspectorTab::Yaml => {
                    if ui
                        .add_enabled(obj.kind != "Secret", egui::Button::new("Refresh YAML"))
                        .clicked()
                    {
                        a.fetch_yaml = true;
                    }
                    if let Some(yaml) = &obj.yaml {
                        super::components::copy_button(ui, &obj.id, "Copy YAML", yaml);
                        if ui.button("Edit YAML…").clicked() {
                            a.edit_yaml = true;
                        }
                    }
                },
                InspectorTab::Events => {
                    if ui.button("Refresh events").clicked() {
                        a.fetch_events = true;
                    }
                },
                _ => {},
            });
        });
        ui.separator();
    }

    // detail
    egui::ScrollArea::vertical()
        .id_salt(("inspector_scroll", &obj.id, *tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match *tab {
                InspectorTab::Overview => {
                    if let Some(reason) = &obj.reason {
                        if notice(ui, t, if obj.status.is_empty() { "Attention" } else { &obj.status }, reason, is_pod) {
                            a.logs = true;
                        }
                    }
                    section_card(ui, t, "Properties", |ui| {
                        let status_color = if obj.neutral {
                            t.value
                        } else {
                            match obj.health {
                                Health::Ok => t.ok,
                                Health::Warn => t.warn,
                                Health::Err => t.err,
                            }
                        };
                        kv_row(ui, t, "Status", &obj.status, status_color, false);
                        if let Some(v) = obj.restarts.filter(|count| *count > 0) {
                            boxed_kv(ui, t, "Restarts", &v.to_string());
                        }
                        boxed_kv(ui, t, "Name", &obj.name);
                        boxed_kv(ui, t, "UID", &obj.id);
                        boxed_kv(ui, t, "Kind", &obj.kind);
                        boxed_kv(ui, t, "Namespace", &obj.ns);
                        boxed_kv(ui, t, "Age", &obj.age);
                        if let Some(v) = &obj.ready {
                            boxed_kv(ui, t, "Ready", v);
                        }
                        if let Some(v) = &obj.node {
                            boxed_kv(ui, t, "Node", v);
                        }
                        if let Some(v) = obj.restarts.filter(|count| *count == 0) {
                            boxed_kv(ui, t, "Restarts", &v.to_string());
                        }
                        if let Some(v) = &obj.image {
                            boxed_kv(ui, t, "Image", v);
                        }
                        if let Some(v) = &obj.ip {
                            boxed_kv(ui, t, "Cluster IP", v);
                        }

                        for (key, value) in &obj.properties {
                            if !matches!(key.as_str(), "Conditions" | "Labels") && !(is_pod && is_resource_quantity(key)) {
                                boxed_kv(ui, t, key, value);
                            }
                        }
                    });

                    for (key, value) in &obj.properties {
                        if matches!(key.as_str(), "Conditions" | "Labels") {
                            metadata_card(ui, t, key, value);
                        }
                    }

                    if !obj.related.is_empty() {
                        section_card(ui, t, "Dependencies", |ui| {
                            for r in obj.related.iter().take(5) {
                                if relation_row(ui, t, r, false) {
                                    a.open_related = Some(r.id.clone());
                                }
                            }
                        });
                    }
                }
                InspectorTab::Yaml => {
                    if let Some(yaml) = &obj.yaml {
                        super::yaml_view::viewer(ui, t, yaml);
                    } else {
                        ui.label(RichText::new(if obj.kind == "Secret" {
                            "Secret values are not exposed."
                            } else {
                                "No manifest loaded."
                            }).color(t.muted));
                    }
                }
                InspectorTab::Events => {
                    match &obj.events {
                        None => {
                            ui.label("Request Kubernetes Events for this resource UID.");
                        }
                        Some(Err(error)) => {
                            notice(ui, t, "Unable to load events", error, false);
                        }
                        Some(Ok(events)) => {
                            if events.is_empty() {
                                ui.label("No retained Kubernetes Events returned.");
                            }
                            if !events.is_empty() {
                                ui.add_space(8.0);
                                let warnings = events.iter().filter(|event| {
                                    event.severity.eq_ignore_ascii_case("Warning")
                                }).count();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("{} event records", events.len()))
                                        .size(12.0).color(t.value));
                                    if warnings > 0 {
                                        ui.label(RichText::new(format!("{warnings} warning records"))
                                            .size(12.0).color(t.warn));
                                    }
                                });
                                ui.add_space(8.0);
                                for event in events {
                                    event_card(ui, t, event);
                                    ui.add_space(6.0);
                                }
                            }
                        }
                    }
                }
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
                InspectorTab::Security => {
                    h3(ui, t, "Declared security configuration");
                    ui.label(RichText::new("Observed Pod specification, not an audit of effective runtime permissions.").color(t.muted));
                    match &obj.security {
                        None => { ui.label("Security configuration was not retained in this observation."); }
                        Some(details) => {
                            for (key, value) in details {
                                let risk = (matches!(key.as_str(), "Host network" | "Host PID" | "Host IPC") || key.ends_with(" / Privileged") || key.ends_with(" / Allow privilege escalation")) && value == "true"
                                    || key.ends_with(" / Run as user") && value == "0"
                                    || key == "HostPath volumes" && value.parse::<usize>().is_ok_and(|count| count > 0);
                                kv_with_color(ui, t, key, value, if risk { t.warn } else { t.value });
                            }
                        }
                    }
                }
                InspectorTab::Resources => {
                    for (key,
                        value) in &obj.properties {
                        if is_resource_quantity(key) || key.contains("CPU") || key.contains("memory") || key.contains("Ready") || key.contains("Scheduled") {
                            kv(ui,
                                t,
                                key,
                                value);
                        }
                    }
                    ui.label(RichText::new("Configured resource quantities (not measured utilization).").color(t.muted));
                }
                InspectorTab::Timeline => {
                    h3(ui, t, "Current snapshot");
                    kv(ui, t, "Age", &obj.age);
                    kv(ui, t, "Status", &obj.status);
                    if ui.button("Open resource timeline").clicked() {
                        a.history = true;
                    }
                    ui.label("Browse recorded observations for this resource UID.");
                }
            }
        });
    });

    a
}
