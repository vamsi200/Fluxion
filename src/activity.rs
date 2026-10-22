#![allow(unused)]
use std::time::Duration;

use chrono::format::Numeric::Timestamp;
use chrono::{DateTime, Utc};
use futures::AsyncBufReadExt;
use futures::TryStreamExt;
use k8s_openapi::{NamespaceResourceScope, jiff};
use k8s_openapi::{serde, serde_json};
use kube::Client;
use kube::ResourceExt;
use kube::api::LogParams;
use rusqlite::ToSql;
use rusqlite::types::FromSql;
use rusqlite::types::ValueRef::Real;
use serde::Serialize;
use tokio::time::{Sleep, sleep};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Default, Hash)]
pub enum ResourceKind {
    #[default]
    All,
    Namespace,
    ReplicaSet,
    Pod,
    Node,
    Deployment,
    DaemonSet,
    StatefulSet,
    CronJob,
    Service,
    Ingress,
    NetworkPolicy,
    ConfigMap,
    Secret,
    ServiceAccount,
    PersistentVolume,
    PersistentVolumeClaim,
    StorageClass,
    Role,
    RoleBinding,
    ClusterRole,
    ClusterRoleBinding,
}

impl ToSql for ResourceKind {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(rusqlite::types::ToSqlOutput::Owned(
            rusqlite::types::Value::Text(format!("{self:?}")),
        ))
    }
}

impl FromSql for ResourceKind {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        let s = value.as_str()?;
        match s {
            "Namespace" => Ok(ResourceKind::Namespace),
            "ReplicaSet" => Ok(ResourceKind::ReplicaSet),
            "Pod" => Ok(ResourceKind::Pod),
            "Node" => Ok(ResourceKind::Node),
            "Deployment" => Ok(ResourceKind::Deployment),
            "DaemonSet" => Ok(ResourceKind::DaemonSet),
            "StatefulSet" => Ok(ResourceKind::StatefulSet),
            "CronJob" => Ok(ResourceKind::CronJob),
            "Service" => Ok(ResourceKind::Service),
            "Ingress" => Ok(ResourceKind::Ingress),
            "NetworkPolicy" => Ok(ResourceKind::NetworkPolicy),
            "ConfigMap" => Ok(ResourceKind::ConfigMap),
            "Secret" => Ok(ResourceKind::Secret),
            "ServiceAccount" => Ok(ResourceKind::ServiceAccount),
            "PersistentVolume" => Ok(ResourceKind::PersistentVolume),
            "PersistentVolumeClaim" => Ok(ResourceKind::PersistentVolumeClaim),
            "StorageClass" => Ok(ResourceKind::StorageClass),
            "Role" => Ok(ResourceKind::Role),
            "RoleBinding" => Ok(ResourceKind::RoleBinding),
            "ClusterRole" => Ok(ResourceKind::ClusterRole),
            "ClusterRoleBinding" => Ok(ResourceKind::ClusterRoleBinding),
            other => Err(rusqlite::types::FromSqlError::Other(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Unknown ResourceKind: {other}"),
                ),
            ))),
        }
    }
}

impl ResourceKind {
    pub fn label(&self) -> &'static str {
        match self {
            ResourceKind::All => "all",
            ResourceKind::Namespace => "ns",
            ResourceKind::ReplicaSet => "rs",
            ResourceKind::Pod => "pod",
            ResourceKind::Node => "node",
            ResourceKind::Deployment => "deploy",
            ResourceKind::DaemonSet => "ds",
            ResourceKind::StatefulSet => "sts",
            ResourceKind::CronJob => "cj",
            ResourceKind::Service => "svc",
            ResourceKind::Ingress => "ing",
            ResourceKind::NetworkPolicy => "netpol",
            ResourceKind::ConfigMap => "cm",
            ResourceKind::Secret => "secret",
            ResourceKind::ServiceAccount => "sa",
            ResourceKind::PersistentVolume => "pv",
            ResourceKind::PersistentVolumeClaim => "pvc",
            ResourceKind::StorageClass => "sc",
            ResourceKind::Role => "role",
            ResourceKind::RoleBinding => "rolebinding",
            ResourceKind::ClusterRole => "clusterrole",
            ResourceKind::ClusterRoleBinding => "clusterrolebinding",
        }
    }

    pub fn is_cluster_scoped(&self) -> bool {
        matches!(
            self,
            ResourceKind::Namespace
                | ResourceKind::Node
                | ResourceKind::PersistentVolume
                | ResourceKind::StorageClass
                | ResourceKind::ClusterRole
                | ResourceKind::ClusterRoleBinding
        )
    }

    pub fn all_resource_kinds() -> Vec<ResourceKind> {
        vec![
            ResourceKind::Namespace,
            ResourceKind::ReplicaSet,
            ResourceKind::Pod,
            ResourceKind::Node,
            ResourceKind::Deployment,
            ResourceKind::DaemonSet,
            ResourceKind::StatefulSet,
            ResourceKind::CronJob,
            ResourceKind::Service,
            ResourceKind::Ingress,
            ResourceKind::NetworkPolicy,
            ResourceKind::ConfigMap,
            ResourceKind::Secret,
            ResourceKind::ServiceAccount,
            ResourceKind::PersistentVolume,
            ResourceKind::PersistentVolumeClaim,
            ResourceKind::StorageClass,
            ResourceKind::Role,
            ResourceKind::RoleBinding,
            ResourceKind::ClusterRole,
            ResourceKind::ClusterRoleBinding,
        ]
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ResourceKind::All => "All",
            ResourceKind::Namespace => "Namespace",
            ResourceKind::ReplicaSet => "ReplicaSet",
            ResourceKind::Pod => "Pod",
            ResourceKind::Node => "Node",
            ResourceKind::Deployment => "Deployment",
            ResourceKind::DaemonSet => "DaemonSet",
            ResourceKind::StatefulSet => "StatefulSet",
            ResourceKind::CronJob => "CronJob",
            ResourceKind::Service => "Service",
            ResourceKind::Ingress => "Ingress",
            ResourceKind::NetworkPolicy => "NetworkPolicy",
            ResourceKind::ConfigMap => "ConfigMap",
            ResourceKind::Secret => "Secret",
            ResourceKind::ServiceAccount => "ServiceAccount",
            ResourceKind::PersistentVolume => "PersistentVolume",
            ResourceKind::PersistentVolumeClaim => "PersistentVolumeClaim",
            ResourceKind::StorageClass => "StorageClass",
            ResourceKind::Role => "Role",
            ResourceKind::RoleBinding => "RoleBinding",
            ResourceKind::ClusterRole => "ClusterRole",
            ResourceKind::ClusterRoleBinding => "ClusterRoleBinding",
        }
    }
}

// This is supposed to answer who the hell did it,
// TODO: add ClusterID as well
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResourceRef {
    pub kind: ResourceKind,
    pub namespace: Option<String>,
    pub name: String,
    pub uid: String,
    pub resource_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    Unknown,
}

impl AsRef<str> for Severity {
    fn as_ref(&self) -> &str {
        match self {
            Severity::Trace => "Trace",
            Severity::Debug => "Debug",
            Severity::Info => "Info",
            Severity::Warn => "Warn",
            Severity::Error => "Error",
            Severity::Fatal => "Fatal",
            Severity::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActivityAction {
    Create,
    Delete,
    Change,
    Update,
    Restart,
}

#[derive(Debug, Clone)]
pub struct ActivityChange {
    pub field: String,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivitySource {
    Log,             // From Containers StdOut/StdErr
    KubernetesEvent, // From KubernetesEvents
    Derived,         // From Fluxion own observations
    Audit,           // From Kubernetes Audits
}

impl AsRef<str> for ActivitySource {
    fn as_ref(&self) -> &str {
        match self {
            ActivitySource::Log => "Log",
            ActivitySource::KubernetesEvent => "KubernetesEvent",
            ActivitySource::Derived => "Derived",
            ActivitySource::Audit => "Audit",
        }
    }
}

// This is supposed to answer what the hell happened - OperationsLog (normalized from both raw_logs
// and KubernetesEvent)
#[derive(Debug, Clone)]
pub struct ActivityEntry {
    pub id: Uuid,
    pub timestamp: DateTime<Utc>,

    pub source: ActivitySource,
    pub action: Option<ActivityAction>,
    pub change: Option<ActivityChange>,
    pub severity: Severity,

    pub resource: ResourceRef,
    pub container: Option<String>,

    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventType {
    Normal,
    Warning,
}

// Events Tab
#[derive(Debug, Clone)]
pub struct KubernetesEvent {
    pub timestamp: DateTime<Utc>,

    pub resource: ResourceRef,

    pub event_type: EventType,
    pub reason: String,
    pub message: String,

    pub involved_object: ResourceRef,

    pub count: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct LogSource {
    pub resource: ResourceRef,
    pub container: String,
    pub container_id: Option<String>,
}

// Logs Tab
#[derive(Debug, Clone)]
pub struct RawLog {
    pub timestamp: DateTime<Utc>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct RawLogEntry {
    pub source: LogSource,
    pub timestamp: DateTime<Utc>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ParsedMessage {
    pub app_timestamp: Option<DateTime<Utc>>,
    pub severity: Option<Severity>,
    pub message: String,
}

pub trait LogParse: Send + Sync {
    fn parse(&self, message: &str) -> Option<ParsedMessage>;
}

pub struct LogfmtParser;

impl LogParse for LogfmtParser {
    fn parse(&self, message: &str) -> Option<ParsedMessage> {
        todo!()
    }
}

pub struct JsonLogParser;

impl LogParse for JsonLogParser {
    fn parse(&self, message: &str) -> Option<ParsedMessage> {
        todo!()
    }
}

fn parse_ts(line: &str) -> Option<DateTime<Utc>> {
    let ts_str = line.split_whitespace().next()?;
    DateTime::parse_from_rfc3339(ts_str)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn detect_severity(message: &str) -> Severity {
    let text = message.to_ascii_lowercase();

    if text.contains("fatal") || text.contains("panic") {
        Severity::Fatal
    } else if text.contains("error") {
        Severity::Error
    } else if text.contains("warn") {
        Severity::Warn
    } else {
        Severity::Unknown
    }
}

pub async fn fetch_all_logs<K>(
    client: Client,
    resource: &ResourceRef,
    log_params: &LogParams,
) -> anyhow::Result<(Option<DateTime<Utc>>, Vec<RawLog>)>
where
    K: kube::Resource<Scope = NamespaceResourceScope, DynamicType = ()>
        + kube::api::Log
        + Clone
        + serde::de::DeserializeOwned
        + std::fmt::Debug,
{
    let mut raw_logs: Vec<RawLog> = Vec::new();
    let Some(namespace) = &resource.namespace else {
        return anyhow::bail!("invalid namespace or not found");
    };

    let api = kube::Api::<K>::namespaced(client, namespace);
    let logs = api.logs(&resource.name, log_params).await?;
    let lines: Vec<String> = logs.lines().map(String::from).collect();
    let last_ts = lines.last().and_then(|last| parse_ts(last));

    lines.iter().for_each(|x| {
        raw_logs.push(RawLog {
            timestamp: parse_ts(x).unwrap_or_default(), // timestamp is guaranteed by log_params
            message: x.clone(),
        });
    });

    Ok((last_ts, raw_logs))
}

pub async fn fetch_logs_since<K>(
    client: Client,
    resource: &ResourceRef,
    log_params: &LogParams,
) -> anyhow::Result<Vec<RawLog>>
where
    K: kube::Resource<Scope = NamespaceResourceScope, DynamicType = ()>
        + kube::api::Log
        + Clone
        + serde::de::DeserializeOwned
        + std::fmt::Debug,
{
    let Some(namespace) = &resource.namespace else {
        return anyhow::bail!("invalid namespace or not found");
    };

    let api = kube::Api::<K>::namespaced(client, namespace);
    let logs = api.logs(&resource.name, log_params).await?;
    let mut raw_logs = Vec::new();

    logs.lines().for_each(|x| {
        raw_logs.push(RawLog {
            timestamp: parse_ts(x).unwrap_or_default(),
            message: x.to_owned(),
        });
    });

    Ok(raw_logs)
}

pub async fn fetch_logs(
    client: Client,
    resource: &ResourceRef,
    log_send_channel: &tokio::sync::mpsc::Sender<Vec<RawLog>>,
) -> anyhow::Result<()> {
    let mut log_params = LogParams {
        timestamps: true,
        ..Default::default()
    };

    let (last_ts, raw_logs) = match resource.kind {
        ResourceKind::Pod => {
            fetch_all_logs::<k8s_openapi::api::core::v1::Pod>(client.clone(), resource, &log_params)
                .await?
        }
        _ => return Ok(()),
    };

    log_send_channel.send(raw_logs).await?;

    let mut last_ts = match last_ts {
        Some(ts) => ts,
        None => return Ok(()),
    };

    let timestamp = jiff::Timestamp::from_second(last_ts.timestamp())?;
    log_params.since_time = Some(timestamp);

    loop {
        tokio::select! {
            _ = log_send_channel.closed() => break Ok(()),
            _ =  tokio::time::sleep(Duration::from_secs(5)) => {
                let new_logs = fetch_logs_since::<k8s_openapi::api::core::v1::Pod>(
                    client.clone(),
                    resource,
                    &log_params,
                ).await?;

                if let Some(last_line) = new_logs.last() {
                    last_ts = last_line.timestamp;
                }

                if log_send_channel.send(new_logs).await.is_err() {
                    break Ok(());
                }

            }
        }
        println!("sleeping 5secs...");
    }
}

// This would be in Operations Log Tab
//TODO: need to use diff parser types to extract timestamp and message
pub fn process_logs(
    logs: Vec<RawLog>,
    resource: &ResourceRef,
    container: Option<String>,
) -> anyhow::Result<ActivityEntry> {
    todo!()
}
