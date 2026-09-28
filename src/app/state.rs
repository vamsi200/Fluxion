use crate::{
    activity::ResourceRef,
    cluster::search::SearchData,
    model::resource::*,
    setup::{ConfigLoadType, ContextSelectionResult, DiscoveredConfig, SetupView},
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResourceScope {
    Cluster,
    Namespace(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjectType {
    Nodes(Vec<Node>),
    Namespaces(Vec<Namespace>),
    Pods(Vec<Pod>),
    Deployments(Vec<Deployment>),
    StatefulSets(Vec<StatefulSet>),
    DaemonSets(Vec<DaemonStatus>),
    CronJobs(Vec<CronJob>),
    Ingresses(Vec<Ingress>),
    NetworkPolicies(Vec<NetworkPolicy>),
    ConfigMaps(Vec<ConfigMap>),
    Secrets(Vec<Secret>),
    ServiceAccounts(Vec<ServiceAccount>),
    NetworkServices(Vec<NetworkService>),
    PersistentVolumes(Vec<PersistentVolume>),
    StorageClasses(Vec<StorageClass>),
    Roles(Vec<Role>),
    RoleBindings(Vec<RoleBinding>),
    ClusterRoles(Vec<ClusterRole>),
    ClusterRoleBindings(Vec<ClusterRoleBinding>),
    ReplicaSets(Vec<ReplicaSet>),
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
