use crate::{
    model::{
        ClusterRole, ClusterRoleBinding, ConfigMap, CronJob, DaemonStatus, Deployment, Ingress,
        Namespace, NetworkPolicy, Node, PersistentVolume, Pod, ReplicaSet, Role, RoleBinding,
        Secret, ServiceAccount, StatefulSet, StorageClass,
    },
    setup::DiscoveredConfig,
    ui::ContextSelectionResult,
};

#[derive(Debug, Clone)]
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

pub enum Msg {
    ObjectLoaded(ObjectType),
    ObjectFailed(String),

    ConfigLoaded(DiscoveredConfig),
    ConfigFailed(String),

    ContextSelection(ContextSelectionResult),

    ConfigState(ConfigState),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigLoadType {
    Local,
    LoadFromEnv,
    LoadFromFile(String),
    LoadFromYaml(String),
}

// upon selection of a certain context
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigState {
    ClusterFound,
    LoadingClusterResources,
    LoadedClusterResources,
}
