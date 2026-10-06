#![allow(unused)]

use crate::{
    app::{
        query::{FluxionStorage, ResourceStore},
        state::{
            AppEvent, BackendCommand, ObjectType, ResourceScope,
            SetupPhase::{self, Ready, ResourcesLoaded},
            SetupState,
        },
    },
    cluster::{
        search::{SearchData, SearchIndex, Searchable},
        watch::ResourceEvent,
    },
    model::resource::{
        ConfigMap, Deployment, Namespace, NamespaceResources, NetworkService, Node, Pod, Secret,
        ServiceAccount,
    },
    setup::{
        BootApp, Config, ConfigLoadType, ConfigSourceApp, ContextSelectionApp,
        ContextSelectionResult, SetupView, get_kube_contexts,
    },
    ui::{
        namespaces::{NamespaceMetadata, make_namespace_data, namespace_view},
        nodes::{node_overview, nodes_collection},
        search::{CommandPalette, SearchItem, SearchItems},
        themes::FluxionTheme,
        *,
    },
};
use egui::ThemePreference;
use log::info;
use rayon::iter::IntoParallelRefIterator;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{
    Notify,
    mpsc::{Receiver, Sender},
};

// STORAGE / MEMORY MODEL:
// Three storage layers:
//
// 1. GUI working set (RAM)
//      ObjectType -> Arc<Vec<T>>
//      - Contains only the currently relevant/visible resource batches.
//      - Bounded to N objects/batches.
//      - Old/off-screen batches can be dropped from RAM.
//
// 2. Moka cache
//      Cache<ResourceKey, Arc<ResourceObject>>
//      - Cache for individually hydrated resources.
//      - NOT the GUI working set.
//      - Initially mostly/entirely empty.
//      - Populated lazily by get() when an object must be loaded from SQLite.
//      - Avoids repeated SQLite + Zstd + RMP work.
//      - Invalidated when WATCH modifies/deletes a cached resource.
//
// 3. SQLite
//      resources table
//      - Canonical current-state store.
//      - Contains ALL currently known resources.
//      - Objects stored individually as RMP -> Zstd -> BLOB.
//      - FTS5 indexes lightweight searchable metadata.
//      - Current resources can be rebuilt/reset from Kubernetes LIST.
//
//      resource_history table
//      - Persistent historical state.
//      - Append-only historical observations/events.
//      - Survives Fluxion restarts.
//      - Completely separate from the current GUI/Moka state.

#[derive(Debug, Clone, PartialEq)]
pub enum ResourceObject {
    Pod(Pod),
    Node(Node),
    Namespace(Namespace),
    Deployment(Deployment),
}

impl ResourceObject {
    pub fn search_item(&self) -> Option<SearchItem> {
        match self {
            Self::Pod(pod) => Some(pod.search_item()),
            _ => None,
        }
    }
}

pub struct BackendHandle {
    pub commands: Sender<BackendCommand>,
    pub events: Receiver<AppEvent>,
}

#[derive(Default)]
pub struct Data {
    pub node_data: Arc<Vec<Node>>,
    pub namespace_data: Arc<Vec<Namespace>>,
    pub namespace_resources: HashMap<String, NamespaceResources>,
    pub pod_data: Vec<Pod>,
    pub deployment_data: Option<Vec<Deployment>>,
    pub service_data: Option<Vec<ServiceAccount>>,
    pub config_maps_data: Option<Vec<ConfigMap>>,
    pub secrets_data: Option<Vec<Secret>>,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(Default)]
pub struct AppState {
    pub batch_id: i64,
    pub selected_page: usize,
    pub data: Data,
    pub view_state: ViewState,
    pub setup: SetupState,
    pub setup_view: SetupView,
    pub backend_handle: Option<BackendHandle>,
}

pub struct App {
    pub search_index: SearchIndex,
    pub search_items: SearchItems,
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
                self.state.setup.phase = super::state::SetupPhase::ConfigFailed;
            }
            AppEvent::ContextConnectionFailed(err) => {
                self.state.setup.phase = super::state::SetupPhase::ConnectionFailed;
                self.state.setup.error = err;
            }
            AppEvent::ContextSelected(context) => match context {
                ContextSelectionResult::Continue { context_index } => {
                    self.state.setup.selected_context = Some(context_index);
                }
                _ => {}
            },
            AppEvent::ContextConnected => {
                self.state.setup.phase = super::state::SetupPhase::ContextConnected
            }
            AppEvent::ContextNotFound => {
                self.state.setup.phase = super::state::SetupPhase::ContextNotFound
            }
            AppEvent::ResourcesLoaded => {
                self.state.setup_view = SetupView::Main;
            }
            AppEvent::SearchDataAdded(data) => {
                for sd in data {
                    self.search_index.insert(sd);
                }
            }
            AppEvent::SearchItemsAdded(item) => self.search_items.extend(item),
            AppEvent::ResourcesFailed(err) => self.state.setup.phase = SetupPhase::ResourcesFailed,
            AppEvent::ObjectLoaded {
                scope,
                object,
                batch_id,
                batch_len,
            } => {
                self.state.batch_id = batch_id;

                match scope {
                    ResourceScope::Cluster => match object {
                        ObjectType::Nodes(nodes) => {
                            self.state.data.node_data = nodes;
                        }
                        ObjectType::Namespaces(namespaces) => {
                            self.state.data.namespace_data = namespaces;
                        }
                        _ => {}
                    },

                    ResourceScope::Namespace(namespace) => {
                        let resources = self
                            .state
                            .data
                            .namespace_resources
                            .entry(namespace)
                            .or_default();

                        match object {
                            ObjectType::Pods(pods) => {
                                resources.pods.insert(self.state.batch_id, pods);
                            }
                            ObjectType::Deployments(deployments) => {
                                resources
                                    .deployments
                                    .insert(self.state.batch_id, deployments);
                            }
                            ObjectType::NetworkServices(ns) => {
                                resources.network_services.insert(self.state.batch_id, ns);
                            }
                            ObjectType::ConfigMaps(cm) => {
                                resources.configmaps.insert(self.state.batch_id, cm);
                            }
                            ObjectType::Secrets(secrets) => {
                                resources.secrets.insert(self.state.batch_id, secrets);
                            }
                            _ => {}
                        }
                    }
                }

                self.state.data.loading = false;
                self.state.data.error = None;
            }
            AppEvent::ObjectFailed(err) => {
                self.state.data.error = Some(err);
                self.state.data.loading = false;
            }
            AppEvent::ConfigWritten => {
                self.state.setup.phase = SetupPhase::ConfigWritten;
                log::info!("ConfigWritten");

                if let Some(backend) = &self.state.backend_handle {
                    if let Err(error) = backend.commands.try_send(BackendCommand::ReloadConfig) {
                        log::error!("Failed to send ReloadConfig: {error}");
                    }
                }
            }
            AppEvent::WatchEvents(ev) => match ev {
                ResourceEvent::Modified(obj) => match obj {
                    ResourceObject::Pod(pod) => {
                        let resources = self
                            .state
                            .data
                            .namespace_resources
                            .get_mut(&pod.namespace)
                            .unwrap();

                        for batch in resources.pods.values_mut() {
                            if let Some(index) = batch.iter().position(|p| p.uid == pod.uid) {
                                Arc::make_mut(batch)[index] = pod;
                                break;
                            }
                        }
                    }
                    _ => {}
                },
                ResourceEvent::Deleted(obj) => match obj {
                    ResourceObject::Pod(pod) => {
                        if let Some(resources) =
                            self.state.data.namespace_resources.get_mut(&pod.namespace)
                        {
                            for batch in resources.pods.values_mut() {
                                if let Some(index) = batch.iter().position(|p| p.uid == pod.uid) {
                                    Arc::make_mut(batch).swap_remove(index);
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                },
                _ => {}
            },

            _ => {}
        }

        Ok(())
    }
}

impl Default for App {
    fn default() -> Self {
        Self {
            search_items: SearchItems::default(),
            search_index: SearchIndex::default(),
            state: AppState::default(),
            open: GroupOpen::default(),
            theme: Theme::default(),
        }
    }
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

        let mut result = None;
        let mut config_source_app = ConfigSourceApp::new(result.clone());
        let mut context_selection_app = ContextSelectionApp::new();

        let mut get_config_result = None;
        let mut boot_app = BootApp::new(get_config_result);
        let mut cmd_pallete = CommandPalette::default();
        let theme = FluxionTheme::default();
        let mut ns_filter = NamespaceFilter::default();

        eframe::run_ui_native("App", options, move |ctx, _frame| {
            while let Ok(msg) = self
                .state
                .backend_handle
                .as_mut()
                .unwrap()
                .events
                .try_recv()
            {
                self.handle_event(msg);
            }

            match self.state.setup_view {
                SetupView::Boot => {
                    boot_app.update(ctx, &mut self.state, &theme);
                }
                SetupView::ConfigSource => {
                    config_source_app.update(ctx, &mut self.state, &theme);
                }
                SetupView::ContextSelection => {
                    context_selection_app.update(ctx, &mut self.state, &theme);
                }
                SetupView::Main => {
                    if let Some(uid) = cmd_pallete.show(&ctx, self.search_items.as_slice()) {
                        println!("{uid}");
                        //println!("{:?}", self.search_index.get(&uid));
                    }

                    egui::containers::panel::Panel::left("left")
                        .frame(egui::Frame::NONE.fill(colors::BG))
                        .resizable(true)
                        .default_size(240.0)
                        .show(ctx, |ui| {
                            sidebar(ui, &mut self.state, &mut self.open);
                        });

                    let central_panel = egui::containers::panel::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(colors::BG));

                    match self.state.view_state.view {
                        View::Nodes => {
                            central_panel.show(ctx, |ui| {
                                match self.state.view_state.selected_node.as_deref() {
                                    Some(node_name) => {
                                        if let Some(node) = self
                                            .state
                                            .data
                                            .node_data
                                            .iter()
                                            .find(|n| n.name == node_name)
                                        {
                                            node_overview(
                                                ui,
                                                node,
                                                &OvTheme::default(),
                                                &mut self.state.view_state.selected_node,
                                            );
                                        }
                                    }

                                    None => {
                                        nodes_collection(
                                            ui,
                                            &mut self.state.view_state.selected_node,
                                            self.state.data.node_data.as_ref(),
                                        );
                                    }
                                }
                            });
                        }

                        View::Namespaces => {
                            central_panel.show(ctx, |ui| {
                                let Some(namespace_name) =
                                    self.state.view_state.selected_namespace.as_deref()
                                else {
                                    return;
                                };

                                let Some(namespace) = self
                                    .state
                                    .data
                                    .namespace_data
                                    .as_ref()
                                    .iter()
                                    .find(|n| n.name == namespace_name)
                                else {
                                    return;
                                };

                                if let Some(resources) =
                                    self.state.data.namespace_resources.get(namespace_name)
                                {
                                    if let Ok((meta, nsp)) = make_namespace_data(resources) {
                                        {
                                            namespace_view(
                                                ui,
                                                namespace,
                                                "",
                                                &meta,
                                                &nsp,
                                                &mut ns_filter,
                                                &OvTheme::default(),
                                            );
                                        }
                                    }
                                }
                            });
                        }
                        _ => {}
                    }
                }
                _ => ctx.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }
            ctx.request_repaint();
        })
    }
}
