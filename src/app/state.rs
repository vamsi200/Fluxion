use std::sync::Arc;

use crate::{
    activity::{ResourceKind, ResourceRef},
    app::{app::ResourceObject, query::ResourceKey},
    cluster::{fetch::FetchType, search::SearchData, watch::ResourceEvent},
    model::resource::*,
    setup::{
        ConfigLoadType, ConstructConfig, ContextInfo, ContextSelectionResult, DiscoveredConfig,
        SetupView,
    },
    ui::{
        cmd_palette::SearchItem,
        logs::{LogLine, PageActions},
        overview::Overview,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResourceScope {
    Cluster,
    Namespace(String),
}

impl From<&FetchType> for ResourceScope {
    fn from(value: &FetchType) -> Self {
        match value {
            FetchType::Fetch => Self::Cluster,
            FetchType::WithNamespaced(ns) => Self::Namespace(ns.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectType {
    Nodes(Arc<Vec<Node>>),
    Namespaces(Arc<Vec<Namespace>>),
    Pods(Arc<Vec<Pod>>),
    Deployments(Arc<Vec<Deployment>>),
    StatefulSets(Arc<Vec<StatefulSet>>),
    DaemonSets(Arc<Vec<DaemonSet>>),
    CronJobs(Arc<Vec<CronJob>>),
    Ingresses(Arc<Vec<Ingress>>),
    NetworkPolicies(Arc<Vec<NetworkPolicy>>),
    ConfigMaps(Arc<Vec<ConfigMap>>),
    Secrets(Arc<Vec<Secret>>),
    ServiceAccounts(Arc<Vec<ServiceAccount>>),
    NetworkServices(Arc<Vec<NetworkService>>),
    PersistentVolumes(Arc<Vec<PersistentVolume>>),
    StorageClasses(Arc<Vec<StorageClass>>),
    Roles(Arc<Vec<Role>>),
    RoleBindings(Arc<Vec<RoleBinding>>),
    ClusterRoles(Arc<Vec<ClusterRole>>),
    ClusterRoleBindings(Arc<Vec<ClusterRoleBinding>>),
    ReplicaSets(Arc<Vec<ReplicaSet>>),
}

impl ObjectType {
    pub fn len(&self) -> usize {
        match self {
            Self::Nodes(items) => items.len(),
            Self::Namespaces(items) => items.len(),
            Self::Pods(items) => items.len(),
            Self::Deployments(items) => items.len(),
            Self::StatefulSets(items) => items.len(),
            Self::DaemonSets(items) => items.len(),
            Self::CronJobs(items) => items.len(),
            Self::Ingresses(items) => items.len(),
            Self::NetworkPolicies(items) => items.len(),
            Self::ConfigMaps(items) => items.len(),
            Self::Secrets(items) => items.len(),
            Self::ServiceAccounts(items) => items.len(),
            Self::NetworkServices(items) => items.len(),
            Self::PersistentVolumes(items) => items.len(),
            Self::StorageClasses(items) => items.len(),
            Self::Roles(items) => items.len(),
            Self::RoleBindings(items) => items.len(),
            Self::ClusterRoles(items) => items.len(),
            Self::ClusterRoleBindings(items) => items.len(),
            Self::ReplicaSets(items) => items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn search_items(&self) -> Vec<SearchItem> {
        match self {
            Self::Pods(pods) => pods.iter().map(Pod::search_item).collect(),
            Self::Namespaces(ns) => ns.iter().map(Namespace::search_item).collect(),
            Self::Nodes(nd) => nd.iter().map(Node::search_item).collect(),
            _ => Vec::new(),
        }
    }
}

#[derive(Debug)]
pub enum IndexCommand {
    Pods(Arc<Vec<Pod>>),
    Namespaces(Arc<Vec<Namespace>>),
    Nodes(Arc<Vec<Node>>),
    Deployments(Arc<Vec<Deployment>>),
    ServiceAccounts(Arc<Vec<ServiceAccount>>),
    ConfigMaps(Arc<Vec<ConfigMap>>),
    Secrets(Arc<Vec<Secret>>),
}

// Backend to UI communication
#[derive(Debug, PartialEq)]
pub enum AppEvent {
    ConfigLoaded(DiscoveredConfig),
    ConfigFailed(String),

    ContextSelected(ContextSelectionResult),

    //setup
    ConfigWritten,
    ContextConnected,
    ContextNotFound,
    ContextConnectionFailed(String),

    ObjectLoaded {
        batch_id: i64,
        page_idx: i64,
        batch_len: i64,
        scope: ResourceScope,
        object: ObjectType,
    },

    ObjectFailed(String),

    ResourcesLoaded,
    ResourcesFailed(String),

    SearchItemsAdded(Vec<SearchItem>),
    SearchDataAdded(Vec<SearchData>),

    WatchEvents(ResourceEvent),
    ContextInfo(Context),
    NavigateToResource(Arc<ResourceObject>),
    LogLine(Vec<LogLine>),
    LoadOverviewData(ObjectType),
    OverviewInfo(Overview),
    LoadState(LoadState),
}

#[derive(Debug, PartialEq)]
pub struct Context {
    pub context_id: i64,
    pub context_names: Vec<String>,
    pub selected_context: String,
}

#[derive(Debug, PartialEq)]
pub struct SearchTerm {
    pub cluster_id: i64,
    pub term: String,
}

// UI to backend communication
#[derive(Debug)]
pub enum BackendCommand {
    LoadConfig(ConfigLoadType),
    WithNamespace(String),
    WriteContextInfoToDb(Vec<ContextInfo>),
    WriteConfig(ConstructConfig),
    ConnectCluster,
    LoadResources,
    ReloadConfig,
    WatchResources,
    SearchDaThing(ResourceKey),
    Search(SearchTerm),
    FetchLogs(ResourceRef),
    LoadOverviewData(ResourceKind),
    CloseLogTab,
    LoadPage(PageActions),
}

pub enum InternalCommand {
    TabOpen,
    TabClose,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum SetupPhase {
    #[default]
    ConfigLoading,
    ConfigWritten,
    ConfigLoaded,

    ContextFound,
    ContextConnecting,
    ContextConnected,

    ResourcesLoading,
    ResourcesLoaded,

    Ready,

    ConfigFailed,
    ContextNotFound,
    ConnectionFailed,
    ResourcesFailed,
}

#[derive(Debug, Clone, Default)]
pub struct SetupState {
    pub view: SetupView,
    pub phase: SetupPhase,

    pub config: Option<DiscoveredConfig>,
    pub selected_context: Option<usize>,
    pub config_source: Option<ConfigLoadType>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SearchCommand {
    Add(SearchData),
    Remove(ResourceRef),
    Update(SearchData),
    Rebuild(Vec<SearchData>),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum LoadState {
    #[default]
    NotLoaded,
    Loading,
    Loaded(ResourceKind),
    Failed,
}
