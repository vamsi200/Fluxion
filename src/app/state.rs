use std::sync::Arc;
use uuid::Uuid;

use crate::{
    activity::{ResourceKind, ResourceRef},
    app::{app::ResourceObject, query::ResourceKey},
    cluster::{fetch::FetchType, search::SearchData},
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
    Extra(Arc<Vec<crate::model::extra::ExtraResource>>),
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
    // Apply a single-kind delta without changing other kinds.
    pub fn merge(&mut self, delta: ObjectType) {
        macro_rules! merge {
            ($items: ident, $incoming: ident) => {{
                let items = Arc::make_mut($items);
                for item in $incoming.iter() {
                    if let Some(index) = items.iter().position(|old| old.uid == item.uid) {
                        items[index] = item.clone();
                    } else {
                        items.push(item.clone());
                    }
                }
            }};
        }
        match (self, delta) {
            (Self::Extra(items), Self::Extra(incoming)) => merge!(items, incoming),
            (Self::Pods(items), Self::Pods(incoming)) => merge!(items, incoming),
            (Self::Nodes(items), Self::Nodes(incoming)) => merge!(items, incoming),
            (Self::Namespaces(items), Self::Namespaces(incoming)) => merge!(items, incoming),
            (Self::Deployments(items), Self::Deployments(incoming)) => merge!(items, incoming),
            (Self::DaemonSets(items), Self::DaemonSets(incoming)) => merge!(items, incoming),
            (Self::StatefulSets(items), Self::StatefulSets(incoming)) => merge!(items, incoming),
            (Self::CronJobs(items), Self::CronJobs(incoming)) => merge!(items, incoming),
            (Self::Ingresses(items), Self::Ingresses(incoming)) => merge!(items, incoming),
            (Self::NetworkPolicies(items), Self::NetworkPolicies(incoming)) => {
                merge!(items, incoming)
            },
            (Self::ConfigMaps(items), Self::ConfigMaps(incoming)) => merge!(items, incoming),
            (Self::Secrets(items), Self::Secrets(incoming)) => merge!(items, incoming),
            (Self::ServiceAccounts(items), Self::ServiceAccounts(incoming)) => {
                merge!(items, incoming)
            },
            (Self::NetworkServices(items), Self::NetworkServices(incoming)) => {
                merge!(items, incoming)
            },
            (Self::PersistentVolumes(items), Self::PersistentVolumes(incoming)) => {
                merge!(items, incoming)
            },
            (Self::StorageClasses(items), Self::StorageClasses(incoming)) => {
                merge!(items, incoming)
            },
            (Self::Roles(items), Self::Roles(incoming)) => merge!(items, incoming),
            (Self::RoleBindings(items), Self::RoleBindings(incoming)) => merge!(items, incoming),
            (Self::ClusterRoles(items), Self::ClusterRoles(incoming)) => merge!(items, incoming),
            (Self::ClusterRoleBindings(items), Self::ClusterRoleBindings(incoming)) => {
                merge!(items, incoming)
            },
            (Self::ReplicaSets(items), Self::ReplicaSets(incoming)) => merge!(items, incoming),
            _ => log::warn!("Ignoring resource delta with mismatched ObjectType variant"),
        }
    }

    pub fn remove_uid(&mut self, uid: &str) {
        match self {
            Self::Extra(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Pods(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Nodes(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Namespaces(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Deployments(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::DaemonSets(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::StatefulSets(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::CronJobs(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Ingresses(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::NetworkPolicies(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::ConfigMaps(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Secrets(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::ServiceAccounts(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::NetworkServices(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::PersistentVolumes(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::StorageClasses(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::Roles(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::RoleBindings(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::ClusterRoles(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::ClusterRoleBindings(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
            Self::ReplicaSets(items) => Arc::make_mut(items).retain(|item| item.uid != uid),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Extra(items) => items.len(),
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
            Self::Extra(items) => {
                items.iter().map(crate::model::extra::ExtraResource::search_item).collect()
            },
            Self::Nodes(items) => items.iter().map(Node::search_item).collect(),
            Self::Namespaces(items) => items.iter().map(Namespace::search_item).collect(),
            Self::Pods(items) => items.iter().map(Pod::search_item).collect(),
            Self::Deployments(items) => items.iter().map(Deployment::search_item).collect(),
            Self::StatefulSets(items) => items.iter().map(StatefulSet::search_item).collect(),
            Self::DaemonSets(items) => items.iter().map(DaemonSet::search_item).collect(),
            Self::CronJobs(items) => items.iter().map(CronJob::search_item).collect(),
            Self::Ingresses(items) => items.iter().map(Ingress::search_item).collect(),
            Self::NetworkPolicies(items) => items.iter().map(NetworkPolicy::search_item).collect(),
            Self::ConfigMaps(items) => items.iter().map(ConfigMap::search_item).collect(),
            Self::Secrets(items) => items.iter().map(Secret::search_item).collect(),
            Self::ServiceAccounts(items) => items.iter().map(ServiceAccount::search_item).collect(),
            Self::NetworkServices(items) => items.iter().map(NetworkService::search_item).collect(),
            Self::PersistentVolumes(items) => {
                items.iter().map(PersistentVolume::search_item).collect()
            },
            Self::StorageClasses(items) => items.iter().map(StorageClass::search_item).collect(),
            Self::Roles(items) => items.iter().map(Role::search_item).collect(),
            Self::RoleBindings(items) => items.iter().map(RoleBinding::search_item).collect(),
            Self::ClusterRoles(items) => items.iter().map(ClusterRole::search_item).collect(),
            Self::ClusterRoleBindings(items) => {
                items.iter().map(ClusterRoleBinding::search_item).collect()
            },
            Self::ReplicaSets(items) => items.iter().map(ReplicaSet::search_item).collect(),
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
    BackendError(String),
    CommandRecorded {
        time: String,
        command: String,
    },
    ResourceYaml {
        uid: String,
        generation: u64,
        yaml: String,
    },
    ForwardStatus {
        generation: u64,
        endpoint: Option<String>,
    },
    ManifestResult {
        uid: String,
        generation: u64,
        result: Result<String, String>,
    },
    OperationNotice {
        generation: u64,
        message: String,
    },
    ResourceEvents {
        uid: String,
        generation: u64,
        result: Result<Vec<crate::cluster::operations::EventRow>, String>,
    },

    ResourcesLoaded,
    ResourcesFailed(String),

    SearchItemsAdded(Vec<SearchItem>),
    SearchResults {
        generation: u64,
        term: String,
        items: Vec<SearchItem>,
    },
    SearchDataAdded(Vec<SearchData>),

    LiveReset {
        generation: u64,
        request: Option<Uuid>,
    },
    LiveSnapshot {
        generation: u64,
        kind: ResourceKind,
        object: ObjectType,
    },
    ConnectionStatus {
        generation: u64,
        status: String,
    },
    ContextInfo(Context),
    NavigateToResource(Arc<ResourceObject>),
    LogLine {
        uid: String,
        lines: Vec<LogLine>,
        next_cursor: Option<i64>,
    },
    LogPage {
        uid: String,
        index: u16,
        lines: Vec<LogLine>,
        next_cursor: Option<i64>,
    },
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
pub enum BackendCommand {
    Capture {
        cluster: i64,
        generation: u64,
        action: crate::db::capture::Action,
        reply: tokio::sync::oneshot::Sender<Result<crate::db::capture::Response, String>>,
    },
    HistoryQuery {
        query: crate::db::history::Request,
        reply: tokio::sync::oneshot::Sender<Result<crate::db::history::Page, String>>,
    },
    HistoryDetail {
        cluster: i64,
        event: i64,
        reply: tokio::sync::oneshot::Sender<Result<String, String>>,
    },
    HistoryPolicy {
        policy: crate::db::history::Policy,
        reply: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
    LoadConfig(ConfigLoadType),
    WriteContextInfoToDb(Vec<ContextInfo>),
    WriteConfig(ConstructConfig),
    ConnectCluster,
    LoadResources,
    ReloadConfig,
    RefreshContexts,
    WatchResources,
    SwitchContext {
        name: String,
        request: Uuid,
    },
    Disconnect {
        request: Uuid,
    },
    SearchDaThing(ResourceKey),
    Search(SearchTerm),
    FetchLogs(ResourceRef),
    FetchResourceYaml {
        resource: ResourceRef,
        generation: u64,
    },
    ReplaceResourceYaml {
        resource: ResourceRef,
        generation: u64,
        original: String,
        edited: String,
    },
    FetchResourceEvents {
        resource: ResourceRef,
        generation: u64,
    },
    StartForward {
        resource: ResourceRef,
        generation: u64,
        local: u16,
        remote: u16,
    },
    StopForward {
        generation: u64,
    },
    QuickAction {
        resource: ResourceRef,
        generation: u64,
        action: crate::cluster::operations::QuickAction,
    },
    OpenPodShell {
        resource: ResourceRef,
        container: String,
        reply: tokio::sync::oneshot::Sender<Result<kube::api::AttachedProcess, String>>,
    },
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
