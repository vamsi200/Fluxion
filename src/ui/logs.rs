use egui::{Align2, Color32, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use crate::{
    activity::{ActivitySource, Severity},
    ui::OvTheme,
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
pub enum LogLayout {
    #[default]
    Bottom,
    Right,
    Floating,
    Maximized,
}

impl LogLayout {
    const ALL: [LogLayout; 4] = [Self::Bottom, Self::Right, Self::Floating, Self::Maximized];
    fn label(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Right => "Right",
            Self::Floating => "Floating",
            Self::Maximized => "Maximized",
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum LogTab {
    Session(String), // session id
    Operations,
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
    pub layout: LogLayout,
    pub sessions: Vec<LogSession>,
    pub active: LogTab,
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
            layout: LogLayout::Bottom,
            sessions: vec![],
            active: LogTab::Operations,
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
        self.active = LogTab::Session(id);
        self.open = true;
    }

    pub fn open_operations(&mut self) {
        self.active = LogTab::Operations;
        self.open = true;
    }
}

fn log_tab(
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

pub fn logs_content(
    ui: &mut egui::Ui,
    t: &OvTheme,
    pane: &mut LogPane,
    lines: &[LogLine],
    ops: &[OpEntry],
    container_names: &[String],
) {
    let mut close: Option<String> = None;
    let mut activate: Option<LogTab> = None;
    let mut hide = false;
    let mut toggle_max = false;

    //FIX: Change this later
    let query = pane.query.to_lowercase();
    let filtered_lines: Vec<&LogLine> = lines
        .iter()
        .filter(|x| x.message.contains(&query))
        .collect();

    egui::Frame::NONE.fill(t.card_bg).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal(|ui| {
            ui.set_height(30.0);

            for s in &pane.sessions {
                let active = pane.active == LogTab::Session(s.id.clone());
                let title: String = s.title.chars().take(20).collect();
                let (clicked, closed) =
                    log_tab(ui, t, &format!("{} · {}", s.kind, title), active, true);
                if clicked {
                    activate = Some(LogTab::Session(s.id.clone()));
                }
                if closed {
                    close = Some(s.id.clone());
                }
            }

            let (clicked, _) = log_tab(
                ui,
                t,
                "Operations Log",
                pane.active == LogTab::Operations,
                false,
            );
            if clicked {
                activate = Some(LogTab::Operations);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.add_space(6.0);
                if ui
                    .add(egui::Button::new(RichText::new("×").color(t.muted)).frame(false))
                    .on_hover_text("Hide")
                    .clicked()
                {
                    hide = true;
                }
                egui::ComboBox::from_id_salt("log_layout")
                    .width(90.0)
                    .selected_text(RichText::new(pane.layout.label()).monospace().size(10.0))
                    .show_ui(ui, |ui| {
                        for l in LogLayout::ALL {
                            ui.selectable_value(&mut pane.layout, l, l.label());
                        }
                    });
                if ui
                    .add(egui::Button::new(RichText::new("⛶ ").color(t.muted)).frame(false))
                    .on_hover_text("Maximize / restore")
                    .clicked()
                {
                    toggle_max = true;
                }
            });
        });
    });
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, t.card_border),
    );

    // body
    egui::Frame::NONE
        .fill(t.terminal_bg)
        .inner_margin(Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::both()
                .id_salt("log_body")
                .auto_shrink([false, false])
                .show(ui, |ui| match &pane.active {
                    LogTab::Operations => {
                        ui.label(
                            RichText::new("Kubernetes events · Fluxion observations · audit records · UI actions")
                                .monospace()
                                .size(10.0)
                                .color(t.muted),
                        );
                        ui.add_space(6.0);
                        for op in ops {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    op.time, op.context, op.kind
                                ))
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
                        egui::ComboBox::from_id_salt("operations_log").selected_text(
                            match &pane.operations_log {
                                OperationsLog::All => RichText::new("All Sources"),
                                OperationsLog::ActivitySource(rs) => RichText::new(rs.as_ref())
                            }).show_ui(ui, |ui| {

                            ui.selectable_value(&mut pane.operations_log, OperationsLog::All, "All Sources");
                            for name in &ACTIVITY_SOURCE {
                                ui.selectable_value(&mut pane.operations_log, OperationsLog::ActivitySource(name.clone()), name.as_ref());
                            }
                        });
                    }
                    LogTab::Session(id) => {
                        let Some(session) = pane.sessions.iter().find(|s| &s.id == id) else {
                            return;
                        };
                        let command = session.command.clone();
                        let is_logs = session.kind == "logs";

                        if is_logs {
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

                                        for name in container_names.iter(){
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

                                        for name in SEVERITY_TYPES.iter(){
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
                                )
                            });
                            ui.add_space(6.0);
                        }

                        ui.label(RichText::new(command).monospace().size(10.0).color(t.muted));
                        ui.add_space(8.0);

                        if is_logs {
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
                        }
                    }
                });
        });

    if let Some(tab) = activate {
        pane.active = tab;
    }

    if let Some(id) = close {
        pane.sessions.retain(|s| s.id != id);
        if pane.active == LogTab::Session(id) {
            pane.active = pane
                .sessions
                .first()
                .map(|s| LogTab::Session(s.id.clone()))
                .unwrap_or(LogTab::Operations);
        }
    }

    if toggle_max {
        pane.layout = if pane.layout == LogLayout::Maximized {
            LogLayout::Bottom
        } else {
            LogLayout::Maximized
        };
    }

    if hide {
        pane.open = false;
    }
}

pub fn logs_panel(
    ctx: &mut egui::Ui,
    t: &OvTheme,
    pane: &mut LogPane,
    lines: &[LogLine],
    ops: &[OpEntry],
    container_names: &[String],
) {
    if !pane.open {
        return;
    }
    let screen = ctx.content_rect();
    let frame = egui::Frame::NONE
        .fill(t.terminal_bg)
        .stroke(Stroke::new(1.0, t.card_border));

    match pane.layout {
        LogLayout::Bottom => {
            egui::Panel::bottom("logs_bottom")
                .resizable(true)
                .frame(frame)
                .show(ctx, |ui| {
                    logs_content(ui, t, pane, lines, ops, container_names)
                });
        }
        LogLayout::Right => {
            egui::Panel::right("logs_right")
                .resizable(true)
                .frame(frame)
                .show(ctx, |ui| {
                    logs_content(ui, t, pane, lines, ops, container_names)
                });
        }
        LogLayout::Floating => {
            egui::Window::new("")
                .title_bar(true)
                .collapsible(false)
                .resizable(true)
                .default_size(Vec2::new(screen.width() * 0.76, screen.height() * 0.5))
                .default_pos(Pos2::new(screen.width() * 0.12, screen.height() * 0.17))
                .frame(frame)
                .show(ctx, |ui| {
                    logs_content(ui, t, pane, lines, ops, container_names)
                });
        }
        LogLayout::Maximized => {
            let rect = Rect::from_min_max(
                Pos2::new(screen.left(), screen.top() + 42.0),
                Pos2::new(screen.right(), screen.bottom() - 30.0),
            );
            egui::Window::new("logs_maximized")
                .title_bar(false)
                .movable(false)
                .resizable(false)
                .fixed_rect(rect)
                .frame(frame)
                .show(ctx, |ui| {
                    logs_content(ui, t, pane, lines, ops, container_names)
                });
        }
    }
}
