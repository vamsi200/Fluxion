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
        history_and_retention::{HistoryData, HistoryDialog, HistoryPolicy},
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
        themes::FluxionTheme,
        *,
    },
};
use anyhow::Context;
use egui::{Margin, Stroke, ThemePreference, panel};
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
    pub fn search_item(&self) -> Option<SearchItem> {
        match self {
            Self::Pod(pod) => Some(pod.search_item()),
            Self::Node(node) => Some(node.search_item()),
            Self::Namespace(ns) => Some(ns.search_item()),
            Self::Deployment(dp) => Some(dp.search_item()),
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
    pub overview_state: HashMap<ResourceKind, LoadState>,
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
}

impl App {
    fn update_inspector(&mut self) {
        let val = self
            .pods(self.state.view_state.selected_namespace.as_deref())
            .find(|pod| Some(pod.uid.as_str()) == self.selected_resource.as_deref())
            .map(|pod| pod.inspector_object());
        self.inspector_object = val;
    }

    pub fn pods_len(&self) -> usize {
        self.state.data.pod_data.len()
    }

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
                        }
                        ObjectType::Namespaces(namespaces) => {
                            self.state.data.namespace_data.insert(page_idx, namespaces);
                        }
                        ObjectType::Pods(pods) => {
                            self.state.data.pod_data.insert(page_idx, pods);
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
                                resources.pods.insert(page_idx, pods);
                            }
                            ObjectType::Deployments(deployments) => {
                                resources.deployments.insert(page_idx, deployments);
                            }
                            ObjectType::NetworkServices(ns) => {
                                resources.network_services.insert(page_idx, ns);
                            }
                            ObjectType::ConfigMaps(cm) => {
                                resources.configmaps.insert(page_idx, cm);
                            }
                            ObjectType::Secrets(secrets) => {
                                resources.secrets.insert(page_idx, secrets);
                            }
                            _ => {}
                        }
                    }
                }

                self.state.data.loading = false;
                self.state.data.error = None;
            }
            AppEvent::LoadOverviewData(object) => {
                let resources = self
                    .state
                    .data
                    .namespace_resources
                    .entry(String::from("Overview"))
                    .or_default();

                match object {
                    ObjectType::Pods(pods) => {
                        resources.pods.insert(0, pods);
                    }

                    ObjectType::Namespaces(ns) => {
                        log::info!("ns: {ns:?}");
                    }

                    ObjectType::Deployments(deployments) => {
                        resources.deployments.insert(0, deployments);
                    }
                    ObjectType::NetworkServices(ns) => {
                        resources.network_services.insert(0, ns);
                    }
                    ObjectType::ConfigMaps(cm) => {
                        resources.configmaps.insert(0, cm);
                    }
                    ObjectType::Secrets(secrets) => {
                        resources.secrets.insert(0, secrets);
                    }
                    _ => {}
                }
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
            AppEvent::ContextInfo(context) => {
                self.selected_context = context.selected_context;
                self.contexts.extend(context.context_names);
                self.context_id = context.context_id;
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

                ResourceEvent::Added(obj) => match obj {
                    ResourceObject::Pod(pod) => {
                        if let Some(resources) =
                            self.state.data.namespace_resources.get_mut(&pod.namespace)
                        {
                            let batch = resources
                                .pods
                                .entry(self.state.page_idx)
                                .or_insert_with(|| Arc::new(Vec::new()));

                            Arc::make_mut(batch).insert(self.state.page_idx as usize, pod);
                        }
                    }
                    _ => {}
                },
            },

            AppEvent::NavigateToResource(res) => match res.as_ref() {
                ResourceObject::Pod(pod) => {
                    self.state.view_state.view = View::Pods;
                    self.selected_resource = Some(pod.uid.clone());
                }
                ResourceObject::Node(node) => {
                    self.state.view_state.view = View::Nodes;
                    self.selected_resource = Some(node.uid.clone());
                }

                _ => {}
            },
            AppEvent::LogLine(log) => self.state.log_line.extend(log),
            AppEvent::LoadState(st) => match st {
                LoadState::Loaded(ref kind) => {
                    self.state.overview_state.insert(kind.clone(), st);
                }
                _ => {}
            },
            AppEvent::OverviewInfo(overview) => self.overview = overview,
            _ => {}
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
    fn request_overview(&mut self, kind: ResourceKind) {
        let state = self
            .state
            .overview_state
            .entry(kind.clone())
            .or_insert(LoadState::NotLoaded);

        if matches!(state, LoadState::NotLoaded) {
            if self
                .state
                .backend_handle
                .as_ref()
                .unwrap()
                .commands
                .try_send(BackendCommand::LoadOverviewData(kind))
                .is_ok()
            {
                *state = LoadState::Loading;
            }
        }
    }

    pub fn overview_data<'a>(
        resources: &'a NamespaceResources,
    ) -> anyhow::Result<OverviewData<'a>> {
        let nd = make_namespace_data(resources)?;
        Ok(OverviewData {
            metadata: nd.0,
            preview: nd.1,
        })
    }

    pub fn pods_view<'a>(
        &'a self,
        table_mode: TableMode,
        namespace: Option<&'a str>,
    ) -> Box<dyn Iterator<Item = &'a Pod> + 'a> {
        match table_mode {
            TableMode::Preview { limit } => {
                if let Some(data) = self.state.data.pod_data.get(&0) {
                    Box::new(data[..self.pods_len().min(limit)].iter())
                } else {
                    Box::new(std::iter::empty())
                }
            }

            TableMode::Full => self.pods(namespace),
        }
    }

    pub fn pods<'a>(
        &'a self,
        namespace: Option<&'a str>,
    ) -> Box<dyn Iterator<Item = &'a Pod> + 'a> {
        match namespace {
            None => Box::new(self.state.data.pod_data.values().flat_map(|v| v.iter())),

            Some(ns) => Box::new(
                self.state
                    .data
                    .namespace_resources
                    .get(ns)
                    .into_iter()
                    .flat_map(|resources| resources.pods.values())
                    .flat_map(|batch| batch.iter()),
            ),
        }
    }

    pub fn deployments<'a>(
        &'a self,
        namespace: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Deployment> + 'a {
        self.state
            .data
            .namespace_resources
            .iter()
            .filter(move |(name, _)| namespace.map_or(true, |selected| name.as_str() == selected))
            .flat_map(|(_, resources)| resources.deployments.values())
            .flat_map(|batch| batch.iter())
    }

    fn handle_backend_events(&mut self, workspace: &mut Workspace) {
        while let Ok(msg) = self
            .state
            .backend_handle
            .as_mut()
            .unwrap()
            .events
            .try_recv()
        {
            self.handle_event(msg);
            workspace.overview = self.overview.clone();
        }
    }

    fn handle_palette_action(&mut self, action: PaletteAction) {
        let command = match action {
            PaletteAction::Search(term) => BackendCommand::Search(SearchTerm {
                cluster_id: self.context_id,
                term,
            }),
            PaletteAction::Selected(uid) => BackendCommand::SearchDaThing(ResourceKey {
                cluster_id: self.context_id,
                uid: uid.to_string(),
            }),
        };

        let _ = self
            .state
            .backend_handle
            .as_ref()
            .unwrap()
            .commands
            .try_send(command);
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
        let _ = self
            .state
            .backend_handle
            .as_ref()
            .unwrap()
            .commands
            .try_send(BackendCommand::FetchLogs(resource.clone()));

        self.state
            .dock_pane
            .open_logs(format!("{}", resource.uid), resource.name.clone());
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
        egui::Panel::left("nav")
            .exact_size(196.0)
            .resizable(true)
            .frame(
                egui::Frame::NONE
                    .fill(theme.card_bg)
                    .inner_margin(Margin::symmetric(0, 8)),
            )
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter()
                    .vline(r.right(), r.y_range(), Stroke::new(1.0, theme.card_border));

                sidebar(ui, theme, &mut self.state, &mut self.open);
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
            }
            None => {
                let len = self.state.data.node_data.values().count();

                nodes_collection(
                    ui,
                    &mut self.state.view_state.selected_node,
                    self.state.data.node_data.values().flat_map(|x| x.iter()),
                    len,
                );
            }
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

        if let Some(resources) = self.state.data.namespace_resources.get(namespace_name) {
            if let Ok((meta, nsp)) = make_namespace_data(resources) {
                resource_tables_ui(
                    ui,
                    "something",
                    "",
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
        let theme = FluxionTheme::default();
        let ov_theme = OvTheme::default();
        let mut ns_filter = NamespaceFilter::default();
        let mut resource_filter = ResourceFilters::new();
        let mut workspace = Workspace::new();
        let mut inspector_tab = InspectorTab::Overview;
        let mut logs_resource_ref: Option<ResourceRef> = None;
        let mut open_inspect = false;

        let mut operations_log = OperationsLog::All;

        let mut resource_search = ResourceSearch {
            term: String::new(),
            sort_type: ResourceSort::NameAsc,
        };

        let (tsw_tx, mut tsw_rx) = tokio::sync::mpsc::channel::<portable_pty::ExitStatus>(5);

        let mut terminal_session = TerminalSession {
            id: String::new(),
            command: String::new(),
            terminal_type: TerminalType::Local,
            term: Term::local("zsh").context("terminal creation").unwrap(),
            connected: true,
            focus_pending: true,
            size: (0, 0),
        };

        let mut page_no = 0;
        let mut history_data = HistoryData::default();
        let mut history_dialogue = HistoryDialog::new(HistoryPolicy::default(), 0);
        history_dialogue.open = true;

        eframe::run_ui_native("App", options, move |ui, _frame| {
            history_dialogue.show(&ui.ctx(), &history_data);

            terminal_session.pump();
            self.handle_backend_events(&mut workspace);

            match self.state.setup_view {
                SetupView::Boot => boot_app.update(ui, &mut self.state, &theme),
                SetupView::ConfigSource => config_source_app.update(ui, &mut self.state, &theme),
                SetupView::ContextSelection => {
                    context_selection_app.update(ui, &mut self.state, &theme)
                }
                SetupView::Main => {
                    self.active_view = self.state.view_state.view;
                    if self.active_view != self.prev_view {
                        self.prev_view = self.active_view;
                        self.state.overview_state.clear();
                    }

                    if open_inspect {
                        self.update_inspector();
                    }

                    let inspector_actions = inspector_panel(
                        ui,
                        &ov_theme,
                        &mut open_inspect,
                        &mut inspector_tab,
                        self.inspector_object.as_ref(),
                        false,
                    );

                    if inspector_actions.logs {
                        logs_resource_ref = self.selected_pod_resource();
                    }

                    let exit_action = if terminal_session.term.has_exited() {
                        let id = &terminal_session.id;

                        if self
                            .state
                            .dock_pane
                            .sessions
                            .iter()
                            .any(|s| s.id == *id && s.kind == "shell")
                        {
                            self.state
                                .dock_pane
                                .close_tab(&DockTab::Terminal(id.clone()))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    let dock_action = panel(
                        ui,
                        &ov_theme,
                        &mut self.state.dock_pane,
                        |ui, dock| match dock.active.clone() {
                            Some(DockTab::Logs(id)) => {
                                if let Some(session) = dock.sessions.iter().find(|s| s.id == id) {
                                    let page_action = logs_content(
                                        ui,
                                        &ov_theme,
                                        &mut self.state.log_pane,
                                        &self.state.log_line,
                                        &[],
                                        &mut page_no,
                                    );
                                    if let Some(action) = page_action {
                                        self.state
                                            .backend_handle
                                            .as_ref()
                                            .unwrap()
                                            .commands
                                            .try_send(BackendCommand::LoadPage(action));
                                    }
                                }
                            }
                            Some(DockTab::Terminal(id)) => {
                                terminal_session.id = id;
                                terminal_view(ui, &ov_theme, &mut terminal_session);
                            }
                            Some(DockTab::Operations) => {
                                operations_content(ui, &ov_theme, &[], &mut operations_log);
                            }
                            None => {}
                        },
                    );

                    for action in [exit_action, dock_action].into_iter().flatten() {
                        match action {
                            DockAction::CloseLogs(_) => {
                                let _ = self
                                    .state
                                    .backend_handle
                                    .as_ref()
                                    .unwrap()
                                    .commands
                                    .try_send(BackendCommand::CloseLogTab);
                            }

                            DockAction::CloseTerminal(id) => {
                                if terminal_session.id == id {
                                    log::info!("Killing terminal session: {id}");
                                    if !terminal_session.term.has_exited() {
                                        terminal_session.term.kill();
                                    }

                                    terminal_session.connected = false;
                                }
                            }
                        }
                    }

                    if let Some(resource) = logs_resource_ref.take() {
                        self.state.dock_pane.open = true;
                        self.open_logs(&resource);
                        ui.request_repaint();
                    }

                    if inspector_actions.shell {
                        if !terminal_session.connected || terminal_session.term.has_exited() {
                            terminal_session.term =
                                Term::local("zsh").expect("failed to create terminal");

                            terminal_session.connected = true;
                            terminal_session.focus_pending = true;
                            terminal_session.size = (0, 0);
                        }

                        let id = format!("shell:{}", self.selected_pod_resource().unwrap().uid);

                        terminal_session.id = id.clone();

                        self.state
                            .dock_pane
                            .open_terminal(id, self.selected_pod_resource().unwrap().name.clone());
                    }

                    let actions = top_bar(
                        ui,
                        &ov_theme,
                        &mut self.selected_context,
                        &self.contexts,
                        false,
                    );

                    let was_open = self.state.log_pane.open;
                    self.close_logs_if_needed(was_open);

                    if let Some(action) = cmd_pallete.show(
                        &ui,
                        &ov_theme,
                        self.search_items.as_slice(),
                        actions.palette,
                    ) {
                        self.handle_palette_action(action);
                    }

                    self.sidebar_ui(ui, &ov_theme);

                    let central_panel = egui::containers::panel::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(colors::BG));

                    match self.state.view_state.view {
                        View::Overview => {
                            self.request_overview(ResourceKind::All);

                            central_panel.show(ui, |ui| {
                                egui::Frame::NONE.fill(ov_theme.terminal_bg).show(ui, |ui| {
                                    ui.vertical(|ui| {
                                        workspace.tab_ui(ui, &ov_theme);
                                        resource_search.search_ui(ui, &ov_theme);
                                        ui.horizontal(|ui| {
                                            resource_filter.resource_filter_ui(
                                                ui,
                                                &ov_theme,
                                                &["kube-system".into()],
                                            );
                                        });

                                        if let Some(resource) =
                                            self.state.data.namespace_resources.get("Overview")
                                        {
                                            if let Ok((meta, nsp)) = make_namespace_data(resource) {
                                                resource_tables_ui(
                                                    ui,
                                                    "nothing",
                                                    "",
                                                    &meta,
                                                    &nsp,
                                                    &mut ns_filter,
                                                    &ov_theme,
                                                );
                                            }
                                        }
                                    });
                                });
                            });
                        }
                        View::Nodes => {
                            central_panel.show(ui, |ui| self.nodes_ui(ui));
                        }
                        View::Namespaces => {
                            central_panel.show(ui, |ui| self.namespaces_ui(ui, &mut ns_filter));
                        }
                        View::Pods => {
                            self.request_overview(ResourceKind::Pod);

                            central_panel.show(ui, |ui| {
                                workspace.tab_ui(ui, &ov_theme);
                                let actions = pods_view(
                                    ui,
                                    &ov_theme,
                                    self.state
                                        .view_state
                                        .selected_namespace
                                        .as_deref()
                                        .unwrap_or_default(),
                                    self.selected_context.as_ref(),
                                    &NamespaceMetadata::default(),
                                    &mut ns_filter,
                                    self.selected_resource.as_deref(),
                                    self.pods(self.state.view_state.selected_namespace.as_deref()),
                                );

                                if actions.logs_resource_ref.is_some() {
                                    logs_resource_ref = actions.logs_resource_ref;
                                }

                                if actions.deselect {
                                    self.selected_resource = None;
                                    open_inspect = false;
                                } else if let Some(uid) = actions.select {
                                    self.selected_resource = Some(uid);
                                    open_inspect = true;
                                }
                            });
                        }
                        View::Deployments => {
                            central_panel.show(ui, |ui| {
                                deployments_view(
                                    ui,
                                    &ov_theme,
                                    "All",
                                    "",
                                    &NamespaceMetadata::default(),
                                    &self.state.data.deployment_data,
                                    &mut ns_filter,
                                    None,
                                );
                            });
                        }
                        _ => {}
                    }
                }
                _ => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            }

            ui.request_repaint();
        })
    }
}
