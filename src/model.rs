use crate::error::ConvertError;
use crate::query::convert_time;
use k8s_openapi::{
    api::core::v1::{NodeCondition, PodCondition},
    apimachinery::pkg::apis::meta::v1::Time,
};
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
pub struct Deployments {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub creation_time: Option<Time>,
    pub images: Vec<String>,
    pub revision: Option<String>,
}

impl Deployments {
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

impl TryFrom<k8s_openapi::api::apps::v1::Deployment> for Deployments {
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
pub struct DaemonStatus {
    pub current_num_scheduled: i32,
    pub desired_num_scheduled: i32,
}

#[derive(Debug, Clone)]
pub struct CronJob {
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
