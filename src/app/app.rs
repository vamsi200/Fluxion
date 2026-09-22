#![allow(unused)]

use crate::{
    app::state::{
        AppEvent, BackendCommand, ObjectType,
        SetupPhase::{self, Ready, ResourcesLoaded},
        SetupState,
    },
    model::resource::{Namespace, Node},
    setup::{
        BootApp, Config, ConfigLoadType, ConfigSourceApp, ContextSelectionApp,
        ContextSelectionResult, SetupView, get_kube_contexts,
    },
    ui::{nodes::nodes_collection, *},
};
use std::sync::Arc;
use tokio::sync::{
    Notify,
    mpsc::{Receiver, Sender},
};

pub struct BackendHandle {
    pub commands: Sender<BackendCommand>,
    pub events: Receiver<AppEvent>,
}

#[derive(Default)]
pub struct Data {
    pub node_data: Option<Vec<Node>>,
    pub namespace_data: Option<Vec<Namespace>>,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(Default)]
pub struct AppState {
    pub data: Data,
    pub view_state: ViewState,
    pub setup: SetupState,
    pub setup_view: SetupView,
    pub backend_handle: Option<BackendHandle>,
}

pub struct App {
    pub state: AppState,
    pub open: GroupOpen,
    pub theme: Theme,
}

impl App {
    pub fn handle_event(&mut self, event: AppEvent) -> anyhow::Result<()> {
        match event {
            AppEvent::ConfigLoaded(config) => {
                self.state.setup.config = Some(config);
                self.state.setup.phase = SetupPhase::ConfigLoaded;
            }
            AppEvent::ConfigFailed(err) => {
                self.state.setup.error = err;
                self.state.setup.phase = super::state::SetupPhase::Failed;
            }
            AppEvent::ContextSelected(context) => match context {
                ContextSelectionResult::Continue { context_index } => {
                    self.state.setup.selected_context = Some(context_index);
                }
                _ => {}
            },
            AppEvent::ClusterConnected => {
                self.state.setup.phase = super::state::SetupPhase::ClusterConnected
            }
            AppEvent::ResourcesLoaded => {
                self.state.setup.phase = ResourcesLoaded;
                self.state.setup.phase = Ready;
            }
            AppEvent::ResourcesFailed(err) => self.state.setup.phase = SetupPhase::Failed,
            AppEvent::ObjectLoaded(obj) => match obj {
                ObjectType::Nodes(nodes) => {
                    self.state.data.node_data = Some(nodes);
                    self.state.data.loading = false;
                    self.state.data.error = None;
                }
                ObjectType::Namespaces(namespaces) => {
                    self.state.data.namespace_data = Some(namespaces);
                    self.state.data.loading = false;
                    self.state.data.error = None;
                }
                _ => {}
            },
            AppEvent::ObjectFailed(err) => {
                self.state.data.error = Some(err);
                self.state.data.loading = false;
            }
            _ => {}
        }

        Ok(())
    }
}

impl Default for App {
    fn default() -> Self {
        Self {
            state: AppState::default(),
            open: GroupOpen::default(),
            theme: Theme::default(),
        }
    }
}

fn spawn_config_worker(
    mut rx: tokio::sync::mpsc::Receiver<ConfigLoadType>,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
) {
    tokio::spawn(async move {
        while let Some(config_type) = rx.recv().await {
            match get_kube_contexts(config_type).await {
                Ok(config) => {
                    let _ = tx.send(AppEvent::ConfigLoaded(config)).await;
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::ConfigFailed(e.to_string())).await;
                }
            }
        }
    });
}

#[derive(Debug)]
pub struct ClusterConfigInfo {
    pub context: String,
    pub config: Config,
}

impl App {
    pub async fn app(mut self) -> eframe::Result<()> {
        let options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };

        let (config_load_type_tx, mut config_load_type_rx) =
            tokio::sync::mpsc::channel::<ConfigLoadType>(1);

        let (result_tx, mut result_rx) = tokio::sync::mpsc::channel::<AppEvent>(1);

        spawn_config_worker(config_load_type_rx, result_tx);

        let mut result = None;
        let mut config_source_app = ConfigSourceApp::new(result.clone());
        let mut context_selection_app = ContextSelectionApp::new();

        let mut get_config_result = None;
        let mut boot_app = BootApp::new(get_config_result);

        eframe::run_ui_native("App", options, move |ctx, _frame| {
            while let Ok(event) = result_rx.try_recv() {
                self.handle_event(event);
                self.state.setup_view = SetupView::ContextSelection;
            }

            while let Ok(msg) = self
                .state
                .backend_handle
                .as_mut()
                .unwrap()
                .events
                .try_recv()
            {
                self.handle_event(msg);
                // match msg {
                //     AppEvent::ObjectLoaded(obj) => match obj {
                //         ObjectType::Nodes(nodes) => {
                //             self.state.data.node_data = Some(nodes);
                //             self.state.data.loading = false;
                //             self.state.data.error = None;
                //         }
                //         ObjectType::Namespaces(namespaces) => {
                //             self.state.data.namespace_data = Some(namespaces);
                //             self.state.data.loading = false;
                //             self.state.data.error = None;
                //         }
                //         _ => {}
                //     },
                //     AppEvent::ObjectFailed(err) => {
                //         self.state.data.error = Some(err);
                //         self.state.data.loading = false;
                //     }
                //     _ => {}
                // }
            }

            match self.state.setup_view {
                SetupView::Boot => {
                    boot_app.update(ctx, &mut self.state);
                }
                SetupView::ConfigSource => {
                    config_source_app.update(ctx, &mut self.state);
                    if let Some(config_type) = config_source_app.result.take() {
                        let _ = config_load_type_tx.try_send(config_type);
                        // self.state.msg = None;
                    }
                }
                SetupView::ContextSelection => {
                    context_selection_app.update(ctx, &mut self.state);
                }
                SetupView::Main => {
                    egui::containers::panel::Panel::left("left")
                        .frame(egui::Frame::NONE.fill(colors::BG))
                        .resizable(true)
                        .default_size(240.0)
                        .show(ctx, |ui| {
                            sidebar(ui, &mut self.state, &mut self.open);
                        });

                    let central_panel = egui::containers::panel::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(colors::BG));

                    if self.state.view_state.view == View::Nodes {
                        central_panel.show(ctx, |ui| {
                            nodes_collection(ui, &mut self.state);
                            // if let Some(nodes) = &self.state.data.node_data {
                            //     for node in nodes {
                            //         node_overview(ui, node, &OvTheme::default());
                            //     }
                        });
                    }
                    // if self.state.view_state.selected_namespace.is_some() {
                    //     central_panel.show(ctx, |ui| {
                    //         if let Some(namespaces) = &self.state.data.namespace_data {
                    //             for namespace in namespaces {
                    //                 namespace_view(ui, namespace, &OvTheme::default());
                    //             }
                    //         }
                    //     });
                    // }
                }
                _ => ctx.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }
            ctx.request_repaint();
        })
    }
}
