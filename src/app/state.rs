use std::sync::Arc;

use crate::{
    activity::ResourceRef,
    cluster::search::SearchData,
    model::resource::*,
    setup::{ConfigLoadType, ContextSelectionResult, DiscoveredConfig, SetupView},
    ui::search::SearchItem,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResourceScope {
    Cluster,
    Namespace(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectType {
    Nodes(Arc<Vec<Node>>),
    Namespaces(Arc<Vec<Namespace>>),
    Pods(Arc<Vec<Pod>>),
    Deployments(Arc<Vec<Deployment>>),
    StatefulSets(Vec<StatefulSet>),
    DaemonSets(Vec<DaemonStatus>),
    CronJobs(Vec<CronJob>),
    Ingresses(Vec<Ingress>),
    NetworkPolicies(Vec<NetworkPolicy>),
    ConfigMaps(Arc<Vec<ConfigMap>>),
    Secrets(Arc<Vec<Secret>>),
    ServiceAccounts(Arc<Vec<ServiceAccount>>),
    NetworkServices(Arc<Vec<NetworkService>>),
    PersistentVolumes(Vec<PersistentVolume>),
    StorageClasses(Vec<StorageClass>),
    Roles(Vec<Role>),
    RoleBindings(Vec<RoleBinding>),
    ClusterRoles(Vec<ClusterRole>),
    ClusterRoleBindings(Vec<ClusterRoleBinding>),
    ReplicaSets(Vec<ReplicaSet>),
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
    ContextConnected,
    ContextNotFound,
    ContextConnectionFailed(String),

    ObjectLoaded {
        scope: ResourceScope,
        object: ObjectType,
    },

    ObjectFailed(String),

    ResourcesLoaded,
    ResourcesFailed(String),

    SearchItemsAdded(Vec<SearchItem>),
    SearchDataAdded(Vec<SearchData>),
}

// UI to backend communication
pub enum BackendCommand {
    LoadConfig(ConfigLoadType),
    WithNamespace(String),
    ConnectCluster,
    LoadResources,
    ReloadConfig,
    WatchResources,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum SetupPhase {
    #[default]
    ConfigLoading,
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
