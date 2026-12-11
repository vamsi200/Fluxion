use crate::{
    app::{
        app::AppState,
        state::{BackendCommand, SetupPhase},
    },
    setup::{Config, SetupView, get_init_config, presentation as p},
    ui::{OvTheme, components},
};

pub struct BootApp {
    config: Option<Config>,
    started: bool,
    config_error: Option<String>,
    result: Option<Config>,
}

impl BootApp {
    pub fn new(result: Option<Config>) -> Self {
        Self {
            config: None,
            started: false,
            config_error: None,
            result,
        }
    }

    pub fn update(&mut self, ui: &mut egui::Ui, state: &mut AppState, t: &OvTheme) {
        if !self.started {
            self.started = true;
            match get_init_config() {
                Ok(config) => {
                    self.config = Some(config);
                    Self::reload(state);
                },
                Err(error) => self.config_error = Some(format!("{error:#}")),
            }
        }

        let name = self
            .config
            .as_ref()
            .and_then(|c| c.config.selected_context.as_deref())
            .unwrap_or("No context selected");

        let failed = matches!(
            state.setup.phase,
            SetupPhase::ConnectionFailed
                | SetupPhase::ContextNotFound
                | SetupPhase::ResourcesFailed
                | SetupPhase::ConfigFailed
        );

        let syncing = matches!(
            state.setup.phase,
            SetupPhase::ContextConnected | SetupPhase::ResourcesLoading
        );

        let ready = matches!(state.setup.phase, SetupPhase::ResourcesLoaded | SetupPhase::Ready);

        if ready && self.config_error.is_none() {
            self.result = self.config.take();
            state.setup_view = SetupView::Main;
            return;
        }

        let (title, description) = if self.config_error.is_some() {
            ("Connect to Kubernetes", "Choose a kubeconfig to start exploring your cluster.")
        } else if failed {
            (
                if matches!(state.setup.phase, SetupPhase::ResourcesFailed) {
                    "Cluster initialization failed"
                } else {
                    "Unable to connect"
                },
                "Check the cluster connection or choose a different configuration.",
            )
        } else if syncing {
            ("Loading workspace", "Reading the initial resource state from Kubernetes.")
        } else {
            ("Connecting to Kubernetes", "Establishing a connection to your saved context.")
        };

        let mut configure = false;
        let mut retry = false;
        p::page(ui, t, p::Step::Workspace, title, description, |ui| {
            p::card(ui, t, |ui| {
                if let Some(error) = &self.config_error {
                    ui.label(egui::RichText::new("Configuration required").strong().color(t.title));
                    ui.label(egui::RichText::new("Use your local kubeconfig, an environment variable, a file, or inline YAML.").color(t.muted));
                    p::error_details(ui, t, error);
                } else {
                    ui.label(egui::RichText::new("Context").size(11.0).color(t.muted));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(name).monospace().size(14.0).color(t.title),
                        )
                        .wrap()
                        .selectable(true),
                    );
                    ui.separator();
                    if failed {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 18.0), egui::Sense::hover());
                            crate::ui::icons::paint(ui.painter(), crate::ui::icons::Icon::Alert, rect.center(), 15.0, t.warn);
                            ui.label(egui::RichText::new("Check that the API server is running and your credentials are valid.").color(t.muted));
                        });
                        p::error_details(ui, t, &state.setup.error);
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(if syncing {
                                "Synchronizing resources"
                            } else {
                                "Connecting"
                            });
                        });
                    }
                }
            });

            ui.horizontal_wrapped(|ui| {
                if self.config_error.is_some() {
                    configure = p::primary(ui, t, "Choose configuration", true);
                } else if failed {
                    retry = p::primary(ui, t, "Retry connection", true);
                    configure =
                        components::action(ui, "Change configuration", components::CONTROL_HEIGHT)
                            .clicked();
                }
            });
        });

        if configure {
            state.setup.error.clear();
            state.setup_view = SetupView::ConfigSource;
        } else if retry {
            Self::reload(state);
        }
        if !failed && self.config_error.is_none() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn reload(state: &mut AppState) {
        state.setup.error.clear();
        state.setup.phase = SetupPhase::ContextConnecting;
        let result = state
            .backend_handle
            .as_ref()
            .ok_or_else(|| "Backend unavailable".to_owned())
            .and_then(|backend| {
                backend
                    .commands
                    .try_send(BackendCommand::ReloadConfig)
                    .map_err(|e| e.to_string())
            });
        if let Err(error) = result {
            state.setup.error = error;
            state.setup.phase = SetupPhase::ConnectionFailed;
        }
    }
}
