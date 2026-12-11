use crate::{
    activity::{ResourceKind, ResourceRef},
    cluster::{
        fetch::convert_time,
        search::{SearchData, Searchable},
    },
    convert_labels,
    error::ConvertError,
    get_containers, get_image_generic, impl_age, impl_search_item, object_condition, object_taints,
    ui::{
        cmd_palette::SearchItem, inspection::InspectorObject, namespaces::pod_health,
        overview::NeedsAttention,
    },
};
use k8s_openapi::{
    api::core::v1::{Container, NodeCondition, PodCondition, PodStatus},
    apimachinery::pkg::apis::meta::v1::{OwnerReference, Time},
    serde_json,
};
use kube::ResourceExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct Condition {
    pub type_: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct Taint {
    pub key: String,
    pub value: String,
    pub effect: String,
}

// impl_object_condition!(k8s_openapi::api::core::v1::Pod);
// impl_object_condition!(k8s_openapi::api::core::v1::Namespace);
// impl_object_condition!(k8s_openapi::api::apps::v1::Deployment);
// impl_object_condition!(k8s_openapi::api::apps::v1::StatefulSet);
// impl_object_condition!(k8s_openapi::api::apps::v1::DaemonSet);
// impl_object_condition!(k8s_openapi::api::core::v1::Service);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub uid: String,
    pub name: String,
    pub status: NodeStatus,
    pub roles: Option<Vec<String>>,
    pub kubelet_version: Option<String>,
    pub resource_version: Option<String>,
    pub creation_time: Option<Time>,
    pub node_capacity: NodeCapacity,
    pub internal_ip: Option<Vec<String>>,
    pub sys_info: Option<SysInfo>,
    pub unschedulable: Option<bool>,
    pub conditions: Option<Vec<Condition>>,
    pub taints: Option<Vec<Taint>>,
    pub owner_references: Option<Vec<OwnerReference>>,
    pub labels: String,
}

impl NeedsAttention for Node {
    fn needs_attention(&self) -> bool {
        self.status != NodeStatus::Ready
    }
}

impl Searchable for Node {
    fn search_data(&self) -> SearchData {
        let resource_ref = ResourceRef {
            kind: ResourceKind::Node,
            namespace: None,
            name: self.name.clone(),
            resource_version: self.resource_version.clone(),
            uid: self.uid.clone(),
        };

        let mut terms: Vec<String> = Vec::new();

        terms.extend(self.internal_ip.as_ref().into_iter().cloned().flatten());
        if self.kubelet_version.is_some() {
            terms.push(self.kubelet_version.as_ref().unwrap().clone());
        }
        terms.extend(self.roles.as_ref().into_iter().cloned().flatten());
        terms.push(self.name.clone());

        SearchData { resource: resource_ref, terms }
    }
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
pub struct NodeCapacity {
    pub cpu: Cpu,
    pub memory: Memory,
    pub pods: Pods_,
}

impl NodeCapacity {
    fn from_status(status: &k8s_openapi::api::core::v1::NodeStatus) -> Self {
        let capacity = status.capacity.as_ref();
        let allocatable = status.allocatable.as_ref();

        Self {
            cpu: Cpu {
                cap: capacity.and_then(|c| c.get("cpu")).map(|q| q.0.clone()).unwrap_or_default(),

                alloc: allocatable
                    .and_then(|a| a.get("cpu"))
                    .map(|q| q.0.clone())
                    .unwrap_or_default(),
            },

            memory: Memory {
                cap: capacity
                    .and_then(|c| c.get("memory"))
                    .map(|q| q.0.clone())
                    .unwrap_or_default(),

                alloc: allocatable
                    .and_then(|a| a.get("memory"))
                    .map(|q| q.0.clone())
                    .unwrap_or_default(),
            },

            pods: Pods_ {
                cap: capacity.and_then(|c| c.get("pods")).map(|q| q.0.clone()).unwrap_or_default(),

                alloc: allocatable
                    .and_then(|a| a.get("pods"))
                    .map(|q| q.0.clone())
                    .unwrap_or_default(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
pub struct Cpu {
    pub cap: String,
    pub alloc: String,
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
pub struct Memory {
    pub cap: String,
    pub alloc: String,
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
pub struct Pods_ {
    pub cap: String,
    pub alloc: String,
}

impl Node {
    fn get_ready_status(conditions: &[NodeCondition]) -> NodeStatus {
        match conditions.iter().find(|c| c.type_ == "Ready").map(|c| c.status.as_str()) {
            Some("True") => NodeStatus::Ready,
            Some("False") => NodeStatus::NotReady,
            _ => NodeStatus::Unknown,
        }
    }

    fn get_roles(labels: &BTreeMap<String, String>) -> Option<Vec<String>> {
        if labels.len() == 0 {
            None
        } else {
            Some(
                labels
                    .keys()
                    .filter_map(|key| key.strip_prefix("node-role.kubernetes.io/"))
                    .map(|s| s.to_owned())
                    .collect::<Vec<_>>(),
            )
        }
    }

    fn get_internal_ip(status: &k8s_openapi::api::core::v1::NodeStatus) -> Option<Vec<String>> {
        let filtered = status.addresses.as_ref().and_then(|addr| {
            Some(addr.iter().filter(|na| na.type_ == "InternalIP")).map(|x| x.collect::<Vec<_>>())
        });

        if let Some(filtered_addresses) = filtered {
            Some(filtered_addresses.iter().map(|x| x.address.to_owned()).collect::<Vec<_>>())
        } else {
            None
        }
    }

    fn get_sys_info(status: &k8s_openapi::api::core::v1::NodeStatus) -> Option<SysInfo> {
        if let Some(node_info) = status.node_info.as_ref() {
            Some(SysInfo {
                arch: node_info.architecture.clone(),
                os: node_info.operating_system.clone(),
            })
        } else {
            None
        }
    }

    convert_labels!();

    impl_age!();
    object_condition!(k8s_openapi::api::core::v1::Node);
    object_taints!(k8s_openapi::api::core::v1::Node);
    impl_search_item!();
}

impl TryFrom<k8s_openapi::api::core::v1::Node> for Node {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Node) -> Result<Self, Self::Error> {
        let labels = Self::convert_labels(&value.labels());
        let conditions = Self::get_object_condition(&value).as_ref().cloned();
        let taints = Self::get_object_taints(&value).as_ref().cloned();
        let labels_map = value.metadata.labels.unwrap_or_default();
        let owner_references = value.metadata.owner_references;

        let node_condition = value
            .status
            .as_ref()
            .and_then(|s| s.clone().conditions.and_then(|nc| Some(nc.clone())));

        let node_status = if let Some(nc) = node_condition {
            Self::get_ready_status(&nc)
        } else {
            NodeStatus::Unknown
        };

        let internal_ip = if let Some(val) = value.status.as_ref() {
            Self::get_internal_ip(val)
        } else {
            None
        };

        let sys_info = if let Some(val) = value.status.as_ref() {
            Self::get_sys_info(val)
        } else {
            None
        };

        let node_capacity = if let Some(val) = value.status.as_ref() {
            NodeCapacity::from_status(val)
        } else {
            NodeCapacity::default()
        };

        Ok(Self {
            owner_references,
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[Node] metadata.uid"))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField("[Node] metadata.name"))?,
            status: node_status,
            roles: Self::get_roles(&labels_map),
            kubelet_version: value.status.as_ref().and_then(|status| {
                status.node_info.as_ref().and_then(|ni| Some(ni.kubelet_version.clone()))
            }),
            creation_time: value.metadata.creation_timestamp,
            resource_version: value.metadata.resource_version,
            node_capacity,
            internal_ip,
            sys_info,
            unschedulable: value.spec.as_ref().and_then(|x| x.unschedulable),
            conditions,
            taints,
            labels,
        })
    }
}

#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct SysInfo {
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeStatus {
    Ready,
    NotReady,
    Unknown,
}

impl AsRef<str> for NodeStatus {
    fn as_ref(&self) -> &str {
        match self {
            NodeStatus::NotReady => "NotReady",
            NodeStatus::Ready => "Ready",
            _ => "Unknown",
        }
    }
}

impl NodeStatus {
    pub fn try_convert(value: &str) -> Self {
        match value {
            "Ready" => NodeStatus::Ready,
            "NotReady" => NodeStatus::NotReady,
            _ => NodeStatus::Unknown,
        }
    }
}

// key here is page_idx
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NamespaceResources {
    pub pods: HashMap<i64, Arc<Vec<Pod>>>,
    pub deployments: HashMap<i64, Arc<Vec<Deployment>>>,
    pub network_services: HashMap<i64, Arc<Vec<NetworkService>>>,
    pub configmaps: HashMap<i64, Arc<Vec<ConfigMap>>>,
    pub secrets: HashMap<i64, Arc<Vec<Secret>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Namespace {
    pub uid: String,
    pub name: String,
    pub status: Option<String>,
    pub creation_time: Option<Time>,
    pub owner_references: Option<Vec<OwnerReference>>,
    pub resource_version: Option<String>,
    pub labels: String,
}

impl Searchable for Namespace {
    fn search_data(&self) -> SearchData {
        let resource_ref = ResourceRef {
            kind: ResourceKind::Namespace,
            namespace: None,
            name: self.name.clone(),
            resource_version: self.resource_version.clone(),
            uid: self.uid.clone(), // unwrap fine? it is guaranteed to be Uuid
        };

        let mut terms: Vec<String> = Vec::new();

        terms.push(self.name.clone());

        SearchData { resource: resource_ref, terms }
    }
}

impl Namespace {
    convert_labels!();

    impl_age!();
    impl_search_item!();
    object_condition!(k8s_openapi::api::core::v1::Namespace);
}

impl TryFrom<k8s_openapi::api::core::v1::Namespace> for Namespace {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Namespace) -> Result<Self, Self::Error> {
        Ok(Self {
            labels: Self::convert_labels(value.labels()),
            owner_references: value.metadata.owner_references,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Namespace] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Namespace] metadata.name"))?,
            status: value.status.and_then(|s| s.phase),
            resource_version: value.metadata.resource_version,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pod {
    pub uid: String,
    pub namespace: String,
    pub node: Option<String>,
    pub name: String,
    pub status: Option<String>,
    pub pod_condition: Option<Vec<PodCondition>>,
    pub conditions: Option<Vec<Condition>>,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
    pub owner_references: Option<Vec<OwnerReference>>,
    pub pod_status: Option<PodStatus>,
    pub containers: Option<Vec<Container>>,
    pub labels: String,
    #[serde(default)]
    pub security: Option<Vec<(String, String)>>,
    #[serde(default)]
    pub service_account: Option<String>,
}

impl NeedsAttention for Pod {
    fn needs_attention(&self) -> bool {
        match self.status.as_deref() {
            Some("Running") => !self.is_ready(),
            Some("Succeeded") => false,
            _ => true,
        }
    }
}

impl From<Pod> for ResourceRef {
    fn from(rs: Pod) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: Some(rs.namespace),
            resource_version: rs.resource_version,
            kind: ResourceKind::Pod,
        }
    }
}

impl Searchable for Pod {
    fn search_data(&self) -> SearchData {
        let resource_ref = ResourceRef {
            kind: ResourceKind::Pod,
            namespace: Some(self.namespace.clone()),
            name: self.name.clone(),
            resource_version: self.resource_version.clone(),
            uid: self.uid.clone(),
        };

        let mut terms: Vec<String> = Vec::new();

        terms.push(self.name.clone());
        terms.extend(self.node.iter().cloned());
        terms.extend(self.status.iter().cloned());
        terms.extend(self.service_account.iter().cloned());
        terms.extend(self.containers.iter().flatten().filter_map(|c| c.image.clone()));
        terms.extend(self.owner_references.iter().flatten().map(|o| o.name.clone()));

        SearchData { resource: resource_ref, terms }
    }
}

impl Pod {
    pub fn inspector_object(&self) -> crate::ui::inspection::InspectorObject {
        InspectorObject {
            id: self.uid.clone(),
            kind: ResourceKind::Pod.as_str().to_string(),
            ns: self.namespace.clone(),
            name: self.name.clone(),
            status: self.status.clone().unwrap_or_default(),
            health: pod_health(&self).0,
            age: self.age(),
            ready: Some(self.readiness().to_string()),
            node: self.node.clone(),
            restarts: Some(self.restarts()),
            image: None,
            ip: None,
            reason: None,
            related: self
                .owner_references
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|owner| crate::ui::inspection::RelatedObject {
                    id: owner.uid.clone(),
                    name: owner.name.clone(),
                    kind: owner.kind.clone(),
                })
                .collect(),
            yaml: None,
            ..Default::default()
        }
    }

    pub fn is_ready(&self) -> bool {
        if let Some(pc) = self.pod_condition.as_ref() {
            pc.iter()
                .find(|x| x.type_ == "Ready")
                .map(|y| y.status == "True")
                .unwrap_or(false)
        } else {
            false
        }
    }

    pub fn readiness(&self) -> &'static str {
        self.pod_condition
            .as_ref()
            .and_then(|conditions| conditions.iter().find(|c| c.type_ == "Ready"))
            .map(|c| match c.status.as_str() {
                "True" => "Ready",
                "False" => "NotReady",
                _ => "Unknown",
            })
            .unwrap_or("Unknown")
    }

    convert_labels!();

    pub fn restarts(&self) -> i32 {
        self.pod_status
            .as_ref()
            .and_then(|s| s.container_statuses.as_ref())
            .map(|containers| containers.iter().map(|c| c.restart_count).sum())
            .unwrap_or(0)
    }

    impl_search_item!();
    impl_age!();
    object_condition!(k8s_openapi::api::core::v1::Pod);
}

fn pod_security(spec: &k8s_openapi::api::core::v1::PodSpec) -> Vec<(String, String)> {
    let mut details = Vec::new();
    let mut push = |key: &str, value: Option<bool>| {
        details.push((
            key.to_owned(),
            value.map(|v| v.to_string()).unwrap_or_else(|| "Not specified".into()),
        ));
    };

    push("Host network", Some(spec.host_network.unwrap_or(false)));
    push("Host PID", Some(spec.host_pid.unwrap_or(false)));
    push("Host IPC", Some(spec.host_ipc.unwrap_or(false)));
    push("Automount service account token", spec.automount_service_account_token);

    let pod_context = spec.security_context.as_ref();
    let pod_non_root = pod_context.and_then(|c| c.run_as_non_root);
    let pod_uid = pod_context.and_then(|c| c.run_as_user);

    for container in spec
        .containers
        .iter()
        .chain(spec.init_containers.as_deref().unwrap_or_default())
    {
        let context = container.security_context.as_ref();
        push(
            &format!("{} / Privileged", container.name),
            Some(context.and_then(|c| c.privileged).unwrap_or(false)),
        );
        push(
            &format!("{} / Allow privilege escalation", container.name),
            context.and_then(|c| c.allow_privilege_escalation),
        );
        push(
            &format!("{} / Read-only root filesystem", container.name),
            Some(context.and_then(|c| c.read_only_root_filesystem).unwrap_or(false)),
        );
        push(
            &format!("{} / Run as non-root", container.name),
            context.and_then(|c| c.run_as_non_root).or(pod_non_root),
        );
    }

    drop(push);
    for container in spec
        .containers
        .iter()
        .chain(spec.init_containers.as_deref().unwrap_or_default())
    {
        let context = container.security_context.as_ref();
        let user = context.and_then(|c| c.run_as_user).or(pod_uid);
        let key = format!("{} / Run as user", container.name);

        details.push((
            key,
            user.map(|v| v.to_string())
                .unwrap_or_else(|| "Image default / unspecified".into()),
        ));

        let profile = context
            .and_then(|c| c.seccomp_profile.as_ref())
            .or_else(|| pod_context.and_then(|c| c.seccomp_profile.as_ref()));
        details.push((
            format!("{} / Seccomp profile", container.name),
            profile.map(|p| p.type_.clone()).unwrap_or_else(|| "Not specified".into()),
        ));

        if let Some(capabilities) = context.and_then(|c| c.capabilities.as_ref()) {
            if let Some(add) = &capabilities.add {
                details.push((format!("{} / Added capabilities", container.name), add.join(", ")));
            }
            if let Some(drop) = &capabilities.drop {
                details
                    .push((format!("{} / Dropped capabilities", container.name), drop.join(", ")));
            }
        }
    }

    let host_paths = spec
        .volumes
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|volume| volume.host_path.is_some())
        .count();
    details.push(("HostPath volumes".into(), host_paths.to_string()));
    details
}

impl TryFrom<k8s_openapi::api::core::v1::Pod> for Pod {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Pod) -> Result<Self, Self::Error> {
        let conditions = Self::get_object_condition(&value).as_ref().cloned();
        let labels = Self::convert_labels(&value.labels());
        let owner_ref = value.metadata.owner_references;
        let containers = get_containers!(value);
        let security = value.spec.as_ref().map(pod_security);
        let service_account = value
            .spec
            .as_ref()
            .map(|spec| spec.service_account_name.clone().unwrap_or_else(|| "default".into()));

        Ok(Self {
            security,
            service_account,
            containers,
            conditions,
            labels,
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[Pod] metadata.uid"))?,
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[Pod] metadata.namespace"))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField("[Pod] metadata.name"))?,
            owner_references: owner_ref,
            status: value.status.as_ref().and_then(|s| s.phase.clone()),
            node: value.spec.as_ref().and_then(|spec| spec.node_name.clone()),
            resource_version: value.metadata.resource_version,
            pod_condition: value.status.as_ref().and_then(|s| s.conditions.clone()),
            creation_time: value.metadata.creation_timestamp,
            pod_status: value.status,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeploymentHealth {
    Healthy,
    Progressing,
    Degraded,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplicaStatus {
    pub desired: i32,
    pub current: i32,
    pub ready: i32,
    pub updated: i32,
    pub available: i32,
    pub unavailable: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeploymentStrategy {
    RollingUpdate,
    Recreate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rollout {
    pub status: DeploymentHealth,
    pub strategy: DeploymentStrategy,
    pub revision: Option<String>,
    pub selector: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deployment {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub creation_time: Option<Time>,
    pub images: Vec<String>,
    pub rollout: Rollout,
    pub replica_status: ReplicaStatus,
    pub resource_version: Option<String>,
    pub labels: String,
    pub owner_references: Option<Vec<OwnerReference>>,
}

impl From<Deployment> for ResourceRef {
    fn from(rs: Deployment) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: Some(rs.namespace),
            resource_version: rs.resource_version,
            kind: ResourceKind::Deployment,
        }
    }
}

impl Searchable for Deployment {
    fn search_data(&self) -> SearchData {
        let resource_ref = ResourceRef {
            kind: ResourceKind::Deployment,
            namespace: Some(self.namespace.clone()),
            resource_version: self.resource_version.clone(),
            name: self.name.clone(),
            uid: self.uid.clone(),
        };

        let mut terms: Vec<String> = Vec::new();

        terms.push(self.name.clone());
        terms.extend(self.images.iter().cloned());
        terms.extend(self.owner_references.iter().flatten().map(|o| o.name.clone()));

        SearchData { resource: resource_ref, terms }
    }
}

impl Deployment {
    fn convert_labels(labels_map: &BTreeMap<String, String>) -> String {
        serde_json::to_string(labels_map).unwrap_or_default()
    }

    fn deployment_strategy(
        deployment: &k8s_openapi::api::apps::v1::Deployment,
    ) -> DeploymentStrategy {
        deployment
            .spec
            .as_ref()
            .and_then(|spec| spec.strategy.as_ref())
            .and_then(|strategy| strategy.type_.as_deref())
            .map(|strategy| match strategy {
                "Recreate" => DeploymentStrategy::Recreate,
                _ => DeploymentStrategy::RollingUpdate,
            })
            .unwrap_or(DeploymentStrategy::RollingUpdate)
    }

    fn get_selector(deployment: &k8s_openapi::api::apps::v1::Deployment) -> String {
        deployment
            .spec
            .as_ref()
            .and_then(|x| x.selector.match_labels.as_ref())
            .map(|labels| {
                labels.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")
            })
            .unwrap_or_else(|| "<none>".into())
    }

    fn rollout(deployment: &k8s_openapi::api::apps::v1::Deployment) -> Rollout {
        Rollout {
            selector: Self::get_selector(deployment),
            status: Self::deployment_health(deployment),
            strategy: Self::deployment_strategy(deployment),
            revision: Self::get_revision(deployment),
        }
    }

    get_image_generic!(get_image, k8s_openapi::api::apps::v1::Deployment);

    fn get_revision(deployment: &k8s_openapi::api::apps::v1::Deployment) -> Option<String> {
        if let Some(annon) = deployment.metadata.annotations.as_ref() {
            Some(
                annon
                    .get("deployment.kubernetes.io/revision")
                    .unwrap_or(&String::new())
                    .to_string(),
            )
        } else {
            None
        }
    }

    fn replica_status(deployment: &k8s_openapi::api::apps::v1::Deployment) -> ReplicaStatus {
        let desired = deployment.spec.as_ref().and_then(|spec| spec.replicas).unwrap_or(1);

        let status = deployment.status.as_ref();

        let current = status.and_then(|status| status.replicas).unwrap_or(0);

        let ready = status.and_then(|status| status.ready_replicas).unwrap_or(0);

        let updated = status.and_then(|status| status.updated_replicas).unwrap_or(0);

        let available = status.and_then(|status| status.available_replicas).unwrap_or(0);

        let unavailable = status.and_then(|status| status.unavailable_replicas).unwrap_or(0);

        ReplicaStatus {
            desired,
            current,
            ready,
            updated,
            available,
            unavailable,
        }
    }

    fn has_condition(
        status: &k8s_openapi::api::apps::v1::DeploymentStatus,
        condition_type: &str,
        condition_status: &str,
    ) -> bool {
        status
            .conditions
            .as_ref()
            .map(|conditions| {
                conditions.iter().any(|condition| {
                    condition.type_ == condition_type && condition.status == condition_status
                })
            })
            .unwrap_or(false)
    }

    fn has_condition_reason(
        status: &k8s_openapi::api::apps::v1::DeploymentStatus,
        condition_type: &str,
        reason: &str,
    ) -> bool {
        status
            .conditions
            .as_ref()
            .map(|conditions| {
                conditions.iter().any(|condition| {
                    condition.type_ == condition_type && condition.reason.as_deref() == Some(reason)
                })
            })
            .unwrap_or(false)
    }

    pub fn deployment_health(
        deployment: &k8s_openapi::api::apps::v1::Deployment,
    ) -> DeploymentHealth {
        let Some(status) = &deployment.status else {
            return DeploymentHealth::Unknown;
        };

        let desired = deployment.spec.as_ref().and_then(|spec| spec.replicas).unwrap_or(1);

        let ready = status.ready_replicas.unwrap_or(0);

        if ready == desired {
            return DeploymentHealth::Healthy;
        }

        if Self::has_condition(status, "ReplicaFailure", "True")
            || Self::has_condition_reason(status, "Progressing", "ProgressDeadlineExceeded")
        {
            return DeploymentHealth::Degraded;
        }

        if Self::has_condition(status, "Progressing", "True") {
            return DeploymentHealth::Progressing;
        }

        DeploymentHealth::Degraded
    }

    impl_search_item!();
    impl_age!();
    object_condition!(k8s_openapi::api::apps::v1::Deployment);
}

impl TryFrom<k8s_openapi::api::apps::v1::Deployment> for Deployment {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::Deployment) -> Result<Self, Self::Error> {
        let labels = Self::convert_labels(&value.labels());
        let rollout = Self::rollout(&value);
        let replica_status = Self::replica_status(&value);
        let images = Self::get_image(&value);
        let owner_ref = value.metadata.owner_references;

        Ok(Self {
            labels,
            images,
            owner_references: owner_ref,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Deployment] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Deployment] metadata.name"))?,
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[Deployment] metadata.namespace"))?,
            creation_time: value.metadata.creation_timestamp,
            rollout,
            replica_status,
            resource_version: value.metadata.resource_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatefulSet {
    pub uid: String,
    pub name: String,
    pub image: Vec<String>,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
    pub namespace: Option<String>,
    pub labels: String,
    #[serde(default)]
    pub replica_status: Option<StatefulReplicaStatus>,
    #[serde(default)]
    pub owner_references: Option<Vec<OwnerReference>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatefulReplicaStatus {
    pub desired: i32,
    pub current: i32,
    pub ready: i32,
    pub updated: i32,
}

impl From<StatefulSet> for ResourceRef {
    fn from(rs: StatefulSet) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: rs.namespace,
            resource_version: rs.resource_version,
            kind: ResourceKind::StatefulSet,
        }
    }
}

impl Searchable for StatefulSet {
    fn search_data(&self) -> SearchData {
        let mut terms = vec![self.name.clone()];
        terms.extend(self.image.iter().cloned());
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::StatefulSet,
                namespace: self.namespace.clone(),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms,
        }
    }
}

impl StatefulSet {
    impl_search_item!();
    get_image_generic!(get_image, k8s_openapi::api::apps::v1::StatefulSet);
    object_condition!(k8s_openapi::api::apps::v1::StatefulSet);
    impl_age!();
    convert_labels!();
}

impl TryFrom<k8s_openapi::api::apps::v1::StatefulSet> for StatefulSet {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::StatefulSet) -> Result<Self, Self::Error> {
        let replica_status = value.status.as_ref().map(|status| StatefulReplicaStatus {
            desired: value.spec.as_ref().and_then(|spec| spec.replicas).unwrap_or(1),
            current: status.replicas,
            ready: status.ready_replicas.unwrap_or_default(),
            updated: status.updated_replicas.unwrap_or_default(),
        });

        Ok(Self {
            replica_status,
            owner_references: value.metadata.owner_references.clone(),
            labels: Self::convert_labels(&value.labels()),
            namespace: Some(
                value
                    .namespace()
                    .ok_or(ConvertError::MissingField("[StatefulSet] metadata.namespace"))?,
            ),
            resource_version: value.resource_version(),
            image: Self::get_image(&value),
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[StatefulSet] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[StatefulSet] metadata.name"))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonSet {
    pub uid: String,
    pub name: String,
    pub image: Vec<String>,
    pub creation_time: Option<Time>,
    pub status: Option<DaemonStatus>,
    pub resource_version: Option<String>,
    pub namespace: String,
    pub labels: String,
    #[serde(default)]
    pub owner_references: Option<Vec<OwnerReference>>,
}

impl From<DaemonSet> for ResourceRef {
    fn from(rs: DaemonSet) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: Some(rs.namespace),
            resource_version: rs.resource_version,
            kind: ResourceKind::DaemonSet,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub current_num_scheduled: i32,
    pub desired_num_scheduled: i32,
    #[serde(default)]
    pub ready: Option<i32>,
    #[serde(default)]
    pub available: Option<i32>,
}

impl Searchable for DaemonSet {
    fn search_data(&self) -> SearchData {
        let mut terms = vec![self.name.clone()];
        terms.extend(self.image.iter().cloned());
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::DaemonSet,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms,
        }
    }
}

impl DaemonSet {
    impl_search_item!();
    get_image_generic!(get_image, k8s_openapi::api::apps::v1::DaemonSet);

    fn get_status(status: &k8s_openapi::api::apps::v1::DaemonSetStatus) -> DaemonStatus {
        DaemonStatus {
            current_num_scheduled: status.current_number_scheduled,
            desired_num_scheduled: status.desired_number_scheduled,
            ready: Some(status.number_ready),
            available: status.number_available,
        }
    }

    convert_labels!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::apps::v1::DaemonSet> for DaemonSet {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::DaemonSet) -> Result<Self, Self::Error> {
        let labels = Self::convert_labels(&value.labels());
        let status = if let Some(d_status) = value.status.as_ref() {
            Some(Self::get_status(d_status))
        } else {
            None
        };

        Ok(Self {
            owner_references: value.metadata.owner_references.clone(),
            labels,
            image: Self::get_image(&value),
            namespace: value
                .namespace()
                .ok_or(ConvertError::MissingField("[DaemonSet] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            status,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[DaemonSet] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[DaemonSet] metadata.name"))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CronJob {
    pub uid: String,
    pub namespace: Option<String>,
    pub name: String,
    pub schedule: String,
    pub suspend: bool,
    pub active: u32,
    pub creation_time: Option<Time>,
    pub last_schedule: String,
    pub resource_version: Option<String>,
    pub labels: String,
    #[serde(default)]
    pub owner_references: Option<Vec<OwnerReference>>,
}

impl From<CronJob> for ResourceRef {
    fn from(rs: CronJob) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: rs.namespace,
            resource_version: rs.resource_version,
            kind: ResourceKind::CronJob,
        }
    }
}

impl Searchable for CronJob {
    fn search_data(&self) -> SearchData {
        let terms = vec![
            self.name.clone(),
            self.schedule.clone(),
            if self.suspend { "Suspended" } else { "Enabled" }.to_owned(),
        ];
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::CronJob,
                namespace: self.namespace.clone(),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms,
        }
    }
}

impl CronJob {
    impl_search_item!();
    convert_labels!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::batch::v1::CronJob> for CronJob {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::batch::v1::CronJob) -> Result<Self, Self::Error> {
        let status = value.status.as_ref();
        let last_schedule = status
            .and_then(|s| s.last_schedule_time.as_ref())
            .map(convert_time)
            .transpose()
            .map_err(|_| ConvertError::MissingField("[CronJob] status.last_schedule_time"))?
            .unwrap_or_default();

        Ok(Self {
            owner_references: value.metadata.owner_references.clone(),
            labels: Self::convert_labels(&value.labels()),
            resource_version: value.resource_version(),
            namespace: Some(
                value
                    .namespace()
                    .ok_or(ConvertError::MissingField("[CronJob] metadata.namespace"))?,
            ),
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[CronJob] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[CronJob] metadata.name"))?,
            schedule: value.spec.schedule,
            suspend: value.spec.suspend.unwrap_or(false),
            active: status.and_then(|s| s.active.as_ref()).map(|a| a.len() as u32).unwrap_or(0),
            creation_time: value.metadata.creation_timestamp,
            last_schedule,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkService {
    pub uid: String,
    pub name: String,
    pub _type: String,
    pub cluster_ip: String,
    pub ports: String,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for NetworkService {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::Service,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![
                self.name.clone(),
                self._type.clone(),
                self.cluster_ip.clone(),
                self.ports.clone(),
            ],
        }
    }
}

impl NetworkService {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::Service> for NetworkService {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Service) -> Result<Self, Self::Error> {
        let spec = value.spec.as_ref();

        let ports = spec
            .and_then(|s| s.ports.as_ref())
            .map(|ps| {
                ps.iter()
                    .map(|p| {
                        let proto = p.protocol.clone().unwrap_or_else(|| "TCP".into());
                        format!("{}/{}", p.port, proto)
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[NetworkService] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[NetworkService] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Service] metadata.name"))?,
            _type: spec.and_then(|s| s.type_.clone()).unwrap_or_else(|| "ClusterIP".into()),
            cluster_ip: spec.and_then(|s| s.cluster_ip.clone()).unwrap_or_default(),
            ports,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ingress {
    pub uid: String,
    pub name: String,
    pub class: String,
    pub host: String,
    pub service: String,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for Ingress {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::Ingress,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![
                self.name.clone(),
                self.class.clone(),
                self.host.clone(),
                self.service.clone(),
            ],
        }
    }
}

impl Ingress {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::networking::v1::Ingress> for Ingress {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::networking::v1::Ingress) -> Result<Self, Self::Error> {
        let spec = value.spec.as_ref();

        let class = spec
            .and_then(|s| s.ingress_class_name.clone())
            .unwrap_or_else(|| "<none>".into());

        let (host, service) = spec
            .and_then(|s| s.rules.as_ref())
            .and_then(|r| r.first())
            .map(|rule| {
                let host = rule.host.clone().unwrap_or_else(|| "*".into());
                let svc = rule
                    .http
                    .as_ref()
                    .and_then(|h| h.paths.first())
                    .and_then(|p| p.backend.service.as_ref())
                    .map(|s| {
                        let port = s
                            .port
                            .as_ref()
                            .and_then(|p| {
                                p.number.map(|number| number.to_string()).or_else(|| p.name.clone())
                            })
                            .unwrap_or_else(|| "-".into());
                        format!("{}:{}", s.name, port)
                    })
                    .unwrap_or_else(|| "<none>".into());
                (host, svc)
            })
            .unwrap_or_else(|| ("*".into(), "<none>".into()));

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[Ingress] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[Ingress] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Ingress] metadata.name"))?,
            class,
            host,
            service,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkPolicy {
    pub uid: String,
    pub name: String,
    pub pod_selector: String,
    pub policy_type: String,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for NetworkPolicy {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::NetworkPolicy,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone(), self.pod_selector.clone(), self.policy_type.clone()],
        }
    }
}

impl NetworkPolicy {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::networking::v1::NetworkPolicy> for NetworkPolicy {
    type Error = ConvertError;
    fn try_from(
        value: k8s_openapi::api::networking::v1::NetworkPolicy,
    ) -> Result<Self, Self::Error> {
        let spec = value.spec.as_ref();

        let pod_selector = spec
            .and_then(|s| s.pod_selector.as_ref())
            .and_then(|ls| ls.match_labels.as_ref())
            .map(|labels| {
                labels.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")
            })
            .unwrap_or_else(|| "<none>".into());

        let policy_type = spec
            .and_then(|s| s.policy_types.as_ref())
            .map(|t| t.join(","))
            .unwrap_or_else(|| "<none>".into());

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[NetworkPolicy] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[NetworkPolicy] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[NetworkPolicy] metadata.name"))?,
            pod_selector,
            policy_type,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigMap {
    pub uid: String,
    pub name: String,
    pub keys: String,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
    pub namespace: String,
}

impl Searchable for ConfigMap {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::ConfigMap,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone(), self.keys.clone()],
        }
    }
}

impl ConfigMap {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::ConfigMap> for ConfigMap {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::ConfigMap) -> Result<Self, Self::Error> {
        let keys = value
            .data
            .as_ref()
            .map(|d| d.keys().cloned().collect::<Vec<_>>().join(","))
            .unwrap_or_default();

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[ConfigMap] metadata.namespace"))?,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ConfigMap] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ConfigMap] metadata.name"))?,
            keys,
            creation_time: value.metadata.creation_timestamp,
            resource_version: value.metadata.resource_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Secret {
    pub uid: String,
    pub name: String,
    pub _type: String,
    pub keys: u32,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
    pub namespace: String,
}

impl Searchable for Secret {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::Secret,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone(), self._type.clone()],
        }
    }
}

impl Secret {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::Secret> for Secret {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Secret) -> Result<Self, Self::Error> {
        let keys = value.data.as_ref().map(|d| d.len() as u32).unwrap_or(0)
            + value.string_data.as_ref().map(|d| d.len() as u32).unwrap_or(0);

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[Secret] metadata.namespace"))?,
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[Secret] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Secret] metadata.name"))?,
            _type: value.type_.unwrap_or_else(|| "Opaque".into()),
            keys,
            creation_time: value.metadata.creation_timestamp,
            resource_version: value.metadata.resource_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServiceAccount {
    pub uid: String,
    pub name: String,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
    pub namespace: String,
}

impl Searchable for ServiceAccount {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::ServiceAccount,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone()],
        }
    }
}

impl ServiceAccount {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::ServiceAccount> for ServiceAccount {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::ServiceAccount) -> Result<Self, Self::Error> {
        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[ServiceAccount] metadata.namespace"))?,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ServiceAccount] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ServiceAccount] metadata.name"))?,
            creation_time: value.metadata.creation_timestamp,
            resource_version: value.metadata.resource_version,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersistentVolume {
    pub uid: String,
    pub name: String,
    pub status: PersistentVolumeStatus,
    pub capacity: String,
    pub storage_class: String,
    pub claim: String,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
}

impl Searchable for PersistentVolume {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::PersistentVolume,
                namespace: None,
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![
                self.name.clone(),
                format!("{:?}", self.status),
                self.storage_class.clone(),
                self.capacity.clone(),
                self.claim.clone(),
            ],
        }
    }
}

impl PersistentVolume {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::PersistentVolume> for PersistentVolume {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::PersistentVolume) -> Result<Self, Self::Error> {
        let spec = value.spec.as_ref();

        let status = PersistentVolumeStatus::from_phase(
            value.status.as_ref().and_then(|s| s.phase.as_deref()),
        );

        let capacity = spec
            .and_then(|s| s.capacity.as_ref())
            .and_then(|c| c.get("storage"))
            .map(|q| q.0.clone())
            .unwrap_or_else(|| "<none>".into());

        let storage_class = spec.and_then(|s| s.storage_class_name.clone()).unwrap_or_default();

        let claim = spec
            .and_then(|s| s.claim_ref.as_ref())
            .map(|c| {
                format!(
                    "{}/{}",
                    c.namespace.as_deref().unwrap_or(""),
                    c.name.as_deref().unwrap_or("")
                )
            })
            .unwrap_or_default();

        Ok(Self {
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[PersistentVolume] metadata.uid"))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField("[PV] metadata.name"))?,
            status,
            capacity,
            storage_class,
            claim,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PersistentVolumeStatus {
    Bound,
    Available,
    Released,
    Failed,
    Pending,
    Lost,
    Unknown,
}

impl PersistentVolumeStatus {
    pub fn from_phase(phase: Option<&str>) -> Self {
        match phase {
            Some("Bound") => Self::Bound,
            Some("Available") => Self::Available,
            Some("Released") => Self::Released,
            Some("Failed") => Self::Failed,
            Some("Pending") => Self::Pending,
            Some("Lost") => Self::Lost,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PersistentVolumeClaim {
    pub uid: String,
    pub name: String,
    pub status: PersistentVolumeStatus,
    pub capacity: String,
    pub storage_class: String,
    pub volume: String,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for PersistentVolumeClaim {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::PersistentVolumeClaim,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![
                self.name.clone(),
                format!("{:?}", self.status),
                self.storage_class.clone(),
                self.capacity.clone(),
                self.volume.clone(),
            ],
        }
    }
}

impl PersistentVolumeClaim {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::core::v1::PersistentVolumeClaim> for PersistentVolumeClaim {
    type Error = ConvertError;
    fn try_from(
        value: k8s_openapi::api::core::v1::PersistentVolumeClaim,
    ) -> Result<Self, Self::Error> {
        let spec = value.spec.as_ref();

        let status = PersistentVolumeStatus::from_phase(
            value.status.as_ref().and_then(|s| s.phase.as_deref()),
        );

        let capacity = value
            .status
            .as_ref()
            .and_then(|s| s.capacity.as_ref())
            .and_then(|c| c.get("storage"))
            .map(|q| q.0.clone())
            .unwrap_or_else(|| "<none>".into());

        let storage_class = spec.and_then(|s| s.storage_class_name.clone()).unwrap_or_default();

        let volume = spec.and_then(|s| s.volume_name.clone()).unwrap_or_default();

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[PersistentVolumeClaim] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[PersistentVolumeClaim] metadata.uid"))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField("[PVC] metadata.name"))?,
            status,
            capacity,
            storage_class,
            volume,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StorageClass {
    pub uid: String,
    pub name: String,
    pub provisioner: String,
    pub reclaim: String,
    pub binding: String,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
}

impl Searchable for StorageClass {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::StorageClass,
                namespace: None,
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![
                self.name.clone(),
                self.provisioner.clone(),
                self.reclaim.clone(),
                self.binding.clone(),
            ],
        }
    }
}

impl StorageClass {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::storage::v1::StorageClass> for StorageClass {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::storage::v1::StorageClass) -> Result<Self, Self::Error> {
        Ok(Self {
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[StorageClass] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[StorageClass] metadata.name"))?,
            provisioner: value.provisioner,
            reclaim: value.reclaim_policy.unwrap_or_else(|| "Delete".into()),
            binding: value.volume_binding_mode.unwrap_or_else(|| "Immediate".into()),
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Role {
    pub uid: String,
    pub name: String,
    pub rules: u32,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for Role {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::Role,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone()],
        }
    }
}

impl Role {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::rbac::v1::Role> for Role {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::rbac::v1::Role) -> Result<Self, Self::Error> {
        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[Role] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value.metadata.uid.ok_or(ConvertError::MissingField("[Role] metadata.uid"))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField("[Role] metadata.name"))?,
            rules: value.rules.as_ref().map_or(0, |rules| rules.len() as u32),
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoleBinding {
    pub uid: String,
    pub name: String,
    pub role: String,
    pub subjects: String,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for RoleBinding {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::RoleBinding,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone(), self.role.clone(), self.subjects.clone()],
        }
    }
}

impl RoleBinding {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::rbac::v1::RoleBinding> for RoleBinding {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::rbac::v1::RoleBinding) -> Result<Self, Self::Error> {
        let role = {
            let r = value.role_ref;
            format!("{}/{}", r.kind, r.name)
        };

        let subjects = value
            .subjects
            .as_ref()
            .map(|s| {
                s.iter()
                    .map(|sub| format!("{}/{}", sub.kind, sub.name))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();

        Ok(Self {
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[RoleBinding] metadata.namespace"))?,
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[RoleBinding] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[RoleBinding] metadata.name"))?,
            role,
            subjects,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClusterRole {
    pub uid: String,
    pub name: String,
    pub rules: u32,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
}

impl Searchable for ClusterRole {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::ClusterRole,
                namespace: None,
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone()],
        }
    }
}

impl ClusterRole {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::rbac::v1::ClusterRole> for ClusterRole {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::rbac::v1::ClusterRole) -> Result<Self, Self::Error> {
        Ok(Self {
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ClusterRole] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ClusterRole] metadata.name"))?,
            rules: value.rules.as_ref().map_or(0, |rules| rules.len() as u32),
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClusterRoleBinding {
    pub uid: String,
    pub name: String,
    pub role: String,
    pub subjects: String,
    pub creation_time: Option<Time>,
    pub resource_version: Option<String>,
}

impl Searchable for ClusterRoleBinding {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::ClusterRoleBinding,
                namespace: None,
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone(), self.role.clone(), self.subjects.clone()],
        }
    }
}

impl ClusterRoleBinding {
    impl_search_item!();
    impl_age!();
}

impl TryFrom<k8s_openapi::api::rbac::v1::ClusterRoleBinding> for ClusterRoleBinding {
    type Error = ConvertError;
    fn try_from(
        value: k8s_openapi::api::rbac::v1::ClusterRoleBinding,
    ) -> Result<Self, Self::Error> {
        let role = {
            let r = value.role_ref;
            format!("{}/{}", r.kind, r.name)
        };

        let subjects = value
            .subjects
            .as_ref()
            .map(|s| {
                s.iter()
                    .map(|sub| format!("{}/{}", sub.kind, sub.name))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();

        Ok(Self {
            resource_version: value.metadata.resource_version,
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ClusterRoleBinding] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ClusterRoleBinding] metadata.name"))?,
            role,
            subjects,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplicaSet {
    pub uid: String,
    pub name: String,
    pub status: ReplicateSetsStatus,
    pub creation_time: Option<Time>,
    pub namespace: String,
    pub resource_version: Option<String>,
}

impl Searchable for ReplicaSet {
    fn search_data(&self) -> SearchData {
        SearchData {
            resource: ResourceRef {
                kind: ResourceKind::ReplicaSet,
                namespace: Some(self.namespace.clone()),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms: vec![self.name.clone()],
        }
    }
}

impl ReplicaSet {
    impl_search_item!();
    impl_age!();
}

impl From<ReplicaSet> for ResourceRef {
    fn from(rs: ReplicaSet) -> Self {
        Self {
            name: rs.name,
            uid: rs.uid,
            namespace: Some(rs.namespace),
            resource_version: rs.resource_version,
            kind: ResourceKind::ReplicaSet,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplicateSetsStatus {
    pub desired: i32,
    pub available: i32,
    pub ready: i32,
}

impl ReplicaSet {
    fn get_status(status: &k8s_openapi::api::apps::v1::ReplicaSetStatus) -> ReplicateSetsStatus {
        ReplicateSetsStatus {
            desired: status.replicas,
            available: status.available_replicas.unwrap_or_default(),
            ready: status.ready_replicas.unwrap_or_default(),
        }
    }
}

impl TryFrom<k8s_openapi::api::apps::v1::ReplicaSet> for ReplicaSet {
    type Error = ConvertError;

    fn try_from(value: k8s_openapi::api::apps::v1::ReplicaSet) -> Result<Self, Self::Error> {
        let status = value.status.as_ref().map(Self::get_status).unwrap_or(ReplicateSetsStatus {
            desired: 0,
            available: 0,
            ready: 0,
        });

        Ok(Self {
            resource_version: value.resource_version(),
            uid: value.uid().ok_or(ConvertError::MissingField("[ReplicaSet] metadata.uid"))?,
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[ReplicaSet] metadata.namespace"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ReplicaSet] metadata.name"))?,
            status,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}
