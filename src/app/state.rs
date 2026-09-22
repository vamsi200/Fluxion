use crate::{
    app::app::ClusterConfigInfo,
    model::resource::*,
    setup::{ConfigLoadType, ContextSelectionResult, DiscoveredConfig, SetupView},
};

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
    ClusterFound,
    ClusterConnected,
    ClusterConnectionFailed(String),

    ObjectLoaded(ObjectType),
    ObjectFailed(String),

    ResourcesLoaded,
    ResourcesFailed(String),
}

// UI to backend communication
pub enum BackendCommand {
    LoadConfig(ClusterConfigInfo),
    ConnectCluster,
    LoadResources,
    WatchResources,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum SetupPhase {
    #[default]
    ConfigLoaded,
    ClusterConnected,
    ResourcesLoaded,
    Ready,
    Failed,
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
