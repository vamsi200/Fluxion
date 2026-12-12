use egui::{RichText, Ui};

use crate::{
    app::{
        app::AppState,
        state::{BackendCommand, SetupPhase},
    },
    setup::{ConfigLoadType, SetupView, presentation as p, state::SelectedLogType},
    ui::OvTheme,
};

pub struct ConfigSourceApp {
    selected: SelectedLogType,
    file_path: String,
    yaml_content: String,
    pub result: Option<ConfigLoadType>,
}

impl ConfigSourceApp {
    pub fn new(result: Option<ConfigLoadType>) -> Self {
        Self {
            selected: SelectedLogType::Local,
            file_path: String::new(),
            yaml_content: String::new(),
            result,
        }
    }

    fn build(&self) -> Option<ConfigLoadType> {
        match self.selected {
            SelectedLogType::Local => Some(ConfigLoadType::Local),
            SelectedLogType::LoadFromEnv => Some(ConfigLoadType::LoadFromEnv),
            SelectedLogType::LoadFromFile if !self.file_path.trim().is_empty() => {
                Some(ConfigLoadType::LoadFromFile(self.file_path.trim().to_owned()))
            },
            SelectedLogType::LoadFromYaml if !self.yaml_content.trim().is_empty() => {
                Some(ConfigLoadType::LoadFromYaml(self.yaml_content.clone()))
            },
            _ => None,
        }
    }

    pub fn update(&mut self, ui: &mut Ui, state: &mut AppState, t: &OvTheme) {
        p::page(
            ui,
            t,
            p::Step::Configuration,
            "Connect to Kubernetes",
            "Choose the configuration Fluxion should use to discover your contexts.",
            |ui| {
                p::card(ui, t, |ui| {
                    for (source, label, description) in [
                        (
                            SelectedLogType::Local,
                            "Default kubeconfig",
                            if cfg!(windows) {
                                r"%USERPROFILE%\.kube\config"
                            } else {
                                "~/.kube/config"
                            },
                        ),
                        (
                            SelectedLogType::LoadFromEnv,
                            "Environment variable",
                            "Paths defined in KUBECONFIG",
                        ),
                        (
                            SelectedLogType::LoadFromFile,
                            "Custom file",
                            "Read a specific kubeconfig file",
                        ),
                        (
                            SelectedLogType::LoadFromYaml,
                            "Inline YAML",
                            "Paste a kubeconfig directly",
                        ),
                    ] {
                        let selected = self.selected == source;
                        let response = p::choice(ui, t, label, description, selected, t.muted);
                        if response.clicked() {
                            self.selected = source;
                            state.setup.error.clear();
                        }
                    }
                    match self.selected {
                        SelectedLogType::LoadFromFile => {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Kubeconfig path").color(t.muted));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.file_path)
                                    .hint_text(if cfg!(windows) {
                                        r"C:\path\to\kubeconfig"
                                    } else {
                                        "/path/to/kubeconfig"
                                    })
                                    .desired_width(f32::INFINITY),
                            );
                        },
                        SelectedLogType::LoadFromYaml => {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Kubeconfig contents").color(t.muted));
                            egui::ScrollArea::vertical()
                                .id_salt("inline_config")
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.yaml_content)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_rows(8)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("apiVersion: v1\nkind: Config\n..."),
                                    );
                                });
                            ui.label(RichText::new("Inline credentials are saved in the local Fluxion configuration.").size(11.0).color(t.muted));
                        },
                        _ => {},
                    }
                });

                if !state.setup.error.is_empty() {
                    ui.label(RichText::new("Configuration could not be loaded").color(t.err));
                    p::error_details(ui, t, &state.setup.error);
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Connects directly to your Kubernetes API.")
                            .size(11.0)
                            .color(t.muted),
                    );
                });

                let config = self.build();
                let disconnecting = state.pending_context_change.is_some();
                if disconnecting {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Closing the previous connection");
                    });
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }

                if p::primary(ui, t, "Find contexts", config.is_some() && !disconnecting) {
                    if let Some(config) = config {
                        let result = state
                            .backend_handle
                            .as_ref()
                            .ok_or_else(|| "Backend unavailable".to_owned())
                            .and_then(|backend| {
                                backend
                                    .commands
                                    .try_send(BackendCommand::LoadConfig(config.clone()))
                                    .map_err(|e| e.to_string())
                            });
                        match result {
                            Ok(()) => {
                                state.setup.config_source = Some(config);
                                state.setup.phase = SetupPhase::ConfigLoading;
                                state.setup.config = None;
                                state.setup.error.clear();
                                state.setup_view = SetupView::ContextSelection;
                            },
                            Err(error) => state.setup.error = error,
                        }
                    }
                }
            },
        );
    }
}
