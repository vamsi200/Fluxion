#![allow(unused)]
use anyhow::Error;
use chrono::{Local, Timelike, Utc};
use k8s_openapi::{
    Resource,
    api::core::v1::PodCondition,
    apimachinery::pkg::apis::meta::v1::Time,
    jiff::{self, Span, Timestamp, ToSpan},
};
use kube::{Api, Client, api::ListParams, core::Duration};

#[derive(Debug, Clone)]
pub struct Node {
    pub uid: String,
    pub name: String,
    pub status: Option<String>,
    pub labels: Vec<String>,
    pub creation_time: Option<Time>,
}

impl TryFrom<k8s_openapi::api::core::v1::Node> for Node {
    type Error = Error;
    fn try_from(value: k8s_openapi::api::core::v1::Node) -> Result<Self, Self::Error> {
        let labels = value.metadata.labels.unwrap_or_default();
        let labels = labels
            .keys()
            .filter_map(|key| key.strip_prefix("node-role.kubernetes.io/"))
            .map(|s| s.to_owned())
            .collect::<Vec<_>>();

        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(Error::msg("Missing Field: metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(Error::msg("Missing Field: metadata.name"))?,
            status: value.status.and_then(|s| s.phase),
            labels: labels,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

pub async fn fetch_nodes(client: Client) -> anyhow::Result<Vec<Node>> {
    let nodes = Api::<k8s_openapi::api::core::v1::Node>::all(client);
    let mut output = Vec::new();

    for n in nodes.list(&ListParams::default()).await? {
        output.push(n.try_into()?);
    }

    Ok(output)
}

#[derive(Debug, Clone)]
pub struct Namespace {
    pub uid: String,
    pub name: String,
    pub status: Option<String>,
    pub creation_time: Option<Time>,
}

impl TryFrom<k8s_openapi::api::core::v1::Namespace> for Namespace {
    type Error = Error;
    fn try_from(value: k8s_openapi::api::core::v1::Namespace) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(Error::msg("Missing Field: metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(Error::msg("Missing Field: metadata.name"))?,
            status: value.status.and_then(|s| s.phase),
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

fn convert_time(time: Time) -> anyhow::Result<String> {
    let duration = Timestamp::now() - time.0;

    let hours = duration.total(jiff::Unit::Hour)?;

    if hours >= 24.0 {
        let days = duration.total(jiff::Unit::Day)?.floor();
        Ok(format!("{days}d"))
    } else if hours >= 1.0 {
        Ok(format!("{}h", hours.floor()))
    } else {
        let minutes = duration.total(jiff::Unit::Minute)?.floor();
        Ok(format!("{minutes}m"))
    }
}

pub async fn fetch_namespaces(client: Client) -> anyhow::Result<Vec<Namespace>> {
    let namespaces = Api::<k8s_openapi::api::core::v1::Namespace>::all(client);
    let mut output = Vec::new();

    for n in namespaces.list(&ListParams::default()).await? {
        output.push(n.try_into()?);
    }

    Ok(output)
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
    type Error = Error;
    fn try_from(value: k8s_openapi::api::core::v1::Pod) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(Error::msg("Missing Field: metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(Error::msg("Missing Field: metadata.name"))?,
            status: value.status.as_ref().and_then(|s| s.phase.clone()),
            pod_condition: value
                .status
                .and_then(|s| s.conditions.clone())
                .ok_or(Error::msg("Missing Field: PodCondition"))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

pub async fn fetch_pods(client: Client, namespace: &str) -> anyhow::Result<Vec<Pod>> {
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let mut output = Vec::new();
    for p in pods.list(&ListParams::default()).await? {
        output.push(p.try_into()?);
    }

    Ok(output)
}

#[derive(Debug, Clone)]
pub struct Deployments {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    // pub available: String,
    pub creation_time: Option<Time>,
}

impl TryFrom<k8s_openapi::api::apps::v1::Deployment> for Deployments {
    type Error = Error;
    fn try_from(value: k8s_openapi::api::apps::v1::Deployment) -> Result<Self, Self::Error> {
        Ok(Self {
            uid: value
                .metadata
                .uid
                .ok_or(Error::msg("Missing Field: metadata.uid"))?,
            name: value
                .metadata
                .name
                .ok_or(Error::msg("Missing Field: metadata.name"))?,
            namespace: value
                .metadata
                .namespace
                .ok_or(Error::msg("Missing Field: metadata.namespace"))?,
            creation_time: value.metadata.creation_timestamp,
        })
    }
}

pub async fn fetch_deployments(client: Client) -> anyhow::Result<Vec<Deployments>> {
    let deployments = Api::<k8s_openapi::api::apps::v1::Deployment>::all(client);
    let mut output = Vec::new();
    for d in deployments.list(&ListParams::default()).await? {
        output.push(d.try_into()?);
    }

    Ok(output)
}
