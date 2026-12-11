use egui::{RichText, Ui};

use crate::{
    app::{
        app::AppState,
        state::{BackendCommand, SetupPhase},
    },
    setup::{ConstructConfig, ContextStatus, SetupView, presentation as p},
    ui::{OvTheme, components},
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextSelectionResult {
    Continue { context_index: usize },
    Back,
}

pub struct ContextSelectionApp {
    selected: Option<String>,
}

impl ContextSelectionApp {
    pub fn new() -> Self {
        Self { selected: None }
    }

    pub fn update(&mut self, ui: &mut Ui, state: &mut AppState, t: &OvTheme) {
        let loading = matches!(
            state.setup.phase,
            SetupPhase::ConfigLoading
                | SetupPhase::ContextConnecting
                | SetupPhase::ConfigWritten
                | SetupPhase::ContextConnected
                | SetupPhase::ResourcesLoading
        );

        let failed = matches!(
            state.setup.phase,
            SetupPhase::ConfigFailed
                | SetupPhase::ConnectionFailed
                | SetupPhase::ContextNotFound
                | SetupPhase::ResourcesFailed
        );

        let config = state.setup.config.clone();
        if let Some(config) = &config {
            if !config
                .init
                .contexts
                .iter()
                .any(|c| Some(c.name.as_str()) == self.selected.as_deref())
            {
                self.selected = config
                    .init
                    .contexts
                    .iter()
                    .find(|c| matches!(&c.context_status, ContextStatus::Connected { .. }))
                    .or_else(|| config.init.contexts.first())
                    .map(|c| c.name.clone());
            }
        }

        p::page(
            ui,
            t,
            p::Step::Context,
            "Choose a context",
            "Select the Kubernetes context to open in your workspace.",
            |ui| {
                if loading {
                    p::card(ui, t, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(match state.setup.phase {
                                SetupPhase::ConfigLoading => "Discovering contexts",
                                SetupPhase::ContextConnected | SetupPhase::ResourcesLoading => {
                                    "Synchronizing resources"
                                },
                                _ => "Connecting to selected context",
                            });
                        });
                        if !matches!(state.setup.phase, SetupPhase::ConfigLoading) {
                            if let Some(name) = &self.selected {
                                ui.label(RichText::new(name).monospace().color(t.muted));
                            }
                        }
                    });
                    return;
                }

                if failed {
                    p::card(ui, t, |ui| {
                        ui.label(
                            RichText::new(if config.is_none() {
                                "Unable to read configuration"
                            } else {
                                "Unable to open the workspace"
                            })
                            .strong()
                            .color(t.err),
                        );
                        ui.label(RichText::new("Retry, select another context, or change the configuration source.").color(t.muted));
                        p::error_details(ui, t, &state.setup.error);
                    });
                }

                let mut refresh = false;
                if let Some(config) = &config {
                    p::card(ui, t, |ui| {
                        let source = if config.init.config_paths.is_empty() {
                            "Inline kubeconfig".to_owned()
                        } else {
                            config.init.config_paths.join("\n")
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(source).monospace().size(11.0).color(t.muted),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} available contexts",
                                    config.init.contexts.len()
                                ))
                                .strong(),
                            );
                            refresh = components::action(
                                ui,
                                "Refresh contexts",
                                components::CONTROL_HEIGHT,
                            )
                            .clicked();
                        });
                        for context in &config.init.contexts {
                            let selected = self.selected.as_deref() == Some(context.name.as_str());
                            let (status, color) = match &context.context_status {
                                ContextStatus::Connected { version } => {
                                    (format!("Reachable · Kubernetes {version}"), t.ok)
                                },
                                ContextStatus::Unreachable => {
                                    ("Unreachable during discovery".to_owned(), t.warn)
                                },
                            };
                            let response =
                                p::choice(ui, t, &context.name, &status, selected, color);
                            if response.clicked() {
                                self.selected = Some(context.name.clone());
                            }
                            components::copy_menu(&response, "Copy context name", &context.name);
                        }
                        if config.init.contexts.is_empty() {
                            ui.label("No contexts were found in this kubeconfig.");
                        }
                    });
                }

                ui.horizontal_wrapped(|ui| {
                    if components::action(ui, "Change source", components::CONTROL_HEIGHT).clicked()
                    {
                        state.setup.error.clear();
                        state.setup_view = SetupView::ConfigSource;
                        self.selected = None;
                        return;
                    }

                    if refresh
                        || (config.is_none()
                            && components::action(
                                ui,
                                "Refresh contexts",
                                components::CONTROL_HEIGHT,
                            )
                            .clicked())
                    {
                        if let Some(source) = state.setup.config_source.clone() {
                            match state
                                .backend_handle
                                .as_ref()
                                .ok_or_else(|| "Backend unavailable".to_owned())
                                .and_then(|b| {
                                    b.commands
                                        .try_send(BackendCommand::LoadConfig(source))
                                        .map_err(|e| e.to_string())
                                }) {
                                Ok(()) => {
                                    state.setup.phase = SetupPhase::ConfigLoading;
                                    state.setup.error.clear();
                                    state.setup.config = None;
                                },
                                Err(error) => {
                                    state.setup.phase = SetupPhase::ConfigFailed;
                                    state.setup.error = error;
                                },
                            }
                        }
                        return;
                    }

                    let valid = config.as_ref().is_some_and(|c| {
                        c.init
                            .contexts
                            .iter()
                            .any(|entry| Some(entry.name.as_str()) == self.selected.as_deref())
                    });

                    if p::primary(
                        ui,
                        t,
                        if failed {
                            "Retry connection"
                        } else {
                            "Connect"
                        },
                        valid,
                    ) {
                        if let (Some(config), Some(name)) =
                            (config.as_ref(), self.selected.as_ref())
                        {
                            let request = ConstructConfig {
                                discovered_config: config.clone(),
                                selected_context: name.clone(),
                            };
                            match state
                                .backend_handle
                                .as_ref()
                                .ok_or_else(|| "Backend unavailable".to_owned())
                                .and_then(|b| {
                                    b.commands
                                        .try_send(BackendCommand::WriteConfig(request))
                                        .map_err(|e| e.to_string())
                                }) {
                                Ok(()) => {
                                    state.setup.phase = SetupPhase::ContextConnecting;
                                    state.setup.error.clear();
                                },
                                Err(error) => {
                                    state.setup.phase = SetupPhase::ConfigFailed;
                                    state.setup.error = error;
                                },
                            }
                        }
                    }
                });
            },
        );

        if loading {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
