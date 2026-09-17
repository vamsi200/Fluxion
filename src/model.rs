use crate::error::ConvertError;
use crate::query::convert_time;
use k8s_openapi::{
    api::core::v1::{NodeCondition, PodCondition},
    apimachinery::pkg::apis::meta::v1::Time,
};
use kube::ResourceExt;
use std::collections::BTreeMap;

macro_rules! get_image_generic {
    ($fn_name:ident, $value:ty) => {
        fn $fn_name(value: &$value) -> Vec<String> {
            let containers = value
                .spec
                .as_ref()
                .and_then(|s| s.template.spec.as_ref())
                .and_then(|s| Some(s.containers.clone()));

            let mut images = Vec::new();

            if let Some(containers) = containers {
                for container in containers {
                    if let Some(image) = container.image {
                        images.push(image);
                    }
                }
            }
            images
        }
    };
}

#[derive(Debug, Clone)]
pub struct Node {
    pub uid: String,
    pub name: String,
    pub status: NodeStatus,
    pub roles: Option<Vec<String>>,
    pub version: Option<String>,
    pub creation_time: Option<Time>,
    pub cpu: Option<String>,
    pub memory: Option<String>,
    pub internal_ip: Option<Vec<String>>,
    pub sys_info: Option<SysInfo>,
}

impl Node {
    fn get_ready_status(node_condition: &Vec<NodeCondition>) -> NodeStatus {
        NodeStatus::try_convert(
            node_condition
                .iter()
                .filter(|x| x.type_ == "Ready" || x.type_ == "NotReady")
                .map(|x| x.type_.as_str())
                .next()
                .unwrap_or_default(),
        )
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
            Some(
                filtered_addresses
                    .iter()
                    .map(|x| x.address.to_owned())
                    .collect::<Vec<_>>(),
            )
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
}

impl TryFrom<k8s_openapi::api::core::v1::Node> for Node {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Node) -> Result<Self, Self::Error> {
        let labels = value.metadata.labels.unwrap_or_default();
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

        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Node] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Node] metadata.name"))?,
            status: node_status,
            roles: Self::get_roles(&labels),
            version: value.status.as_ref().and_then(|status| {
                status
                    .node_info
                    .as_ref()
                    .and_then(|ni| Some(ni.kubelet_version.clone()))
            }),
            creation_time: value.metadata.creation_timestamp,
            cpu: value
                .status
                .as_ref()
                .and_then(|status| status.capacity.as_ref())
                .and_then(|capacity| capacity.get("cpu").and_then(|s| Some(s.0.clone()))),
            memory: value
                .status
                .as_ref()
                .and_then(|status| status.capacity.as_ref())
                .and_then(|capacity| capacity.get("memory").and_then(|s| Some(s.0.clone()))),
            internal_ip,
            sys_info,
        })
    }
}

#[derive(Debug, Clone)]
pub struct SysInfo {
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeStatus {
    Ready,
    NotReady,
    Unknown,
}

impl NodeStatus {
    fn try_convert(value: &str) -> Self {
        match value {
            "Ready" => NodeStatus::Ready,
            "NotReady" => NodeStatus::NotReady,
            _ => NodeStatus::Unknown,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Namespace {
    pub uid: String,
    pub name: String,
    pub status: Option<String>,
    pub creation_time: Option<Time>,
}

impl TryFrom<k8s_openapi::api::core::v1::Namespace> for Namespace {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Namespace) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Namespace] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Namespace] metadata.name"))?,
            status: value.status.and_then(|s| s.phase),
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Pod {
    pub uid: String,
    pub name: String,
    pub status: Option<String>,
    pub pod_condition: Vec<PodCondition>,
    pub creation_time: Option<Time>,
}

impl TryFrom<k8s_openapi::api::core::v1::Pod> for Pod {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Pod) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Pod] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Pod] metadata.name"))?,
            status: value.status.as_ref().and_then(|s| s.phase.clone()),
            pod_condition: value
                .status
                .and_then(|s| s.conditions.clone())
                .ok_or(ConvertError::MissingField("[Pod] PodCondition"))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Deployment {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub creation_time: Option<Time>,
    pub images: Vec<String>,
    pub revision: Option<String>,
}

impl Deployment {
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
}

impl TryFrom<k8s_openapi::api::apps::v1::Deployment> for Deployment {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::Deployment) -> Result<Self, Self::Error> {
        Ok(Self {
            images: Self::get_image(&value),
            revision: Self::get_revision(&value),
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Deployment] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Deployment] metadata.name"))?,
            namespace: value.metadata.namespace.ok_or(ConvertError::MissingField(
                "[Deployment] metadata.namespace",
            ))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

#[derive(Debug, Clone)]
pub struct StatefulSet {
    pub uid: String,
    pub name: String,
    pub image: Vec<String>,
    pub creation_time: Option<Time>,
}

impl StatefulSet {
    get_image_generic!(get_image, k8s_openapi::api::apps::v1::StatefulSet);
}

impl TryFrom<k8s_openapi::api::apps::v1::StatefulSet> for StatefulSet {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::StatefulSet) -> Result<Self, Self::Error> {
        Ok(Self {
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

#[derive(Debug, Clone)]
pub struct DaemonSet {
    pub uid: String,
    pub name: String,
    pub image: Vec<String>,
    pub creation_time: Option<Time>,
    pub status: Option<DaemonStatus>,
}

#[derive(Debug, Clone)]
pub struct DaemonStatus {
    pub current_num_scheduled: i32,
    pub desired_num_scheduled: i32,
}

impl DaemonSet {
    get_image_generic!(get_image, k8s_openapi::api::apps::v1::DaemonSet);

    fn get_status(status: &k8s_openapi::api::apps::v1::DaemonSetStatus) -> DaemonStatus {
        DaemonStatus {
            current_num_scheduled: status.current_number_scheduled,
            desired_num_scheduled: status.desired_number_scheduled,
        }
    }
}

impl TryFrom<k8s_openapi::api::apps::v1::DaemonSet> for DaemonSet {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::apps::v1::DaemonSet) -> Result<Self, Self::Error> {
        let status = if let Some(d_status) = value.status.as_ref() {
            Some(Self::get_status(d_status))
        } else {
            None
        };

        Ok(Self {
            image: Self::get_image(&value),
            status,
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

#[derive(Debug, Clone)]
pub struct CronJob {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub schedule: String,
    pub suspend: bool,
    pub active: u32,
    pub creation_time: Option<Time>,
    pub last_schedule: String,
}

impl TryFrom<k8s_openapi::api::batch::v1::CronJob> for CronJob {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::batch::v1::CronJob) -> Result<Self, Self::Error> {
        let status = value.status.as_ref();
        let last_schedule = status
            .and_then(|s| s.last_schedule_time.clone())
            .map(convert_time)
            .transpose()
            .map_err(|_| ConvertError::MissingField("[CronJob] status.last_schedule_time"))?
            .unwrap_or_default();

        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[CronJob] metadata.uid"))?,
            namespace: value
                .metadata
                .namespace
                .ok_or(ConvertError::MissingField("[CronJob] metadata.namespace"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[CronJob] metadata.name"))?,
            schedule: value.spec.schedule,
            suspend: value.spec.suspend.unwrap_or(false),
            active: status
                .and_then(|s| s.active.as_ref())
                .map(|a| a.len() as u32)
                .unwrap_or(0),
            creation_time: value.metadata.creation_timestamp,
            last_schedule,
        })
    }
}

#[derive(Debug, Clone)]
pub struct NetworkService {
    pub uid: String,
    pub name: String,
    pub _type: String,
    pub cluster_ip: String,
    pub ports: String,
    pub age: String,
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
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[NetworkService] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Service] metadata.name"))?,
            _type: spec
                .and_then(|s| s.type_.clone())
                .unwrap_or_else(|| "ClusterIP".into()),
            cluster_ip: spec.and_then(|s| s.cluster_ip.clone()).unwrap_or_default(),
            ports,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[NetworkService] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Ingress {
    pub uid: String,
    pub name: String,
    pub class: String,
    pub host: String,
    pub service: String,
    pub age: String,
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
                            .and_then(|p| p.number.or_else(|| p.name.as_deref().and_then(|_| None)))
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "-".into());
                        format!("{}:{}", s.name, port)
                    })
                    .unwrap_or_else(|| "<none>".into());
                (host, svc)
            })
            .unwrap_or_else(|| ("*".into(), "<none>".into()));

        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Ingress] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Ingress] metadata.name"))?,
            class,
            host,
            service,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[Ingress] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct NetworkPolicy {
    pub uid: String,
    pub name: String,
    pub pod_selector: String,
    pub policy_type: String,
    pub age: String,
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
                labels
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_else(|| "<none>".into());

        let policy_type = spec
            .and_then(|s| s.policy_types.as_ref())
            .map(|t| t.join(","))
            .unwrap_or_else(|| "<none>".into());

        Ok(Self {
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
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[NetworkPolicy] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ConfigMap {
    pub uid: String,
    pub name: String,
    pub keys: String,
    pub age: String,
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
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ConfigMap] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ConfigMap] metadata.name"))?,
            keys,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[ConfigMap] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Secret {
    pub uid: String,
    pub name: String,
    pub _type: String,
    pub keys: u32,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::core::v1::Secret> for Secret {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::Secret) -> Result<Self, Self::Error> {
        let keys = value.data.as_ref().map(|d| d.len() as u32).unwrap_or(0)
            + value
                .string_data
                .as_ref()
                .map(|d| d.len() as u32)
                .unwrap_or(0);

        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Secret] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Secret] metadata.name"))?,
            _type: value.type_.unwrap_or_else(|| "Opaque".into()),
            keys,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[Secret] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ServiceAccount {
    pub uid: String,
    pub name: String,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::core::v1::ServiceAccount> for ServiceAccount {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::core::v1::ServiceAccount) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ServiceAccount] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ServiceAccount] metadata.name"))?,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[ServiceAccount] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct PersistentVolume {
    pub uid: String,
    pub name: String,
    pub status: PersistentVolumeStatus,
    pub capacity: String,
    pub storage_class: String,
    pub claim: String,
    pub age: String,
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

        let storage_class = spec
            .and_then(|s| s.storage_class_name.clone())
            .unwrap_or_default();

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
            uid: value.metadata.uid.ok_or(ConvertError::MissingField(
                "[PersistentVolume] metadata.uid",
            ))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[PV] metadata.name"))?,
            status,
            capacity,
            storage_class,
            claim,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[PersistentVolume] creation_timestamp"))?
                .unwrap_or_default(),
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

#[derive(Debug, Clone)]
pub struct PersistentVolumeClaims {
    pub uid: String,
    pub name: String,
    pub status: PersistentVolumeStatus,
    pub capacity: String,
    pub storage_class: String,
    pub volume: String,
}

impl TryFrom<k8s_openapi::api::core::v1::PersistentVolumeClaim> for PersistentVolumeClaims {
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

        let storage_class = spec
            .and_then(|s| s.storage_class_name.clone())
            .unwrap_or_default();

        let volume = spec.and_then(|s| s.volume_name.clone()).unwrap_or_default();

        Ok(Self {
            uid: value.metadata.uid.ok_or(ConvertError::MissingField(
                "[PersistentVolumeClaim] metadata.uid",
            ))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[PVC] metadata.name"))?,
            status,
            capacity,
            storage_class,
            volume,
        })
    }
}

#[derive(Debug, Clone)]
pub struct StorageClass {
    pub uid: String,
    pub name: String,
    pub provisioner: String,
    pub reclaim: String,
    pub binding: String,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::storage::v1::StorageClass> for StorageClass {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::storage::v1::StorageClass) -> Result<Self, Self::Error> {
        Ok(Self {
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
            binding: value
                .volume_binding_mode
                .unwrap_or_else(|| "Immediate".into()),
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[StorageClass] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Role {
    pub uid: String,
    pub name: String,
    pub rules: u32,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::rbac::v1::Role> for Role {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::rbac::v1::Role) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[Role] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[Role] metadata.name"))?,
            rules: value.rules.iter().len() as u32,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[Role] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct RoleBindings {
    pub uid: String,
    pub name: String,
    pub role: String,
    pub subjects: String,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::rbac::v1::RoleBinding> for RoleBindings {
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
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[RoleBinding] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ClusterRole {
    pub uid: String,
    pub name: String,
    pub rules: u32,
    pub age: String,
}

impl TryFrom<k8s_openapi::api::rbac::v1::ClusterRole> for ClusterRole {
    type Error = ConvertError;
    fn try_from(value: k8s_openapi::api::rbac::v1::ClusterRole) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(ConvertError::MissingField("[ClusterRole] metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ClusterRole] metadata.name"))?,
            rules: value.rules.iter().len() as u32,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[ClusterRole] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ClusterRoleBinding {
    pub uid: String,
    pub name: String,
    pub role: String,
    pub subjects: String,
    pub age: String,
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
            uid: value.metadata.uid.ok_or(ConvertError::MissingField(
                "[ClusterRoleBinding] metadata.uid",
            ))?,
            name: value.metadata.name.ok_or(ConvertError::MissingField(
                "[ClusterRoleBinding] metadata.name",
            ))?,
            role,
            subjects,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[ClusterRoleBinding] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ReplicaSet {
    pub uid: String,
    pub name: String,
    pub status: ReplicateSetsStatus,
    pub age: String,
}

#[derive(Debug, Clone)]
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
        println!("{:#?}", value.metadata.owner_references);

        let status = value
            .status
            .as_ref()
            .map(Self::get_status)
            .unwrap_or(ReplicateSetsStatus {
                desired: 0,
                available: 0,
                ready: 0,
            });

        Ok(Self {
            uid: value.uid().unwrap_or_default(),
            name: value
                .metadata
                .name
                .ok_or(ConvertError::MissingField("[ReplicaSet] metadata.name"))?,
            status,
            age: value
                .metadata
                .creation_timestamp
                .map(convert_time)
                .transpose()
                .map_err(|_| ConvertError::MissingField("[ReplicaSet] creation_timestamp"))?
                .unwrap_or_default(),
        })
    }
}
