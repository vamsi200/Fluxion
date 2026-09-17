#![allow(unused)]
use std::fmt;

use crate::activity::ResourceRef;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub enum KubectlResource {
    Pods,
    Pod,
    Deployments,
    Deployment,
    ReplicaSets,
    ReplicaSet,
    Services,
    Service,
    Nodes,
    Node,
    Events,
}

impl fmt::Display for KubectlResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Pods => "pods",
            Self::Pod => "pod",
            Self::Deployments => "deployments",
            Self::Deployment => "deployment",
            Self::ReplicaSets => "replicasets",
            Self::ReplicaSet => "replicaset",
            Self::Services => "services",
            Self::Service => "service",
            Self::Nodes => "nodes",
            Self::Node => "node",
            Self::Events => "events",
        };

        write!(f, "{value}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum KubectlVerb {
    Get,
    Describe,
    Logs,
    Apply,
    Delete,
    Patch,
}

impl fmt::Display for KubectlVerb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Get => "get",
            Self::Describe => "describe",
            Self::Logs => "logs",
            Self::Apply => "apply",
            Self::Delete => "delete",
            Self::Patch => "patch",
        };

        write!(f, "{value}")
    }
}

#[derive(Debug, Clone, Copy)]
pub enum OutputFormat {
    Wide,
    Yaml,
    Json,
    Name,
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Wide => "wide",
            Self::Yaml => "yaml",
            Self::Json => "json",
            Self::Name => "name",
        };

        write!(f, "{value}")
    }
}

#[derive(Debug, Clone)]
pub struct KubectlOptions {
    pub namespace: Option<String>,
    pub all_namespaces: bool,
    pub output: Option<OutputFormat>,
    pub watch: bool,
    pub container: Option<String>,
    pub previous: bool,
    pub tail: Option<i64>,
    pub follow: bool,
}

impl Default for KubectlOptions {
    fn default() -> Self {
        Self {
            namespace: None,
            all_namespaces: false,
            output: None,
            watch: false,
            container: None,
            previous: false,
            tail: None,
            follow: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KubectlCommand {
    pub id: Uuid,
    pub timestamp: DateTime<Utc>,

    pub verb: KubectlVerb,
    pub resource: KubectlResource,
    pub name: Option<String>,

    pub options: KubectlOptions,
}

impl KubectlCommand {
    pub fn render(&self) -> String {
        let mut args = vec![
            "kubectl".to_string(),
            self.verb.to_string(),
            self.resource.to_string(),
        ];

        if let Some(name) = &self.name {
            args.push(name.clone());
        }

        if let Some(namespace) = &self.options.namespace {
            args.push("-n".into());
            args.push(namespace.clone());
        }

        if self.options.all_namespaces {
            args.push("--all-namespaces".into());
        }

        if let Some(output) = self.options.output {
            args.push("-o".into());
            args.push(output.to_string());
        }

        if self.options.watch {
            args.push("--watch".into());
        }

        if let Some(container) = &self.options.container {
            args.push("-c".into());
            args.push(container.clone());
        }

        if self.options.previous {
            args.push("--previous".into());
        }

        if let Some(tail) = self.options.tail {
            args.push("--tail".into());
            args.push(tail.to_string());
        }

        if self.options.follow {
            args.push("--follow".into());
        }

        args.join(" ")
    }
}

#[derive(Debug, Clone)]
pub enum CommandStatus {
    Started,
    Completed { duration_ms: u64 },
    Failed { duration_ms: u64, error: String },
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct CommandRecord {
    pub id: Uuid,
    pub timestamp: DateTime<Utc>,

    pub command: KubectlCommand,
    pub rendered: String,

    pub status: CommandStatus,
    // Optional link to the user action that triggered this command.
    // pub parent_action_id: Option<Uuid>,
}
