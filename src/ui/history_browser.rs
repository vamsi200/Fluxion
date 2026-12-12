use crate::{
    app::state::BackendCommand,
    db::history::{self, Mode, Page, Policy, Request},
    ui::{OvTheme, layout},
};
use egui::RichText;
use tokio::sync::{mpsc::Sender, oneshot};

type Reply<T> = oneshot::Receiver<Result<T, String>>;

pub struct Browser {
    pub open: bool,
    pub open_raw_logs: bool,
    cluster: i64,
    request: Request,
    time: String,
    kind_filter: String,
    namespace_filter: String,
    search_filter: String,
    page: Option<Page>,
    pending: Option<Reply<Page>>,
    detail_pending: Option<Reply<String>>,
    policy_pending: Option<Reply<()>>,
    detail: String,
    detail_open: bool,
    error: String,
    policy: Policy,
    policy_open: bool,
    policy_dirty: bool,
    revision: u64,
    filters_open: bool,
}

fn format_time(at: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| at.to_string())
}

fn poll<T>(pending: &mut Option<Reply<T>>) -> Option<Result<T, String>> {
    let rx = pending.as_mut()?;
    match rx.try_recv() {
        Ok(v) => {
            *pending = None;
            Some(v)
        },
        Err(oneshot::error::TryRecvError::Empty) => None,
        Err(oneshot::error::TryRecvError::Closed) => {
            *pending = None;
            Some(Err("Backend request cancelled".into()))
        },
    }
}

impl Default for Browser {
    fn default() -> Self {
        let at = history::now();
        Self {
            open: false,
            open_raw_logs: false,
            cluster: 0,
            request: Request {
                cluster: 0,
                at,
                kind: String::new(),
                namespace: String::new(),
                search: String::new(),
                page: 0,
                mode: Mode::State,
                uid: None,
            },
            time: format_time(at),
            kind_filter: String::new(),
            namespace_filter: String::new(),
            search_filter: String::new(),
            page: None,
            pending: None,
            detail_pending: None,
            policy_pending: None,
            detail: String::new(),
            detail_open: false,
            error: String::new(),
            policy: Policy::default(),
            policy_open: false,
            policy_dirty: false,
            revision: 0,
            filters_open: false,
        }
    }
}

impl Browser {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn open_retention(&mut self) {
        self.open = true;
        self.policy_open = true;
    }

    pub fn open_timeline(&mut self, cluster: i64, uid: String, sender: &Sender<BackendCommand>) {
        if self.cluster != cluster {
            self.reset();
            self.cluster = cluster;
            self.request.cluster = cluster;
        }
        self.open = true;
        self.policy_open = false;
        self.request.at = history::now();
        self.time = format_time(self.request.at);
        self.request.uid = Some(uid);
        self.clear_filters();
        self.request.mode = Mode::Revisions;
        self.request.page = 0;
        self.load(sender);
    }

    fn clear_filters(&mut self) {
        self.kind_filter.clear();
        self.namespace_filter.clear();
        self.search_filter.clear();
        self.request.kind.clear();
        self.request.namespace.clear();
        self.request.search.clear();
    }

    fn apply_filters(&mut self) {
        self.request.kind = self.kind_filter.clone();
        self.request.namespace = self.namespace_filter.clone();
        self.request.search = self.search_filter.clone();
        self.request.page = 0;
    }

    fn load(&mut self, sender: &Sender<BackendCommand>) {
        self.error.clear();
        self.detail.clear();
        self.detail_open = false;
        self.detail_pending = None;
        // New queries must not display rows from an old timestamp or filter.
        // The results viewport itself stays allocated while the request is in flight.
        self.page = None;
        self.revision = self.revision.wrapping_add(1);
        let (reply, rx) = oneshot::channel();
        match sender.try_send(BackendCommand::HistoryQuery { query: self.request.clone(), reply }) {
            Ok(()) => self.pending = Some(rx),
            Err(e) => {
                self.pending = None;
                self.error = e.to_string();
            },
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &OvTheme,
        cluster: i64,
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

        if self.cluster != cluster {
            let policy_open = self.policy_open;
            self.reset();
            self.policy_open = policy_open;
            self.open = true;
            self.cluster = cluster;
            self.request.cluster = cluster;
            self.load(sender);
        }

        if let Some(result) = poll(&mut self.pending) {
            match result {
                Ok(page) => {
                    if !self.policy_dirty {
                        self.policy = page.policy;
                    }
                    self.page = Some(page);
                },
                Err(e) => self.error = e,
            }
        }

        if let Some(result) = poll(&mut self.detail_pending) {
            match result {
                Ok(v) => self.detail = v,
                Err(e) => self.error = e,
            }
        }

        if let Some(result) = poll(&mut self.policy_pending) {
            match result {
                Ok(()) => {
                    self.policy_dirty = false;
                    self.load(sender);
                },
                Err(e) => self.error = e,
            }
        }

        let mut open = self.open;
        let size = layout::browser_size(ctx);
        let mut reload = false;
        let mut chosen = None;
        let mut timeline = None;

        egui::Modal::new(egui::Id::new("historical_workspace"))
            .frame(layout::browser_frame(theme))
            .backdrop_color(egui::Color32::from_black_alpha(100))
            .show(ctx, |ui| {
            let (_, rect) = ui.allocate_space(size);
            layout::region(ui, "history_window", rect, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                layout::browser_header(ui,
                    theme,
                    "Historical workspace",
                    context,
                    "Read only · last observed state; disconnected periods may be incomplete",
                    &mut open,
                    None);

                layout::browser_tabs(ui, theme, "history_tabs", |ui| {
                    for (mode,
                        label) in [(Mode::State,
                        "State at time"),
                        (Mode::Revisions,
                            "Resource revisions"),
                        (Mode::Activities,
                            "Activities")] {
                        let active = !self.policy_open && self.request.mode == mode;
                        if layout::tab(ui, theme, label, active).clicked() {
                            if self.request.mode != mode {
                                self.request.mode = mode;
                                self.request.page = 0;
                                reload = true;
                            }
                            self.policy_open = false;
                            self.detail_open = false;
                            self.detail_pending = None;
                        }
                    }
                    if layout::tab(ui, theme, "Retention policy", self.policy_open).clicked() {
                        self.policy_open = true;
                    }
                    if ui.button("Raw logs").clicked() {
                        self.open_raw_logs = true;
                    }
                });

                let status = if !self.error.is_empty() {
                    self.error.clone()
                } else if self.policy_pending.is_some() {
                    "Saving retention policy…".into()
                } else if self.pending.is_some() {
                    "Loading observations…".into()
                } else if self.detail_pending.is_some() {
                    "Loading stored object…".into()
                } else {
                    "Read only · local historical data".into()
                };

                let body_id = if self.policy_open {
                    3
                } else if self.detail_open {
                    4
                } else {
                    match self.request.mode {
                        Mode::State => 0,
                        Mode::Revisions => 1,
                        Mode::Activities => 2
                    }
                };

                layout::browser_content(ui, theme, ("history_body", body_id), &status, !self.error.is_empty(), |ui| {
                    if self.policy_open {
                        layout::section(ui, theme, |ui| {
                            ui.label(RichText::new("Storage policy").size(15.0).strong());
                            ui.label(RichText::new("Applies to all tracked contexts.").color(theme.muted));
                            ui.add_enabled_ui(self.policy_pending.is_none() && self.page.is_some(), |ui| {
                                egui::Grid::new("history_policy_fields").num_columns(3).spacing([14.0, 12.0]).show(ui, |ui| {
                                    layout::cell(ui, 210.0, RichText::new("Resource history"));
                                    self.policy_dirty |= ui.add(egui::DragValue::new(&mut self.policy.resource_days).range(1..=3650)).changed();
                                    ui.label("days");
                                    ui.end_row();
                                    layout::cell(ui, 210.0, RichText::new("Structured activities"));
                                    self.policy_dirty |= ui.add(egui::DragValue::new(&mut self.policy.activity_days).range(1..=3650)).changed();
                                    ui.label("days");
                                    ui.end_row();
                                });

                                ui.add(egui::Label::new(RichText::new("Saving applies cleanup immediately. Older revisions may be permanently removed; one baseline per surviving UID is retained. SQLite may reuse freed pages rather than shrink the file.").color(theme.warn)).wrap());
                                ui.horizontal_wrapped(|ui| {
                                    if ui.add_enabled(self.policy_dirty, egui::Button::new("Save and prune")).clicked() {
                                        let (reply, rx) = oneshot::channel();
                                        match sender.try_send(BackendCommand::HistoryPolicy {
                                            policy: self.policy,
                                            reply
                                        }) {
                                            Ok(()) => self.policy_pending = Some(rx),
                                            Err(e) => self.error = e.to_string()
                                        }
                                    }
                                    if ui.add_enabled(self.policy_dirty, egui::Button::new("Discard edits")).clicked() {
                                        if let Some(page) = &self.page {
                                            self.policy = page.policy;
                                            self.policy_dirty = false;
                                        }
                                    }
                                });
                            });
                        });
                        return;
                    }

                    if self.detail_open {
                        layout::section(ui, theme, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Stored normalized object").size(14.0).strong());
                                if ui.add_enabled(!self.detail.is_empty(),
                                    egui::Button::new("Copy")).clicked() {
                                    ui.ctx().copy_text(self.detail.clone());
                                }
                                if ui.button("Back to observations").clicked() {
                                    self.detail_open = false;
                                    self.detail_pending = None;
                                    self.detail.clear();
                                }
                            });

                            ui.label(RichText::new("Read only · stored Fluxion model, not the original Kubernetes YAML.").size(11.0).color(theme.muted));
                            egui::ScrollArea::both().id_salt("history_detail").max_height((size.y * 0.68).max(120.0)).min_scrolled_height((size.y * 0.68).max(120.0)).auto_shrink([false,
                                false]).show(ui,
                                    |ui| {
                                    if self.detail.is_empty() {
                                        ui.label(if self.detail_pending.is_some() {
                                            "Loading stored object…"
                                            } else {
                                                "No stored object available."
                                        });
                                    }
                                    else {
                                        let mut content = self.detail.as_str();
                                        ui.add(egui::TextEdit::multiline(&mut content).font(egui::TextStyle::Monospace).desired_width(ui.available_width()).background_color(theme.terminal_bg).interactive(false));
                                    }
                            });
                        });
                        return;
                    }

                    layout::section(ui, theme, |ui| {
                        ui.label(RichText::new("Find an observation").size(17.0).strong());
                        layout::fields(ui, [
                            ("At time (UTC)", &mut self.time),
                            ("Search resources or activities", &mut self.search_filter),
                        ]);

                        let has_filters = !self.kind_filter.is_empty() || !self.namespace_filter.is_empty();
                        let heading = if has_filters { "Resource filters (set)" } else { "Resource filters" };
                        let id = ui.make_persistent_id("history_extra_filters");
                        super::components::disclosure_header(ui, theme, id, heading, None, &mut self.filters_open, None, false);

                        if self.filters_open {
                            layout::fields(ui, [("Namespace", &mut self.namespace_filter)]);
                            super::components::combo("history_kind").width(160.0)
                                .selected_text(if self.kind_filter.is_empty() {
                                "All kinds"
                                } else {
                                    self.kind_filter.as_str()
                            })
                                .show_ui(ui, |ui| {
                                for kind in std::iter::once("").chain(crate::activity::ResourceKind::all_resource_kinds().iter().map(|kind| kind.as_str())) {
                                    ui.selectable_value(&mut self.kind_filter, kind.to_owned(), if kind.is_empty() {
                                        "All kinds"
                                        } else {
                                            kind
                                    });
                                }
                            });
                        }

                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Now").clicked() {
                                self.request.at = history::now();
                                self.time = format_time(self.request.at);
                                self.apply_filters();
                                reload = true;
                            }

                            if ui.add(egui::Button::new("Search history").fill(theme.selection)).clicked() {
                                match chrono::DateTime::parse_from_rfc3339(&self.time) {
                                    Ok(t) if t.timestamp_millis() <= history::now() => {
                                        self.request.at = t.timestamp_millis();
                                        self.apply_filters();
                                        reload = true;
                                    }
                                    _ => self.error = "Enter a valid RFC3339 time no later than now".into(),
                                }
                            }

                            if ui.button("Reset filters").clicked() {
                                self.clear_filters();
                                self.request.uid = None;
                                self.request.page = 0;
                                reload = true;
                            }

                            if self.request.uid.is_some() && ui.button("Clear UID filter").clicked() {
                                self.request.uid = None;
                                self.request.page = 0;
                                reload = true;
                            }
                        });

                        if !self.request.kind.is_empty() || !self.request.namespace.is_empty() || !self.request.search.is_empty() {
                            ui.add(egui::Label::new(RichText::new(format!("Applied: {} · {} · {}",
                                if self.request.kind.is_empty() { "All kinds" } else { &self.request.kind },
                                if self.request.namespace.is_empty() { "All namespaces" } else { &self.request.namespace },
                                if self.request.search.is_empty() { "Any text" } else { &self.request.search },
                            )).color(theme.muted)).wrap());
                        }

                        if let Some(uid) = &self.request.uid {
                            layout::cell(ui,
                                ui.available_width(),
                                RichText::new(format!("UID filter: {uid}")).monospace().size(11.0).color(theme.muted));
                        }
                    });

                    if reload {
                        self.load(sender);
                        reload = false;
                    }

                    layout::section(ui, theme, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Observations").size(14.0).strong());
                            ui.label(RichText::new(format!("As of {}", format_time(self.request.at))).size(11.0).color(theme.muted));
                        });

                        let coverage = self.page.as_ref().map(|page| page.coverage.as_str()).unwrap_or("Coverage will appear after the query completes.");
                        ui.add(egui::Label::new(RichText::new(coverage).size(12.0).color(theme.muted)).wrap());
                        let table_height = (size.y * 0.51).clamp(145.0, 410.0);

                        let widths = layout::table_widths(ui.available_width() - 16.0, [162.0, 100.0, 98.0, 160.0, 82.0, 140.0], 8.0);

                        egui::ScrollArea::both().id_salt(("history_rows",
                            self.revision)).max_height(table_height).min_scrolled_height(table_height).auto_shrink([false,
                            false]).show(ui,
                                |ui| {
                                let Some(page) = &self.page else {
                                    ui.label(if self.pending.is_some() {
                                        "Loading observations…"
                                        } else {
                                            "No results. Apply the query to retry."
                                    });
                                    return;
                                };

                                if !page.available {
                                    ui.colored_label(theme.warn,
                                        "History unavailable: cluster identity could not be verified.");
                                    return;
                                }

                                if page.rows.is_empty() && page.activities.is_empty() {
                                    ui.label(RichText::new("No matching observations retained.").color(theme.muted));
                                    return;
                                }

                                if self.request.mode == Mode::Activities {
                                    egui::Grid::new("history_activity_grid").num_columns(4).min_col_width(0.0).striped(true).spacing([8.0,
                                        4.0]).show(ui,
                                            |ui| {
                                            for (label,
                                                w) in [("Time (UTC)",
                                                182.0),
                                                ("Activity",
                                                    122.0),
                                                ("Resource",
                                                    208.0),
                                                ("Description",
                                                    320.0)] {
                                                layout::cell(ui,
                                                    w,
                                                    RichText::new(label).size(11.0).color(theme.muted));
                                            }
                                            ui.end_row();
                                            for a in &page.activities {
                                                layout::cell(ui, 182.0, RichText::new(format_time(a.at)).monospace().size(11.0).color(theme.muted));
                                                layout::cell(ui, 122.0, RichText::new(&a.category).monospace().size(11.0).color(theme.secondary()));
                                                layout::cell(ui,
                                                    208.0,
                                                    RichText::new(format!("{} {}/{}",
                                                        a.kind.as_deref().unwrap_or(""),
                                                        a.namespace.as_deref().unwrap_or(""),
                                                        a.name.as_deref().unwrap_or(""))).monospace().size(11.0));
                                                layout::log_message(ui, theme, 320.0, &a.detail);
                                                ui.end_row();
                                            }
                                    });
                                } else {
                                    egui::Grid::new("history_resource_grid").num_columns(6).min_col_width(0.0).striped(true).spacing([8.0,
                                        4.0]).show(ui,
                                            |ui| {
                                            for (label,
                                                w) in ["Time (UTC)",
                                                "Kind",
                                                "Namespace",
                                                "Resource",
                                                "Change",
                                                "Actions"].into_iter().zip(widths) {
                                                layout::cell(ui,
                                                    w,
                                                    RichText::new(label).size(11.0).color(theme.muted));
                                            }
                                            ui.end_row();
                                            for row in &page.rows {
                                                layout::cell(ui, widths[0], RichText::new(format_time(row.at)).monospace().size(11.0).color(theme.muted));
                                                layout::cell(ui, widths[1], RichText::new(&row.kind).size(11.0));
                                                layout::copy_cell(ui, widths[2], RichText::new(row.namespace.as_deref().unwrap_or("—")).size(11.0));
                                                layout::copy_cell(ui, widths[3], RichText::new(&row.name).monospace().size(11.0));
                                                layout::cell(ui, widths[4], RichText::new(&row.event).size(11.0).color(theme.secondary()));
                                                let (_, actions_rect) = ui.allocate_space(egui::vec2(widths[5], 28.0));
                                                layout::region(ui, ("history_actions", row.id), actions_rect, |ui| {
                                                    ui.horizontal(|ui| {
                                                        if ui.small_button("Inspect").clicked() {
                                                            chosen = Some(row.id);
                                                        }
                                                        if ui.small_button("Timeline").clicked() {
                                                            timeline = Some(row.uid.clone());
                                                        }
                                                    });
                                                });
                                                ui.end_row();
                                            }
                                    });
                                }
                        });

                        if self.request.page > 0 || self.page.as_ref().is_some_and(|p| p.more) {
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.add_enabled(self.request.page > 0 && self.pending.is_none(),
                                    egui::Button::new("Previous")).clicked() {
                                    self.request.page -= 1;
                                    reload = true;
                                }
                                ui.label(format!("Page {}", self.request.page+1));
                                if ui.add_enabled(self.page.as_ref().is_some_and(|p|p.more) && self.pending.is_none(),
                                    egui::Button::new("Next")).clicked() {
                                    self.request.page += 1;
                                    reload = true;
                                }
                            });
                        }
                    });

                });
            });
        });

        self.open = open;

        if let Some(uid) = timeline {
            self.request.uid = Some(uid);
            self.clear_filters();
            self.request.mode = Mode::Revisions;
            self.request.page = 0;
            reload = true;
        }
        if reload {
            self.load(sender);
        } else if let Some(event) = chosen {
            self.detail.clear();
            self.detail_open = true;
            let (reply, rx) = oneshot::channel();
            match sender.try_send(BackendCommand::HistoryDetail { cluster, event, reply }) {
                Ok(()) => self.detail_pending = Some(rx),
                Err(e) => {
                    self.detail_pending = None;
                    self.error = e.to_string();
                },
            }
        }
    }
}
