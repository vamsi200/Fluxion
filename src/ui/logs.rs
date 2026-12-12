use egui::{Align2, Color32, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, panel};
use k8s_openapi::serde_json;

use crate::{
    activity::{ActivitySource, Severity},
    app::workspace::{DockPane, DockTab},
    render_panel_content,
    ui::{
        OvTheme,
        terminal::{TerminalSession, terminal_view},
    },
};

const LOG_INSET: i8 = 12;

const RANGES: [&str; 1] = ["Live snapshot"];
const SEVERITY_TYPES: [Severity; 7] = [
    Severity::Trace,
    Severity::Debug,
    Severity::Info,
    Severity::Warn,
    Severity::Error,
    Severity::Fatal,
    Severity::Unknown,
];

const ACTIVITY_SOURCE: [ActivitySource; 4] = [
    ActivitySource::Log,
    ActivitySource::KubernetesEvent,
    ActivitySource::Derived,
    ActivitySource::Audit,
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum DockLayout {
    #[default]
    Bottom,
    Right,
    Floating,
    Maximized,
}

impl DockLayout {
    pub const ALL: [DockLayout; 4] = [Self::Bottom, Self::Right, Self::Floating, Self::Maximized];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Right => "Right",
            Self::Floating => "Floating",
            Self::Maximized => "Maximized",
        }
    }
}

pub struct LogSession {
    pub id: String,      // "logs:checkout-api-7d9f-2xqk9"
    pub kind: String,    // "logs" | "shell" | "port"
    pub title: String,   // resource name shown in the tab
    pub command: String, // the example kubectl command
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LogLevel {
    #[default]
    Info,
    Warn,
    Error,
    Trace,
    Debug,
    Fatal,
    Unknown,
}

#[derive(Default, PartialEq, Debug)]
pub struct LogLine {
    pub time: String,
    pub source: String, // pod name or UID
    pub container: String,
    pub level: LogLevel,
    pub message: String,
}

#[derive(Default)]
pub struct OpEntry {
    pub time: String,
    pub context: String,
    pub kind: String, // "LOGS", "OPEN", "SNAPSHOT"...
    pub name: String,
}

pub struct LogPane {
    pub open: bool,
    pub layout: DockLayout,
    pub sessions: Vec<LogSession>,
    pub active: DockTab,
    pub range: usize,          // index into RANGES
    pub scope_namespace: bool, // false = selected resource, true = namespace
    pub container_sel: ContainerSelection,
    pub log_type: LogType,
    pub query: String,
    pub operations_log: OperationsLog,
    pub following: bool,
    pub reset_scroll: bool,
    pub scrolled_away: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerSelection {
    All,
    Single(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogType {
    All,
    Severity(Severity),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationsLog {
    All,
    ActivitySource(ActivitySource),
    Commands,
}

impl Default for LogPane {
    fn default() -> Self {
        Self {
            open: false,
            layout: DockLayout::Bottom,
            sessions: vec![],
            active: DockTab::Operations,
            range: 0,
            scope_namespace: false,
            container_sel: ContainerSelection::All,
            log_type: LogType::All,
            query: String::new(),
            operations_log: OperationsLog::All,
            following: true,
            reset_scroll: true,
            scrolled_away: false,
        }
    }
}

impl LogPane {
    pub fn open_session(&mut self, id: String, kind: &str, title: String, command: String) {
        if !self.sessions.iter().any(|s| s.id == id) {
            self.sessions.push(LogSession {
                id: id.clone(),
                kind: kind.into(),
                title,
                command,
            });
        }
        self.active = DockTab::Logs(id);
        self.open = true;
    }

    pub fn open_operations(&mut self) {
        self.active = DockTab::Operations;
        self.open = true;
    }
}

pub fn log_tab(
    ui: &mut egui::Ui,
    t: &OvTheme,
    text: &str,
    active: bool,
    closable: bool,
) -> (bool, bool) {
    let color = if active { t.accent } else { t.value };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(11.0), color);
    let w = galley.size().x + if closable { 40.0 } else { 24.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());

    let bg = if active || resp.hovered() {
        t.raised
    } else {
        t.card_bg
    };

    ui.painter().rect_filled(rect, 0.0, bg);
    if active {
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0));
        ui.painter().rect_filled(bar, 0.0, t.accent);
    }
    ui.painter()
        .vline(rect.right(), rect.y_range(), Stroke::new(1.0, t.card_border));
    ui.painter().galley(
        Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );

    let mut close_clicked = false;
    if closable {
        let x_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 13.0, rect.center().y),
            Vec2::splat(24.0),
        );
        let x_resp = ui.interact(x_rect, resp.id.with("close"), Sense::click());
        ui.painter().text(
            x_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::monospace(12.0),
            if x_resp.hovered() { t.err } else { t.muted },
        );
        close_clicked = x_resp
            .on_hover_text("Close session")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }

    (resp.clicked() && !close_clicked, close_clicked)
}

impl LogLevel {
    pub fn detect(message: &str) -> Self {
        fn parse(level: &str) -> Option<LogLevel> {
            Some(match level.to_ascii_lowercase().as_str() {
                "trace" => LogLevel::Trace,
                "debug" => LogLevel::Debug,
                "info" | "information" => LogLevel::Info,
                "warn" | "warning" => LogLevel::Warn,
                "error" => LogLevel::Error,
                "fatal" | "panic" | "critical" => LogLevel::Fatal,
                _ => return None,
            })
        }

        if let Ok(value) = serde_json::from_str::<serde_json::Value>(message) {
            for key in ["level", "severity", "log.level", "lvl"] {
                if let Some(level) = value.get(key).and_then(|v| v.as_str()).and_then(parse) {
                    return level;
                }
            }
        }

        for token in message.split_whitespace().take(4) {
            let token = token.trim_matches(|c: char| c == '[' || c == ']' || c == ':' || c == ',');
            let level = token
                .strip_prefix("level=")
                .or_else(|| token.strip_prefix("severity="))
                .unwrap_or(token);
            if let Some(level) = parse(level.trim_matches('"')) {
                return level;
            }
        }
        Self::Unknown
    }

    pub fn severity(self) -> Severity {
        match self {
            Self::Trace => Severity::Trace,
            Self::Debug => Severity::Debug,
            Self::Info => Severity::Info,
            Self::Warn => Severity::Warn,
            Self::Error => Severity::Error,
            Self::Fatal => Severity::Fatal,
            Self::Unknown => Severity::Unknown,
        }
    }
}

impl LogLine {
    pub fn from_live(row: crate::app::query::LiveLogRow) -> Self {
        let raw = row.log.message;
        let message = raw
            .split_once(' ')
            .filter(|(prefix, _)| chrono::DateTime::parse_from_rfc3339(prefix).is_ok())
            .map(|(_, body)| body.to_owned())
            .unwrap_or(raw);
        Self {
            time: chrono::DateTime::<chrono::Utc>::from_timestamp_millis(row.log.timestamp)
                .filter(|_| row.log.timestamp != 0)
                .map(|t| t.to_rfc3339())
                .unwrap_or_else(|| "—".into()),
            source: row.pod_name,
            container: row.container,
            level: LogLevel::detect(&message),
            message,
        }
    }
}

fn level_color(t: &OvTheme, l: LogLevel) -> Color32 {
    match l {
        LogLevel::Info => t.ok,
        LogLevel::Warn => t.warn,
        LogLevel::Error | LogLevel::Fatal => t.err,
        LogLevel::Trace | LogLevel::Debug | LogLevel::Unknown => t.muted,
    }
}

#[derive(Debug, PartialEq)]
pub enum PageActions {
    LoadPrevPage(u16),
    LoadNextPage { index: u16, cursor: i64 },
}

// Distinguish explicit pause from automatic pause caused by scrolling.
fn update_follow_position(pane: &mut LogPane, offset: f32) {
    if offset > 8.0 && pane.following {
        pane.following = false;
        pane.scrolled_away = true;
    } else if offset <= 8.0 && pane.scrolled_away {
        pane.following = true;
        pane.scrolled_away = false;
    }
}

pub fn logs_content(
    ui: &mut egui::Ui,
    t: &OvTheme,
    pane: &mut LogPane,
    lines: &[LogLine],
    container_names: &[String],
    page_no: &mut u16,
    next_cursor: Option<i64>,
) -> Option<PageActions> {
    use crate::ui::layout;
    let mut action = None;
    let (_, area) = ui.allocate_space(ui.available_size().max(Vec2::ZERO));
    let show_pager = *page_no > 0 || next_cursor.is_some();
    let footer_height = if show_pager {
        36.0_f32.min(area.height())
    } else {
        0.0
    };
    let split = area.bottom() - footer_height;
    let body = Rect::from_min_max(area.min, egui::pos2(area.right(), split));
    let footer = Rect::from_min_max(egui::pos2(area.left(), split), area.max);

    let mut visible_count = 0;
    layout::region(ui, "live_log_content", body, |ui| {
        // All filter widgets use a stable row layout and bounded widths.
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        egui::Frame::NONE.fill(t.card_bg).inner_margin(Margin::symmetric(LOG_INSET, 5)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let compact = ui.available_width() < 420.0;
                ui.label(RichText::new("Container logs").strong().color(t.title));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if *page_no == 0 {
                        let label = match (pane.following, compact) {
                            (true, true) => "Pause",
                            (false, true) => "Resume",
                            (true, false) => "Pause following",
                            (false, false) => "Resume following",
                        };
                        let width = if compact { 84.0 } else { 132.0 };
                        if ui.add_sized([width, 24.0], egui::Button::new(label))
                            .on_hover_text("Newest entries appear at the top. Pause to read without shifting rows.")
                            .clicked()
                        {
                            pane.following = !pane.following;
                            pane.reset_scroll = pane.following;
                            pane.scrolled_away = false;
                        }
                    }
                    if !compact {
                        ui.label(RichText::new("Live output · not captured").size(10.0).color(t.muted));
                    }
                });
            });
        });

        if ui.available_height() >= 38.0 {
            egui::Frame::NONE
                .fill(t.background())
                .inner_margin(Margin::symmetric(LOG_INSET, 5))
                .show(ui, |ui| {
                    let narrow = ui.available_width() < 540.0;
                    let available = ui.available_width();
                    let scope = match &pane.container_sel {
                        ContainerSelection::All => "All containers",
                        ContainerSelection::Single(name) => name.as_str(),
                    };
                    let short = crate::ui::layout::short_label(scope, 18);

                    ui.horizontal_wrapped(|ui| {
                        super::components::combo("resource_scope")
                            .width(125.0)
                            .selected_text(short)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut pane.container_sel,
                                    ContainerSelection::All,
                                    "All containers",
                                );
                                for name in container_names {
                                    ui.selectable_value(
                                        &mut pane.container_sel,
                                        ContainerSelection::Single(name.clone()),
                                        name,
                                    );
                                }
                            });

                        super::components::combo("log_type_scope")
                            .width(100.0)
                            .selected_text(match &pane.log_type {
                                LogType::All => "All levels",
                                LogType::Severity(sev) => sev.as_ref(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut pane.log_type, LogType::All, "All levels");
                                for sev in SEVERITY_TYPES.iter() {
                                    ui.selectable_value(
                                        &mut pane.log_type,
                                        LogType::Severity(sev.clone()),
                                        sev.as_ref(),
                                    );
                                }
                            });

                        if !narrow {
                            ui.add_sized(
                                [(available - 296.0).max(80.0), 24.0],
                                egui::TextEdit::singleline(&mut pane.query)
                                    .hint_text("Search messages…"),
                            );
                        }
                    });

                    if narrow {
                        ui.add_sized(
                            [ui.available_width().max(1.0), 24.0],
                            egui::TextEdit::singleline(&mut pane.query)
                                .hint_text("Search messages…"),
                        );
                    }
                });
        }

        let query = pane.query.to_lowercase();
        let filtered: Vec<_> = lines
            .iter()
            .filter(|x| query.is_empty() || x.message.to_lowercase().contains(&query))
            .filter(|x| match &pane.container_sel {
                ContainerSelection::All => true,
                ContainerSelection::Single(n) => &x.container == n,
            })
            .filter(|x| match &pane.log_type {
                LogType::All => true,
                LogType::Severity(s) => &x.level.severity() == s,
            })
            .collect();

        visible_count = filtered.len();
        let h = ui.available_height().max(0.0);
        if h < 12.0 {
            return;
        }

        let message_width = (ui.available_width()
            - 2.0 * f32::from(LOG_INSET)
            - 182.0
            - 180.0
            - 100.0
            - 65.0
            - 52.0)
            .max(280.0);
        let mut scroll = egui::ScrollArea::both()
            .id_salt(("log_body", *page_no))
            .max_height(h)
            .auto_shrink([false, false]);

        let reset = std::mem::take(&mut pane.reset_scroll);
        if reset {
            scroll = scroll.vertical_scroll_offset(0.0);
        }

        let output = scroll.show(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin::symmetric(LOG_INSET, 0)).show(ui, |ui| {
                egui::Grid::new("log_grid")
                    .num_columns(5)
                    .min_col_width(0.0)
                    .striped(true)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        for (label, w) in [
                            ("Time (UTC)", 182.0),
                            ("Source", 180.0),
                            ("Container", 100.0),
                            ("Level", 65.0),
                            ("Message", message_width),
                        ] {
                            layout::cell(ui, w, RichText::new(label).size(11.0).color(t.muted));
                        }
                        ui.end_row();
                        for l in &filtered {
                            let mono = |s: &str, c: Color32| {
                                RichText::new(s).monospace().size(11.0).color(c)
                            };
                            layout::cell(ui, 182.0, mono(&l.time, t.muted));
                            layout::copy_cell(ui, 180.0, mono(&l.source, t.link()));
                            layout::copy_cell(ui, 100.0, mono(&l.container, t.value));
                            let level = match l.level {
                                LogLevel::Info => "INFO",
                                LogLevel::Warn => "WARN",
                                LogLevel::Error => "ERROR",
                                LogLevel::Trace => "TRACE",
                                LogLevel::Debug => "DEBUG",
                                LogLevel::Fatal => "FATAL",
                                LogLevel::Unknown => "UNKNOWN",
                            };
                            layout::cell(ui, 65.0, mono(level, level_color(t, l.level)));
                            layout::log_message_search(
                                ui,
                                t,
                                message_width,
                                &l.message,
                                &pane.query,
                            );
                            ui.end_row();
                        }
                    });
                if filtered.is_empty() {
                    let message = if lines.is_empty() {
                        "No log output received on this page yet."
                    } else {
                        "No log lines match the current filters."
                    };
                    ui.label(RichText::new(message).color(t.muted));
                }
            });
        });
        if *page_no == 0 && !reset {
            // The newest page is ordered descending. Freeze it once the user
            // leaves the top, and resume when they deliberately return there.
            let offset = output.state.offset.y;
            update_follow_position(pane, offset);
        }
    });

    if show_pager {
        // The pager is not a child of the scroll area. Its y-coordinate cannot be
        // affected by the number, width, or height of log lines in the current page.
        ui.painter().rect_filled(footer, 0.0, t.card_bg);
        ui.painter()
            .hline(footer.x_range(), footer.top(), Stroke::new(1.0, t.card_border));
        layout::region(
            ui,
            "live_log_pager",
            footer.shrink2(egui::vec2(f32::from(LOG_INSET).min(footer.width() * 0.5), 4.0)),
            |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(*page_no > 0, egui::Button::new("Newer")).clicked() {
                        action = Some(PageActions::LoadPrevPage(page_no.saturating_sub(1)));
                    }
                    ui.label(
                        RichText::new(format!("Page {}", u32::from(*page_no) + 1))
                            .size(11.0)
                            .color(t.muted),
                    );
                    if ui.add_enabled(next_cursor.is_some(), egui::Button::new("Older")).clicked() {
                        if let Some(cursor) = next_cursor {
                            action = Some(PageActions::LoadNextPage {
                                index: page_no.saturating_add(1),
                                cursor,
                            });
                        }
                    }
                    layout::cell(
                        ui,
                        ui.available_width().max(1.0),
                        RichText::new(format!("{} / {} lines", visible_count, lines.len()))
                            .size(11.0)
                            .color(t.muted),
                    );
                });
            },
        );
    }
    action
}

pub fn operations_content(
    ui: &mut egui::Ui,
    t: &OvTheme,
    ops: &[OpEntry],
    _operations_log: &mut OperationsLog,
) {
    use crate::ui::layout;
    egui::Frame::NONE
        .fill(t.card_bg)
        .inner_margin(Margin::symmetric(LOG_INSET, 5))
        .show(ui, |ui| {
            ui.label(RichText::new("Operations log").strong().color(t.title));
            ui.label(
                RichText::new("API request equivalents · not executed shell commands")
                    .size(10.0)
                    .color(t.muted),
            );
        });

    let id = ui.make_persistent_id("operations_search");
    let mut query = ui.ctx().data_mut(|d| d.get_temp::<String>(id).unwrap_or_default());

    egui::Frame::NONE.inner_margin(Margin::symmetric(LOG_INSET, 5)).show(ui, |ui| {
        ui.add_sized(
            [ui.available_width().max(1.0), 24.0],
            egui::TextEdit::singleline(&mut query).hint_text("Search operations…"),
        );
    });

    ui.ctx().data_mut(|d| d.insert_temp(id, query.clone()));
    let term = query.to_lowercase();
    let message_width =
        (ui.available_width() - 2.0 * f32::from(LOG_INSET) - 182.0 - 155.0 - 120.0 - 44.0)
            .max(320.0);

    let h = ui.available_height().max(0.0);
    if h < 12.0 {
        return;
    }

    egui::ScrollArea::both()
        .id_salt("operations_rows")
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin::symmetric(LOG_INSET, 0)).show(ui, |ui| {
                egui::Grid::new("operations_grid")
                    .striped(true)
                    .num_columns(4)
                    .min_col_width(0.0)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        for (name, w) in [
                            ("Time (UTC)", 182.0),
                            ("Context", 155.0),
                            ("Operation", 120.0),
                            ("Request equivalent", message_width),
                        ] {
                            layout::cell(ui, w, RichText::new(name).size(11.0).color(t.muted));
                        }
                        ui.end_row();
                        for op in ops.iter().rev().filter(|o| {
                            term.is_empty()
                                || format!("{} {} {}", o.context, o.kind, o.name)
                                    .to_lowercase()
                                    .contains(&term)
                        }) {
                            layout::cell(
                                ui,
                                182.0,
                                RichText::new(&op.time).monospace().size(11.0).color(t.muted),
                            );
                            layout::copy_cell(
                                ui,
                                155.0,
                                RichText::new(&op.context).monospace().size(11.0).color(t.link()),
                            );
                            layout::cell(
                                ui,
                                120.0,
                                RichText::new(&op.kind).monospace().size(11.0).color(t.secondary()),
                            );
                            layout::log_message(ui, t, message_width, &op.name);
                            ui.end_row();
                        }
                    });
                if ops.is_empty() {
                    ui.label(
                        RichText::new("No operations recorded in this session.").color(t.muted),
                    );
                }
            });
        });
}
