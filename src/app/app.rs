#![allow(unused)]

use crate::{
    HIGHLIGHT, OVERVIEW_TABLE_SIZE,
    activity::{CaptureTarget, ResourceKind, ResourceRef},
    app::{
        query::{
            FluxionStorage, ResourceFilter, ResourceKey, ResourceQuery, ResourceSort, ResourceStore,
        },
        state::{
            AppEvent, BackendCommand, LoadState, ObjectType, ResourceScope, SearchTerm,
            SetupPhase::{self, Ready, ResourcesLoaded},
            SetupState,
        },
        terminal::{Session, Term},
        workspace::{DockAction, DockPane, DockTab, PanelContent, TabView, Workspace, panel},
    },
    cluster::{
        search::{SearchData, SearchIndex, Searchable},
        watch::ResourceEvent,
    },
    model::resource::{
        ClusterRole, ClusterRoleBinding, ConfigMap, CronJob, DaemonSet, Deployment, Ingress,
        Namespace, NamespaceResources, NetworkPolicy, NetworkService, Node, PersistentVolume,
        PersistentVolumeClaim, Pod, Role, RoleBinding, Secret, ServiceAccount, StatefulSet,
        StorageClass,
    },
    setup::{
        BootApp, Config, ConfigLoadType, ConfigSourceApp, ContextSelectionApp,
        ContextSelectionResult, SetupView, get_kube_contexts,
    },
    ui::{
        cmd_palette::{CommandPalette, PaletteAction, SearchItem, SearchItems},
        deployments::deployments_view,
        inspection::{InspectorObject, InspectorTab, inspector_panel},
        logs::{
            DockLayout, LogLine, LogPane, OpEntry, OperationsLog, logs_content, operations_content,
        },
        namespaces::{
            NamespaceMetadata, NamespacePreview, make_namespace_data, resource_tables_ui,
        },
        nodes::{node_overview, nodes_collection},
        overview::{NeedsAttention, Overview},
        pods::pods_view,
        search::{ResourceFilters, ResourceSearch},
        terminal::{TerminalSession, TerminalType, terminal_view},
        *,
    },
};
use anyhow::Context;
use egui::{Margin, ThemePreference, panel};
use log::info;
use rayon::iter::IntoParallelRefIterator;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{
    Notify,
    mpsc::{Receiver, Sender},
};
use uuid::Uuid;

// STORAGE / MEMORY MODEL:
// Three storage layers:
//
// 1. GUI working set (RAM)
//      ObjectType -> Arc<Vec<T>>
//      - Phase 2 keeps the seven supported kinds as shared Arc snapshots.
//      - Only the selected namespace is materialized as a separate view.
//      - Large-cluster bounded page hydration remains a future optimization.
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
    Extra(crate::model::extra::ExtraResource),
    Pod(Pod),
    Node(Node),
    Namespace(Namespace),
    Deployment(Deployment),
    DaemonSet(DaemonSet),
    StatefulSet(StatefulSet),
    CronJob(CronJob),
    Service(NetworkService),
    Ingress(Ingress),
    NetworkPolicy(NetworkPolicy),
    ConfigMap(ConfigMap),
    Secret(Secret),
    ServiceAccount(ServiceAccount),
    PersistentVolume(PersistentVolume),
    PersistentVolumeClaim(PersistentVolumeClaim),
    StorageClass(StorageClass),
    Role(Role),
    RoleBinding(RoleBinding),
    ClusterRole(ClusterRole),
    ClusterRoleBinding(ClusterRoleBinding),
}

impl ResourceObject {
    pub fn search_item(&self) -> SearchItem {
        match self {
            Self::Extra(r) => r.search_item(),
            Self::Pod(r) => r.search_item(),
            Self::Node(r) => r.search_item(),
            Self::Namespace(r) => r.search_item(),
            Self::Deployment(r) => r.search_item(),
            Self::DaemonSet(r) => r.search_item(),
            Self::StatefulSet(r) => r.search_item(),
            Self::CronJob(r) => r.search_item(),
            Self::Service(r) => r.search_item(),
            Self::Ingress(r) => r.search_item(),
            Self::NetworkPolicy(r) => r.search_item(),
            Self::ConfigMap(r) => r.search_item(),
            Self::Secret(r) => r.search_item(),
            Self::ServiceAccount(r) => r.search_item(),
            Self::PersistentVolume(r) => r.search_item(),
            Self::PersistentVolumeClaim(r) => r.search_item(),
            Self::StorageClass(r) => r.search_item(),
            Self::Role(r) => r.search_item(),
            Self::RoleBinding(r) => r.search_item(),
            Self::ClusterRole(r) => r.search_item(),
            Self::ClusterRoleBinding(r) => r.search_item(),
        }
    }
}

pub struct BackendHandle {
    pub commands: Sender<BackendCommand>,
    pub events: Receiver<AppEvent>,
}

#[derive(Default)]
pub struct Data {
    pub node_data: HashMap<i64, Arc<Vec<Node>>>,
    pub namespace_data: HashMap<i64, Arc<Vec<Namespace>>>,
    pub namespace_resources: HashMap<String, NamespaceResources>,
    pub pod_data: HashMap<i64, Arc<Vec<Pod>>>,
    pub deployment_data: Vec<Deployment>,
    pub service_data: Option<Vec<ServiceAccount>>,
    pub config_maps_data: Option<Vec<ConfigMap>>,
    pub secrets_data: Option<Vec<Secret>>,
    pub error: Option<String>,
    pub loading: bool,
}

// Session-local observation bookmark, keyed by UID.
#[derive(Clone)]
pub struct Watchpoint {
    pub name: String,
    pub kind: ResourceKind,
    pub version: Option<String>,
    pub changes: u32,
    pub present: bool,
}

impl Watchpoint {
    fn new(r: &ResourceRef) -> Self {
        Self {
            name: format!("{} / {}", r.kind.as_str(), r.name),
            kind: r.kind.clone(),
            version: r.resource_version.clone(),
            changes: 0,
            present: true,
        }
    }
    fn observe(&mut self, resource: Option<&ResourceRef>) {
        let present = resource.is_some();
        let version = resource.and_then(|r| r.resource_version.clone());
        if self.present != present || (present && self.version != version) {
            self.changes = self.changes.saturating_add(1);
        }
        self.present = present;
        if present {
            self.version = version;
        }
    }
}

#[derive(Default)]
pub struct AppState {
    pub page_idx: i64,
    pub selected_page: usize,
    pub data: Data,
    pub view_state: ViewState,
    pub setup: SetupState,
    pub setup_view: SetupView,
    pub backend_handle: Option<BackendHandle>,
    pub dock_pane: DockPane,
    pub log_pane: LogPane,
    pub log_line: Vec<LogLine>,
    pub log_page: u16,
    pub log_next_cursor: Option<i64>,
    pub pending_live_page: Option<(Vec<LogLine>, Option<i64>)>,
    pub manifest_result: Option<(String, Result<String, String>)>,
    pub operations: Vec<OpEntry>,
    pub yaml_cache: Option<(String, String)>,
    pub events_cache: Option<(String, Result<Vec<crate::cluster::operations::EventRow>, String>)>,
    pub watchpoints: std::collections::BTreeMap<String, Watchpoint>,
    pub watchpoint_jump: Option<String>,
    pub forward_endpoint: Option<String>,
    pub operation_notice: Option<String>,
    pub overview_state: HashMap<ResourceKind, LoadState>,
    pub live_generation: u64,
    pub pending_context_change: Option<Uuid>,
    pub connection_status: String,
    pub live_objects: HashMap<ResourceKind, ObjectType>,
    pub live_preview: NamespaceResources,
}

#[derive(Default)]
pub struct App {
    pub active_view: View,
    pub prev_view: View,
    pub overview: Overview,
    pub search_index: SearchIndex,
    pub search_items: SearchItems,
    pub context_id: i64,
    pub contexts: Vec<String>,
    pub selected_context: String,
    pub selected_resource: Option<String>,
    pub state: AppState,
    pub open: GroupOpen,
    pub theme: Theme,
    pub inspector_object: Option<InspectorObject>,
    inspector_revision: u64,
    pub catalog: crate::ui::collection::Catalog,
}

impl App {
    fn update_inspector(&mut self) {
        let Some(uid) = self.selected_resource.as_deref() else {
            self.inspector_object = None;
            return;
        };

        if self.inspector_revision != self.catalog.revision()
            || self.inspector_object.as_ref().map(|o| o.id.as_str()) != Some(uid)
        {
            self.inspector_object = self.catalog.inspector(uid);
            self.inspector_revision = self.catalog.revision();
        }

        if let Some(object) = self.inspector_object.as_mut() {
            let yaml =
                self.state.yaml_cache.as_ref().filter(|(id, _)| id == uid).map(|(_, yaml)| yaml);
            if object.yaml.as_ref() != yaml {
                object.yaml = yaml.cloned();
            }

            let events = self
                .state
                .events_cache
                .as_ref()
                .filter(|(id, _)| id == uid)
                .map(|(_, events)| events);

            if object.events.as_ref() != events {
                object.events = events.cloned();
            }

            object.pinned = self.state.watchpoints.contains_key(uid);

            if let Some(row) = self.catalog.get(uid) {
                object.age = row.age();
            }
        }
    }

    pub fn pods_len(&self) -> usize {
        self.state.data.pod_data.values().map(|batch| batch.len()).sum()
    }

    fn reset_live_view(&mut self) {
        self.state.data = Data::default();
        self.state.live_objects.clear();
        self.catalog.clear();
        self.state.live_preview = NamespaceResources::default();
        self.state.overview_state.clear();
        self.state.view_state = ViewState::default();
        self.state.dock_pane = DockPane::default();
        self.state.log_pane = LogPane::default();
        self.state.log_line.clear();
        self.state.log_page = 0;
        self.state.log_next_cursor = None;
        self.state.pending_live_page = None;
        self.state.manifest_result = None;
        self.state.yaml_cache = None;
        self.state.events_cache = None;
        self.state.watchpoints.clear();
        self.state.watchpoint_jump = None;
        self.state.forward_endpoint = None;
        self.state.operation_notice = None;
        self.state.operations.clear();
        self.overview = Overview::default();
        self.search_items = SearchItems::default();
        self.search_index = SearchIndex::default();
        self.selected_resource = None;
        self.inspector_object = None;
    }

    fn apply_live_snapshot(&mut self, kind: ResourceKind, object: ObjectType) {
        let selected_kind_changed = self
            .selected_resource
            .as_deref()
            .and_then(|uid| self.catalog.get(uid))
            .is_some_and(|r| r.resource.kind == kind);

        self.catalog.replace(kind.clone(), &object);

        for (uid, pin) in &mut self.state.watchpoints {
            if pin.kind == kind {
                pin.observe(self.catalog.get(uid).map(|r| &r.resource));
            }
        }

        if selected_kind_changed
            && self
                .selected_resource
                .as_deref()
                .is_some_and(|uid| self.catalog.get(uid).is_none())
        {
            self.state.operation_notice =
                Some("The selected resource is no longer observed in this context.".into());
            self.selected_resource = None;
            self.inspector_object = None;
            self.state.yaml_cache = None;
        }

        // Namespace and global views share the same authoritative kind snapshot.
        // Rebuild only the changed kind, empty lists must clear previous rows.
        match &object {
            ObjectType::Nodes(items) => {
                self.state.data.node_data.clear();
                self.state.data.node_data.insert(0, items.clone());
                if self
                    .state
                    .view_state
                    .selected_node
                    .as_ref()
                    .is_some_and(|name| !items.iter().any(|node| &node.name == name))
                {
                    self.state.view_state.selected_node = None;
                }
            },
            ObjectType::Namespaces(items) => {
                self.state.data.namespace_data.clear();
                self.state.data.namespace_data.insert(0, items.clone());
                if self
                    .state
                    .view_state
                    .selected_namespace
                    .as_ref()
                    .is_some_and(|name| !items.iter().any(|ns| &ns.name == name))
                {
                    self.state.view_state.selected_namespace = None;
                    self.state.view_state.view = View::Overview;
                }
            },
            ObjectType::Pods(items) => {
                self.state.data.pod_data.clear();
                self.state.data.pod_data.insert(0, items.clone());
            },
            _ => {},
        }

        let preview = &mut self.state.live_preview;
        match &object {
            ObjectType::Pods(items) => {
                preview.pods.insert(0, items.clone());
            },
            ObjectType::Deployments(items) => {
                preview.deployments.insert(0, items.clone());
            },
            _ => {},
        }

        self.search_items.replace_kind(&kind, self.catalog.search_items(&kind));

        let scope_changed =
            matches!(&kind, ResourceKind::Pod | ResourceKind::Deployment | ResourceKind::Namespace);

        self.state.live_objects.insert(kind, object);

        if scope_changed {
            self.refresh_namespace_view();
        }

        self.overview = Overview {
            selected_context: self.selected_context.clone(),
            ..Default::default()
        };

        for object in self.state.live_objects.values() {
            crate::ui::overview::construct_overview_info(&mut self.overview, object);
        }
    }

    fn refresh_namespace_view(&mut self) {
        self.state.data.namespace_resources.clear();
        let Some(namespace) = self.state.view_state.selected_namespace.clone() else {
            return;
        };

        let mut scoped = NamespaceResources::default();

        let pods = self
            .state
            .live_preview
            .pods
            .values()
            .flat_map(|batch| batch.iter())
            .filter(|pod| pod.namespace == namespace)
            .cloned()
            .collect();

        let deployments = self
            .state
            .live_preview
            .deployments
            .values()
            .flat_map(|batch| batch.iter())
            .filter(|deployment| deployment.namespace == namespace)
            .cloned()
            .collect();

        scoped.pods.insert(0, Arc::new(pods));
        scoped.deployments.insert(0, Arc::new(deployments));

        self.state.data.namespace_resources.insert(namespace, scoped);
    }

    pub fn handle_event(&mut self, event: AppEvent) -> anyhow::Result<()> {
        if let Some(pending) = self.state.pending_context_change.as_ref() {
            // A relist failure can also reset a generation. Only the acknowledgement
            // for the user's requested context change may release this gate.
            if !matches!(&event, AppEvent::LiveReset {
                request: Some(request),
                    ..
                }
                if request == pending)
            {
                return Ok(());
            }
        }

        match event {
            AppEvent::LiveReset { generation, .. } => {
                if generation <= self.state.live_generation {
                    return Ok(());
                }
                self.state.live_generation = generation;
                self.context_id = 0;
                self.state.pending_context_change = None;
                self.reset_live_view();
                self.state.connection_status = "Synchronizing".into();
            },
            AppEvent::LiveSnapshot { generation, kind, object } => {
                if generation == self.state.live_generation {
                    self.apply_live_snapshot(kind, object);
                }
            },
            AppEvent::ConnectionStatus { generation, status } => {
                if generation == self.state.live_generation {
                    self.state.connection_status = status;
                }
            },
            AppEvent::ConfigLoaded(config) => {
                self.state.setup.config = Some(config);
                self.state.setup.error.clear();
                self.state.setup.phase = SetupPhase::ConfigLoaded;
            },
            AppEvent::ConfigFailed(err) => {
                self.state.setup.error = err;
                self.state.setup.phase = super::state::SetupPhase::ConfigFailed;
            },
            AppEvent::ContextConnectionFailed(err) => {
                self.state.setup.phase = super::state::SetupPhase::ConnectionFailed;
                self.state.setup.error = err;
            },
            AppEvent::ContextSelected(context) => match context {
                ContextSelectionResult::Continue { context_index } => {
                    self.state.setup.selected_context = Some(context_index);
                },
                _ => {},
            },
            AppEvent::ContextConnected => {
                self.state.setup.phase = super::state::SetupPhase::ContextConnected
            },
            AppEvent::ContextNotFound => {
                self.state.setup.phase = super::state::SetupPhase::ContextNotFound
            },
            AppEvent::ResourcesLoaded => {
                self.state.setup.phase = SetupPhase::ResourcesLoaded;
                self.state.setup_view = SetupView::Main;
            },
            AppEvent::SearchDataAdded(data) => {
                for sd in data {
                    self.search_index.insert(sd);
                }
            },
            AppEvent::SearchItemsAdded(item) => self.search_items.extend(item),
            AppEvent::SearchResults { generation, term, items } => {
                if generation == self.state.live_generation {
                    self.search_items.set_query_results(term, items);
                }
            },
            AppEvent::ResourcesFailed(err) => {
                self.state.setup.phase = SetupPhase::ResourcesFailed;
                self.state.setup.error = err.clone();
                self.state.data.error = Some(err);
            },
            AppEvent::BackendError(err) => self.state.data.error = Some(err),
            AppEvent::ResourceYaml { uid, generation, yaml } => {
                if generation == self.state.live_generation {
                    self.state.yaml_cache = Some((uid, yaml));
                }
            },
            AppEvent::ManifestResult { uid, generation, result } => {
                if generation == self.state.live_generation {
                    self.state.manifest_result = Some((uid, result));
                }
            },
            AppEvent::OperationNotice { generation, message } => {
                if generation == self.state.live_generation {
                    self.state.operation_notice = Some(message);
                }
            },
            AppEvent::ForwardStatus { generation, endpoint } => {
                if generation == self.state.live_generation {
                    self.state.forward_endpoint = endpoint;
                }
            },
            AppEvent::ResourceEvents { uid, generation, result } => {
                if generation == self.state.live_generation {
                    self.state.events_cache = Some((uid, result));
                }
            },
            AppEvent::CommandRecorded { time, command } => {
                self.state.operations.push(OpEntry {
                    time,
                    context: self.selected_context.clone(),
                    kind: "API request equivalent".into(),
                    name: command,
                });
                if self.state.operations.len() > 1000 {
                    self.state.operations.remove(0);
                }
            },
            AppEvent::ObjectLoaded {
                batch_id,
                scope,
                object,
                page_idx,
                batch_len,
            } => {
                self.state.page_idx = page_idx;

                match scope {
                    ResourceScope::Cluster => match object {
                        ObjectType::Nodes(nodes) => {
                            self.state.data.node_data.insert(page_idx, nodes);
                        },
                        ObjectType::Namespaces(namespaces) => {
                            self.state.data.namespace_data.insert(page_idx, namespaces);
                        },
                        ObjectType::Pods(pods) => {
                            self.state.data.pod_data.insert(page_idx, pods);
                        },

                        _ => {},
                    },

                    ResourceScope::Namespace(namespace) => {
                        let resources =
                            self.state.data.namespace_resources.entry(namespace).or_default();

                        match object {
                            ObjectType::Pods(pods) => {
                                resources.pods.insert(page_idx, pods);
                            },
                            ObjectType::Deployments(deployments) => {
                                resources.deployments.insert(page_idx, deployments);
                            },
                            ObjectType::NetworkServices(ns) => {
                                resources.network_services.insert(page_idx, ns);
                            },
                            ObjectType::ConfigMaps(cm) => {
                                resources.configmaps.insert(page_idx, cm);
                            },
                            ObjectType::Secrets(secrets) => {
                                resources.secrets.insert(page_idx, secrets);
                            },
                            _ => {},
                        }
                    },
                }

                self.state.data.loading = false;
            },
            AppEvent::ObjectFailed(err) => {
                self.state.data.error = Some(err);
                self.state.data.loading = false;
            },
            AppEvent::ConfigWritten => {
                self.state.setup.phase = SetupPhase::ConfigWritten;
                log::info!("ConfigWritten");

                if let Some(backend) = &self.state.backend_handle {
                    if let Err(error) = backend.commands.try_send(BackendCommand::ReloadConfig) {
                        self.state.setup.error = error.to_string();
                        self.state.setup.phase = SetupPhase::ConnectionFailed;
                    }
                }
            },
            AppEvent::ContextInfo(context) => {
                self.selected_context = context.selected_context;
                self.contexts = context.context_names;
                self.context_id = context.context_id;
            },

            AppEvent::NavigateToResource(res) => {
                let item = res.search_item();
                if !self.navigate_to_catalog_resource(&item.uuid) {
                    self.state.data.error =
                        Some("Resource is no longer present in the live catalog".into());
                }
            },
            AppEvent::LogLine { uid, lines, next_cursor } => {
                if self.state.log_page == 0
                    && self.state.dock_pane.sessions.iter().any(|s| s.kind == "logs" && s.id == uid)
                {
                    if self.state.log_pane.following {
                        self.state.pending_live_page = None;
                        self.state.log_line = lines;
                        self.state.log_next_cursor = next_cursor;
                    } else {
                        self.state.pending_live_page = Some((lines, next_cursor));
                    }
                }
            },
            AppEvent::LogPage { uid, index, lines, next_cursor } => {
                if self.state.dock_pane.sessions.iter().any(|s| s.kind == "logs" && s.id == uid) {
                    self.state.log_page = index;
                    self.state.pending_live_page = None;
                    self.state.log_pane.following = index == 0;
                    self.state.log_pane.scrolled_away = false;
                    self.state.log_pane.reset_scroll = true;
                    self.state.log_line = lines;
                    self.state.log_next_cursor = next_cursor;
                }
            },
            AppEvent::LoadState(st) => match st {
                LoadState::Loaded(ref kind) => {
                    self.state.overview_state.insert(kind.clone(), st);
                },
                _ => {},
            },
            AppEvent::OverviewInfo(overview) => self.overview = overview,
            _ => {},
        }

        Ok(())
    }
}

#[derive(Debug)]
pub struct ClusterConfigInfo {
    pub context: String,
    pub config: Config,
}

#[derive(Default)]
pub struct OverviewData<'a> {
    metadata: NamespaceMetadata,
    preview: NamespacePreview<'a>,
}

impl App {
    pub fn overview_data<'a>(
        resources: &'a NamespaceResources,
    ) -> anyhow::Result<OverviewData<'a>> {
        let nd = make_namespace_data(resources)?;
        Ok(OverviewData { metadata: nd.0, preview: nd.1 })
    }

    pub fn pods_view<'a>(
        &'a self,
        table_mode: TableMode,
        namespace: Option<&'a str>,
    ) -> Box<dyn Iterator<Item = &'a Pod> + 'a> {
        match table_mode {
            TableMode::Preview { limit } => {
                if let Some(data) = self.state.data.pod_data.get(&0) {
                    Box::new(data[..data.len().min(limit)].iter())
                } else {
                    Box::new(std::iter::empty())
                }
            },

            TableMode::Full => self.pods(namespace),
        }
    }

    pub fn pods<'a>(
        &'a self,
        namespace: Option<&'a str>,
    ) -> Box<dyn Iterator<Item = &'a Pod> + 'a> {
        match namespace {
            None => Box::new(self.state.data.pod_data.values().flat_map(|v| v.iter())),

            Some(ns) => match self.state.data.namespace_resources.get(ns) {
                Some(resources) => Box::new(resources.pods.values().flat_map(|batch| batch.iter())),
                None => Box::new(
                    self.state
                        .data
                        .pod_data
                        .values()
                        .flat_map(|batch| batch.iter())
                        .filter(move |pod| pod.namespace == ns),
                ),
            },
        }
    }

    pub fn deployments<'a>(
        &'a self,
        namespace: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Deployment> + 'a {
        self.state
            .live_preview
            .deployments
            .values()
            .flat_map(|batch| batch.iter())
            .filter(move |deployment| {
                namespace.map_or(true, |selected| deployment.namespace == selected)
            })
    }

    fn handle_backend_events(&mut self, workspace: &mut Workspace) {
        let started = std::time::Instant::now();
        for _ in 0..128 {
            let Ok(message) = self.state.backend_handle.as_mut().unwrap().events.try_recv() else {
                break;
            };
            if let Err(error) = self.handle_event(message) {
                self.state.data.error = Some(error.to_string());
            }
            workspace.overview = self.overview.clone();
            if started.elapsed() >= std::time::Duration::from_millis(6) {
                break;
            }
        }
    }

    fn navigate_to_catalog_resource(&mut self, uid: &str) -> bool {
        let Some(row) = self.catalog.get(uid) else {
            return false;
        };
        self.state.view_state.view = collection::kind_view(&row.resource.kind);
        self.state.view_state.selected_namespace = row.resource.namespace.clone();
        self.selected_resource = Some(uid.to_owned());
        self.refresh_namespace_view();
        true
    }

    fn handle_palette_action(&mut self, action: PaletteAction) {
        if let PaletteAction::Selected(uid) = &action {
            if self.navigate_to_catalog_resource(uid) {
                return;
            }
        }
        let command = match action {
            PaletteAction::Command(_) => return,
            PaletteAction::Search(term) => {
                BackendCommand::Search(SearchTerm { cluster_id: self.context_id, term })
            },
            PaletteAction::Selected(uid) => BackendCommand::SearchDaThing(ResourceKey {
                cluster_id: self.context_id,
                uid: uid.to_string(),
            }),
        };

        let _ = self.state.backend_handle.as_ref().unwrap().commands.try_send(command);
    }

    fn selected_live_resource(&self) -> Option<ResourceRef> {
        self.selected_resource
            .as_deref()
            .and_then(|uid| self.catalog.get(uid))
            .map(|row| row.resource.clone())
    }

    fn fetch_selected_yaml(&mut self) {
        if let (Some(resource), Some(backend)) =
            (self.selected_live_resource(), &self.state.backend_handle)
        {
            if let Err(error) = backend.commands.try_send(BackendCommand::FetchResourceYaml {
                resource,
                generation: self.state.live_generation,
            }) {
                self.state.data.error = Some(error.to_string());
            }
        }
    }

    fn selected_pod_resource(&self) -> Option<ResourceRef> {
        self.pods(self.state.view_state.selected_namespace.as_deref())
            .find(|p| Some(p.uid.as_ref()) == self.selected_resource.as_deref())
            .map(|p| p.search_data().resource)
    }

    fn open_terminal(&mut self, resource: &ResourceRef) {
        self.state
            .dock_pane
            .open_terminal(format!("{}", resource.uid), resource.name.clone());
    }

    fn open_logs(&mut self, resource: &ResourceRef) {
        if self
            .state
            .dock_pane
            .sessions
            .iter()
            .any(|session| session.kind == "logs" && session.id == resource.uid)
        {
            self.state.dock_pane.open_logs(resource.uid.clone(), resource.name.clone());
            return;
        }
        let Some(backend) = &self.state.backend_handle else {
            self.state.data.error = Some("No active backend connection".into());
            return;
        };
        if let Err(error) = backend.commands.try_send(BackendCommand::FetchLogs(resource.clone())) {
            self.state.data.error = Some(error.to_string());
            return;
        }

        self.state.log_line.clear();
        self.state.log_page = 0;
        self.state.log_next_cursor = None;
        self.state.pending_live_page = None;
        self.state.log_pane.following = true;
        self.state.log_pane.reset_scroll = true;
        self.state.log_pane.scrolled_away = false;
        self.state.log_pane.container_sel = crate::ui::logs::ContainerSelection::All;
        self.state.log_pane.query.clear();
        self.state.log_pane.log_type = crate::ui::logs::LogType::All;
        // The backend supports exactly one live log session.
        self.state.dock_pane.sessions.retain(|session| session.kind != "logs");
        self.state.dock_pane.open_logs(resource.uid.clone(), resource.name.clone());
    }

    fn close_logs_if_needed(&mut self, was_open: bool) {
        if was_open && !self.state.dock_pane.open {
            log::info!("sending close..");
            if let Err(e) = self
                .state
                .backend_handle
                .as_ref()
                .unwrap()
                .commands
                .try_send(BackendCommand::CloseLogTab)
            {
                log::info!("{e:?}");
            }
        }
    }

    fn sidebar_ui(&mut self, ui: &mut egui::Ui, theme: &OvTheme) {
        let width = ui.available_width();
        let sidebar_width = if width < 600.0 {
            125.0
        } else if width < 850.0 {
            150.0
        } else if width < 1100.0 {
            180.0
        } else {
            228.0
        };
        let max_width = (width * 0.34).clamp(125.0, 320.0);
        let min_width = 180.0_f32.min(max_width).min(sidebar_width);
        egui::Panel::left("nav")
            .default_size(sidebar_width.min(max_width))
            .size_range(min_width..=max_width)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(theme.card_bg).inner_margin(Margin::symmetric(7, 8)))
            .show(ui, |ui| {
                sidebar(ui, theme, &mut self.state, &mut self.open, &self.catalog);
            });
    }

    fn nodes_ui(&mut self, ui: &mut egui::Ui) {
        match self.state.view_state.selected_node.as_deref() {
            Some(node_name) => {
                if let Some(node) = self
                    .state
                    .data
                    .node_data
                    .values()
                    .find_map(|n| n.iter().find(|x| x.name == node_name))
                {
                    node_overview(
                        ui,
                        node,
                        &OvTheme::default(),
                        &mut self.state.view_state.selected_node,
                    );
                }
            },
            None => {
                let len = self.state.data.node_data.values().map(|batch| batch.len()).sum();

                nodes_collection(
                    ui,
                    &mut self.state.view_state.selected_node,
                    self.state.data.node_data.values().flat_map(|x| x.iter()),
                    len,
                );
            },
        }
    }

    fn namespaces_ui(&mut self, ui: &mut egui::Ui, ns_filter: &mut NamespaceFilter) {
        let Some(namespace_name) = self.state.view_state.selected_namespace.as_deref() else {
            return;
        };

        let Some(_namespace) = self
            .state
            .data
            .namespace_data
            .values()
            .find_map(|x| x.iter().find(|n| n.name == namespace_name))
        else {
            return;
        };

        if !self.state.data.namespace_resources.contains_key(namespace_name) {
            self.refresh_namespace_view();
        }
        if let Some(resources) = self
            .state
            .view_state
            .selected_namespace
            .as_ref()
            .and_then(|name| self.state.data.namespace_resources.get(name))
        {
            if let Ok((meta, nsp)) = make_namespace_data(resources) {
                resource_tables_ui(
                    ui,
                    self.state.view_state.selected_namespace.as_deref().unwrap_or_default(),
                    &self.selected_context,
                    &meta,
                    &nsp,
                    ns_filter,
                    &OvTheme::default(),
                );
            }
        }
    }

    pub async fn app(mut self) -> eframe::Result<()> {
        let options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        };

        let mut config_source_app = ConfigSourceApp::new(None);
        let mut context_selection_app = ContextSelectionApp::new();
        let mut boot_app = BootApp::new(None);
        let mut cmd_pallete = CommandPalette::default();
        let mut copy_picker: Option<crate::ui::copy_picker::CopyPicker> = None;
        let mut copy_notice: Option<(String, f64)> = None;
        let mut ov_theme = OvTheme::default();
        let mut gruvbox = false;
        let mut ns_filter = NamespaceFilter::default();
        let mut resource_filter = ResourceFilters::new();
        let mut workspace = Workspace::new();
        let mut inspector_tab = InspectorTab::Overview;
        let mut logs_resource_ref: Option<ResourceRef> = None;
        let mut open_inspect = false;
        let mut expanded_inspector = false;
        let mut quick_choice: Option<(
            ResourceRef,
            crate::cluster::operations::QuickAction,
            String,
        )> = None;
        let mut forward_choice: Option<(ResourceRef, u16, u16)> = None;
        let mut action_error: Option<String> = None;
        let mut edit_manifest: Option<(ResourceRef, String, String)> = None;
        let mut manifest_pending = false;
        let mut manifest_generation = 0u64;
        let mut manifest_context = String::new();
        let mut manifest_error: Option<String> = None;
        let mut resource_tabs: Vec<String> = Vec::new();
        let mut expanded_actions: Option<(String, crate::ui::inspection::InspectorActions)> = None;
        let mut collection_query = collection::Query::default();
        collection_query.reset();
        let mut collection_queries = HashMap::<(View, Option<String>), collection::Query>::new();
        let mut query_location: Option<(View, Option<String>)> = None;
        let mut reveal_selection = false;
        let mut workspace_style_installed = false;
        let mut workspace_style = Arc::new(crate::ui::themes::workspace_style(&ov_theme));
        let mut workspace_count = 0usize;
        let mut navigation: Vec<(View, Option<String>)> = Vec::new();
        let mut navigation_index = 0usize;

        let mut operations_log = OperationsLog::All;

        let mut resource_search = ResourceSearch {
            term: String::new(),
            sort_type: ResourceSort::NameAsc,
        };

        let (tsw_tx, mut tsw_rx) = tokio::sync::mpsc::channel::<portable_pty::ExitStatus>(5);

        let mut terminal_session: Option<TerminalSession> = None;
        let mut pending_shell: Option<(
            String,
            String,
            tokio::sync::oneshot::Receiver<Result<kube::api::AttachedProcess, String>>,
        )> = None;
        let mut shell_choice: Option<(ResourceRef, Vec<String>, String)> = None;

        let mut history_dialogue = crate::ui::history_browser::Browser::default();
        let mut capture_dialogue = crate::ui::capture::Browser::default();

        eframe::run_ui_native("Fluxion", options, move |ui, _frame| {
            let frame_started =
                log::log_enabled!(target: "fluxion::ui", log::Level::Trace).then(Instant::now);

            if let Some(session) = &mut terminal_session {
                session.pump();
            }

            if let Some((id, title, mut reply)) = pending_shell.take() {
                match reply.try_recv() {
                    Ok(Ok(process)) => match Term::from_pod_process(process) {
                        Ok(term) => {
                            if let Some(old) = terminal_session.take() {
                                let _ = self.state.dock_pane.close_tab(&DockTab::Terminal(old.id));
                            }
                            terminal_session = Some(TerminalSession::new(
                                id.clone(),
                                TerminalType::Pod,
                                title.clone(),
                                term,
                            ));
                            self.state.dock_pane.open_terminal(id, title);
                        },
                        Err(error) => self.state.data.error = Some(error.to_string()),
                    },
                    Ok(Err(error)) => self.state.data.error = Some(error),
                    Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                        pending_shell = Some((id, title, reply))
                    },
                    Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                        self.state.data.error = Some("Pod shell request was cancelled".into())
                    },
                }
            }

            let prior_selection = self.selected_resource.clone();
            let previous_generation = self.state.live_generation;

            self.handle_backend_events(&mut workspace);
            if previous_generation != self.state.live_generation {
                copy_picker = None;
                copy_notice = None;
                if edit_manifest.is_some() {
                    manifest_error = Some("The connection changed. Copy your draft before closing; reopen the manifest to make further changes.".into());
                }
                manifest_pending = false;
                forward_choice = None;
                quick_choice = None;
                action_error = None;
                resource_tabs.clear();
                history_dialogue.reset();
                capture_dialogue.reset();
                collection_query.reset();
                collection_queries.clear();
                query_location = None;
                reveal_selection = false;
                workspace_count = 0;
                expanded_actions = None;
                navigation.clear();
                navigation_index = 0;
                workspace = Workspace::new();
                workspace.overview = self.overview.clone();
                cmd_pallete.close();
                ns_filter = NamespaceFilter::default();
                resource_filter.reset();
                resource_search.term.clear();
                resource_search.sort_type = ResourceSort::NameAsc;
                operations_log = OperationsLog::All;
                terminal_session = None;
                pending_shell = None;
                shell_choice = None;
                logs_resource_ref = None;
                expanded_inspector = false;
                open_inspect = false;
            }

            if manifest_pending
                && self
                    .state
                    .backend_handle
                    .as_ref()
                    .is_none_or(|backend| backend.commands.is_closed())
            {
                manifest_pending = false;
                manifest_error = Some("Backend disconnected; replacement outcome is unknown. Copy your draft before reconnecting.".into());
            }

            if let Some((uid, result)) = self.state.manifest_result.take() {
                if edit_manifest.as_ref().is_some_and(|(resource, _, _)| resource.uid == uid) {
                    manifest_pending = false;
                    match result {
                        Ok(yaml) => {
                            self.state.yaml_cache = Some((uid, yaml));
                            self.state.operation_notice =
                                Some("Manifest replacement accepted by the API server".into());
                            edit_manifest = None;
                            manifest_error = None;
                        },
                        Err(error) => manifest_error = Some(error),
                    }
                }
            }

            if prior_selection != self.selected_resource {
                if self.selected_resource.is_some() {
                    open_inspect = true;
                    inspector_tab = InspectorTab::Overview;
                } else {
                    open_inspect = false;
                    expanded_inspector = false;
                }
            }

            if !workspace_style_installed {
                ui.ctx().set_global_style(Arc::clone(&workspace_style));
                workspace_style_installed = true;
            }
            ui.set_style(Arc::clone(&workspace_style));

            if self.state.setup_view != SetupView::Main
                && self.state.backend_handle.as_ref().is_none_or(|b| b.commands.is_closed())
                && matches!(
                    self.state.setup.phase,
                    SetupPhase::ConfigLoading
                        | SetupPhase::ConfigWritten
                        | SetupPhase::ContextConnecting
                        | SetupPhase::ContextConnected
                        | SetupPhase::ResourcesLoading
                )
            {
                self.state.setup.error =
                    "The backend is no longer available. Restart Fluxion to reconnect.".into();
                self.state.setup.phase = SetupPhase::ConnectionFailed;
            }

            match self.state.setup_view {
                SetupView::Boot => boot_app.update(ui, &mut self.state, &ov_theme),
                SetupView::ConfigSource => config_source_app.update(ui, &mut self.state, &ov_theme),
                SetupView::ContextSelection => {
                    context_selection_app.update(ui, &mut self.state, &ov_theme)
                },
                SetupView::Main => {
                    if self.state.pending_context_change.is_some() {
                        egui::CentralPanel::default().show(ui, |ui| {
                            ui.spinner();
                            ui.label("Switching Kubernetes context…");
                        });
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                        return;
                    }
                    self.active_view = self.state.view_state.view;
                    if self.active_view != self.prev_view {
                        self.prev_view = self.active_view;
                        self.state.overview_state.clear();
                    }

                    let previous_namespace = self.state.view_state.selected_namespace.clone();
                    let previous_view = self.state.view_state.view;
                    let previous_context = self.selected_context.clone();
                    let mut actions = top_bar(
                        ui,
                        &ov_theme,
                        &mut self.selected_context,
                        &self.contexts,
                        &mut self.state.view_state,
                        self.catalog.namespaces(),
                        history_dialogue.open,
                    );

                    if actions.refresh_contexts {
                        if let Some(backend) = &self.state.backend_handle {
                            if let Err(error) =
                                backend.commands.try_send(BackendCommand::RefreshContexts)
                            {
                                self.state.data.error = Some(error.to_string());
                            }
                        }
                    }
                    if actions.toggle_theme {
                        gruvbox = !gruvbox;
                        ov_theme = if gruvbox {
                            OvTheme::gruvbox()
                        } else {
                            OvTheme::black()
                        };
                        workspace_style = Arc::new(crate::ui::themes::workspace_style(&ov_theme));
                        ui.ctx().set_global_style(Arc::clone(&workspace_style));
                        ui.set_style(Arc::clone(&workspace_style));
                    }
                    if actions.context_changed && edit_manifest.is_some() {
                        self.selected_context = previous_context.clone();
                        actions.context_changed = false;
                        manifest_error = Some(
                            "Close or save the manifest draft before switching contexts.".into(),
                        );
                    }
                    if edit_manifest.is_some() && actions.change_source {
                        actions.change_source = false;
                        manifest_error = Some(
                            "Close or save the manifest draft before changing the config source."
                                .into(),
                        );
                    }
                    if actions.context_changed {
                        copy_picker = None;
                        copy_notice = None;
                        let target =
                            std::mem::replace(&mut self.selected_context, previous_context);
                        if let Some(backend) = &self.state.backend_handle {
                            let request = Uuid::new_v4();
                            match backend.commands.try_send(BackendCommand::SwitchContext {
                                name: target,
                                request: request.clone(),
                            }) {
                                Ok(()) => {
                                    self.reset_live_view();
                                    self.state.pending_context_change = Some(request);
                                    self.state.connection_status = "Connecting".into();
                                    workspace = Workspace::new();
                                    terminal_session = None;
                                    pending_shell = None;
                                    shell_choice = None;
                                    logs_resource_ref = None;
                                    expanded_inspector = false;
                                    open_inspect = false;
                                    return;
                                },
                                Err(error) => self.state.data.error = Some(error.to_string()),
                            }
                        }
                    }

                    //NOTE: Escape dismisses the foremost workspace dialog, rather than changing the
                    // selected resource or collapsing an inspector behind it.
                    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    let had_overlay = copy_picker.is_some()
                        || cmd_pallete.is_open()
                        || history_dialogue.open
                        || capture_dialogue.open
                        || quick_choice.is_some()
                        || forward_choice.is_some()
                        || edit_manifest.is_some()
                        || shell_choice.is_some();
                    if escape && !cmd_pallete.is_open() && copy_picker.is_none() {
                        if quick_choice.is_some() {
                            quick_choice = None;
                        } else if forward_choice.is_some() {
                            forward_choice = None;
                        } else if edit_manifest.is_some() {
                            // Keep unsaved YAML until explicit Cancel
                        } else if shell_choice.is_some() {
                            shell_choice = None;
                        } else if capture_dialogue.open {
                            capture_dialogue.open = false;
                        } else if history_dialogue.open {
                            history_dialogue.open = false;
                        }
                    }

                    if copy_picker.is_some() || (had_overlay && !cmd_pallete.is_open()) {
                        actions.palette = false;
                    }

                    if actions.history {
                        history_dialogue.open = !history_dialogue.open;
                        if history_dialogue.open {
                            capture_dialogue.open = false;
                        }
                    }

                    if actions.capture {
                        history_dialogue.open = false;
                        capture_dialogue.open_targets();
                    }

                    if let Some(backend) = &self.state.backend_handle {
                        history_dialogue.show(
                            ui.ctx(),
                            &ov_theme,
                            self.context_id,
                            &self.selected_context,
                            &backend.commands,
                        );
                        if std::mem::take(&mut history_dialogue.open_raw_logs) {
                            history_dialogue.open = false;
                            capture_dialogue.open_logs();
                        }
                        capture_dialogue.show(
                            ui.ctx(),
                            &ov_theme,
                            self.context_id,
                            self.state.live_generation,
                            &self.selected_context,
                            &backend.commands,
                        );
                    }

                    if actions.command {
                        self.state.dock_pane.open_operations();
                    }

                    if actions.layout {
                        let layout = match self.state.dock_pane.layout {
                            DockLayout::Bottom => DockLayout::Right,
                            DockLayout::Right => DockLayout::Floating,
                            DockLayout::Floating => DockLayout::Maximized,
                            DockLayout::Maximized => DockLayout::Bottom,
                        };
                        self.state.dock_pane.set_layout(layout);
                    }

                    let terminal_active = self.state.dock_pane.open
                        && matches!(
                            self.state.dock_pane.active.as_ref(),
                            Some(DockTab::Terminal(_))
                        );

                    if escape
                        && !had_overlay
                        && !actions.namespace_picker_active
                        && !terminal_active
                        && !ui.ctx().egui_wants_keyboard_input()
                    {
                        open_inspect = false;
                        expanded_inspector = false;
                    }

                    if actions.change_source {
                        copy_picker = None;
                        copy_notice = None;
                        let request = Uuid::new_v4();
                        if let Some(backend) = &self.state.backend_handle {
                            if let Err(error) = backend
                                .commands
                                .try_send(BackendCommand::Disconnect { request: request.clone() })
                            {
                                self.state.data.error = Some(error.to_string());
                                return;
                            }
                        } else {
                            return;
                        }
                        self.state.pending_context_change = Some(request);
                        logs_resource_ref = None;
                        self.reset_live_view();
                        self.state.setup = SetupState::default();
                        self.state.data = Data::default();
                        self.state.overview_state.clear();
                        self.state.view_state = ViewState::default();
                        self.state.dock_pane = DockPane::default();
                        self.state.log_line.clear();
                        self.state.operations.clear();
                        self.overview = Overview::default();
                        workspace = Workspace::new();
                        expanded_inspector = false;
                        self.search_items = SearchItems::default();
                        self.search_index = SearchIndex::default();
                        self.selected_resource = None;
                        open_inspect = false;
                        terminal_session = None;
                        pending_shell = None;
                        shell_choice = None;
                        self.state.yaml_cache = None;
                        config_source_app = ConfigSourceApp::new(None);
                        context_selection_app = ContextSelectionApp::new();
                        self.state.setup_view = SetupView::ConfigSource;
                        return;
                    }

                    egui::Panel::bottom("workspace_footer")
                        .exact_size(30.0)
                        .frame(
                            egui::Frame::NONE
                                .fill(ov_theme.card_bg)
                                .inner_margin(Margin::symmetric(12, 0)),
                        )
                        .show(ui, |ui| {
                            let rect = ui.max_rect();
                            ui.painter().hline(
                                rect.x_range(),
                                rect.top(),
                                egui::Stroke::new(1.0, ov_theme.card_border),
                            );
                            ui.horizontal_centered(|ui| {
                                let width = ui.available_width();
                                let status = &self.state.connection_status;
                                let short = status
                                    .split_once(':')
                                    .map_or(status.as_str(), |(short, _)| short);
                                let text = format!("{workspace_count} matching resources");
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(text).size(10.0).color(ov_theme.muted),
                                    )
                                    .truncate(),
                                );

                                let (icon, color) = if status == "Connected" {
                                    (crate::ui::icons::Icon::Check, ov_theme.ok)
                                } else if status.starts_with("Failed") || status.starts_with("Disconnected") {
                                    (crate::ui::icons::Icon::Unplug, ov_theme.err)
                                } else {
                                    (crate::ui::icons::Icon::Clock, ov_theme.warn)
                                };

                                let (rect, response) = ui.allocate_exact_size(egui::vec2(14.0, 16.0), egui::Sense::hover());
                                crate::ui::icons::paint(ui.painter(), icon, rect.center(), 12.0, color);
                                response.on_hover_text(status);

                                ui.colored_label(color, crate::ui::layout::short_label(short, 24))
                                    .on_hover_text(status);

                                if let Some((message, until)) = &copy_notice {
                                    let now = ui.input(|input| input.time);
                                    if now < *until {
                                        ui.label(egui::RichText::new(message).size(11.0).color(ov_theme.ok));
                                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(*until - now));
                                    }
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Operations Log")
                                                        .size(11.0),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.state.dock_pane.open_operations();
                                        }
                                        if let Some(endpoint) = &self.state.forward_endpoint {
                                            if ui
                                                .button("Copy forward")
                                                .on_hover_text(endpoint)
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(
                                                    endpoint
                                                        .split(" → ")
                                                        .next()
                                                        .unwrap_or(endpoint)
                                                        .to_string(),
                                                );
                                            }
                                            if ui
                                                .button("Stop forward")
                                                .on_hover_text(endpoint)
                                                .clicked()
                                            {
                                                if let Some(backend) = &self.state.backend_handle {
                                                    let _ = backend.commands.try_send(
                                                        BackendCommand::StopForward {
                                                            generation: self.state.live_generation,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                        if width >= 960.0 {
                                            ui.label(
                                                egui::RichText::new(
                                                    "j/k navigate · Enter inspect · y copy · / filter",
                                                )
                                                .size(10.0)
                                                .color(ov_theme.muted),
                                            );
                                        }
                                    },
                                );
                            });
                        });

                    self.sidebar_ui(ui, &ov_theme);

                    if previous_namespace != self.state.view_state.selected_namespace
                        || previous_view != self.state.view_state.view
                    {
                        expanded_inspector = false;
                        self.selected_resource = None;
                        self.inspector_object = None;
                        open_inspect = false;
                        self.refresh_namespace_view();
                    }

                    if let Some(uid) = self.state.watchpoint_jump.take() {
                        if let Some(pin) = self.state.watchpoints.get_mut(&uid) {
                            pin.changes = 0;
                        }
                        if self.catalog.get(&uid).is_some() {
                            self.handle_palette_action(PaletteAction::Selected(uid));
                            reveal_selection = true;
                            open_inspect = true;
                            expanded_inspector = false;
                            inspector_tab = InspectorTab::Overview;
                        }
                    }

                    let exit_action = if terminal_session
                        .as_mut()
                        .is_some_and(|session| session.term.has_exited())
                    {
                        let session = terminal_session.take().expect("checked session");
                        self.state.dock_pane.close_tab(&DockTab::Terminal(session.id))
                    } else {
                        None
                    };

                    let bottom_dock = self.state.dock_pane.open
                        && self.state.dock_pane.layout == DockLayout::Bottom;
                    let mut panel_open = open_inspect && !expanded_inspector;
                    let mut inspector_actions = crate::ui::inspection::InspectorActions::default();
                    if bottom_dock {
                        if open_inspect {
                            self.update_inspector();
                        }
                        inspector_actions = inspector_panel(
                            ui,
                            &ov_theme,
                            &mut panel_open,
                            &mut inspector_tab,
                            self.inspector_object.as_ref(),
                            false,
                        );
                    }

                    let dock_action =
                        panel(ui, &ov_theme, &mut self.state.dock_pane, |ui, dock| {
                            match dock.active.clone() {
                                Some(DockTab::Logs(id)) => {
                                    if let Some(session) = dock.sessions.iter().find(|s| s.id == id)
                                    {
                                        if self.state.log_pane.following && self.state.log_page == 0
                                        {
                                            if let Some((lines, next_cursor)) =
                                                self.state.pending_live_page.take()
                                            {
                                                self.state.log_line = lines;
                                                self.state.log_next_cursor = next_cursor;
                                            }
                                        }

                                        let page_action = logs_content(
                                            ui,
                                            &ov_theme,
                                            &mut self.state.log_pane,
                                            &self.state.log_line,
                                            &self
                                                .state
                                                .log_line
                                                .iter()
                                                .map(|line| line.container.clone())
                                                .collect::<std::collections::BTreeSet<_>>()
                                                .into_iter()
                                                .collect::<Vec<_>>(),
                                            &mut self.state.log_page,
                                            self.state.log_next_cursor,
                                        );

                                        if let Some(action) = page_action {
                                            match self.state.backend_handle.as_ref() {
                                                Some(backend) => {
                                                    if let Err(error) = backend
                                                        .commands
                                                        .try_send(BackendCommand::LoadPage(action))
                                                    {
                                                        self.state.data.error = Some(format!(
                                                            "Unable to load log page: {error}"
                                                        ));
                                                    }
                                                },
                                                None => {
                                                    self.state.data.error =
                                                        Some("No active backend connection".into());
                                                },
                                            }
                                        }
                                    }
                                },
                                Some(DockTab::Terminal(id)) => {
                                    if let Some(session) =
                                        terminal_session.as_mut().filter(|session| session.id == id)
                                    {
                                        crate::ui::terminal::terminal_view_with_input(
                                            ui,
                                            &ov_theme,
                                            session,
                                            !had_overlay
                                                && !actions.palette
                                                && !history_dialogue.open
                                                && !capture_dialogue.open,
                                        );
                                    }
                                },
                                Some(DockTab::Operations) => {
                                    operations_content(
                                        ui,
                                        &ov_theme,
                                        &self.state.operations,
                                        &mut operations_log,
                                    );
                                },
                                None => {},
                            }
                        });

                    for action in [exit_action, dock_action].into_iter().flatten() {
                        match action {
                            DockAction::CloseLogs(_) => {
                                if let Some(backend) = self.state.backend_handle.as_ref() {
                                    if let Err(error) =
                                        backend.commands.try_send(BackendCommand::CloseLogTab)
                                    {
                                        self.state.data.error =
                                            Some(format!("Unable to close log stream: {error}"));
                                    }
                                }
                            },

                            DockAction::CloseTerminal(id) => {
                                if terminal_session.as_ref().is_some_and(|session| session.id == id)
                                {
                                    terminal_session = None;
                                }
                            },
                        }
                    }

                    if !bottom_dock {
                        if open_inspect {
                            self.update_inspector();
                        }
                        inspector_actions = inspector_panel(
                            ui,
                            &ov_theme,
                            &mut panel_open,
                            &mut inspector_tab,
                            self.inspector_object.as_ref(),
                            false,
                        );
                    }

                    let mut close_resource_tab = None;
                    if let Some((uid, actions)) = expanded_actions.take() {
                        if self.selected_resource.as_deref() == Some(uid.as_str()) {
                            inspector_actions = actions;
                            if inspector_actions.close && expanded_inspector {
                                close_resource_tab = Some(uid);
                                inspector_actions.close = false;
                            }
                        }
                    }

                    if let Some(uid) = inspector_actions.open_related.clone() {
                        self.handle_palette_action(PaletteAction::Selected(uid));
                        inspector_tab = InspectorTab::Overview;
                    }

                    if inspector_actions.expand {
                        expanded_inspector = true;
                        if let Some(uid) = self.selected_resource.clone() {
                            if !resource_tabs.contains(&uid) {
                                resource_tabs.push(uid);
                            }
                        }
                    }

                    if inspector_actions.toggle_pin {
                        if let Some(resource) = self.selected_live_resource() {
                            if self.state.watchpoints.remove(&resource.uid).is_none() {
                                self.state
                                    .watchpoints
                                    .insert(resource.uid.clone(), Watchpoint::new(&resource));
                            }
                        }
                    }

                    if inspector_actions.fetch_events {
                        if let (Some(resource), Some(backend)) =
                            (self.selected_live_resource(), &self.state.backend_handle)
                        {
                            if let Err(e) =
                                backend.commands.try_send(BackendCommand::FetchResourceEvents {
                                    resource,
                                    generation: self.state.live_generation,
                                })
                            {
                                self.state.data.error = Some(e.to_string());
                            }
                        }
                    }

                    if inspector_actions.edit_yaml && edit_manifest.is_none() {
                        manifest_error = None;
                        manifest_pending = false;
                        manifest_generation = self.state.live_generation;
                        manifest_context = self.selected_context.clone();
                        if let (Some(resource), Some((uid, yaml))) =
                            (self.selected_live_resource(), &self.state.yaml_cache)
                        {
                            if resource.uid == *uid {
                                edit_manifest = Some((resource, yaml.clone(), yaml.clone()));
                            }
                        }
                    }

                    if inspector_actions.close {
                        open_inspect = false;
                        expanded_inspector = false;
                    } else if !expanded_inspector {
                        open_inspect = panel_open;
                    }

                    if inspector_actions.capture {
                        if let Some(resource) = self.selected_pod_resource() {
                            history_dialogue.open = false;
                            capture_dialogue.open_pod(&resource);
                        }
                    }

                    if inspector_actions.history {
                        if let (Some(uid), Some(backend)) =
                            (self.selected_resource.clone(), &self.state.backend_handle)
                        {
                            history_dialogue.open_timeline(self.context_id, uid, &backend.commands);
                        }
                    }

                    let mut shortcuts = !had_overlay
                        && !actions.namespace_picker_active
                        && !cmd_pallete.is_open()
                        && !actions.palette
                        && !ui.ctx().egui_wants_keyboard_input()
                        && !(self.state.dock_pane.open
                            && matches!(
                                self.state.dock_pane.active.as_ref(),
                                Some(DockTab::Terminal(_))
                            ))
                        && shell_choice.is_none()
                        && edit_manifest.is_none()
                        && forward_choice.is_none()
                        && quick_choice.is_none()
                        && !history_dialogue.open
                        && !capture_dialogue.open;

                    if shortcuts
                        && ui.input(|i| {
                            i.events.iter().any(|e| {
                                matches!(e,
                        egui::Event::Text(text) if text==":")
                            })
                        })
                    {
                        cmd_pallete.open_commands();
                    }

                    if shortcuts
                        && ui.input(|i| {
                            i.modifiers.alt
                                && (i.key_pressed(egui::Key::ArrowLeft)
                                    || i.key_pressed(egui::Key::ArrowRight))
                        })
                    {
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                            navigation_index = navigation_index.saturating_sub(1);
                        } else if navigation_index + 1 < navigation.len() {
                            navigation_index += 1;
                        }
                        if let Some((view, ns)) = navigation.get(navigation_index) {
                            self.state.view_state.view = *view;
                            self.state.view_state.selected_namespace = ns.clone();
                            self.refresh_namespace_view();
                            self.selected_resource = None;
                            open_inspect = false;
                            expanded_inspector = false;
                        }
                    }

                    if shortcuts {
                        if let Some(resource) = self.selected_live_resource() {
                            let (copy_name, open_picker) = ui.ctx().input_mut(|input| {
                                let copy_event = input
                                    .events
                                    .iter()
                                    .any(|event| matches!(event, egui::Event::Copy));
                                let copy_key =
                                    input.consume_shortcut(&egui::KeyboardShortcut::new(
                                        egui::Modifiers::COMMAND,
                                        egui::Key::C,
                                    ));
                                if copy_event {
                                    input
                                        .events
                                        .retain(|event| !matches!(event, egui::Event::Copy));
                                }
                                (
                                    copy_event || copy_key,
                                    !input.modifiers.any()
                                        && input.consume_key(egui::Modifiers::NONE, egui::Key::Y),
                                )
                            });

                            if copy_name {
                                ui.ctx().copy_text(resource.name.clone());
                                copy_notice = Some((
                                    "Copied resource name".into(),
                                    ui.input(|i| i.time) + 1.5,
                                ));
                                ui.ctx().request_repaint();
                                shortcuts = false;
                            } else if open_picker {
                                if let Some(object) = self.catalog.inspector(&resource.uid) {
                                    copy_picker = Some(crate::ui::copy_picker::CopyPicker::new(
                                        &resource, object,
                                    ));
                                    shortcuts = false;
                                }
                            }
                        }
                    }

                    if shortcuts
                        && open_inspect
                        && ui.ctx().input_mut(|input| {
                            input.modifiers.shift
                                && !input.modifiers.ctrl
                                && !input.modifiers.alt
                                && !input.modifiers.mac_cmd
                                && input.consume_key(egui::Modifiers::SHIFT, egui::Key::Y)
                        })
                    {
                        inspector_tab = InspectorTab::Yaml;
                        self.fetch_selected_yaml();
                    }

                    if inspector_actions.logs
                        || (shortcuts
                            && open_inspect
                            && ui.input(|input| {
                                !input.modifiers.any() && input.key_pressed(egui::Key::L)
                            }))
                    {
                        logs_resource_ref = self.selected_pod_resource();
                    }

                    if quick_choice.is_none() && forward_choice.is_none() && shell_choice.is_none()
                    {
                        action_error = None;
                    }

                    if let Some(action) = inspector_actions.quick_action {
                        if let Some(resource) = self.selected_live_resource() {
                            quick_choice = Some((resource, action, String::new()));
                        }
                    }

                    if let Some((resource, action, confirm_name)) = &mut quick_choice {
                        let mut submit = false;
                        let mut cancel = false;
                        egui::Modal::new(egui::Id::new("confirm_live_action"))
                            .frame(crate::ui::layout::browser_frame(&ov_theme).inner_margin(egui::Margin::same(16)))
                            .show(ui.ctx(), |ui| {
                                ui.set_width(460.0_f32.min(ui.ctx().content_rect().width() * 0.85));
                                ui.heading(format!("{} {}", action.label(), resource.kind.as_str()));
                                ui.label(format!("Context: {} · Namespace: {}", self.selected_context, resource.namespace.as_deref().unwrap_or("cluster")));
                                ui.label(format!("Name: {} · UID: {}", resource.name, resource.uid));

                                if *action==crate::cluster::operations::QuickAction::Delete {
                                    ui.colored_label(ov_theme.err,
                                        "Deletion may cascade to dependents; controllers may recreate the resource. No force delete is used.");
                                } else {
                                    ui.label("Request a rolling restart by updating the workload template annotation. Availability is not guaranteed.");
                                }

                                ui.label("Type the exact resource name to confirm:");
                                ui.text_edit_singleline(&mut *confirm_name);
                                if let Some(error) = &action_error {
                                    ui.colored_label(ov_theme.err, error);
                                }
                                ui.horizontal(|ui| {
                                    submit = ui.add_enabled(confirm_name.as_str()==resource.name.as_str(),
                                        egui::Button::new(format!("Confirm {}",
                                            action.label()))).clicked();
                                    cancel = ui.button("Cancel").clicked();
                                });
                        });

                        if submit {
                            if let Some(backend) = &self.state.backend_handle {
                                if let Err(e) =
                                    backend.commands.try_send(BackendCommand::QuickAction {
                                        resource: resource.clone(),
                                        generation: self.state.live_generation,
                                        action: *action,
                                    })
                                {
                                    action_error = Some(e.to_string());
                                    submit = false;
                                }
                            } else {
                                submit = false;
                                action_error = Some("No active backend connection".into());
                            }
                        }
                        if submit || cancel {
                            quick_choice = None;
                        }
                    }

                    if inspector_actions.port_forward {
                        if let Some(resource) = self.selected_pod_resource() {
                            forward_choice = Some((resource, 0, 8080));
                        }
                    }

                    if let Some((resource, local, remote)) = &mut forward_choice {
                        let mut submit = false;
                        let mut cancel = false;
                        egui::Modal::new(egui::Id::new("port_forward"))
                            .frame(crate::ui::layout::browser_frame(&ov_theme).inner_margin(egui::Margin::same(16)))
                            .show(ui.ctx(), |ui| {
                                ui.set_width(420.0_f32.min(ui.ctx().content_rect().width() * 0.85));
                                ui.heading("Port-forward to Pod");
                                ui.label(format!("{} / {}", resource.namespace.as_deref().unwrap_or(""), resource.name));
                                ui.label("Loopback only. Local port 0 selects an available port. Remote connection is established on first local connection.");
                                egui::Grid::new("forward_ports").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                                    ui.label("Local port");
                                    ui.add_sized([100.0, 28.0], egui::DragValue::new(&mut *local));
                                    ui.end_row();
                                    ui.label("Remote port");
                                    ui.add_sized([100.0, 28.0], egui::DragValue::new(&mut *remote));
                                    ui.end_row();
                                });
                                ui.separator();
                                if let Some(error) = &action_error {
                                    ui.colored_label(ov_theme.err, error);
                                }
                                ui.horizontal(|ui| {
                                    cancel = ui.button("Cancel").clicked();
                                    submit = ui.add_enabled(*remote != 0 && self.state.forward_endpoint.is_none(),
                                        egui::Button::new("Open listener")).clicked();
                                });
                        });

                        if submit {
                            if let Some(backend) = &self.state.backend_handle {
                                if let Err(e) =
                                    backend.commands.try_send(BackendCommand::StartForward {
                                        resource: resource.clone(),
                                        generation: self.state.live_generation,
                                        local: *local,
                                        remote: *remote,
                                    })
                                {
                                    action_error = Some(e.to_string());
                                    submit = false;
                                }
                            } else {
                                submit = false;
                                action_error = Some("No active backend connection".into());
                            }
                        }
                        if submit || cancel {
                            forward_choice = None;
                        }
                    }

                    if inspector_actions.fetch_yaml {
                        self.fetch_selected_yaml();
                    }

                    if let Some((resource, original, draft)) = &mut edit_manifest {
                        let mut submit = false;
                        let mut cancel = false;
                        egui::Modal::new(egui::Id::new("edit_live_manifest"))
                            .frame(crate::ui::layout::browser_frame(&ov_theme).inner_margin(egui::Margin::same(16)))
                            .show(ui.ctx(), |ui| {
                                let size = ui.ctx().content_rect().size();
                                ui.set_width(720.0_f32.min(size.x * 0.85));
                                ui.heading("Edit live manifest");
                                ui.label(format!("{} / {} · {}", resource.kind.as_str(), resource.name, manifest_context));
                                ui.label("Replace the live resource. Server dry-run and resourceVersion checks are performed before writing. Status and immutable fields may be rejected.");
                                egui::ScrollArea::vertical()
                                    .max_height((size.y * 0.56).clamp(80.0, 480.0))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.add_enabled_ui(!manifest_pending, |ui| {
                                            crate::ui::yaml_view::editor(ui, &ov_theme, draft);
                                        });
                                    });
                                if let Some(error) = &manifest_error {
                                    ui.colored_label(ov_theme.err, error);
                                }
                                if manifest_pending {
                                    ui.label("Waiting for API server confirmation…");
                                }
                                ui.horizontal(|ui| {
                                    submit = ui.add_enabled(!manifest_pending && manifest_generation == self.state.live_generation && draft.as_str()!=original.as_str(),
                                        egui::Button::new("Validate and replace live resource")).clicked();
                                    crate::ui::components::copy_button(ui, "manifest_draft", "Copy draft", draft);
                                    cancel = ui.add_enabled(!manifest_pending, egui::Button::new("Cancel")).clicked();
                                });
                        });

                        if submit {
                            if let Some(backend) = &self.state.backend_handle {
                                match backend.commands.try_send(
                                    BackendCommand::ReplaceResourceYaml {
                                        resource: resource.clone(),
                                        generation: self.state.live_generation,
                                        original: original.clone(),
                                        edited: draft.clone(),
                                    },
                                ) {
                                    Ok(()) => {
                                        manifest_pending = true;
                                        manifest_error = None;
                                    },
                                    Err(error) => manifest_error = Some(error.to_string()),
                                }
                            } else {
                                manifest_error = Some("No active backend connection".into());
                            }
                        }

                        if cancel {
                            edit_manifest = None;
                            manifest_error = None;
                        }
                    }

                    if let Some(resource) = logs_resource_ref.take() {
                        self.open_logs(&resource);
                        ui.request_repaint();
                    }

                    if (inspector_actions.shell
                        || (shortcuts
                            && open_inspect
                            && ui.input(|input| {
                                !input.modifiers.any() && input.key_pressed(egui::Key::S)
                            })))
                        && pending_shell.is_none()
                    {
                        if let Some(pod) = self
                            .pods(self.state.view_state.selected_namespace.as_deref())
                            .find(|pod| Some(pod.uid.as_str()) == self.selected_resource.as_deref())
                        {
                            let containers: Vec<String> = pod
                                .containers
                                .as_deref()
                                .unwrap_or_default()
                                .iter()
                                .map(|container| container.name.clone())
                                .collect();
                            if let Some(first) = containers.first().cloned() {
                                shell_choice =
                                    Some((pod.search_data().resource, containers, first));
                            }
                        }
                    }

                    if let Some((resource, containers, selected)) = &mut shell_choice {
                        let mut confirm = false;
                        let mut cancel = false;
                        egui::Modal::new(egui::Id::new("pod_shell"))
                            .frame(
                                crate::ui::layout::browser_frame(&ov_theme)
                                    .inner_margin(egui::Margin::same(16)),
                            )
                            .show(ui.ctx(), |ui| {
                                ui.set_width(380.0_f32.min(ui.ctx().content_rect().width() * 0.85));
                                ui.heading("Open pod shell");
                                ui.label(format!(
                                    "{} / {}",
                                    resource.namespace.as_deref().unwrap_or(""),
                                    resource.name
                                ));
                                egui::ComboBox::from_id_salt("shell_container")
                                    .selected_text(selected.as_str())
                                    .show_ui(ui, |ui| {
                                        for container in containers.iter() {
                                            ui.selectable_value(
                                                selected,
                                                container.clone(),
                                                container,
                                            );
                                        }
                                    });
                                ui.label("Shell: /bin/sh (must exist in the container)");
                                ui.separator();
                                if let Some(error) = &action_error {
                                    ui.colored_label(ov_theme.err, error);
                                }
                                ui.horizontal(|ui| {
                                    cancel = ui.button("Cancel").clicked();
                                    confirm = ui.button("Connect").clicked();
                                });
                            });

                        if confirm {
                            if let Some(backend) = &self.state.backend_handle {
                                let (sender, receiver) = tokio::sync::oneshot::channel();
                                let id = format!("shell:{}:{}", resource.uid, selected);
                                let title = format!("{}/{}", resource.name, selected);
                                match backend.commands.try_send(BackendCommand::OpenPodShell {
                                    resource: resource.clone(),
                                    container: selected.clone(),
                                    reply: sender,
                                }) {
                                    Ok(()) => pending_shell = Some((id, title, receiver)),
                                    Err(error) => {
                                        action_error = Some(error.to_string());
                                        confirm = false;
                                    },
                                }
                            } else {
                                confirm = false;
                                action_error = Some("No active backend connection".into());
                            }
                        }
                        if confirm || cancel {
                            shell_choice = None;
                        }
                    }

                    let was_open = self.state.log_pane.open;
                    self.close_logs_if_needed(was_open);

                    if let Some(action) =
                        cmd_pallete.show(ui.ctx(), &ov_theme, &self.search_items, actions.palette)
                    {
                        match action {
                            PaletteAction::Command(command) => match command.as_str() {
                                "overview" => self.state.view_state.view = View::Overview,
                                "pods" => self.state.view_state.view = View::Pods,
                                "deployments" => self.state.view_state.view = View::Deployments,
                                "statefulsets" => self.state.view_state.view = View::StatefulSets,
                                "daemonsets" => self.state.view_state.view = View::DaemonSets,
                                "cronjobs" => self.state.view_state.view = View::CronJobs,
                                "namespaces" => self.state.view_state.view = View::Namespaces,
                                "nodes" => self.state.view_state.view = View::Nodes,
                                "jobs" => self.state.view_state.view = View::Jobs,
                                "replicasets" => self.state.view_state.view = View::ReplicaSets,
                                "services" => self.state.view_state.view = View::Services,
                                "ingresses" => self.state.view_state.view = View::Ingresses,
                                "networkpolicies" => {
                                    self.state.view_state.view = View::NetworkPolicies
                                },
                                "configmaps" => self.state.view_state.view = View::ConfigMaps,
                                "secrets" => self.state.view_state.view = View::Secrets,
                                "pvcs" | "persistentvolumeclaims" => {
                                    self.state.view_state.view = View::PersistentVolumeClaims
                                },
                                "persistentvolumes" => {
                                    self.state.view_state.view = View::PersistentVolumes
                                },
                                "storageclasses" => {
                                    self.state.view_state.view = View::StorageClasses
                                },
                                "serviceaccounts" => {
                                    self.state.view_state.view = View::ServiceAccounts
                                },
                                "roles" => self.state.view_state.view = View::Roles,
                                "rolebindings" => self.state.view_state.view = View::RoleBindings,
                                "clusterroles" => self.state.view_state.view = View::ClusterRoles,
                                "clusterrolebindings" => {
                                    self.state.view_state.view = View::ClusterRoleBindings
                                },
                                "events" => {
                                    open_inspect = true;
                                    inspector_tab = InspectorTab::Events;
                                    if let (Some(resource), Some(backend)) =
                                        (self.selected_live_resource(), &self.state.backend_handle)
                                    {
                                        let _ = backend.commands.try_send(
                                            BackendCommand::FetchResourceEvents {
                                                resource,
                                                generation: self.state.live_generation,
                                            },
                                        );
                                    }
                                },
                                "relationships" => {
                                    open_inspect = true;
                                    inspector_tab = InspectorTab::Relationships;
                                },
                                "timeline" => {
                                    if let (Some(uid), Some(backend)) =
                                        (self.selected_resource.clone(), &self.state.backend_handle)
                                    {
                                        history_dialogue.open_timeline(
                                            self.context_id,
                                            uid,
                                            &backend.commands,
                                        );
                                    }
                                },
                                "expand" => {
                                    if let Some(uid) = self.selected_resource.clone() {
                                        if !resource_tabs.contains(&uid) {
                                            resource_tabs.push(uid);
                                        }
                                        expanded_inspector = true;
                                        open_inspect = true;
                                    }
                                },
                                "close" => {
                                    if expanded_inspector {
                                        close_resource_tab = self.selected_resource.clone();
                                    }
                                    if close_resource_tab.is_none() {
                                        expanded_inspector = false;
                                        open_inspect = false;
                                    }
                                },
                                "restart" | "delete" => {
                                    let action = if command == "restart" {
                                        crate::cluster::operations::QuickAction::Restart
                                    } else {
                                        crate::cluster::operations::QuickAction::Delete
                                    };
                                    if let Some(resource) = self.selected_live_resource() {
                                        if action.allowed(resource.kind.as_str()) {
                                            quick_choice = Some((resource, action, String::new()));
                                        } else {
                                            self.state.data.error = Some(
                                                "Action is unavailable for the selected resource"
                                                    .into(),
                                            );
                                        }
                                    }
                                },
                                "port-forward" => {
                                    if let Some(r) = self.selected_pod_resource() {
                                        forward_choice = Some((r, 0, 8080));
                                    }
                                },
                                "pin" => {
                                    if let Some(r) = self.selected_live_resource() {
                                        if self.state.watchpoints.remove(&r.uid).is_none() {
                                            self.state
                                                .watchpoints
                                                .insert(r.uid.clone(), Watchpoint::new(&r));
                                        }
                                    }
                                },
                                "operations" => self.state.dock_pane.open_operations(),
                                "history" => {
                                    capture_dialogue.open = false;
                                    history_dialogue.open = true;
                                },
                                "capture" => {
                                    history_dialogue.open = false;
                                    capture_dialogue.open_targets();
                                },
                                "historical logs" => {
                                    history_dialogue.open = false;
                                    capture_dialogue.open_logs();
                                },
                                "logs" => logs_resource_ref = self.selected_pod_resource(),
                                "yaml" => {
                                    open_inspect = true;
                                    inspector_tab = InspectorTab::Yaml;
                                    self.fetch_selected_yaml();
                                },
                                _ => {},
                            },
                            other => {
                                let is_selection = matches!(&other, PaletteAction::Selected(_));
                                self.handle_palette_action(other);
                                if is_selection && self.selected_resource.is_some() {
                                    reveal_selection = true;
                                    open_inspect = true;
                                    expanded_inspector = false;
                                    inspector_tab = InspectorTab::Overview;
                                }
                            },
                        }
                    }

                    let current_location = (
                        self.state.view_state.view,
                        self.state.view_state.selected_namespace.clone(),
                    );

                    if navigation.get(navigation_index) != Some(&current_location) {
                        navigation.truncate(navigation_index.saturating_add(1));
                        navigation.push(current_location);
                        navigation_index = navigation.len() - 1;
                    }

                    let old_namespace = self.state.view_state.selected_namespace.clone();
                    let old_view = self.state.view_state.view;
                    let margin = crate::ui::layout::collection_margin(ui.available_width());

                    let central_panel = egui::CentralPanel::default().frame(
                        egui::Frame::NONE
                            .fill(ov_theme.background())
                            .inner_margin(Margin::symmetric(margin, 0)),
                    );

                    central_panel.show(ui, |ui| {
                        resource_tabs.retain(|uid| self.catalog.get(uid).is_some());
                        let mut activate = None;
                        let mut close = close_resource_tab.take();
                        if !resource_tabs.is_empty() {
                            crate::ui::layout::browser_tabs(
                                ui,
                                &ov_theme,
                                "workspace_tabs",
                                |ui| {
                                    if crate::ui::layout::tab(
                                        ui,
                                        &ov_theme,
                                        "Workspace",
                                        !expanded_inspector,
                                    )
                                    .clicked()
                                    {
                                        expanded_inspector = false;
                                        open_inspect = false;
                                    }
                                    for uid in &resource_tabs {
                                        if let Some(row) = self.catalog.get(uid) {
                                            ui.push_id(uid, |ui| {
                                                let name = crate::ui::layout::short_label(
                                                    &row.resource.name,
                                                    30,
                                                );
                                                let active = expanded_inspector
                                                    && self.selected_resource.as_ref() == Some(uid);
                                                if crate::ui::layout::tab(
                                                    ui, &ov_theme, &name, active,
                                                )
                                                .on_hover_text(&row.resource.name)
                                                .clicked()
                                                {
                                                    activate = Some(uid.clone());
                                                }
                                                if crate::ui::components::close_button(
                                                    ui,
                                                    &ov_theme,
                                                    28.0,
                                                    &format!("Close {} tab", row.resource.name),
                                                )
                                                .clicked()
                                                {
                                                    close = Some(uid.clone());
                                                }
                                            });
                                        }
                                    }
                                },
                            );
                        }

                        if let Some(uid) = close {
                            if let Some(index) = resource_tabs.iter().position(|item| item == &uid)
                            {
                                resource_tabs.remove(index);
                                if expanded_inspector
                                    && self.selected_resource.as_ref() == Some(&uid)
                                {
                                    activate = resource_tabs
                                        .get(index.min(resource_tabs.len().saturating_sub(1)))
                                        .cloned();
                                    if activate.is_none() {
                                        expanded_inspector = false;
                                        open_inspect = false;
                                    }
                                }
                            }
                        }

                        if let Some(uid) = activate {
                            self.handle_palette_action(PaletteAction::Selected(uid));
                            self.update_inspector();
                            open_inspect = true;
                            expanded_inspector = true;
                            inspector_tab = InspectorTab::Overview;
                        }

                        if expanded_inspector {
                            if let Some(object) = self.inspector_object.as_ref() {
                                ui.add_space(12.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Resource detail")
                                            .size(11.0)
                                            .color(ov_theme.muted),
                                    );
                                });
                                ui.separator();
                                let actions = crate::ui::inspection::render_details(
                                    ui,
                                    &ov_theme,
                                    &mut inspector_tab,
                                    object,
                                    true,
                                );
                                if actions.close
                                    || actions.logs
                                    || actions.shell
                                    || actions.capture
                                    || actions.port_forward
                                    || actions.quick_action.is_some()
                                    || actions.toggle_pin
                                    || actions.fetch_yaml
                                    || actions.edit_yaml
                                    || actions.fetch_events
                                    || actions.history
                                    || actions.open_related.is_some()
                                {
                                    expanded_actions = Some((object.id.clone(), actions));
                                }
                                return;
                            } else {
                                expanded_inspector = false;
                            }
                        }

                        let location = (
                            self.state.view_state.view,
                            self.state.view_state.selected_namespace.clone(),
                        );

                        if query_location.as_ref() != Some(&location) {
                            if let Some(previous) = query_location.replace(location.clone()) {
                                if collection_queries.len() >= 256 {
                                    collection_queries.clear();
                                }
                                collection_queries.insert(previous, collection_query.clone());
                            }
                            collection_query =
                                collection_queries.remove(&location).unwrap_or_else(|| {
                                    let mut query = collection::Query::default();
                                    query.reset();
                                    query
                                });
                        }

                        if std::mem::take(&mut reveal_selection) {
                            if let Some(uid) = self.selected_resource.as_deref() {
                                collection_query.reveal(
                                    &self.catalog,
                                    self.state.view_state.view,
                                    self.state.view_state.selected_namespace.as_deref(),
                                    uid,
                                );
                            }
                        }

                        let previous_query = collection_query.clone();
                        let result = collection::show(
                            ui,
                            &ov_theme,
                            &self.catalog,
                            &mut self.state.view_state,
                            &mut collection_query,
                            self.selected_resource.as_deref(),
                            &self.selected_context,
                            shortcuts,
                            navigation_index > 0,
                            navigation_index + 1 < navigation.len(),
                        );

                        workspace_count = result.count;
                        if query_location.as_ref()
                            != Some(&(
                                self.state.view_state.view,
                                self.state.view_state.selected_namespace.clone(),
                            ))
                        {
                            // View all inherits the overview query, even when the destination
                            // has a previously saved query.
                            if result.overview_jump {
                                let target = (
                                    self.state.view_state.view,
                                    self.state.view_state.selected_namespace.clone(),
                                );
                                if collection_queries.len() >= 256 {
                                    collection_queries.clear();
                                }
                                collection_queries.remove(&target);
                                if let Some(previous) = query_location.replace(target) {
                                    collection_queries.insert(previous, collection_query.clone());
                                }
                            } else {
                                collection_query = previous_query;
                            }
                        }

                        if result.back || result.forward {
                            if result.back {
                                navigation_index = navigation_index.saturating_sub(1);
                            } else if navigation_index + 1 < navigation.len() {
                                navigation_index += 1;
                            }
                            if let Some((view, ns)) = navigation.get(navigation_index) {
                                self.state.view_state.view = *view;
                                self.state.view_state.selected_namespace = ns.clone();
                            }
                        }

                        if old_namespace != self.state.view_state.selected_namespace
                            || old_view != self.state.view_state.view
                        {
                            self.refresh_namespace_view();
                            self.selected_resource = None;
                            self.inspector_object = None;
                            open_inspect = false;
                        }

                        if let Some(uid) = result.select {
                            if self.selected_resource.as_ref() != Some(&uid) {
                                inspector_tab = InspectorTab::Overview;
                                self.state.yaml_cache = None;
                            }
                            self.selected_resource = Some(uid);
                            if result.inspect {
                                open_inspect = true;
                            }
                        }

                        if result.expand {
                            expanded_inspector = true;
                            open_inspect = true;
                            if let Some(uid) = self.selected_resource.clone() {
                                if !resource_tabs.contains(&uid) {
                                    resource_tabs.push(uid);
                                }
                            }
                        }

                        if result.toggle_inspector && self.selected_resource.is_some() {
                            open_inspect = !open_inspect;
                        }

                        if result.logs.is_some() {
                            logs_resource_ref = result.logs;
                        }

                        if result.history {
                            capture_dialogue.open = false;
                            history_dialogue.open = true;
                        }

                        if result.retention {
                            capture_dialogue.open = false;
                            history_dialogue.open_retention();
                        }
                    });

                    if let Some(picker) = copy_picker.as_mut() {
                        let (close, copied) = picker.show(ui.ctx(), &ov_theme);
                        if let Some(label) = copied {
                            copy_notice =
                                Some((format!("Copied {label}"), ui.input(|i| i.time) + 1.5));
                            ui.ctx().request_repaint();
                        }
                        if close {
                            copy_picker = None;
                        }
                    }

                    if copy_picker.is_none()
                        && !history_dialogue.open
                        && !capture_dialogue.open
                        && !cmd_pallete.is_open()
                        && edit_manifest.is_none()
                        && quick_choice.is_none()
                        && forward_choice.is_none()
                        && shell_choice.is_none()
                    {
                        if let Some(error) = self.state.data.error.as_deref() {
                            if crate::ui::layout::workspace_notice(ui.ctx(), &ov_theme, error, true)
                            {
                                self.state.data.error = None;
                            }
                        } else if let Some(notice) = self.state.operation_notice.as_deref() {
                            if crate::ui::layout::workspace_notice(
                                ui.ctx(),
                                &ov_theme,
                                notice,
                                false,
                            ) {
                                self.state.operation_notice = None;
                            }
                        }
                    }
                },
                _ => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }

            if let Some(frame_started) = frame_started {
                let elapsed = frame_started.elapsed();
                if elapsed.as_millis() >= 16 {
                    log::trace!(target: "fluxion::ui", "UI callback took {:.2} ms", elapsed.as_secs_f64() * 1000.0);
                }
            }

            let visible_terminal = self.state.dock_pane.open
                && matches!(self.state.dock_pane.active.as_ref(), Some(DockTab::Terminal(_)));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(if visible_terminal {
                    16
                } else {
                    50
                }));
        })
    }
}
