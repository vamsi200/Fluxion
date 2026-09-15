// This file should be fetching the things and make relationships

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

use crate::model::{CronJob, DaemonSet, Deployments, Namespace, Node, Pod, StatefulSet};

pub async fn fetch_nodes(client: Client) -> anyhow::Result<Vec<Node>> {
    let nodes = Api::<k8s_openapi::api::core::v1::Node>::all(client);
    let mut output = Vec::new();

    for n in nodes.list(&ListParams::default()).await? {
        output.push(n.try_into()?);
    }

    Ok(output)
}

pub fn convert_time(time: Time) -> anyhow::Result<String> {
    let duration = Timestamp::now() - time.0;
    let secs = duration.total(jiff::Unit::Second)?;

    let (prefix, secs) = if secs < 0.0 {
        ("in ", -secs)
    } else {
        ("", secs)
    };

    let hours = secs / 3600.0;

    let out = if hours >= 24.0 {
        format!("{}d", (hours / 24.0).floor())
    } else if hours >= 1.0 {
        format!("{}h", hours.floor())
    } else if secs < 60.0 {
        format!("{}s", secs.floor().max(1.0))
    } else {
        format!("{}m", (secs / 60.0).floor())
    };

    Ok(format!("{prefix}{out}"))
}

pub async fn fetch_namespaces(client: Client) -> anyhow::Result<Vec<Namespace>> {
    let namespaces = Api::<k8s_openapi::api::core::v1::Namespace>::all(client);
    let mut output = Vec::new();

    for n in namespaces.list(&ListParams::default()).await? {
        output.push(n.try_into()?);
    }

    Ok(output)
}

pub async fn fetch_pods(client: Client, namespace: &str) -> anyhow::Result<Vec<Pod>> {
    let pods = Api::<k8s_openapi::api::core::v1::Pod>::namespaced(client, namespace);
    let mut output = Vec::new();
    for p in pods.list(&ListParams::default()).await? {
        output.push(p.try_into()?);
    }

    Ok(output)
}

pub async fn fetch_deployments(client: Client) -> anyhow::Result<Vec<Deployments>> {
    let deployments = Api::<k8s_openapi::api::apps::v1::Deployment>::all(client);
    let mut output = Vec::new();
    for d in deployments.list(&ListParams::default()).await? {
        output.push(d.try_into()?);
    }

    Ok(output)
}

pub async fn fetch_statefulsets(client: Client) -> anyhow::Result<Vec<StatefulSet>> {
    let stateful_set = Api::<k8s_openapi::api::apps::v1::StatefulSet>::all(client);
    let mut output = Vec::new();

    for s in stateful_set.list(&ListParams::default()).await? {
        output.push(s.try_into()?);
    }

    Ok(output)
}

pub async fn fetch_daemonsets(client: Client) -> anyhow::Result<Vec<DaemonSet>> {
    let daemon_set = Api::<k8s_openapi::api::apps::v1::DaemonSet>::all(client);
    let mut output = Vec::new();

    for s in daemon_set.list(&ListParams::default()).await? {
        output.push(s.try_into()?);
    }

    Ok(output)
}

pub async fn fetch_cronjobs(client: Client) -> anyhow::Result<Vec<CronJob>> {
    let daemon_set = Api::<k8s_openapi::api::batch::v1::CronJob>::all(client);
    let mut output = Vec::new();

    for s in daemon_set.list(&ListParams::default()).await? {
        output.push(s.try_into()?);
    }

    Ok(output)
}
