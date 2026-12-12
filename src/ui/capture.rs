use crate::{
    activity::ResourceRef,
    app::state::BackendCommand,
    db::capture::{Action, Batch, LogQuery, Manual, Page, Policy, Response, View},
    ui::{OvTheme, layout, logs::LogLevel},
};
use egui::RichText;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc::Sender, oneshot};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Targets,
    Streams,
    Rules,
    Logs,
    Policy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestKind {
    Background,
    Refresh,
    Logs,
    Mutation,
    Policy,
}

struct Pending {
    kind: RequestKind,
    reply: oneshot::Receiver<Result<Response, String>>,
}

struct TargetCache {
    namespace: String,
    search: String,
    owner: String,
    rows: Arc<Vec<(usize, usize, Manual)>>,
}

impl TargetCache {
    fn build(
        view: &View,
        namespace: &str,
        search: &str,
        owner: &str,
        order: &mut HashMap<Manual, usize>,
    ) -> Self {
        let term = search.to_lowercase();
        let owner_term = owner.to_lowercase();
        let mut rows = Vec::new();
        for (pod_index, pod) in view.pods.iter().enumerate() {
            if (!namespace.is_empty() && pod.namespace != namespace)
                || (!term.is_empty() && !pod.name.to_lowercase().contains(&term))
                || (!owner_term.is_empty() && !pod.owner.to_lowercase().contains(&owner_term))
            {
                continue;
            }
            for (container_index, container) in pod.containers.iter().enumerate() {
                rows.push((
                    pod_index,
                    container_index,
                    Manual {
                        uid: pod.uid.clone(),
                        container: container.clone(),
                    },
                ));
            }
        }

        rows.sort_by(|(a, _, ac), (b, _, bc)| {
            let a = &view.pods[*a];
            let b = &view.pods[*b];
            (&a.namespace, &a.name, &a.uid, &ac.container).cmp(&(
                &b.namespace,
                &b.name,
                &b.uid,
                &bc.container,
            ))
        });

        let mut next = order.values().copied().max().map_or(0, |index| index + 1);
        for (_, _, target) in &rows {
            order.entry(target.clone()).or_insert_with(|| {
                let index = next;
                next += 1;
                index
            });
        }

        rows.sort_by_key(|(_, _, target)| order[target]);
        Self {
            namespace: namespace.to_owned(),
            search: search.to_owned(),
            owner: owner.to_owned(),
            rows: Arc::new(rows),
        }
    }

    fn matches(&self, namespace: &str, search: &str, owner: &str) -> bool {
        self.namespace == namespace && self.search == search && self.owner == owner
    }
}

#[derive(Default)]
pub struct Browser {
    pub open: bool,
    cluster: i64,
    generation: u64,
    tab: Tab,
    view: Option<View>,
    pending: Option<Pending>,
    last_refresh: Option<Instant>,
    error: String,
    notice: String,
    background_error: String,
    selection: HashSet<Manual>,
    target_order: HashMap<Manual, usize>,
    target_cache: Option<TargetCache>,
    focus_uid: Option<String>,
    namespace: String,
    search: String,
    owner_filter: String,
    target_page: usize,
    rule_uid: String,
    policy: Policy,
    policy_dirty: bool,
    logs: Option<Page>,
    query: LogQuery,
    applied: LogQuery,
    from: String,
    until: String,
    message: String,
    level: Option<LogLevel>,
    log_cursors: Vec<Option<i64>>,
    log_page: usize,
    log_revision: u64,
    log_filters_open: bool,
}

impl Browser {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn open_targets(&mut self) {
        if !self.open {
            self.target_order.clear();
            self.target_cache = None;
        }
        self.error.clear();
        self.open = true;
        self.tab = Tab::Targets;
        self.last_refresh = None;
    }

    pub fn open_pod(&mut self, resource: &ResourceRef) {
        self.open_targets();
        self.namespace = resource.namespace.clone().unwrap_or_default();
        self.search = resource.name.clone();
        self.owner_filter.clear();
        self.target_page = 0;
        self.selection.clear();
        self.focus_uid = Some(resource.uid.clone());
    }

    pub fn open_logs(&mut self) {
        if self.pending.as_ref().is_some_and(|p| p.kind == RequestKind::Logs) {
            self.pending = None;
        }
        self.error.clear();
        self.open = true;
        self.tab = Tab::Logs;
        self.logs = None;
        self.log_cursors.clear();
        self.log_page = 0;
    }

    fn busy(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.kind != RequestKind::Background)
    }

    fn request(
        &mut self,
        sender: &Sender<BackendCommand>,
        action: Action,
        background: bool,
    ) -> bool {
        let kind = match &action {
            Action::View if background => RequestKind::Background,
            Action::View => RequestKind::Refresh,
            Action::Logs(_) => RequestKind::Logs,
            Action::Policy(_) => RequestKind::Policy,
            _ => RequestKind::Mutation,
        };

        if self.busy() || (background && self.pending.is_some()) {
            return false;
        }

        let (reply, rx) = oneshot::channel();

        match sender.try_send(BackendCommand::Capture {
            cluster: self.cluster,
            generation: self.generation,
            action,
            reply,
        }) {
            Ok(()) => {
                // A foreground request may supersede a read-only background poll.
                // The backend still completes the old read, but its reply is dropped.
                self.pending = Some(Pending { kind, reply: rx });
                if !background {
                    self.error.clear();
                }
                true
            },
            Err(e) => {
                if background {
                    self.background_error = e.to_string();
                } else {
                    self.error = e.to_string();
                }
                false
            },
        }
    }

    fn reload_logs(&mut self, sender: &Sender<BackendCommand>) {
        self.logs = None;
        self.log_revision = self.log_revision.wrapping_add(1);
        self.request(sender, Action::Logs(self.applied.clone()), false);
    }

    fn apply_logs(&mut self, sender: &Sender<BackendCommand>) {
        let parse = |v: &str| -> Result<Option<i64>, String> {
            if v.trim().is_empty() {
                Ok(None)
            } else {
                chrono::DateTime::parse_from_rfc3339(v.trim())
                    .map(|t| Some(t.timestamp_millis()))
                    .map_err(|_| "Enter an RFC3339 timestamp, e.g. 2026-12-09T12:00:00Z".into())
            }
        };
        match (parse(&self.from), parse(&self.until)) {
            (Ok(from), Ok(until)) => {
                if matches!((from, until), (Some(a), Some(b)) if a > b) {
                    self.error = "Start time is after end time".into();
                    return;
                }
                self.query.from = from;
                self.query.until = until;
                self.query.before = None;
                self.applied = self.query.clone();
                self.log_cursors = vec![None];
                self.log_page = 0;
                self.reload_logs(sender);
            },
            (Err(e), _) | (_, Err(e)) => self.error = e,
        }
    }

    fn poll(&mut self, sender: &Sender<BackendCommand>) {
        let result = self.pending.as_mut().and_then(|p| match p.reply.try_recv() {
            Ok(r) => Some(r),
            Err(oneshot::error::TryRecvError::Empty) => None,
            Err(oneshot::error::TryRecvError::Closed) => {
                Some(Err("Capture request cancelled".into()))
            },
        });
        let Some(result) = result else {
            return;
        };
        let kind = self.pending.take().expect("polled request").kind;
        match result {
            Ok(Response::View(mut v)) => {
                self.background_error.clear();
                if !self.policy_dirty {
                    self.policy = v.config.policy;
                }
                // Preserve the user's selection during a temporary watch outage.
                if v.synchronized {
                    let valid: HashSet<_> = v
                        .pods
                        .iter()
                        .flat_map(|p| {
                            p.containers
                                .iter()
                                .map(|c| Manual { uid: p.uid.clone(), container: c.clone() })
                        })
                        .collect();
                    self.selection.retain(|m| valid.contains(m));
                    self.target_order.retain(|m, _| valid.contains(m));
                    if let Some(uid) = self.focus_uid.take() {
                        self.selection.extend(valid.iter().filter(|m| m.uid == uid).cloned());
                    }
                }
                v.streams.sort_by(|a, b| {
                    (&a.namespace, &a.pod, &a.container).cmp(&(&b.namespace, &b.pod, &b.container))
                });
                self.target_cache = None;
                self.view = Some(v);
                self.last_refresh = Some(Instant::now());
            },
            Ok(Response::Logs(p)) => {
                if self.log_page == 0 {
                    if let Some(cursor) = self.log_cursors.first_mut() {
                        *cursor = Some(p.anchor);
                    }
                }
                self.logs = Some(p);
            },
            Ok(Response::Saved) => {
                self.notice = "Capture settings saved. Streams reconcile automatically.".into();
                if kind == RequestKind::Policy {
                    self.policy_dirty = false;
                }
                self.last_refresh = None;
                // Keep actions blocked until we receive the authoritative post-save view.
                self.request(sender, Action::View, false);
            },
            Err(e) => {
                if kind == RequestKind::Background {
                    self.background_error = e;
                } else {
                    self.error = e;
                }
                self.last_refresh = Some(Instant::now());
            },
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &OvTheme,
        cluster: i64,
        generation: u64,
        context: &str,
        sender: &Sender<BackendCommand>,
    ) {
        if !self.open {
            return;
        }
        if cluster == 0 {
            self.reset();
            return;
        }

        if self.cluster != cluster || self.generation != generation {
            let tab = self.tab;
            let focus = self.focus_uid.take();
            let ns = std::mem::take(&mut self.namespace);
            let search = std::mem::take(&mut self.search);
            self.reset();
            self.open = true;
            self.cluster = cluster;
            self.generation = generation;
            self.tab = tab;
            self.focus_uid = focus;
            self.namespace = ns;
            self.search = search;
        }

        self.poll(sender);

        if self.pending.is_none()
            && (self.tab != Tab::Logs || self.view.is_none())
            && self.last_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
            && (self.view.is_some() || self.error.is_empty())
        {
            self.request(sender, Action::View, self.view.is_some());
            self.last_refresh = Some(Instant::now());
        }

        if self.tab == Tab::Logs
            && self.logs.is_none()
            && self.pending.is_none()
            && self.error.is_empty()
            && self.view.as_ref().is_some_and(|v| v.available)
        {
            if self.log_cursors.is_empty() {
                self.log_cursors = vec![None];
                self.applied = self.query.clone();
            }
            self.reload_logs(sender);
        }

        ctx.request_repaint_after(Duration::from_millis(if self.pending.is_some() {
            100
        } else {
            500
        }));

        let size = layout::browser_size(ctx);
        let mut open = self.open;
        let mut command = None;
        let mut apply = false;
        let mut move_page = None;
        let mut refresh = false;

        egui::Modal::new(egui::Id::new("capture_workspace"))
            .frame(layout::browser_frame(theme))
            .backdrop_color(egui::Color32::from_black_alpha(100))
            .show(ctx, |ui| {
            let (_, rect) = ui.allocate_space(size);
            layout::region(ui, "capture_window", rect, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let busy = self.busy();
                layout::browser_header(ui,
                    theme,
                    "Raw-log capture",
                    context,
                    "Explicit opt-in · live viewing never enables capture",
                    &mut open,
                    Some((&mut refresh,
                        !busy)));
                if refresh && !busy {
                    if self.tab == Tab::Logs {
                        apply = true;
                    } else {
                        command = Some(Action::View);
                    }
                }
                layout::browser_tabs(ui, theme, "capture_tabs", |ui| {
                    for (tab, label) in [
                        (Tab::Targets, "Manual targets"),
                        (Tab::Streams, "Streams"),
                        (Tab::Rules, "Workload rules"),
                        (Tab::Logs, "Historical logs"),
                        (Tab::Policy, "Retention policy"),
                    ] {
                        if layout::tab(ui, theme, label, self.tab == tab).clicked() && self.tab != tab {
                            self.tab = tab;
                            self.error.clear();
                            self.notice.clear();
                            self.last_refresh = None;
                        }
                    }
                });

                let status = if !self.error.is_empty() {
                    self.error.clone()
                }
                else if busy {
                    "Working…".into()
                }
                else if !self.background_error.is_empty() {
                    format!("Status refresh failed; retrying: {}", self.background_error)
                }
                else if !self.notice.is_empty() {
                    self.notice.clone()
                }
                else {
                    "Ready · active verified context only · raw logs stored locally without encryption".into()
                };

                let status_error = !self.error.is_empty() || !self.background_error.is_empty();
                layout::browser_content(ui, theme, ("capture_body", self.tab as u8), &status, status_error, |ui| {
                    let Some(view) = self.view.as_ref() else {
                        ui.label("Loading capture settings…");
                        return;
                    };

                    if !view.available {
                        ui.colored_label(theme.warn, "Capture unavailable: cluster identity could not be verified.");
                        return;
                    }

                    // Keep collection state visible without repeating several metric cards.
                    if matches!(self.tab, Tab::Targets | Tab::Streams | Tab::Rules) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(if view.config.policy.enabled { "Capture enabled" } else { "Capture paused" })
                                .strong().color(if view.config.policy.enabled { theme.value } else { theme.warn }));
                            ui.label(RichText::new(format!("{} streaming", view.streams.iter().filter(|stream| stream.state == "Capturing").count())).color(theme.ok));
                            ui.label(RichText::new(format!("{} manual targets", view.config.manual.len())).color(theme.muted));
                            ui.label(RichText::new(format!("{} enabled rules", view.config.rules.iter().filter(|rule| rule.enabled).count())).color(theme.muted));
                            ui.label(RichText::new(format!("{:.1} MiB retained", view.bytes as f64 / 1048576.0)).color(theme.muted));
                        });
                        if !view.synchronized {
                            ui.colored_label(theme.warn, "Pod watch unavailable. Capture is suspended.");
                        }
                        if !view.discovery_error.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&view.discovery_error).color(theme.warn)).wrap());
                        }
                    }

                    let can_start = !busy && view.synchronized && view.config.policy.enabled;

                    match self.tab {
                        Tab::Targets => {
                            layout::section(ui, theme, |ui| {
                                ui.label(RichText::new("Select containers").size(17.0).strong());
                                ui.add(egui::Label::new(RichText::new("Select containers, then start capture explicitly.").size(11.0).color(theme.muted)).wrap());
                                if layout::fields(ui,
                                    [("Namespace",
                                        &mut self.namespace),
                                        ("Workload / immediate owner",
                                            &mut self.owner_filter),
                                        ("Pod search",
                                            &mut self.search)]) {
                                    self.target_page = 0;
                                    self.target_order.clear();
                                    self.target_cache = None;
                                }

                                if self.target_cache.as_ref().is_none_or(|cache| !cache.matches(&self.namespace, &self.search, &self.owner_filter)) {
                                    self.target_cache = Some(TargetCache::build(
                                        view, &self.namespace, &self.search, &self.owner_filter, &mut self.target_order,
                                    ));
                                }

                                let rows = Arc::clone(&self.target_cache.as_ref().expect("target cache populated").rows);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("Select all matching").clicked() {
                                        self.selection.extend(rows.iter().map(|(_, _, m)|m.clone()));
                                    }
                                    if ui.button("Clear selection").clicked() {
                                        self.selection.clear();
                                    }
                                    if ui.button("Reset filters").clicked() {
                                        self.namespace.clear();
                                        self.search.clear();
                                        self.owner_filter.clear();
                                        self.target_page = 0;
                                        self.target_order.clear();
                                        self.target_cache = None;
                                    }
                                    ui.label(RichText::new(format!("{} selected · {} matching",
                                        self.selection.len(),
                                        rows.len())).size(11.0).color(theme.muted));
                                });

                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(can_start && !self.selection.is_empty(),
                                        egui::Button::new("Start capture").fill(theme.selection)).clicked() {
                                        command = Some(Action::Manual {
                                            targets: self.selection.iter().cloned().collect(),
                                            start: true
                                        });
                                    }
                                    if ui.add_enabled(!busy && !self.selection.is_empty(), egui::Button::new("Stop manual capture")).clicked() {
                                        command = Some(Action::Manual {
                                            targets: self.selection.iter().cloned().collect(),
                                            start: false
                                        });
                                    }
                                });

                                ui.separator();
                                let pages = rows.len().div_ceil(60).max(1);
                                self.target_page = self.target_page.min(pages-1);
                                let table_height = (size.y * 0.48).clamp(140.0, 390.0);
                                let page_rows = &rows[self.target_page * 60..(self.target_page * 60 + 60).min(rows.len())];
                                let widths = layout::table_widths(ui.available_width() - 18.0, [32.0, 180.0, 100.0, 110.0, 110.0, 100.0], 8.0);

                                egui::ScrollArea::horizontal().id_salt("capture_targets_horizontal").auto_shrink([false, true]).show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 2.0);
                                    let mut table = egui_extras::TableBuilder::new(ui)
                                        .id_salt(("capture_targets_table", self.target_page)).striped(true)
                                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                                        .max_scroll_height(table_height).min_scrolled_height(table_height).auto_shrink([false, false]);

                                    for width in widths {
                                        table = table.column(egui_extras::Column::exact(width).clip(true));
                                    }

                                    table.header(32.0, |mut header| {
                                        for label in ["", "Pod", "Namespace", "Container", "Configured by", "Pod state"] {
                                            header.col(|ui| {
                                                layout::cell(ui,
                                                    ui.available_width(),
                                                    RichText::new(label).size(11.0).color(theme.muted));
                                            });
                                        }
                                    }).body(|body| {
                                        body.rows(34.0, page_rows.len().max(1), |mut row| {
                                            let Some((pod_index, container_index, manual_target)) = page_rows.get(row.index()) else {
                                                row.col(|ui| {
                                                    ui.label("—");
                                                });
                                                row.col(|ui| {
                                                    layout::cell(ui,
                                                        ui.available_width(),
                                                        RichText::new("No matching containers").color(theme.muted));
                                                });
                                                for _ in 0..4 {
                                                    row.col(|_| {});
                                                }
                                                return;
                                            };

                                            let pod = &view.pods[*pod_index];
                                            let container = &pod.containers[*container_index];
                                            let mut checked = self.selection.contains(manual_target);
                                            row.set_selected(checked);
                                            row.col(|ui| {
                                                if ui.push_id((&manual_target.uid,
                                                    &manual_target.container),
                                                        |ui| ui.checkbox(&mut checked,
                                                        "")).inner.changed() {
                                                    if checked {
                                                        self.selection.insert(manual_target.clone());
                                                    } else {
                                                        self.selection.remove(manual_target);
                                                    }
                                                }
                                            });

                                            let manual = view.config.manual.contains(manual_target);
                                            let rule = view.config.rules.iter().any(|r| r.enabled && view.matches.get(&r.id).is_some_and(|ids| ids.contains(&pod.uid)));
                                            let mode = match (manual,
                                                rule) {
                                                (true,
                                                    true) => "MANUAL + RULE",
                                                (true,
                                                    false) => "MANUAL",
                                                (false,
                                                    true) => "RULE",
                                                _ => "OFF"
                                            };

                                            for text in [RichText::new(&pod.name).monospace().size(12.0),
                                                RichText::new(&pod.namespace).size(12.0),
                                                RichText::new(container.as_str()).monospace().size(11.0),
                                                RichText::new(mode).size(11.0).color(if (manual || rule) && view.config.policy.enabled {
                                                    theme.link()
                                                    } else {
                                                        theme.muted
                                                }),
                                                RichText::new(&pod.status).size(11.0)] {
                                                row.col(|ui| {
                                                    layout::copy_cell(ui, ui.available_width(), text);
                                                });
                                            }
                                        });
                                    });
                                });

                                if pages > 1 {
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(self.target_page>0, egui::Button::new("Previous")).clicked() {
                                            self.target_page-=1;
                                        }
                                        ui.label(format!("Page {} / {pages}", self.target_page+1));
                                        if ui.add_enabled(self.target_page+1<pages, egui::Button::new("Next")).clicked() {
                                            self.target_page+=1;
                                        }
                                    });
                                }
                                ui.add(egui::Label::new(RichText::new("Manual targets follow a specific Pod UID and container. Stopping manual capture does not override an enabled rule.").size(11.0).color(theme.muted)).wrap());
                            });
                        }
                        Tab::Streams => {
                            layout::section(ui, theme, |ui| {
                                ui.label(RichText::new(format!("Scheduled streams ({})", view.streams.len())).size(17.0).strong());
                                ui.label(RichText::new("Configured targets may be waiting, retrying, or actively capturing.").color(theme.muted));
                                let height = (size.y * 0.65).clamp(150.0, 500.0);
                                egui::ScrollArea::both().id_salt("capture_streams").max_height(height).min_scrolled_height(height).auto_shrink([false,
                                            false]).show(ui,
                                                |ui| {

                                                egui::Grid::new("capture_stream_grid").num_columns(4).min_col_width(0.0).striped(true).spacing([8.0,
                                                    4.0]).show(ui,
                                                        |ui| {
                                                        let streams = &view.streams;
                                                        for (label, width) in [("Pod", 220.0), ("Namespace", 115.0), ("Container", 140.0), ("State", 160.0)] {
                                                            layout::cell(ui, width, RichText::new(label).size(11.0).color(theme.muted));
                                                        }
                                                        ui.end_row();
                                                        if streams.is_empty() {
                                                            layout::cell(ui, 220.0, RichText::new("No streams scheduled").color(theme.muted));
                                                            for width in [115.0,
                                                                140.0,
                                                                160.0] {
                                                                layout::cell(ui,
                                                                    width,
                                                                    RichText::new("—").color(theme.muted));
                                                            }
                                                            ui.end_row();
                                                        }

                                                        for stream in streams {
                                                            layout::copy_cell(ui, 220.0, RichText::new(&stream.pod).monospace().size(11.0));
                                                            layout::copy_cell(ui, 115.0, RichText::new(&stream.namespace).size(11.0));
                                                            layout::copy_cell(ui, 140.0, RichText::new(&stream.container).monospace().size(11.0));
                                                            layout::cell(ui,
                                                                160.0,
                                                                RichText::new(&stream.state).size(11.0).color(if stream.state=="Capturing" {
                                                                    theme.ok
                                                                    } else {
                                                                        theme.warn
                                                            }));
                                                            ui.end_row();
                                                        }
                                                });
                                        });
                            });
                        }
                        Tab::Rules => {
                            layout::section(ui, theme, |ui| {
                                ui.label(RichText::new("Workload capture rules").size(17.0).strong());
                                ui.add(egui::Label::new(RichText::new("Rules follow workload UIDs across Pod replacements. Create a paused rule, review its matching Pods, then explicitly enable it.").size(11.0).color(theme.muted)).wrap());
                                ui.horizontal_wrapped(|ui| {
                                    super::components::combo("capture_owner").width((ui.available_width()-168.0).clamp(100.0, 380.0))
                                        .selected_text(layout::short_label(&view.workloads.iter().find(|r|r.uid==self.rule_uid).map(|r|format!("{} {}/{}",
                                        r.kind.as_str(),
                                        r.namespace.as_deref().unwrap_or(""),
                                        r.name)).unwrap_or_else(||"Select workload".into()),
                                        42))
                                        .show_ui(ui,
                                            |ui| {
                                            for r in &view.workloads {
                                                ui.selectable_value(&mut self.rule_uid,
                                                    r.uid.clone(),
                                                    format!("{} {}/{}",
                                                        r.kind.as_str(),
                                                        r.namespace.as_deref().unwrap_or(""),
                                                        r.name));
                                            }
                                    });
                                    if ui.add_enabled(!busy&&view.synchronized&&!self.rule_uid.is_empty(),
                                        egui::Button::new("Create paused rule")).clicked() {
                                        if let Some(r) = view.workloads.iter().find(|r|r.uid==self.rule_uid) {
                                            command = Some(Action::AddRule(r.clone()));
                                        }
                                    }
                                });

                                ui.separator();
                                ui.label(RichText::new(format!("Saved rules ({})", view.config.rules.len())).strong());
                                if view.config.rules.is_empty() {
                                    ui.label(RichText::new("No workload rules configured.").color(theme.muted));
                                }

                                for r in &view.config.rules {
                                    ui.push_id(r.id, |ui| {
                                        egui::Frame::NONE.fill(theme.background()).stroke(egui::Stroke::new(1.0,
                                            theme.card_border)).corner_radius(4).inner_margin(egui::Margin::same(10)).show(ui,
                                                |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    layout::cell(ui,
                                                        (ui.available_width()-290.0).max(80.0),
                                                        RichText::new(format!("{} {}/{}",
                                                            r.kind.as_str(),
                                                            r.namespace,
                                                            r.name)).strong().size(12.0));
                                                    layout::cell(ui,
                                                        70.0,
                                                        RichText::new(if r.enabled {
                                                            "ENABLED"
                                                            } else {
                                                                "PAUSED"
                                                        }).size(10.0).color(if r.enabled {
                                                            theme.ok
                                                            } else {
                                                                theme.muted
                                                    }));
                                                    if ui.add_enabled(!busy&&(r.enabled||can_start),
                                                        egui::Button::new(if r.enabled {
                                                            "Pause"
                                                            } else {
                                                                "Enable"
                                                    })).clicked() {
                                                        command = Some(Action::ToggleRule {
                                                            id: r.id,
                                                            enabled: !r.enabled
                                                        });
                                                    }
                                                    if ui.add_enabled(!busy,
                                                        egui::Button::new("Delete rule")).clicked() {
                                                        command = Some(Action::DeleteRule(r.id));
                                                    }
                                                });
                                                if let Some(ids) = view.matches.get(&r.id) {
                                                    ui.label(RichText::new(format!("{} matching Pods · future matching UIDs included",
                                                        ids.len())).size(11.0).color(theme.muted));
                                                    let names: Vec<_>=view.pods.iter().filter(|p|ids.contains(&p.uid)).take(20).map(|p|p.name.as_str()).collect();
                                                    let preview = if names.is_empty() {
                                                        "No matching Pods".into()
                                                    } else if ids.len() > 20 {
                                                        format!("{}, …",
                                                            names.join(", "))
                                                    } else {
                                                        names.join(", ")
                                                    };
                                                    layout::cell(ui,
                                                        ui.available_width(),
                                                        RichText::new(preview).monospace().size(11.0).color(theme.muted));
                                                } else {
                                                    layout::cell(ui,
                                                        ui.available_width(),
                                                        RichText::new("Preview pending or watch unavailable").color(theme.muted));
                                                    layout::cell(ui, ui.available_width(), RichText::new("—").color(theme.muted));
                                                }
                                        });
                                    });
                                }
                            });
                        }
                        Tab::Logs => {
                            layout::section(ui, theme, |ui| {
                                ui.label(RichText::new("Retained output").size(15.0).strong());
                                layout::fields(ui, [
                                    ("Namespace", &mut self.query.namespace),
                                    ("Pod name", &mut self.query.pod),
                                    ("Container", &mut self.query.container),
                                ]);

                                let extra = !self.query.uid.is_empty() || !self.from.is_empty() || !self.until.is_empty();
                                let heading = if extra { "Time and UID filters (set)" } else { "Time and UID filters" };
                                let id = ui.make_persistent_id("raw_log_advanced_filters");
                                super::components::disclosure_header(ui, theme, id, heading, None, &mut self.log_filters_open, None, false);
                                if self.log_filters_open {
                                    layout::fields(ui, [
                                        ("Pod UID", &mut self.query.uid),
                                        ("From UTC", &mut self.from),
                                        ("Until UTC", &mut self.until),
                                    ]);
                                }

                                if self.applied.from.is_some() || self.applied.until.is_some() || !self.applied.uid.is_empty() {
                                    ui.add(egui::Label::new(RichText::new(format!("Applied: UID {} · from {} · until {}",
                                        if self.applied.uid.is_empty() { "Any" } else { &self.applied.uid },
                                        format_bound(self.applied.from),
                                        format_bound(self.applied.until),
                                    )).color(theme.muted)).wrap());
                                }

                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(!busy, egui::Button::new("Find logs").fill(theme.selection)).clicked() {
                                        apply = true;
                                    }
                                    if ui.add_enabled(!busy,
                                        egui::Button::new("Reset")).clicked() {
                                        self.query = LogQuery::default();
                                        self.from.clear();
                                        self.until.clear();
                                        self.message.clear();
                                        self.level = None;
                                        apply = true;
                                    }
                                });
                                ui.label(RichText::new(format!("{} retained lines at last status refresh · newest batches first",
                                    view.lines)).size(11.0).color(theme.muted));
                            });

                            layout::section(ui, theme, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Filter this page").size(12.0).color(theme.muted));
                                    ui.add(egui::TextEdit::singleline(&mut self.message).hint_text("Find text on this page").desired_width(180.0));
                                    super::components::combo("historical_log_level").width(105.0).selected_text(self.level.map(|l|format!("{l:?}")).unwrap_or_else(||"All levels".into())).show_ui(ui,
                                            |ui| {
                                            ui.selectable_value(&mut self.level, None, "All levels");
                                            for l in [LogLevel::Trace,
                                                LogLevel::Debug,
                                                LogLevel::Info,
                                                LogLevel::Warn,
                                                LogLevel::Error,
                                                LogLevel::Fatal,
                                                LogLevel::Unknown] {
                                                ui.selectable_value(&mut self.level,
                                                    Some(l),
                                                    format!("{l:?}"));
                                            }
                                    });
                                });

                                let table_height = (size.y * 0.52).clamp(130.0, 420.0);
                                egui::ScrollArea::both().id_salt(("captured_raw_logs",
                                    self.log_revision)).max_height(table_height).min_scrolled_height(table_height).auto_shrink([false,
                                    false]).show(ui,
                                        |ui| {
                                        let Some(page) = &self.logs else {
                                            ui.label(if busy {
                                                "Loading retained output…"
                                                } else {
                                                    "No page loaded. Apply filters to retry."
                                            });
                                            return;
                                        };
                                        let needle = self.message.to_lowercase();
                                        let mut shown = 0usize;
                                        egui::Grid::new("historical_log_grid").num_columns(5).min_col_width(0.0).striped(true).spacing([8.0,
                                            4.0]).show(ui,
                                                |ui| {
                                                for (label,
                                                    w) in [("Time (UTC)",
                                                    180.0),
                                                    ("Source",
                                                        190.0),
                                                    ("Container",
                                                        100.0),
                                                    ("Level",
                                                        65.0),
                                                    ("Message",
                                                        320.0)] {
                                                    layout::cell(ui,
                                                        w,
                                                        RichText::new(label).size(11.0).color(theme.muted));
                                                }
                                                ui.end_row();
                                                for batch in &page.batches {
                                                    for line in batch.logs.iter().rev() {
                                                        if !needle.is_empty()&&!line.message.to_lowercase().contains(&needle) {
                                                            continue;
                                                        }
                                                        let (_, body) = split_log(&line.message);
                                                        if self.level.is_some_and(|l|LogLevel::detect(body)!=l) {
                                                            continue;
                                                        }
                                                        shown+=1;
                                                        log_row(ui, theme, batch, line, &self.message);
                                                }}
                                        });
                                        if shown==0 {
                                            ui.label(RichText::new(if self.log_page > 0 || self.logs.as_ref().is_some_and(|p| p.next.is_some()) {
                                                "No matching retained lines on this page. Try another page or filter."
                                            } else {
                                                "No matching retained lines. Adjust the filters."
                                            }).color(theme.muted));
                                        }
                                });

                                if self.log_page > 0 || self.logs.as_ref().is_some_and(|p| p.next.is_some()) {
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(!busy&&self.log_page>0,
                                            egui::Button::new("Newer")).clicked() {
                                            move_page = Some(self.log_page-1);
                                        }
                                        ui.label(format!("Page {}", self.log_page+1));
                                        if ui.add_enabled(!busy&&self.logs.as_ref().is_some_and(|p|p.next.is_some()),
                                            egui::Button::new("Older")).clicked() {
                                            if let Some(page) = &self.logs {
                                                self.log_cursors.truncate(self.log_page+1);
                                                self.log_cursors.push(page.next);
                                                move_page = Some(self.log_page+1);
                                            }
                                        }
                                    });
                                }
                                ui.add(egui::Label::new(RichText::new("Coverage is incomplete before capture, during disconnections and after eviction. This is not Kubernetes audit history.").size(11.0).color(theme.muted)).wrap());
                            });
                        }
                        Tab::Policy => {
                            layout::section(ui, theme, |ui| {
                                ui.label(RichText::new("Raw container logs").size(15.0).strong());
                                ui.label(RichText::new("Collection scope: active verified context only · Zstd compressed batches").size(11.0).color(theme.muted));
                                ui.add_enabled_ui(!busy, |ui| {
                                    if ui.checkbox(&mut self.policy.enabled,
                                        "Allow explicitly selected capture").changed() {
                                        self.policy_dirty = true;
                                    }
                                    egui::Grid::new("raw_retention").num_columns(3).spacing([14.0, 12.0]).show(ui, |ui| {
                                        layout::cell(ui,
                                            230.0,
                                            RichText::new("Raw log retention"));
                                        self.policy_dirty|=ui.add(egui::DragValue::new(&mut self.policy.days).range(1..=365)).changed();
                                        ui.label("days");
                                        ui.end_row();
                                        layout::cell(ui,
                                            230.0,
                                            RichText::new("Maximum payload per Pod UID"));
                                        self.policy_dirty|=ui.add(egui::DragValue::new(&mut self.policy.pod_mib).range(1..=10240)).changed();
                                        ui.label("MiB");
                                        ui.end_row();
                                        layout::cell(ui,
                                            230.0,
                                            RichText::new("Maximum total raw-log payload"));
                                        self.policy_dirty|=ui.add(egui::DragValue::new(&mut self.policy.total_mib).range(1..=102400)).changed();
                                        ui.label("MiB");
                                        ui.end_row();
                                    });
                                    ui.add(egui::Label::new(RichText::new("Limits apply globally to compressed raw-log payloads, not the SQLite file, resource revisions or activities. Saving may permanently evict older batches. Turning capture off stops streams but retains saved targets and existing logs until retention expires.").color(theme.warn)).wrap());
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add_enabled(self.policy_dirty&&self.policy.pod_mib<=self.policy.total_mib,
                                            egui::Button::new("Save and prune")).clicked() {
                                            command = Some(Action::Policy(self.policy));
                                        }
                                        if ui.add_enabled(self.policy_dirty,
                                            egui::Button::new("Discard edits")).clicked() {
                                            self.policy = view.config.policy;
                                            self.policy_dirty = false;
                                        }
                                    });
                                });
                            });
                        }
                    }
                });
            });
        });
        self.open = open;
        if let Some(action) = command {
            self.request(sender, action, false);
        } else if apply {
            self.apply_logs(sender);
        } else if let Some(page) = move_page {
            self.log_page = page;
            self.applied.before = self.log_cursors.get(page).copied().flatten();
            self.reload_logs(sender);
        }
    }
}

fn format_bound(at: Option<i64>) -> String {
    at.and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
        .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "Any".to_owned())
}

fn split_log(raw: &str) -> (&str, &str) {
    raw.split_once(' ')
        .filter(|(prefix, _)| chrono::DateTime::parse_from_rfc3339(prefix).is_ok())
        .unwrap_or(("", raw))
}

fn log_row(
    ui: &mut egui::Ui,
    t: &OvTheme,
    batch: &Batch,
    line: &crate::activity::RawLog,
    query: &str,
) {
    let (prefix, message) = split_log(&line.message);
    let time = if prefix.is_empty() {
        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(line.timestamp)
            .filter(|_| line.timestamp != 0)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
            .unwrap_or_else(|| "—".into())
    } else {
        prefix.to_owned()
    };
    let level = LogLevel::detect(message);
    let color = match level {
        LogLevel::Error | LogLevel::Fatal => t.err,
        LogLevel::Warn => t.warn,
        LogLevel::Info => t.ok,
        _ => t.muted,
    };
    layout::cell(ui, 180.0, RichText::new(time).monospace().size(11.0).color(t.muted));
    layout::copy_cell(
        ui,
        190.0,
        RichText::new(format!("{}/{}", batch.namespace, batch.pod))
            .monospace()
            .size(11.0)
            .color(t.link()),
    );
    layout::copy_cell(ui, 100.0, RichText::new(&batch.container).monospace().size(11.0));
    layout::cell(
        ui,
        65.0,
        RichText::new(format!("{level:?}")).monospace().size(11.0).color(color),
    );
    layout::log_message_search(ui, t, 320.0, message, query);
    ui.end_row();
}
