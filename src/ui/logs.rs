use egui::{Align2, Color32, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, panel};

use crate::{
    activity::{ActivitySource, Severity},
    app::workspace::{DockPane, DockTab},
    render_panel_content,
    ui::{
        OvTheme,
        terminal::{TerminalSession, terminal_view},
    },
};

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
}

#[derive(Default, PartialEq, Debug)]
pub struct LogLine {
    pub time: String,
    pub source: String, // pod name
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
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::monospace(10.0), color);
    let w = galley.size().x + if closable { 36.0 } else { 22.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());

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
    ui.painter().vline(
        rect.right(),
        rect.y_range(),
        Stroke::new(1.0, t.card_border),
    );
    ui.painter().galley(
        Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );

    let mut close_clicked = false;
    if closable {
        let x_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 13.0, rect.center().y),
            Vec2::splat(16.0),
        );
        let x_resp = ui.interact(x_rect, resp.id.with("close"), Sense::click());
        ui.painter().text(
            x_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::monospace(12.0),
            if x_resp.hovered() { t.err } else { t.muted },
        );
        close_clicked = x_resp.clicked();
    }

    (resp.clicked() && !close_clicked, close_clicked)
}

fn level_color(t: &OvTheme, l: LogLevel) -> Color32 {
    match l {
        LogLevel::Info => t.ok,
        LogLevel::Warn => t.warn,
        LogLevel::Error => t.err,
    }
}

#[derive(Debug, PartialEq)]
pub enum PageActions {
    LoadPrevPage(u16),
    LoadNextPage(u16),
}

pub fn logs_content(
    ui: &mut egui::Ui,
    t: &OvTheme,
    pane: &mut LogPane,
    lines: &[LogLine],
    container_names: &[String],
    page_no: &mut u16,
) -> Option<PageActions> {
    let query = pane.query.to_lowercase();
    let mut action = None;
    let filtered_lines: Vec<&LogLine> = lines
        .iter()
        .filter(|x| x.message.contains(&query))
        .collect();

    egui::Frame::NONE
        .fill(t.terminal_bg)
        .inner_margin(Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.allocate_ui_with_layout(
                ui.available_size(),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::both()
                        .id_salt("log_body")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;

                                egui::ComboBox::from_id_salt("log_range")
                                    .selected_text(
                                        RichText::new(RANGES[pane.range]).monospace().size(10.0),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (i, r) in RANGES.iter().enumerate() {
                                            ui.selectable_value(&mut pane.range, i, *r);
                                        }
                                    });

                                egui::ComboBox::from_id_salt("log_scope")
                                    .selected_text(
                                        RichText::new(if pane.scope_namespace {
                                            "Namespace"
                                        } else {
                                            "Selected resource"
                                        })
                                        .monospace()
                                        .size(10.0),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut pane.scope_namespace,
                                            false,
                                            "Selected resource",
                                        );

                                        ui.selectable_value(
                                            &mut pane.scope_namespace,
                                            true,
                                            "Namespace",
                                        );
                                    });

                                egui::ComboBox::from_id_salt("resource_scope")
                                    .selected_text(
                                        RichText::new(match &pane.container_sel {
                                            ContainerSelection::All => "All Containers",
                                            ContainerSelection::Single(name) => name.as_str(),
                                        })
                                        .monospace()
                                        .size(10.0),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut pane.container_sel,
                                            ContainerSelection::All,
                                            "All Containers",
                                        );

                                        for name in container_names.iter() {
                                            ui.selectable_value(
                                                &mut pane.container_sel,
                                                ContainerSelection::Single(name.clone()),
                                                name,
                                            );
                                        }
                                    });

                                egui::ComboBox::from_id_salt("log_type_scope")
                                    .selected_text(
                                        RichText::new(match &pane.log_type {
                                            LogType::All => "All",
                                            LogType::Severity(sev) => sev.as_ref(),
                                        })
                                        .monospace()
                                        .size(10.0),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut pane.log_type,
                                            LogType::All,
                                            "All",
                                        );

                                        for name in SEVERITY_TYPES.iter() {
                                            ui.selectable_value(
                                                &mut pane.log_type,
                                                LogType::Severity(name.clone()),
                                                name.as_ref(),
                                            );
                                        }
                                    });

                                ui.label(
                                    RichText::new(format!("{} targets", lines.len()))
                                        .monospace()
                                        .size(10.0)
                                        .color(t.muted),
                                );

                                ui.add(
                                    egui::TextEdit::singleline(&mut pane.query)
                                        .hint_text("Search Messages")
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(180.0),
                                );
                            });

                            ui.add_space(6.0);

                            egui::Grid::new("log_grid")
                                .num_columns(5)
                                .spacing([14.0, 5.0])
                                .show(ui, |ui| {
                                    for l in filtered_lines {
                                        let mono = |s: &str, c: Color32| {
                                            RichText::new(s).monospace().size(12.0).color(c)
                                        };

                                        ui.label(mono(&l.time, t.muted));
                                        ui.label(mono(&l.source, t.muted));
                                        ui.label(mono(&l.container, t.value));

                                        let lvl = match l.level {
                                            LogLevel::Info => "INFO",
                                            LogLevel::Warn => "WARN",
                                            LogLevel::Error => "ERROR",
                                        };

                                        ui.label(mono(lvl, level_color(t, l.level)));
                                        ui.label(mono(&l.message, t.value));
                                        ui.end_row();
                                    }
                                });

                            ui.horizontal(|ui| {
                                if ui.button("Previous").clicked() && *page_no > 0 {
                                    action = Some(PageActions::LoadPrevPage(*page_no - 1));
                                }

                                ui.label(format!("Page {}", *page_no + 1));

                                if ui.button("Next").clicked() {
                                    action = Some(PageActions::LoadNextPage(*page_no + 1));
                                }
                            });
                        });
                },
            );
        });

    action
}

pub fn operations_content(
    ui: &mut egui::Ui,
    t: &OvTheme,
    ops: &[OpEntry],
    operations_log: &mut OperationsLog,
) {
    ui.label(
        RichText::new("Kubernetes events · Fluxion observations · audit records · UI actions")
            .monospace()
            .size(10.0)
            .color(t.muted),
    );

    ui.add_space(6.0);

    for op in ops {
        ui.label(
            RichText::new(format!("{} · {} · {}", op.time, op.context, op.kind))
                .monospace()
                .size(10.0)
                .color(t.muted),
        );

        ui.label(
            RichText::new(&op.name)
                .monospace()
                .size(11.0)
                .color(t.value),
        );

        ui.add_space(3.0);
        ui.separator();
        ui.add_space(3.0);
    }

    egui::ComboBox::from_id_salt("operations_log")
        .selected_text(match operations_log {
            OperationsLog::All => RichText::new("All Sources"),
            OperationsLog::ActivitySource(rs) => RichText::new(rs.as_ref()),
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(operations_log, OperationsLog::All, "All Sources");

            for name in &ACTIVITY_SOURCE {
                ui.selectable_value(
                    operations_log,
                    OperationsLog::ActivitySource(name.clone()),
                    name.as_ref(),
                );
            }
        });
}
