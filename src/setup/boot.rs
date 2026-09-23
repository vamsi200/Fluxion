use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use tokio::sync::mpsc::error::TryRecvError;

use crate::{
    app::{
        app::AppState,
        state::{AppEvent, BackendCommand, SetupPhase},
    },
    setup::{Config, ConfigLoadType, SetupView, get_init_config, state::SelectedLogType},
    ui::{Button, colors},
};

#[derive(Clone, PartialEq)]
enum LineState {
    Pending,
    Ok,
    Fail,
    NotFound,
}

#[derive(Clone, Copy, PartialEq)]
enum BootStep {
    Kubeconfig,
    Context,
    Resources,
    Done,
}

pub struct BootApp {
    step: BootStep,
    step_rendered: bool,

    kubeconfig_state: LineState,
    context_state: LineState,
    pending_source_change: bool,
    resources_state: LineState,

    config: Option<Config>,
    done_at: Option<Instant>,
    start: Instant,

    result: Option<Config>,
}

impl BootApp {
    pub fn new(result: Option<Config>) -> Self {
        Self {
            step: BootStep::Kubeconfig,
            step_rendered: false,
            kubeconfig_state: LineState::Pending,
            context_state: LineState::Pending,
            pending_source_change: false,
            resources_state: LineState::Pending,
            config: None,
            done_at: None,
            start: Instant::now(),
            result,
        }
    }

    fn status(&self) -> (&'static str, egui::Color32, bool) {
        match self.step {
            BootStep::Kubeconfig => {
                if self.kubeconfig_state == LineState::Fail {
                    ("Failed to load kubeconfig", colors::RED, true)
                } else {
                    ("Loading kubeconfig", colors::FG_1, false)
                }
            }
            BootStep::Context => {
                if self.context_state == LineState::Fail {
                    ("Failed to connect to context", colors::RED, true)
                } else if self.context_state == LineState::NotFound {
                    ("Context not found", colors::RED, true)
                } else {
                    ("Connecting to context", colors::FG_1, false)
                }
            }
            BootStep::Resources => {
                if self.resources_state == LineState::Fail {
                    ("Failed to load resources", colors::RED, true)
                } else {
                    ("Loading resources", colors::FG_1, false)
                }
            }
            BootStep::Done => ("Ready", colors::FG_3, false),
        }
    }

    fn progress(&self) -> f32 {
        let completed = [
            self.kubeconfig_state == LineState::Ok,
            self.context_state == LineState::Ok,
            self.resources_state == LineState::Ok,
        ]
        .into_iter()
        .filter(|ok| *ok)
        .count();

        completed as f32 / 3.0
    }

    pub fn update(&mut self, ctx: &mut egui::Ui, app_state: &mut AppState) {
        let mut configure_clicked = false;
        let mut confirm_source_change = false;
        let mut retry_clicked = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(colors::BG)
                    .inner_margin(egui::Margin::symmetric(28, 22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("FLUXION")
                            .strong()
                            .size(12.0)
                            .color(colors::FG),
                    );

                    ui.add_space(10.0);

                    ui.label(RichText::new("SETUP").size(10.0).color(colors::FG_1));
                });

                ui.add_space(20.0);

                let content_w = 380.0_f32.min(ui.available_width());
                let content_h = 180.0;

                ui.add_space(((ui.available_height() - content_h) / 2.0).max(0.0));

                ui.vertical_centered(|ui| {
                    ui.set_width(content_w);

                    if self.kubeconfig_state == LineState::Fail {
                        ui.label(
                            RichText::new("No cluster configured")
                                .size(17.0)
                                .strong()
                                .color(colors::FG),
                        );

                        ui.add_space(8.0);

                        ui.label(
                            RichText::new("Fluxion needs a kubeconfig to connect to your cluster.")
                                .size(12.5)
                                .color(colors::FG_1),
                        );

                        ui.add_space(18.0);

                        if ui
                            .add_sized([110.0, 34.0], Button::new("Configure"))
                            .clicked()
                        {
                            configure_clicked = true;
                        }
                    } else {
                        let (status_text, status_color, failed) = self.status();
                        let progress = self.progress().clamp(0.0, 1.0);

                        ui.label(
                            RichText::new(status_text)
                                .size(14.0)
                                .strong()
                                .color(status_color),
                        );

                        ui.add_space(10.0);

                        let bar_h = 4.0;
                        let (bar_rect, _) = ui.allocate_exact_size(
                            egui::vec2(content_w, bar_h),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(bar_rect, 2.0, colors::BG_1);

                        let fill_w = bar_rect.width() * progress;
                        if fill_w > 0.0 {
                            let fill_rect =
                                egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_h));
                            ui.painter().rect_filled(
                                fill_rect,
                                2.0,
                                if failed { colors::RED } else { colors::FG },
                            );
                        }

                        if self.pending_source_change {
                            ui.add_space(16.0);

                            ui.label(
                                RichText::new("Couldn't connect to this cluster.")
                                    .size(12.5)
                                    .color(colors::FG_1),
                            );

                            ui.add_space(10.0);

                            ui.horizontal(|ui| {
                                let offset = ((content_w - 200.0) / 2.0).max(0.0);
                                ui.add_space(offset);

                                if ui
                                    .add_sized([110.0, 30.0], Button::new("Change source"))
                                    .clicked()
                                {
                                    confirm_source_change = true;
                                }

                                ui.add_space(8.0);

                                if ui.add_sized([80.0, 30.0], Button::new("Retry")).clicked() {
                                    retry_clicked = true;
                                }
                            });
                        }
                    }
                });
            });

        if configure_clicked {
            app_state.setup_view = SetupView::ConfigSource;
        }

        if confirm_source_change {
            self.pending_source_change = false;
            app_state.setup_view = SetupView::ConfigSource;
        }

        if retry_clicked {
            self.pending_source_change = false;
            self.context_state = LineState::Pending;
            self.step_rendered = false;
        }

        match self.step {
            BootStep::Kubeconfig => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    ctx.request_repaint();
                } else {
                    match get_init_config() {
                        Ok(config) => {
                            self.kubeconfig_state = LineState::Ok;
                            self.config = Some(config);
                            self.step = BootStep::Context;
                            self.step_rendered = false;
                        }
                        Err(_e) => {
                            self.kubeconfig_state = LineState::Fail;
                        }
                    }
                }
            }

            BootStep::Context => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    app_state
                        .backend_handle
                        .as_ref()
                        .unwrap()
                        .commands
                        .try_send(BackendCommand::ConnectCluster);
                    ctx.request_repaint();
                } else {
                    let _config = self
                        .config
                        .as_ref()
                        .expect("kubeconfig step must succeed first");

                    match app_state.setup.phase {
                        SetupPhase::ContextConnected => {
                            self.context_state = LineState::Ok;
                            self.step = BootStep::Resources;
                            self.step_rendered = false;
                        }
                        SetupPhase::ConnectionFailed => {
                            if !self.pending_source_change {
                                self.context_state = LineState::Fail;
                                self.pending_source_change = true;
                                log::info!(
                                    "connection failed, awaiting confirmation to change source"
                                );
                            }
                        }
                        SetupPhase::ContextNotFound => {
                            self.context_state = LineState::Fail;
                        }
                        SetupPhase::ConfigLoading => {
                            self.context_state = LineState::Pending;
                            ctx.request_repaint();
                            return;
                        }
                        _ => {
                            ctx.request_repaint();
                            return;
                        }
                    }
                }
            }

            BootStep::Resources => {
                if !self.step_rendered {
                    self.step_rendered = true;
                    app_state
                        .backend_handle
                        .as_ref()
                        .unwrap()
                        .commands
                        .try_send(BackendCommand::LoadResources);

                    ctx.request_repaint();
                } else {
                    let _config = self
                        .config
                        .as_ref()
                        .expect("kubeconfig step must succeed first");

                    match app_state.setup.phase {
                        SetupPhase::ResourcesLoaded | SetupPhase::Ready => {
                            self.resources_state = LineState::Ok;
                            self.step = BootStep::Done;
                            self.done_at = Some(Instant::now());
                        }
                        SetupPhase::ResourcesFailed => {
                            self.resources_state = LineState::Fail;
                        }
                        SetupPhase::ResourcesLoading => {
                            self.resources_state = LineState::Pending;
                        }
                        _ => {
                            ctx.request_repaint();
                            return;
                        }
                    }
                }
            }

            BootStep::Done => {
                ctx.request_repaint();

                if self.done_at.unwrap().elapsed() >= Duration::from_millis(400) {
                    self.result = self.config.take();
                    app_state.setup_view = SetupView::Main;
                }
            }
        }
    }
}
