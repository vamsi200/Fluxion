use std::collections::{BTreeMap, HashSet};

use egui::{Align, Color32, DragValue, Margin, RichText, Stroke, Ui};
use egui::{Frame, Layout};
use egui_extras::{Column, TableBuilder};

mod c {
    use egui::Color32;
    pub const PANEL: Color32 = Color32::from_rgb(0x0e, 0x12, 0x17);
    pub const RAISED: Color32 = Color32::from_rgb(0x14, 0x1b, 0x22);
    pub const LINE: Color32 = Color32::from_rgb(0x22, 0x2d, 0x3b);
    pub const MUTED: Color32 = Color32::from_rgb(0x6e, 0x7c, 0x91);
    pub const CYAN: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
    pub const GREEN: Color32 = Color32::from_rgb(0x4a, 0xde, 0x80);
    pub const RED: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
    pub const AMBER: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24);
}

const MIB: u64 = 1024 * 1024;

fn muted(s: impl Into<String>) -> RichText {
    RichText::new(s.into()).color(c::MUTED).size(11.0)
}

fn warn(s: impl Into<String>) -> RichText {
    RichText::new(s.into()).color(c::AMBER).size(11.0)
}

fn pill(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .stroke(Stroke::new(1.0, color))
        .corner_radius(2.0)
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(9.0).monospace().color(color));
        });
}

fn card(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(c::RAISED)
        .stroke(Stroke::new(1.0, c::LINE))
        .corner_radius(3.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().size(13.0));
            ui.add_space(6.0);
            add(ui);
        });
}

fn stat_card(ui: &mut Ui, label: &str, value: String) {
    Frame::new()
        .fill(c::RAISED)
        .stroke(Stroke::new(1.0, c::LINE))
        .corner_radius(3.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(muted(label));
            ui.label(RichText::new(value).strong().size(18.0));
        });
}

fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

fn days_row(ui: &mut Ui, label: &str, v: &mut u32, max: u32) {
    row(ui, label, |ui| {
        ui.label(muted("days"));
        ui.add(DragValue::new(v).range(1..=max));
    });
}

fn mib_row(ui: &mut Ui, label: &str, bytes: &mut u64, min_mib: u64, max_mib: u64) {
    row(ui, label, |ui| {
        ui.label(muted("MiB"));
        let mut mib = *bytes / MIB;
        if ui.add(DragValue::new(&mut mib).range(min_mib..=max_mib)).changed() {
            *bytes = mib * MIB;
        }
    });
}

fn fmt_bytes(b: u64) -> String {
    if b >= 1024 * MIB {
        format!("{:.1} GiB", b as f64 / (1024 * MIB) as f64)
    } else {
        format!("{} MiB", b / MIB)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogCaptureMode {
    Off,
    ExplicitOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogCaptureScope {
    ActiveContext,
    AllConnected,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryPolicy {
    pub resource_retention_days: u32,
    pub activity_retention_days: u32,
    pub raw_log_retention_days: u32,
    pub max_disk_bytes: u64,
    pub max_raw_log_bytes: u64,
    pub event_retention_days: u32,
    pub max_age_days: u32,
    pub log_mode: LogCaptureMode,
    pub log_scope: LogCaptureScope,
    pub compress_logs: bool,
    pub keep_deleted_history: bool,
    pub derive_activities: bool,
    pub aggregate_repeats: bool,
    pub aggregation_window_secs: u32,
}

impl Default for HistoryPolicy {
    fn default() -> Self {
        Self {
            resource_retention_days: 30,
            activity_retention_days: 90,
            raw_log_retention_days: 3,
            max_disk_bytes: 1024 * MIB,
            max_raw_log_bytes: 100 * MIB,
            event_retention_days: 30,
            max_age_days: 7,
            log_mode: LogCaptureMode::ExplicitOnly,
            log_scope: LogCaptureScope::ActiveContext,
            compress_logs: true,
            keep_deleted_history: true,
            derive_activities: true,
            aggregate_repeats: true,
            aggregation_window_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkloadRef {
    pub kind: String, // Deployment, StatefulSet etc...
    pub name: String,
    pub uid: String,
}

impl WorkloadRef {
    fn label(&self) -> String {
        format!("{}/{}", self.kind, self.name)
    }
}

#[derive(Debug, Clone)]
pub struct ContextInfo {
    pub cluster_id: i64,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct PodRow {
    pub cluster_id: i64,
    pub namespace: String,
    pub pod_uid: String,
    pub pod_name: String,
    pub owner: Option<WorkloadRef>,
}

#[derive(Debug, Clone)]
pub struct CaptureRule {
    pub id: u64,
    pub cluster_id: i64,
    pub namespace: Option<String>, // None = all namespaces
    pub owner: WorkloadRef,
    pub enabled: bool,
}

impl CaptureRule {
    fn matches(&self, p: &PodRow) -> bool {
        self.cluster_id == p.cluster_id
            && self.namespace.as_deref().map_or(true, |n| n == p.namespace)
            && p.owner.as_ref() == Some(&self.owner)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureState {
    Off,
    Manual,
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivitySource {
    Derived,
    KubernetesEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone)]
pub struct ActivityRecord {
    pub id: u64,
    pub time_label: String,
    pub source: ActivitySource,
    pub severity: Severity,
    pub resource: String,
    pub title: String,
    pub detail: String,
    pub evidence: Vec<String>,
    pub basis: String,
    pub count: u32,
}

#[derive(Default)]
pub struct HistoryData {
    pub current_cluster_id: i64,
    pub contexts: Vec<ContextInfo>,
    pub pods: Vec<PodRow>,
    pub manual_captures: HashSet<String>,
    pub rules: Vec<CaptureRule>,
    pub activities: Vec<ActivityRecord>,
}

impl HistoryData {
    fn state_of(&self, p: &PodRow) -> CaptureState {
        if self.manual_captures.contains(&p.pod_uid) {
            CaptureState::Manual
        } else if self.rules.iter().any(|r| r.enabled && r.matches(p)) {
            CaptureState::Rule
        } else {
            CaptureState::Off
        }
    }

    fn ctx_name(&self, id: i64) -> &str {
        self.contexts
            .iter()
            .find(|c| c.cluster_id == id)
            .map_or("?", |c| c.name.as_str())
    }
}

#[derive(Debug, Clone)]
pub enum HistoryAction {
    SavePolicy(HistoryPolicy),
    StartCapture(Vec<String>),
    StopCapture(Vec<String>),
    CreateRule {
        cluster_id: i64,
        namespace: Option<String>,
        owner: WorkloadRef,
    },
    SetRuleEnabled {
        id: u64,
        enabled: bool,
    },
    DeleteRule(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Policy,
    Capture,
    Activity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum CaptureView {
    #[default]
    NotCapturing,
    Capturing,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SourceFilter {
    #[default]
    All,
    Only(ActivitySource),
}

#[derive(Default)]
pub struct HistoryDialog {
    pub open: bool,
    tab: Tab,
    saved: HistoryPolicy,
    draft: HistoryPolicy,
    status: Option<String>,

    // capture list filters
    f_context: Option<i64>, // None = all contexts
    f_namespace: Option<String>,
    f_owner: Option<String>, // workload uid
    f_view: CaptureView,
    f_query: String,
    selected: HashSet<String>,

    // rule draft
    rule_cluster: Option<i64>, // None = current context
    rule_namespace: Option<String>,
    rule_owner: Option<String>, // workload uid
    rule_preview: bool,

    // activity
    source: SourceFilter,
    expanded: HashSet<u64>,
}

impl HistoryDialog {
    pub fn new(policy: HistoryPolicy, current_cluster_id: i64) -> Self {
        Self {
            open: false,
            tab: Tab::Policy,
            saved: policy.clone(),
            draft: policy,
            status: None,
            f_context: Some(current_cluster_id),
            f_namespace: None,
            f_owner: None,
            f_view: CaptureView::NotCapturing,
            f_query: String::new(),
            selected: HashSet::new(),
            rule_cluster: None,
            rule_namespace: None,
            rule_owner: None,
            rule_preview: false,
            source: SourceFilter::All,
            expanded: HashSet::new(),
        }
    }

    // Call after the backend confirms a save or when the policy changes.
    pub fn set_saved_policy(&mut self, policy: HistoryPolicy) {
        self.saved = policy.clone();
        self.draft = policy;
    }

    pub fn show(&mut self, ctx: &egui::Context, data: &HistoryData) -> Vec<HistoryAction> {
        let mut actions = Vec::new();
        let mut open = self.open;
        egui::Window::new("History & retention")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([900.0, 680.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(Frame::window(&ctx.style_of(egui::Theme::Dark)).fill(c::PANEL))
            .show(ctx, |ui| self.ui(ui, data, &mut actions));
        self.open = open;
        actions
    }

    fn ui(&mut self, ui: &mut Ui, data: &HistoryData, actions: &mut Vec<HistoryAction>) {
        ui.label(muted("Resource history · raw log cache · derived operations"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Policy, "Storage policy");
            ui.selectable_value(&mut self.tab, Tab::Capture, "Capture targets");
            ui.selectable_value(&mut self.tab, Tab::Activity, "Derived activity");
        });
        ui.separator();

        let body_h = (ui.available_height() - 40.0).max(120.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(body_h)
            .show(ui, |ui| match self.tab {
                Tab::Policy => self.policy_tab(ui),
                Tab::Capture => self.capture_tab(ui, data, actions),
                Tab::Activity => self.activity_tab(ui, data),
            });

        ui.separator();
        ui.horizontal(|ui| {
            let note = match (&self.status, self.tab) {
                (Some(s), _) => s.clone(),
                (None, Tab::Policy) => "Changes apply when you press Save policy".into(),
                (None, Tab::Capture) => "Only explicit Start capture enables persistence".into(),
                (None, Tab::Activity) => "Derived ≠ proven root cause".into(),
            };
            ui.label(muted(note));
            if self.tab == Tab::Policy {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let dirty = self.draft != self.saved;
                    if ui.add_enabled(dirty, egui::Button::new("Save policy")).clicked() {
                        actions.push(HistoryAction::SavePolicy(self.draft.clone()));
                        self.status = Some("Policy saved".into());
                    }
                    if ui.button("Reset defaults").clicked() {
                        self.draft = HistoryPolicy::default();
                    }
                    if dirty {
                        ui.label(warn("unsaved changes"));
                    }
                });
            }
        });
    }

    fn policy_tab(&mut self, ui: &mut Ui) {
        let p = &mut self.draft;

        ui.columns(3, |cols| {
            stat_card(&mut cols[0], "Global disk budget", fmt_bytes(p.max_disk_bytes));
            stat_card(&mut cols[1], "Raw log cache", format!("{} days", p.raw_log_retention_days));
            stat_card(
                &mut cols[2],
                "Activity retention",
                format!("{} days", p.activity_retention_days),
            );
        });
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            card(&mut cols[0], "Global limits", |ui| {
                mib_row(ui, "Maximum history disk usage", &mut p.max_disk_bytes, 128, 102_400);
                mib_row(ui, "Maximum raw logs per resource", &mut p.max_raw_log_bytes, 1, 10_240);
                days_row(ui, "Maximum age (fallback)", &mut p.max_age_days, 365);
                ui.label(muted(
                    "Shared across all Kubernetes contexts. Oldest eligible raw log batches are evicted first.",
                ));
            });
            cols[0].add_space(10.0);
            card(&mut cols[0], "Structured history", |ui| {
                days_row(ui, "Resource snapshot retention", &mut p.resource_retention_days, 365);
                days_row(ui, "Kubernetes Event retention", &mut p.event_retention_days, 365);
                days_row(ui, "Derived activity retention", &mut p.activity_retention_days, 3650);
                ui.checkbox(&mut p.keep_deleted_history, "Retain history for deleted resources");
                ui.label(muted("Resource state and events are tracked separately from raw container logs."));
            });

            card(&mut cols[1], "Raw container logs", |ui| {
                row(ui, "Collection mode", |ui| {
                    super::components::combo("log_mode")
                        .selected_text(match p.log_mode {
                        LogCaptureMode::Off => "Do not persist",
                        LogCaptureMode::ExplicitOnly => "Explicitly selected only",
                    })
                        .show_ui(ui, |ui| {
                        ui.selectable_value(&mut p.log_mode, LogCaptureMode::Off, "Do not persist");
                        ui.selectable_value(
                            &mut p.log_mode,
                            LogCaptureMode::ExplicitOnly,
                            "Explicitly selected resources only",
                        );
                    });
                });
                row(ui, "Collection scope", |ui| {
                    super::components::combo("log_scope")
                        .selected_text(match p.log_scope {
                        LogCaptureScope::ActiveContext => "Active context only",
                        LogCaptureScope::AllConnected => "All connected contexts",
                    })
                        .show_ui(ui, |ui| {
                        ui.selectable_value(&mut p.log_scope, LogCaptureScope::ActiveContext, "Active context only");
                        ui.selectable_value(&mut p.log_scope, LogCaptureScope::AllConnected, "All connected contexts");
                    });
                });
                days_row(ui, "Raw log retention", &mut p.raw_log_retention_days, 365);
                ui.checkbox(&mut p.compress_logs, "Use zstd compressed batches");
                ui.label(muted(
                    "Opening a resource or its Logs tab never enables persistence. Use Capture targets to \
                     select Pods or create explicit workload rules.",
                ));
                ui.label(warn(
                    "Raw logs are never stored automatically.",
                ));
            });
            cols[1].add_space(10.0);
            card(&mut cols[1], "Correlation engine", |ui| {
                ui.checkbox(&mut p.derive_activities, "Generate derived activities");
                ui.label(muted(
                    "Uses structured Kubernetes events and status changes first; application-log inference \
                     is optional and uncertain.",
                ));
                ui.checkbox(&mut p.aggregate_repeats, "Aggregate repeated activities");
                row(ui, "Aggregation time window", |ui| {
                    ui.label(muted("seconds"));
                    ui.add_enabled(
                        p.aggregate_repeats,
                        DragValue::new(&mut p.aggregation_window_secs).range(5..=3600),
                    );
                });
                ui.label(muted(
                    "Aggregation preserves first seen, last seen and occurrence count. It does not discard \
                     distinct raw messages.",
                ));
            });
        });
    }

    fn pod_visible(&self, data: &HistoryData, p: &PodRow) -> bool {
        let q = self.f_query.to_lowercase();
        let state = data.state_of(p);
        self.f_context.map_or(true, |id| id == p.cluster_id)
            && self.f_namespace.as_deref().map_or(true, |n| n == p.namespace)
            && self
                .f_owner
                .as_deref()
                .map_or(true, |u| p.owner.as_ref().map(|o| o.uid.as_str()) == Some(u))
            && match self.f_view {
                CaptureView::All => true,
                CaptureView::Capturing => state != CaptureState::Off,
                CaptureView::NotCapturing => state == CaptureState::Off,
            }
            && (q.is_empty()
                || [
                    p.pod_name.as_str(),
                    p.namespace.as_str(),
                    data.ctx_name(p.cluster_id),
                    p.owner.as_ref().map_or("", |o| o.name.as_str()),
                ]
                .join(" ")
                .to_lowercase()
                .contains(&q))
    }

    fn capture_tab(&mut self, ui: &mut Ui, data: &HistoryData, actions: &mut Vec<HistoryAction>) {
        let visible: Vec<usize> = data
            .pods
            .iter()
            .enumerate()
            .filter(|(_, p)| self.pod_visible(data, p))
            .map(|(i, _)| i)
            .collect();
        let active: Vec<&PodRow> =
            data.pods.iter().filter(|p| data.state_of(p) != CaptureState::Off).collect();
        let mode_off = self.draft.log_mode == LogCaptureMode::Off;

        let namespaces: Vec<&str> = {
            let mut v: Vec<&str> = data.pods.iter().map(|p| p.namespace.as_str()).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let owners: BTreeMap<&str, &WorkloadRef> = data
            .pods
            .iter()
            .filter_map(|p| p.owner.as_ref())
            .map(|o| (o.uid.as_str(), o))
            .collect();

        ui.columns(3, |cols| {
            stat_card(&mut cols[0], "Capturing", format!("{} Pods", active.len()));
            stat_card(&mut cols[1], "Selected for bulk action", self.selected.len().to_string());
            stat_card(&mut cols[2], "Capture mode", "Explicit opt-in".into());
        });
        ui.add_space(10.0);

        card(ui, "Choose what to capture", |ui| {
            ui.label(muted(
                "Select Pods below, or narrow by namespace/workload \
                 and select all matching. Capture begins only when you press Start capture or enable a rule.",
            ));
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                super::components::combo("f_ctx")
                    .selected_text(match self.f_context {
                        None => "All contexts".to_string(),
                        Some(id) if id == data.current_cluster_id => {
                            format!("{} (current)", data.ctx_name(id))
                        },
                        Some(id) => data.ctx_name(id).to_string(),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.f_context, None, "All contexts");
                        for cx in &data.contexts {
                            ui.selectable_value(&mut self.f_context, Some(cx.cluster_id), &cx.name);
                        }
                    });
                super::components::combo("f_ns")
                    .selected_text(
                        self.f_namespace.clone().unwrap_or_else(|| "All namespaces".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.f_namespace, None, "All namespaces");
                        for ns in &namespaces {
                            ui.selectable_value(&mut self.f_namespace, Some(ns.to_string()), *ns);
                        }
                    });
                super::components::combo("f_owner")
                    .selected_text(
                        self.f_owner
                            .as_deref()
                            .and_then(|u| owners.get(u))
                            .map_or("All workloads".to_string(), |o| o.label()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.f_owner, None, "All workloads");
                        for (uid, o) in &owners {
                            ui.selectable_value(
                                &mut self.f_owner,
                                Some(uid.to_string()),
                                o.label(),
                            );
                        }
                    });
                super::components::combo("f_view")
                    .selected_text(match self.f_view {
                        CaptureView::NotCapturing => "Not capturing",
                        CaptureView::Capturing => "Capturing",
                        CaptureView::All => "All Pods",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.f_view,
                            CaptureView::NotCapturing,
                            "Not capturing",
                        );
                        ui.selectable_value(&mut self.f_view, CaptureView::Capturing, "Capturing");
                        ui.selectable_value(&mut self.f_view, CaptureView::All, "All Pods");
                    });
            });
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.f_query)
                    .hint_text("Filter by Pod, namespace, workload…")
                    .desired_width(f32::INFINITY),
            );

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(format!("Select all {} matching", visible.len())).clicked() {
                    for &i in &visible {
                        self.selected.insert(data.pods[i].pod_uid.clone());
                    }
                }
                if ui.button("Clear selection").clicked() {
                    self.selected.clear();
                }
                let n_vis_sel = visible
                    .iter()
                    .filter(|&&i| self.selected.contains(&data.pods[i].pod_uid))
                    .count();
                ui.label(muted(format!(
                    "{} of {} visible selected · {} total",
                    n_vis_sel,
                    visible.len(),
                    self.selected.len()
                )));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let none = self.selected.is_empty();
                    if ui
                        .add_enabled(
                            !none,
                            egui::Button::new(format!("Stop capture ({})", self.selected.len())),
                        )
                        .clicked()
                    {
                        actions.push(HistoryAction::StopCapture(
                            self.selected.iter().cloned().collect(),
                        ));
                    }
                    if ui
                        .add_enabled(
                            !none && !mode_off,
                            egui::Button::new(
                                RichText::new(format!("Start capture ({})", self.selected.len()))
                                    .color(c::CYAN),
                            ),
                        )
                        .clicked()
                    {
                        actions.push(HistoryAction::StartCapture(
                            self.selected.iter().cloned().collect(),
                        ));
                    }
                });
            });

            if mode_off {
                ui.label(warn(
                    "Raw log persistence is disabled in Storage policy. Enable explicit capture mode first.",
                ));
            }
            ui.add_space(6.0);

            let all_checked = !visible.is_empty()
                && visible.iter().all(|&i| self.selected.contains(&data.pods[i].pod_uid));
            TableBuilder::new(ui)
                .striped(true)
                .resizable(false)
                .max_scroll_height(280.0)
                .column(Column::exact(28.0))
                .column(Column::remainder().at_least(200.0))
                .column(Column::initial(120.0))
                .column(Column::initial(130.0))
                .column(Column::exact(70.0))
                .header(22.0, |mut h| {
                    h.col(|ui| {
                        let mut all = all_checked;
                        if ui.checkbox(&mut all, "").changed() {
                            for &i in &visible {
                                let uid = &data.pods[i].pod_uid;
                                if all {
                                    self.selected.insert(uid.clone());
                                } else {
                                    self.selected.remove(uid);
                                }
                            }
                        }
                    });
                    for t in ["Pod / workload", "Namespace", "Context", "Capture"] {
                        h.col(|ui| {
                            ui.label(RichText::new(t).size(10.0).strong().color(c::MUTED));
                        });
                    }
                })
                .body(|body| {
                    body.rows(32.0, visible.len(), |mut r| {
                        let p = &data.pods[visible[r.index()]];
                        r.col(|ui| {
                            let mut sel = self.selected.contains(&p.pod_uid);
                            if ui.checkbox(&mut sel, "").changed() {
                                if sel {
                                    self.selected.insert(p.pod_uid.clone());
                                } else {
                                    self.selected.remove(&p.pod_uid);
                                }
                            }
                        });
                        r.col(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&p.pod_name).strong());
                                ui.label(muted(p.owner.as_ref().map_or("—".into(), |o| o.label())));
                            });
                        });
                        r.col(|ui| {
                            ui.label(&p.namespace);
                        });
                        r.col(|ui| {
                            ui.label(muted(data.ctx_name(p.cluster_id)));
                        });
                        r.col(|ui| match data.state_of(p) {
                            CaptureState::Manual => pill(ui, "MANUAL", c::GREEN),
                            CaptureState::Rule => pill(ui, "RULE", c::GREEN),
                            CaptureState::Off => pill(ui, "OFF", c::MUTED),
                        });
                    });
                });
        });
        ui.add_space(10.0);

        card(ui, "Currently captured resources", |ui| {
            if active.is_empty() {
                ui.label(muted(
                    "No Pods are being captured. Select resources above and start capture.",
                ));
            }
            for p in &active {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.pod_name).strong());
                    let why = match data.state_of(p) {
                        CaptureState::Manual => "Manual".to_string(),
                        _ => format!(
                            "Rule: {}",
                            data.rules
                                .iter()
                                .filter(|r| r.enabled && r.matches(p))
                                .map(|r| r.owner.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    };
                    ui.label(muted(format!(
                        "· {} / {} · {}",
                        data.ctx_name(p.cluster_id),
                        p.namespace,
                        why
                    )));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if data.manual_captures.contains(&p.pod_uid) {
                            if ui.button("Stop manual capture").clicked() {
                                actions.push(HistoryAction::StopCapture(vec![p.pod_uid.clone()]));
                            }
                        } else {
                            pill(ui, "MANAGED BY RULE", c::MUTED);
                        }
                    });
                });
                ui.separator();
            }
            ui.label(muted(
                "Capture applies to Pod UIDs, not names, and stops when the Pod terminates. Stopping a manual \
                 capture does not override an active rule.",
            ));
        });
        ui.add_space(10.0);

        self.rules_card(ui, data, &owners, &namespaces, mode_off, actions);
    }

    fn rules_card(
        &mut self,
        ui: &mut Ui,
        data: &HistoryData,
        owners: &BTreeMap<&str, &WorkloadRef>,
        namespaces: &[&str],
        mode_off: bool,
        actions: &mut Vec<HistoryAction>,
    ) {
        let cluster = self.rule_cluster.unwrap_or(data.current_cluster_id);
        let owner = self.rule_owner.as_deref().and_then(|u| owners.get(u)).copied();

        // just a preview
        let draft_rule = owner.map(|o| CaptureRule {
            id: 0,
            cluster_id: cluster,
            namespace: self.rule_namespace.clone(),
            owner: o.clone(),
            enabled: true,
        });
        let matching: Vec<&PodRow> = draft_rule
            .as_ref()
            .map(|r| data.pods.iter().filter(|p| r.matches(p)).collect())
            .unwrap_or_default();

        card(ui, "Dynamic capture rules", |ui| {
            ui.label(muted(
                "Explicitly opt in to a workload. A rule follows its owner across Pod replacements and captures \
                 new matching Pods while Fluxion is running and connected. Viewing a Pod never creates a rule.",
            ));
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                super::components::combo("r_ctx")
                    .selected_text(format!("{}", data.ctx_name(cluster)))
                    .show_ui(ui, |ui| {
                        for cx in &data.contexts {
                            if ui
                                .selectable_value(
                                    &mut self.rule_cluster,
                                    Some(cx.cluster_id),
                                    &cx.name,
                                )
                                .clicked()
                            {
                                self.rule_preview = false;
                            }
                        }
                    });
                super::components::combo("r_ns")
                    .selected_text(
                        self.rule_namespace.clone().unwrap_or_else(|| "All namespaces".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.rule_namespace, None, "All namespaces");
                        for ns in namespaces {
                            ui.selectable_value(
                                &mut self.rule_namespace,
                                Some(ns.to_string()),
                                *ns,
                            );
                        }
                    });
                super::components::combo("r_owner")
                    .selected_text(owner.map_or("Choose workload…".to_string(), |o| o.label()))
                    .show_ui(ui, |ui| {
                        for (uid, o) in owners {
                            ui.selectable_value(
                                &mut self.rule_owner,
                                Some(uid.to_string()),
                                o.label(),
                            );
                        }
                    });
            });
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(owner.is_some(), egui::Button::new("Preview matching Pods"))
                    .clicked()
                {
                    self.rule_preview = !self.rule_preview;
                }
                ui.label(muted(if owner.is_some() {
                    format!("{} currently matching Pods", matching.len())
                } else {
                    "Select a workload to create a rule".into()
                }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let create =
                        egui::Button::new(RichText::new("Create & enable rule").color(c::CYAN));
                    if ui.add_enabled(owner.is_some() && !mode_off, create).clicked() {
                        let o = owner.unwrap().clone();
                        let exists = data.rules.iter().any(|r| {
                            r.cluster_id == cluster
                                && r.namespace == self.rule_namespace
                                && r.owner == o
                        });
                        if exists {
                            self.status = Some("That capture rule already exists".into());
                        } else {
                            self.status = Some(format!("Enabled dynamic capture for {}", o.name));
                            actions.push(HistoryAction::CreateRule {
                                cluster_id: cluster,
                                namespace: self.rule_namespace.clone(),
                                owner: o,
                            });
                            self.rule_preview = false;
                        }
                    }
                });
            });

            if self.rule_preview && owner.is_some() {
                Frame::new()
                    .fill(c::PANEL)
                    .stroke(Stroke::new(1.0, c::LINE))
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if matching.is_empty() {
                            ui.label(muted(
                                "No Pods currently match; future matching Pods will be captured.",
                            ));
                        } else {
                            ui.label(muted(
                                matching
                                    .iter()
                                    .map(|p| p.pod_name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            ));
                        }
                    });
            }

            ui.add_space(8.0);
            ui.label(RichText::new(format!("Saved rules ({})", data.rules.len())).strong());
            if data.rules.is_empty() {
                ui.label(muted(
                    "No dynamic rules yet. Create one to automatically capture replacement Pods.",
                ));
            }
            for r in &data.rules {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(r.owner.label()).strong());
                            if r.enabled {
                                pill(ui, "ENABLED", c::GREEN);
                            } else {
                                pill(ui, "PAUSED", c::MUTED);
                            }
                        });
                        ui.label(muted(format!(
                            "{} / {} · {} matching Pods · Future Pods included",
                            data.ctx_name(r.cluster_id),
                            r.namespace.as_deref().unwrap_or("All namespaces"),
                            data.pods.iter().filter(|p| r.matches(p)).count()
                        )));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Delete").clicked() {
                            actions.push(HistoryAction::DeleteRule(r.id));
                        }
                        if ui.button(if r.enabled { "Pause" } else { "Enable" }).clicked() {
                            actions.push(HistoryAction::SetRuleEnabled {
                                id: r.id,
                                enabled: !r.enabled,
                            });
                        }
                    });
                });
            }
        });
    }

    fn activity_tab(&mut self, ui: &mut Ui, data: &HistoryData) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Operations log").strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                super::components::combo("src_filter")
                    .selected_text(match self.source {
                        SourceFilter::All => "All sources",
                        SourceFilter::Only(ActivitySource::Derived) => "Derived",
                        SourceFilter::Only(ActivitySource::KubernetesEvent) => "Kubernetes Events",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.source, SourceFilter::All, "All sources");
                        ui.selectable_value(
                            &mut self.source,
                            SourceFilter::Only(ActivitySource::Derived),
                            "Derived",
                        );
                        ui.selectable_value(
                            &mut self.source,
                            SourceFilter::Only(ActivitySource::KubernetesEvent),
                            "Kubernetes Events",
                        );
                    });
            });
        });
        ui.label(muted(
            "Structured observations are stored independently from raw logs. Expand an activity to inspect \
             its supporting evidence.",
        ));
        ui.add_space(8.0);

        let rows: Vec<&ActivityRecord> = data
            .activities
            .iter()
            .filter(|a| match self.source {
                SourceFilter::All => true,
                SourceFilter::Only(s) => a.source == s,
            })
            .filter(|a| self.draft.derive_activities || a.source != ActivitySource::Derived)
            .collect();

        if rows.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(muted(if self.draft.derive_activities {
                    "No activity recorded yet."
                } else {
                    "Derived activity generation is disabled."
                }));
            });
        }

        for a in rows {
            let open = self.expanded.contains(&a.id);
            Frame::new()
                .fill(c::RAISED)
                .stroke(Stroke::new(1.0, c::LINE))
                .corner_radius(3.0)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(muted(&a.time_label));
                        pill(
                            ui,
                            match a.source {
                                ActivitySource::Derived => "Derived",
                                ActivitySource::KubernetesEvent => "KubernetesEvent",
                            },
                            c::MUTED,
                        );
                        let (txt, col) = match a.severity {
                            Severity::Critical => ("Critical", c::RED),
                            Severity::Warning => ("Warning", c::AMBER),
                            Severity::Info => ("Info", c::GREEN),
                        };
                        ui.label(RichText::new(txt).color(col));
                        ui.label(RichText::new(&a.title).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if open { "Hide" } else { "Evidence" };
                            if ui.button(label).clicked() {
                                if open {
                                    self.expanded.remove(&a.id);
                                } else {
                                    self.expanded.insert(a.id);
                                }
                            }
                        });
                    });
                    let mut sub = format!("{} · {}", a.resource, a.detail);
                    if self.draft.aggregate_repeats && a.count > 1 {
                        sub.push_str(&format!(" · ×{} occurrences", a.count));
                    }
                    ui.label(muted(sub));

                    if open {
                        ui.add_space(4.0);
                        Frame::new()
                            .fill(c::PANEL)
                            .stroke(Stroke::new(1.0, c::LINE))
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(format!("Basis: {}", a.basis)).size(11.0));
                                for e in &a.evidence {
                                    ui.label(muted(format!("• {e}")));
                                }
                            });
                    }
                });
            ui.add_space(4.0);
        }
    }
}
