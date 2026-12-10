#![allow(unused)]
use std::time::Duration;
use std::time::Instant;

use chrono::{DateTime, Utc};
use futures::AsyncBufReadExt;
use futures::StreamExt;
use futures::TryStreamExt;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::{NamespaceResourceScope, jiff};
use k8s_openapi::{serde, serde_json};
use kube::Client;
use kube::ResourceExt;
use kube::api::ListParams;
use kube::api::LogParams;
use rusqlite::ToSql;
use rusqlite::types::FromSql;
use rusqlite::types::ValueRef::Real;
use serde::Deserialize;
use serde::Serialize;
use tokio::time::{Sleep, sleep};
use uuid::Uuid;

use crate::LOG_BATCH_SIZE;
use crate::LOG_FLUSH_INTERVAL;
use crate::MAX_LOGS_PER_PAGE;
use crate::cluster::init::CapturedLogBatch;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default, Hash)]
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
    Job,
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
            "All" => Ok(ResourceKind::All),
            "Namespace" => Ok(ResourceKind::Namespace),
            "ReplicaSet" => Ok(ResourceKind::ReplicaSet),
            "Pod" => Ok(ResourceKind::Pod),
            "Node" => Ok(ResourceKind::Node),
            "Deployment" => Ok(ResourceKind::Deployment),
            "DaemonSet" => Ok(ResourceKind::DaemonSet),
            "StatefulSet" => Ok(ResourceKind::StatefulSet),
            "CronJob" => Ok(ResourceKind::CronJob),
            "Job" => Ok(ResourceKind::Job),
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
            ResourceKind::Job => "job",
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
            ResourceKind::Job,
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
            ResourceKind::Job => "Job",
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawLog {
    pub timestamp: i64,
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

fn severity_from_name(value: &str) -> Option<Severity> {
    Some(match value.to_ascii_lowercase().as_str() {
        "trace" => Severity::Trace,
        "debug" => Severity::Debug,
        "info" | "information" => Severity::Info,
        "warn" | "warning" => Severity::Warn,
        "error" => Severity::Error,
        "fatal" | "panic" | "critical" => Severity::Fatal,
        _ => return None,
    })
}

fn application_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

// Parse key=value pairs, including quoted values and common escapes. Reject
// malformed input instead of treating a partial parse as structured data.
fn logfmt_fields(input: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let mut chars = input.chars().peekable();
    let mut fields = std::collections::BTreeMap::new();

    while chars.peek().is_some() {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }

        if chars.peek().is_none() {
            break;
        }
        let mut key = String::new();
        while chars
            .peek()
            .is_some_and(|c| !c.is_whitespace() && *c != '=')
        {
            key.push(chars.next()?);
        }

        if key.is_empty() || chars.next() != Some('=') {
            return None;
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => match chars.next()? {
                        'n' => value.push('\n'),
                        'r' => value.push('\r'),
                        't' => value.push('\t'),
                        '"' => value.push('"'),
                        '\\' => value.push('\\'),
                        _ => return None,
                    },
                    c => value.push(c),
                }
            }
            if chars.peek().is_some_and(|c| !c.is_whitespace()) {
                return None;
            }
        } else {
            while chars.peek().is_some_and(|c| !c.is_whitespace()) {
                value.push(chars.next()?);
            }
        }
        fields.insert(key, value);
    }
    (!fields.is_empty()).then_some(fields)
}

impl LogParse for LogfmtParser {
    fn parse(&self, message: &str) -> Option<ParsedMessage> {
        let fields = logfmt_fields(message)?;
        let lookup = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| fields.get(*key).map(String::as_str))
        };

        Some(ParsedMessage {
            app_timestamp: lookup(&["timestamp", "time", "ts", "@timestamp"])
                .and_then(application_time),
            severity: lookup(&["level", "severity", "log.level", "lvl"])
                .and_then(severity_from_name),
            message: lookup(&["message", "msg"]).unwrap_or(message).to_owned(),
        })
    }
}

pub struct JsonLogParser;

impl LogParse for JsonLogParser {
    fn parse(&self, message: &str) -> Option<ParsedMessage> {
        let value: serde_json::Value = serde_json::from_str(message).ok()?;
        let fields = value.as_object()?;
        let lookup = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| fields.get(*key).and_then(|v| v.as_str()))
        };

        Some(ParsedMessage {
            app_timestamp: lookup(&["timestamp", "time", "ts", "@timestamp"])
                .and_then(application_time),
            severity: lookup(&["level", "severity", "log.level", "lvl"])
                .and_then(severity_from_name),
            message: lookup(&["message", "msg"]).unwrap_or(message).to_owned(),
        })
    }
}

pub fn parse_application_log(message: &str) -> ParsedMessage {
    JsonLogParser
        .parse(message)
        .or_else(|| LogfmtParser.parse(message))
        .unwrap_or_else(|| {
            let severity = message.split_whitespace().take(4).find_map(|word| {
                severity_from_name(word.trim_matches(|c| matches!(c, '[' | ']' | ':' | ',' | '"')))
            });
            ParsedMessage {
                app_timestamp: None,
                severity,
                message: message.to_owned(),
            }
        })
}

fn parse_ts(line: &str) -> Option<i64> {
    let ts_str = line.split_whitespace().next()?;
    DateTime::parse_from_rfc3339(ts_str)
        .ok()
        .map(|dt| dt.with_timezone(&Utc).timestamp_millis())
}

pub async fn fetch_all_logs<K>(
    client: Client,
    resource: &ResourceRef,
    log_params: &LogParams,
) -> anyhow::Result<(Option<i64>, Vec<RawLog>)>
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
            timestamp: parse_ts(x).unwrap_or_default(), // timestamp is guaranteed by log_params
            message: x.to_owned(),
        });
    });

    Ok(raw_logs)
}

pub async fn fetch_logs(
    client: Client,
    resource: &ResourceRef,
    timestamp: Option<Timestamp>,
    log_send_channel: &tokio::sync::mpsc::Sender<Vec<RawLog>>,
) -> anyhow::Result<Timestamp> {
    let mut log_params = LogParams {
        timestamps: true,
        ..Default::default()
    };

    let (last_ts, mut raw_logs) = match timestamp {
        None => {
            let (last_ts, mut logs) = match resource.kind {
                ResourceKind::Pod => {
                    fetch_all_logs::<k8s_openapi::api::core::v1::Pod>(
                        client.clone(),
                        resource,
                        &log_params,
                    )
                    .await?
                }
                _ => anyhow::bail!("Unsupported resource kind: {}", resource.kind.as_str()),
            };

            if logs.len() > MAX_LOGS_PER_PAGE {
                logs.drain(..logs.len() - MAX_LOGS_PER_PAGE);
            }

            (last_ts, logs)
        }

        Some(ts) => {
            log_params.since_time = Some(ts);

            let logs = fetch_logs_since::<k8s_openapi::api::core::v1::Pod>(
                client.clone(),
                resource,
                &log_params,
            )
            .await?;

            let last_ts = logs.last().map(|line| line.timestamp);

            (last_ts, logs)
        }
    };

    let last_ts = raw_logs.last().map(|line| line.timestamp).or(last_ts);
    log_send_channel.send(raw_logs).await?;

    Ok(match last_ts {
        Some(ts) => Timestamp::from_millisecond(ts)?,
        None => timestamp.unwrap_or_else(Timestamp::now),
    })
}

fn parse_raw_log(log: String) -> RawLog {
    RawLog {
        timestamp: parse_ts(&log).unwrap_or_default(), // timestamp is guaranteed by log_params
        message: log,
    }
}

// Normalize a batch without dropping entries.
// The raw log is retained separately by the caller. Kubernetes observation
// time takes precedence over an application-supplied timestamp.
pub fn process_logs(
    logs: Vec<RawLog>,
    resource: &ResourceRef,
    container: Option<String>,
) -> anyhow::Result<Vec<ActivityEntry>> {
    logs.into_iter()
        .enumerate()
        .map(|(index, log)| {
            let (prefix_time, body) = log
                .message
                .split_once(' ')
                .and_then(|(prefix, body)| application_time(prefix).map(|time| (Some(time), body)))
                .unwrap_or((None, log.message.as_str()));

            let parsed = parse_application_log(body);
            let timestamp = prefix_time
                .or_else(|| {
                    (log.timestamp != 0)
                        .then(|| DateTime::<Utc>::from_timestamp_millis(log.timestamp))
                        .flatten()
                })
                .or(parsed.app_timestamp)
                .ok_or_else(|| anyhow::anyhow!("Log entry {index} has no valid timestamp"))?;

            Ok(ActivityEntry {
                id: Uuid::new_v4(),
                timestamp,
                source: ActivitySource::Log,
                action: None,
                change: None,
                severity: parsed.severity.unwrap_or(Severity::Unknown),
                resource: resource.clone(),
                container: container.clone(),
                message: parsed.message,
            })
        })
        .collect()
}

pub struct HistoryPolicy {
    pub resource_retention_days: u32,
    pub activity_retention_days: u32,
    pub raw_log_retention_days: u32,

    pub max_disk_bytes: u64,
    pub max_raw_log_bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureTarget {
    Resource(ResourceRef),
    Namespace {
        cluster_id: i64,
        namespace: String,
    },
    LabelSelector {
        cluster_id: i64,
        namespace: Option<String>,
        selector: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContainerTarget {
    pub cluster_id: i64,
    pub namespace: String,
    pub pod_uid: String,
    pub pod_name: String,
    pub container_name: String,
    pub container_id: Option<String>,
}

impl ToSql for ContainerTarget {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        let encoded = serde_json::to_string(self)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        Ok(rusqlite::types::ToSqlOutput::Owned(
            rusqlite::types::Value::Text(encoded),
        ))
    }
}

impl FromSql for ContainerTarget {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?)
            .map_err(|error| rusqlite::types::FromSqlError::Other(Box::new(error)))
    }
}

fn collect_pod_containers(
    pod: k8s_openapi::api::core::v1::Pod,
    cluster_id: i64,
    targets: &mut Vec<ContainerTarget>,
) {
    let Some(uid) = pod.metadata.uid.as_ref() else {
        return;
    };
    let Some(name) = pod.metadata.name.as_ref() else {
        return;
    };
    let Some(namespace) = pod.metadata.namespace.as_ref() else {
        return;
    };
    let Some(spec) = pod.spec.as_ref() else {
        return;
    };

    for container in &spec.containers {
        let container_id = pod
            .status
            .as_ref()
            .and_then(|status| status.container_statuses.as_ref())
            .and_then(|statuses| statuses.iter().find(|s| s.name == container.name))
            .and_then(|s| s.container_id.clone());

        targets.push(ContainerTarget {
            cluster_id,
            namespace: namespace.clone(),
            pod_uid: uid.clone(),
            pod_name: name.clone(),
            container_name: container.name.clone(),
            container_id,
        });
    }
}

async fn collect_owned_pods(
    client: &Client,
    namespace: &str,
    owner_uid: &str,
    owner_kind: &str,
    cluster_id: i64,
    targets: &mut Vec<ContainerTarget>,
) -> anyhow::Result<()> {
    let pods: kube::Api<k8s_openapi::api::core::v1::Pod> =
        kube::Api::namespaced(client.clone(), namespace);

    let pod_list = pods.list(&ListParams::default()).await?;

    for pod in pod_list.items {
        let owned = pod
            .metadata
            .owner_references
            .as_ref()
            .is_some_and(|owners| {
                owners.iter().any(|owner| {
                    owner.uid == owner_uid
                        && owner.kind == owner_kind
                        && owner.controller.unwrap_or(false)
                })
            });

        if owned {
            collect_pod_containers(pod, cluster_id, targets);
        }
    }

    Ok(())
}

pub async fn resolve_capture_targets(
    client: &Client,
    target: &CaptureTarget,
    cluster_id: i64,
) -> anyhow::Result<Vec<ContainerTarget>> {
    let requested_cluster = cluster_id;
    let mut container_targets: Vec<ContainerTarget> = vec![];

    match target {
        CaptureTarget::Resource(resource) => {
            // Pod -> containers
            // Deployment -> ReplicaSets -> Pods
            // Service -> selected Pods

            match resource.kind {
                ResourceKind::Pod => {
                    let namespace = resource
                        .namespace
                        .as_deref()
                        .filter(|ns| !ns.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("Missing resource namespace"))?;

                    let api = kube::Api::<k8s_openapi::api::core::v1::Pod>::namespaced(
                        client.clone(),
                        namespace,
                    );

                    let pod = api.get(&resource.name).await?;
                    anyhow::ensure!(
                        pod.metadata.uid.as_deref() == Some(resource.uid.as_str()),
                        "Pod was replaced"
                    );

                    if let Some(spec) = pod.spec {
                        for container in spec.containers {
                            let container_id = pod
                                .status
                                .as_ref()
                                .and_then(|status| status.container_statuses.as_ref())
                                .and_then(|statuses| {
                                    statuses.iter().find(|s| s.name == container.name)
                                })
                                .and_then(|s| s.container_id.clone());

                            container_targets.push(ContainerTarget {
                                cluster_id,
                                namespace: namespace.to_owned(),
                                pod_uid: resource.uid.clone(),
                                pod_name: resource.name.clone(),
                                container_name: container.name,
                                container_id,
                            });
                        }
                    }
                }

                ResourceKind::Deployment => {
                    let namespace = resource
                        .namespace
                        .as_deref()
                        .filter(|ns| !ns.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("Missing resource namespace"))?;
                    let api = kube::Api::<k8s_openapi::api::apps::v1::Deployment>::namespaced(
                        client.clone(),
                        namespace,
                    );

                    let deployments: kube::Api<k8s_openapi::api::apps::v1::Deployment> =
                        kube::Api::namespaced(client.clone(), namespace);
                    let replicasets: kube::Api<k8s_openapi::api::apps::v1::ReplicaSet> =
                        kube::Api::namespaced(client.clone(), namespace);
                    let pods: kube::Api<k8s_openapi::api::core::v1::Pod> =
                        kube::Api::namespaced(client.clone(), namespace);

                    let deployment = api.get(&resource.name).await?;
                    let deployment_uid = deployment.metadata.uid.as_deref();

                    anyhow::ensure!(
                        deployment_uid == Some(resource.uid.as_str()),
                        "Deployment was replaced"
                    );

                    let replica_set_list = replicasets.list(&ListParams::default()).await?;

                    let owned_rs_uids: std::collections::HashSet<String> = replica_set_list
                        .items
                        .iter()
                        .filter(|rs| {
                            rs.metadata.owner_references.as_ref().is_some_and(|owners| {
                                owners.iter().any(|owner| {
                                    owner.kind == "Deployment"
                                        && Some(owner.uid.as_str()) == deployment_uid
                                })
                            })
                        })
                        .filter_map(|rs| rs.metadata.uid.clone())
                        .collect();

                    let pod_list = pods.list(&ListParams::default()).await?;

                    for pod in pod_list.items {
                        let is_deployment =
                            pod.metadata
                                .owner_references
                                .as_ref()
                                .is_some_and(|owners| {
                                    owners.iter().any(|owner| {
                                        owner.kind == "ReplicaSet"
                                            && owned_rs_uids.contains(&owner.uid)
                                    })
                                });

                        if !is_deployment {
                            continue;
                        }

                        let Some(pod_uid) = pod.metadata.uid.clone() else {
                            continue;
                        };

                        let Some(pod_name) = pod.metadata.name.clone() else {
                            continue;
                        };

                        let Some(spec) = pod.spec else {
                            continue;
                        };

                        for container in spec.containers {
                            let container_id = pod
                                .status
                                .as_ref()
                                .and_then(|status| status.container_statuses.as_ref())
                                .and_then(|statuses| {
                                    statuses.iter().find(|s| s.name == container.name)
                                })
                                .and_then(|s| s.container_id.clone());

                            container_targets.push(ContainerTarget {
                                cluster_id,
                                namespace: namespace.to_owned(),
                                pod_uid: pod_uid.clone(),
                                pod_name: pod_name.clone(),
                                container_name: container.name,
                                container_id,
                            });
                        }
                    }
                }

                ResourceKind::Service => {
                    let namespace = resource
                        .namespace
                        .as_deref()
                        .filter(|ns| !ns.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("Missing resource namespace"))?;

                    let services: kube::Api<k8s_openapi::api::core::v1::Service> =
                        kube::Api::namespaced(client.clone(), namespace);

                    let pods: kube::Api<k8s_openapi::api::core::v1::Pod> =
                        kube::Api::namespaced(client.clone(), namespace);

                    let service = services.get(&resource.name).await?;
                    anyhow::ensure!(
                        service.metadata.uid.as_deref() == Some(resource.uid.as_str()),
                        "Service was replaced"
                    );

                    if let Some(selector) = service
                        .spec
                        .as_ref()
                        .and_then(|spec| spec.selector.as_ref())
                        .filter(|selector| !selector.is_empty())
                    {
                        let selector_string = selector
                            .iter()
                            .map(|(key, value)| format!("{key}={value}"))
                            .collect::<Vec<_>>()
                            .join(",");

                        let pod_list = pods
                            .list(&ListParams::default().labels(&selector_string))
                            .await?;

                        for pod in pod_list.items {
                            let Some(pod_uid) = pod.metadata.uid else {
                                continue;
                            };

                            let Some(pod_name) = pod.metadata.name else {
                                continue;
                            };

                            let Some(spec) = pod.spec else {
                                continue;
                            };

                            for container in spec.containers {
                                let container_id = pod
                                    .status
                                    .as_ref()
                                    .and_then(|status| status.container_statuses.as_ref())
                                    .and_then(|statuses| {
                                        statuses.iter().find(|s| s.name == container.name)
                                    })
                                    .and_then(|s| s.container_id.clone());

                                container_targets.push(ContainerTarget {
                                    cluster_id,
                                    namespace: namespace.to_owned(),
                                    pod_uid: pod_uid.clone(),
                                    pod_name: pod_name.clone(),
                                    container_name: container.name,
                                    container_id,
                                });
                            }
                        }
                    }
                }

                ResourceKind::ReplicaSet
                | ResourceKind::StatefulSet
                | ResourceKind::DaemonSet
                | ResourceKind::Job => {
                    let namespace = resource
                        .namespace
                        .as_deref()
                        .filter(|ns| !ns.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("Missing resource namespace"))?;

                    let kind = match resource.kind {
                        ResourceKind::ReplicaSet => "ReplicaSet",
                        ResourceKind::StatefulSet => "StatefulSet",
                        ResourceKind::DaemonSet => "DaemonSet",
                        ResourceKind::Job => "Job",
                        _ => unreachable!(),
                    };

                    collect_owned_pods(
                        client,
                        namespace,
                        &resource.uid,
                        kind,
                        cluster_id,
                        &mut container_targets,
                    )
                    .await?;
                }

                ResourceKind::CronJob => {
                    use k8s_openapi::api::batch::v1::Job;

                    let namespace = resource
                        .namespace
                        .as_deref()
                        .filter(|ns| !ns.is_empty())
                        .ok_or_else(|| anyhow::anyhow!("Missing resource namespace"))?;

                    let jobs: kube::Api<Job> = kube::Api::namespaced(client.clone(), namespace);

                    let job_list = jobs.list(&ListParams::default()).await?;

                    for job in job_list.items {
                        let belongs_to_cronjob = job
                            .metadata
                            .owner_references
                            .as_ref()
                            .is_some_and(|owners| {
                                owners.iter().any(|owner| {
                                    owner.kind == "CronJob"
                                        && owner.uid == resource.uid
                                        && owner.controller.unwrap_or(false)
                                })
                            });

                        if !belongs_to_cronjob {
                            continue;
                        }

                        let Some(job_uid) = job.metadata.uid else {
                            continue;
                        };

                        collect_owned_pods(
                            client,
                            namespace,
                            &job_uid,
                            "Job",
                            cluster_id,
                            &mut container_targets,
                        )
                        .await?;
                    }
                }

                _ => anyhow::bail!(
                    "Resource kind {} cannot resolve container logs",
                    resource.kind.as_str()
                ),
            }
        }

        CaptureTarget::Namespace {
            cluster_id,
            namespace,
        } => {
            anyhow::ensure!(
                *cluster_id == requested_cluster,
                "Capture target belongs to another cluster"
            );
            let api: kube::Api<k8s_openapi::api::core::v1::Pod> =
                kube::Api::namespaced(client.clone(), namespace);

            let pods = api.list(&ListParams::default()).await?;

            for pod in pods.items {
                collect_pod_containers(pod, *cluster_id, &mut container_targets);
            }
        }

        CaptureTarget::LabelSelector {
            cluster_id,
            namespace,
            selector,
        } => {
            anyhow::ensure!(
                *cluster_id == requested_cluster,
                "Capture target belongs to another cluster"
            );
            anyhow::ensure!(!selector.trim().is_empty(), "Empty capture selector");
            let api: kube::Api<k8s_openapi::api::core::v1::Pod> = match namespace {
                Some(ns) => kube::Api::namespaced(client.clone(), ns),
                None => kube::Api::all(client.clone()),
            };

            let pods = api.list(&ListParams::default().labels(selector)).await?;

            for pod in pods.items {
                collect_pod_containers(pod, *cluster_id, &mut container_targets);
            }
        }
    };

    Ok(container_targets)
}

// capture logs and write to db
pub async fn capture_container_logs(
    client: &Client,
    target: &ContainerTarget,
    channel: &tokio::sync::mpsc::Sender<CapturedLogBatch>,
) -> anyhow::Result<()> {
    let pods: kube::api::Api<k8s_openapi::api::core::v1::Pod> =
        kube::api::Api::namespaced(client.clone(), &target.namespace);

    let mut last_timestamp = None;
    let mut logs = Vec::new();

    let mut flush_interval = tokio::time::interval(Duration::from_secs(2));
    flush_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let params = LogParams {
        follow: true,
        timestamps: true,
        container: Some(target.container_name.clone()),
        since_time: last_timestamp.clone(),
        ..Default::default()
    };

    let stream = pods.log_stream(&target.pod_name, &params).await?;
    let mut lines = stream.lines();
    let mut now = Instant::now();

    loop {
        tokio::select! {
            result = lines.next() => {
                match result {
                    Some(Ok(line)) => {
                        let raw_log = parse_raw_log(line);

                        last_timestamp = Some(
                            Timestamp::from_millisecond(
                                raw_log.timestamp
                            ).unwrap_or_default()
                        );

                        logs.push(raw_log);

                        if logs.len() >= LOG_BATCH_SIZE || now.elapsed() >=  LOG_FLUSH_INTERVAL{
                            channel.send(CapturedLogBatch {
                                logs: std::mem::take(&mut logs),
                                target: target.to_owned()
                            }).await?;
                        }

                        now = Instant::now();
                    }

                    Some(Err(err)) => {
                        log::warn!("Log stream error: {err}");
                        break;
                    }

                    None => break,
                }
            }

            _ = flush_interval.tick() => {
                if !logs.is_empty() {
                     channel.send(CapturedLogBatch {
                        logs: std::mem::take(&mut logs),
                        target: target.to_owned()
                    }).await?;
                }
            }
        }
    }

    if !logs.is_empty() {
        channel
            .send(CapturedLogBatch {
                logs: std::mem::take(&mut logs),
                target: target.to_owned(),
            })
            .await?;
    }

    Ok(())
}
