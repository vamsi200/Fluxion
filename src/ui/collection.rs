use crate::{
    activity::{ResourceKind as Kind, ResourceRef},
    app::{query::ResourceSort, state::ObjectType},
    ui::{
        OvTheme, View, ViewState,
        cmd_palette::SearchItem,
        inspection::{InspectorObject, RelatedObject},
        namespaces::Health,
        overview::Overview,
    },
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Stroke,
    Ui, Vec2,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{OwnerReference, Time};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

pub const KINDS: [Kind; 22] = [
    Kind::Pod,
    Kind::Deployment,
    Kind::StatefulSet,
    Kind::DaemonSet,
    Kind::CronJob,
    Kind::Node,
    Kind::Namespace,
    Kind::Job,
    Kind::ReplicaSet,
    Kind::Service,
    Kind::Ingress,
    Kind::NetworkPolicy,
    Kind::ConfigMap,
    Kind::Secret,
    Kind::PersistentVolumeClaim,
    Kind::PersistentVolume,
    Kind::StorageClass,
    Kind::ServiceAccount,
    Kind::Role,
    Kind::RoleBinding,
    Kind::ClusterRole,
    Kind::ClusterRoleBinding,
];

pub fn view_kind(view: View) -> Option<Kind> {
    match view {
        View::Overview => None,
        View::Jobs => Some(Kind::Job),
        View::ReplicaSets => Some(Kind::ReplicaSet),
        View::Services => Some(Kind::Service),
        View::Ingresses => Some(Kind::Ingress),
        View::NetworkPolicies => Some(Kind::NetworkPolicy),
        View::ConfigMaps => Some(Kind::ConfigMap),
        View::Secrets => Some(Kind::Secret),
        View::PersistentVolumeClaims => Some(Kind::PersistentVolumeClaim),
        View::Pods => Some(Kind::Pod),
        View::Deployments => Some(Kind::Deployment),
        View::StatefulSets => Some(Kind::StatefulSet),
        View::DaemonSets => Some(Kind::DaemonSet),
        View::ServiceAccounts => Some(Kind::ServiceAccount),
        View::PersistentVolumes => Some(Kind::PersistentVolume),
        View::StorageClasses => Some(Kind::StorageClass),
        View::Roles => Some(Kind::Role),
        View::RoleBindings => Some(Kind::RoleBinding),
        View::ClusterRoles => Some(Kind::ClusterRole),
        View::ClusterRoleBindings => Some(Kind::ClusterRoleBinding),
        View::CronJobs => Some(Kind::CronJob),
        View::Nodes => Some(Kind::Node),
        View::Namespaces => Some(Kind::Namespace),
    }
}

pub fn kind_view(kind: &Kind) -> View {
    match kind {
        Kind::Pod => View::Pods,
        Kind::Deployment => View::Deployments,
        Kind::StatefulSet => View::StatefulSets,
        Kind::DaemonSet => View::DaemonSets,
        Kind::CronJob => View::CronJobs,
        Kind::Node => View::Nodes,
        Kind::Namespace => View::Namespaces,
        Kind::Job => View::Jobs,
        Kind::ReplicaSet => View::ReplicaSets,
        Kind::Service => View::Services,
        Kind::Ingress => View::Ingresses,
        Kind::NetworkPolicy => View::NetworkPolicies,
        Kind::ConfigMap => View::ConfigMaps,
        Kind::Secret => View::Secrets,
        Kind::PersistentVolumeClaim => View::PersistentVolumeClaims,
        Kind::ServiceAccount => View::ServiceAccounts,
        Kind::PersistentVolume => View::PersistentVolumes,
        Kind::StorageClass => View::StorageClasses,
        Kind::Role => View::Roles,
        Kind::RoleBinding => View::RoleBindings,
        Kind::ClusterRole => View::ClusterRoles,
        Kind::ClusterRoleBinding => View::ClusterRoleBindings,
        Kind::All => View::Overview,
    }
}

pub fn kind_label(kind: &Kind) -> &'static str {
    match kind {
        Kind::Pod => "Pods",
        Kind::Deployment => "Deployments",
        Kind::StatefulSet => "StatefulSets",
        Kind::DaemonSet => "DaemonSets",
        Kind::CronJob => "CronJobs",
        Kind::Node => "Nodes",
        Kind::Namespace => "Namespaces",
        Kind::Job => "Jobs",
        Kind::ReplicaSet => "ReplicaSets",
        Kind::Service => "Services",
        Kind::Ingress => "Ingresses",
        Kind::NetworkPolicy => "NetworkPolicies",
        Kind::ConfigMap => "ConfigMaps",
        Kind::Secret => "Secrets",
        Kind::PersistentVolumeClaim => "PVCs",
        Kind::ServiceAccount => "Service accounts",
        Kind::PersistentVolume => "Persistent volumes",
        Kind::StorageClass => "Storage classes",
        Kind::Role => "Roles",
        Kind::RoleBinding => "Role bindings",
        Kind::ClusterRole => "Cluster roles",
        Kind::ClusterRoleBinding => "Cluster role bindings",
        Kind::All => "Overview",
    }
}

#[derive(Clone)]
struct Cell {
    text: String,
    tone: Option<Health>,
}

impl Cell {
    fn text(v: impl Into<String>) -> Self {
        Self { text: v.into(), tone: None }
    }
    fn state(v: impl Into<String>, tone: Health) -> Self {
        Self { text: v.into(), tone: Some(tone) }
    }
}

#[derive(Clone)]
pub struct Row {
    pub resource: ResourceRef,
    created: Option<i64>,
    pub health: Option<Health>,
    state: String,
    cells: Vec<Cell>,
    details: Vec<(String, String)>,
    related: Vec<RelatedObject>,
    search: String,
    reason: Option<String>,
    security: Option<Vec<(String, String)>>,
}

impl Row {
    fn new(
        resource: ResourceRef,
        time: &Option<Time>,
        state: String,
        health: Option<Health>,
        cells: Vec<Cell>,
        details: Vec<(String, String)>,
        owners: Option<&[OwnerReference]>,
        labels: &str,
        reason: Option<String>,
    ) -> Self {
        let related: Vec<_> = owners
            .unwrap_or_default()
            .iter()
            .map(|o| RelatedObject {
                id: o.uid.clone(),
                name: o.name.clone(),
                kind: o.kind.clone(),
            })
            .collect();

        let search = std::iter::once(resource.name.as_str())
            .chain(resource.namespace.as_deref())
            .chain(std::iter::once(resource.kind.as_str()))
            .chain(std::iter::once(state.as_str()))
            .chain(cells.iter().map(|c| c.text.as_str()))
            .chain(related.iter().map(|r| r.name.as_str()))
            .chain(details.iter().map(|(_, v)| v.as_str()))
            .chain(std::iter::once(labels))
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();

        let mut details = details;
        if !labels.is_empty() && labels != "{}" {
            details.push(("Labels".into(), labels.into()));
        }

        Self {
            resource,
            created: time.as_ref().map(|t| t.0.as_second()),
            health,
            state,
            cells,
            details,
            related,
            search,
            reason,
            security: None,
        }
    }

    pub fn age(&self) -> String {
        let Some(created) = self.created else {
            return "—".into();
        };
        let secs = chrono::Utc::now().timestamp().saturating_sub(created).max(0);
        if secs >= 86400 {
            format!("{}d", secs / 86400)
        } else if secs >= 3600 {
            format!("{}h", secs / 3600)
        } else if secs >= 60 {
            format!("{}m", secs / 60)
        } else {
            format!("{secs}s")
        }
    }

    pub fn inspector(&self) -> InspectorObject {
        InspectorObject {
            id: self.resource.uid.clone(),
            kind: self.resource.kind.as_str().into(),
            ns: self.resource.namespace.clone().unwrap_or_else(|| "Cluster scoped".into()),
            name: self.resource.name.clone(),
            status: self.state.clone(),
            health: self.health.unwrap_or(Health::Ok),
            neutral: self.health.is_none(),
            age: self.age(),
            reason: self.reason.clone(),
            related: self.related.clone(),
            properties: self.details.clone(),
            security: self.security.clone(),
            ..Default::default()
        }
    }

    fn in_scope(&self, ns: Option<&str>) -> bool {
        ns.map_or(true, |ns| {
            self.resource.namespace.as_deref() == Some(ns)
                || (self.resource.kind == Kind::Namespace && self.resource.name == ns)
        })
    }

    fn attention(&self) -> bool {
        matches!(self.health, Some(Health::Warn | Health::Err))
    }
}

fn resource(
    kind: Kind,
    uid: &str,
    name: &str,
    ns: Option<&str>,
    version: &Option<String>,
) -> ResourceRef {
    ResourceRef {
        kind,
        uid: uid.into(),
        name: name.into(),
        namespace: ns.map(str::to_owned),
        resource_version: version.clone(),
    }
}

fn property(key: &str, value: impl Into<String>) -> (String, String) {
    (key.into(), value.into())
}

fn or_dash(value: Option<&str>) -> &str {
    value.unwrap_or("—")
}

fn pod_state(p: &crate::model::resource::Pod) -> (String, Health, Option<String>) {
    if let Some(status) = &p.pod_status {
        for c in status
            .container_statuses
            .as_deref()
            .unwrap_or_default()
            .iter()
            .chain(status.init_container_statuses.as_deref().unwrap_or_default())
        {
            if let Some(waiting) = c.state.as_ref().and_then(|s| s.waiting.as_ref()) {
                if let Some(reason) = &waiting.reason {
                    let health = if matches!(
                        reason.as_str(),
                        "CrashLoopBackOff"
                            | "ImagePullBackOff"
                            | "ErrImagePull"
                            | "CreateContainerConfigError"
                            | "CreateContainerError"
                    ) {
                        Health::Err
                    } else {
                        Health::Warn
                    };
                    return (reason.clone(), health, waiting.message.clone());
                }
            }
            if let Some(terminated) = c.state.as_ref().and_then(|s| s.terminated.as_ref()) {
                if terminated.exit_code != 0 {
                    return (
                        terminated.reason.clone().unwrap_or_else(|| "Terminated".into()),
                        Health::Err,
                        terminated.message.clone(),
                    );
                }
            }
        }
    }
    let (health, label) = crate::ui::namespaces::pod_health(p);
    (label.into(), health, None)
}

fn detail<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.details.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn service_selects(service: &Row, pod: &Row) -> bool {
    if service.resource.kind != Kind::Service
        || pod.resource.kind != Kind::Pod
        || service.resource.namespace != pod.resource.namespace
    {
        return false;
    }

    let Some(selector) = detail(service, "Selector")
        .and_then(|s| k8s_openapi::serde_json::from_str::<BTreeMap<String, String>>(s).ok())
    else {
        return false;
    };

    let Some(labels) = detail(pod, "Labels")
        .and_then(|s| k8s_openapi::serde_json::from_str::<BTreeMap<String, String>>(s).ok())
    else {
        return false;
    };

    !selector.is_empty() && selector.iter().all(|(k, v)| labels.get(k) == Some(v))
}

fn policy_selects(policy: &Row, pod: &Row) -> bool {
    if policy.resource.kind != Kind::NetworkPolicy
        || pod.resource.kind != Kind::Pod
        || policy.resource.namespace != pod.resource.namespace
    {
        return false;
    }

    let Some(selector) = detail(policy, "Pod selector").and_then(|s| {
        k8s_openapi::serde_json::from_str::<
            k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector,
        >(s)
        .ok()
    }) else {
        return false;
    };

    let labels = detail(pod, "Labels")
        .and_then(|s| k8s_openapi::serde_json::from_str::<BTreeMap<String, String>>(s).ok());
    crate::cluster::fetch::label_selector_matches(&selector, labels.as_ref()).unwrap_or(false)
}

fn volume_binds(volume: &Row, claim: &Row) -> bool {
    volume.resource.kind == Kind::PersistentVolume
        && claim.resource.kind == Kind::PersistentVolumeClaim
        && detail(volume, "Claim UID") == Some(claim.resource.uid.as_str())
}

fn binding_references(binding: &Row, role: &Row) -> bool {
    matches!(binding.resource.kind, Kind::RoleBinding | Kind::ClusterRoleBinding)
        && matches!(role.resource.kind, Kind::Role | Kind::ClusterRole)
        && detail(binding, "Role kind") == Some(role.resource.kind.as_str())
        && detail(binding, "Role name") == Some(role.resource.name.as_str())
        && (role.resource.kind == Kind::ClusterRole
            || binding.resource.namespace == role.resource.namespace)
}

fn ingress_references(ingress: &Row, service: &Row) -> bool {
    ingress.resource.kind == Kind::Ingress
        && service.resource.kind == Kind::Service
        && ingress.resource.namespace == service.resource.namespace
        && detail(ingress, "Backend services")
            .and_then(|s| k8s_openapi::serde_json::from_str::<Vec<String>>(s).ok())
            .is_some_and(|names| names.contains(&service.resource.name))
}

fn extra_row(r: &crate::model::extra::ExtraResource) -> Row {
    let get = |key: &str| {
        r.details
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| "—".into())
    };

    let (state, health, cells) = match r.kind {
        Kind::ReplicaSet => {
            let ready = get("Ready");
            let desired = get("Desired");
            let health = match (ready.parse::<i32>(), desired.parse::<i32>()) {
                (Ok(a), Ok(b)) => Some(if a == b { Health::Ok } else { Health::Warn }),
                _ => None,
            };
            let status = format!("{ready} / {desired}");
            (
                status.clone(),
                health,
                vec![Cell { text: status, tone: health }, Cell::text(get("Replicas"))],
            )
        },
        Kind::Job => {
            let state = get("State");
            let health = match state.as_str() {
                "Failed" => Some(Health::Err),
                "Complete" => Some(Health::Ok),
                _ => None,
            };
            (
                state.clone(),
                health,
                vec![
                    Cell { text: state, tone: health },
                    Cell::text(get("Succeeded")),
                    Cell::text(get("Active")),
                ],
            )
        },
        Kind::Service => (
            get("Type"),
            None,
            vec![Cell::text(get("Type")), Cell::text(get("Cluster IP")), Cell::text(get("Ports"))],
        ),
        Kind::Ingress => (
            "Observed".into(),
            None,
            vec![Cell::text(get("Class")), Cell::text(get("Hosts"))],
        ),
        Kind::NetworkPolicy => (
            "Observed".into(),
            None,
            vec![Cell::text(get("Policy types")), Cell::text(get("Pod selector"))],
        ),
        Kind::ConfigMap => ("Observed".into(), None, vec![Cell::text(get("Key count"))]),
        Kind::Secret => ("Metadata only".into(), None, vec![Cell::text("Metadata only")]),
        Kind::PersistentVolumeClaim => {
            let state = get("Phase");
            let health = match state.as_str() {
                "Bound" => Some(Health::Ok),
                "Pending" => Some(Health::Warn),
                "Lost" => Some(Health::Err),
                _ => None,
            };
            (
                state.clone(),
                health,
                vec![
                    Cell { text: state, tone: health },
                    Cell::text(get("Storage class")),
                    Cell::text(get("Requested storage")),
                ],
            )
        },
        Kind::ServiceAccount => {
            ("Observed".into(), None, vec![Cell::text(get("Image pull secret references"))])
        },
        Kind::PersistentVolume => {
            let phase = get("Phase");
            let health = match phase.as_str() {
                "Bound" | "Available" => Some(Health::Ok),
                "Failed" => Some(Health::Err),
                "Pending" | "Released" => Some(Health::Warn),
                _ => None,
            };
            (
                phase.clone(),
                health,
                vec![
                    Cell { text: phase, tone: health },
                    Cell::text(get("Capacity")),
                    Cell::text(get("Storage class")),
                ],
            )
        },
        Kind::StorageClass => (
            "Observed".into(),
            None,
            vec![Cell::text(get("Provisioner")), Cell::text(get("Binding mode"))],
        ),
        Kind::Role | Kind::ClusterRole => {
            ("Observed".into(), None, vec![Cell::text(get("Rule count"))])
        },
        Kind::RoleBinding | Kind::ClusterRoleBinding => (
            "Observed".into(),
            None,
            vec![Cell::text(get("Role name")), Cell::text(get("Subject count"))],
        ),
        _ => (r.summary.clone(), None, vec![Cell::text(&r.summary)]),
    };
    Row::new(
        resource(r.kind.clone(), &r.uid, &r.name, r.namespace.as_deref(), &r.resource_version),
        &r.creation_time,
        state,
        health,
        cells,
        r.details.clone(),
        Some(&r.owners),
        "",
        None,
    )
}

#[derive(Default)]
pub struct Catalog {
    rows: BTreeMap<Kind, Vec<Row>>,
    revision: u64,
    matching_cache: RefCell<Option<MatchingCache>>,
    overview_cache: RefCell<Option<(Option<String>, String, Overview)>>,
    counts: BTreeMap<Kind, BTreeMap<String, usize>>,
    uid_index: BTreeMap<String, (Kind, usize)>,
    namespaces: Vec<String>,
}

struct MatchingCache {
    view: View,
    namespace: Option<String>,
    search: String,
    exact: String,
    state: StateFilter,
    sort: ResourceSort,
    indices: Arc<Vec<(Kind, usize)>>,
    groups: Arc<BTreeMap<Kind, GroupMatch>>,
}

#[derive(Default)]
struct GroupMatch {
    count: usize,
    preview: Vec<usize>,
}

struct MatchingRows<'a> {
    catalog: &'a Catalog,
    indices: Arc<Vec<(Kind, usize)>>,
    groups: Arc<BTreeMap<Kind, GroupMatch>>,
}

impl<'a> MatchingRows<'a> {
    fn len(&self) -> usize {
        self.indices.len()
    }

    fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    fn iter(&self) -> impl Iterator<Item = &'a Row> + '_ {
        let catalog = self.catalog;
        self.indices.iter().map(move |(kind, index)| &catalog.rows[kind][*index])
    }

    fn page(&self, start: usize, size: usize) -> Vec<&'a Row> {
        let start = start.min(self.len());
        let end = start.saturating_add(size).min(self.len());
        let catalog = self.catalog;
        self.indices[start..end]
            .iter()
            .map(|(kind, index)| &catalog.rows[kind][*index])
            .collect()
    }

    fn preview(&self, kind: &Kind) -> Vec<&'a Row> {
        let catalog = self.catalog;
        self.groups
            .get(kind)
            .into_iter()
            .flat_map(|group| group.preview.iter())
            .map(|index| &catalog.rows[kind][*index])
            .collect()
    }
}

impl Catalog {
    pub fn clear(&mut self) {
        self.rows.clear();
        self.counts.clear();
        self.uid_index.clear();
        self.namespaces.clear();
        self.matching_cache.get_mut().take();
        self.overview_cache.get_mut().take();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn get(&self, uid: &str) -> Option<&Row> {
        let (kind, index) = self.uid_index.get(uid)?;
        self.rows.get(kind)?.get(*index)
    }

    pub fn inspector(&self, uid: &str) -> Option<InspectorObject> {
        let row = self.get(uid)?;
        let mut obj = row.inspector();
        for child in self.rows.values().flatten() {
            if child.resource.uid == uid {
                continue;
            }
            let relation = if child.related.iter().any(|r| r.id == uid) {
                Some("child")
            } else if service_selects(row, child) {
                Some("selected Pod")
            } else if service_selects(child, row) {
                Some("selecting Service")
            } else if row.resource.kind == Kind::ServiceAccount
                && child.resource.kind == Kind::Pod
                && row.resource.namespace == child.resource.namespace
                && detail(child, "Service account") == Some(row.resource.name.as_str())
            {
                Some("using Pod")
            } else if child.resource.kind == Kind::ServiceAccount
                && row.resource.kind == Kind::Pod
                && child.resource.namespace == row.resource.namespace
                && detail(row, "Service account") == Some(child.resource.name.as_str())
            {
                Some("service account")
            } else if policy_selects(row, child) {
                Some("selected Pod")
            } else if policy_selects(child, row) {
                Some("selecting NetworkPolicy")
            } else if volume_binds(row, child) {
                Some("bound claim")
            } else if volume_binds(child, row) {
                Some("bound volume")
            } else if binding_references(row, child) {
                Some("referenced role")
            } else if binding_references(child, row) {
                Some("binding")
            } else if ingress_references(row, child) {
                Some("backend Service")
            } else if ingress_references(child, row) {
                Some("referencing Ingress")
            } else if row.resource.kind == Kind::Node
                && child.resource.kind == Kind::Pod
                && detail(child, "Node") == Some(row.resource.name.as_str())
            {
                Some("scheduled Pod")
            } else if child.resource.kind == Kind::Node
                && row.resource.kind == Kind::Pod
                && detail(row, "Node") == Some(child.resource.name.as_str())
            {
                Some("assigned Node")
            } else {
                None
            };
            if let Some(relation) = relation {
                if !obj.related.iter().any(|r| r.id == child.resource.uid) {
                    obj.related.push(RelatedObject {
                        id: child.resource.uid.clone(),
                        name: child.resource.name.clone(),
                        kind: format!("{} · {relation}", child.resource.kind.as_str()),
                    });
                }
            }
        }
        Some(obj)
    }

    pub fn count(&self, kind: &Kind, scope: Option<&str>) -> usize {
        if let Some(namespace) = scope.filter(|_| !kind.is_cluster_scoped()) {
            self.counts
                .get(kind)
                .and_then(|counts| counts.get(namespace))
                .copied()
                .unwrap_or(0)
        } else {
            self.rows.get(kind).map_or(0, Vec::len)
        }
    }

    pub fn namespaces(&self) -> &[String] {
        &self.namespaces
    }

    pub fn search_items(&self, kind: &Kind) -> Vec<SearchItem> {
        self.rows
            .get(kind)
            .into_iter()
            .flatten()
            .map(|r| {
                SearchItem::new(
                    r.resource.kind.clone(),
                    r.resource.uid.clone(),
                    r.resource.name.clone(),
                    r.resource.namespace.clone(),
                )
            })
            .collect()
    }

    pub fn replace(&mut self, kind: Kind, object: &ObjectType) {
        let rows: Vec<Row> = match object {
            ObjectType::Extra(items) => items.iter().map(extra_row).collect(),
            ObjectType::Pods(items) => items
                .iter()
                .map(|p| {
                    let (state, health, reason) = pod_state(p);
                    let ready = p
                        .pod_status
                        .as_ref()
                        .and_then(|s| s.container_statuses.as_ref())
                        .map(|cs| {
                            format!(
                                "{} / {}",
                                cs.iter().filter(|c| c.ready).count(),
                                p.containers.as_ref().map_or(cs.len(), Vec::len)
                            )
                        })
                        .unwrap_or_else(|| p.readiness().into());

                    let node = or_dash(p.node.as_deref());

                    let images = p
                        .containers
                        .as_deref()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|c| c.image.as_deref())
                        .collect::<Vec<_>>()
                        .join(", ");

                    let mut row = Row::new(
                        resource(
                            Kind::Pod,
                            &p.uid,
                            &p.name,
                            Some(&p.namespace),
                            &p.resource_version,
                        ),
                        &p.creation_time,
                        state.clone(),
                        Some(health),
                        vec![
                            Cell::text(&ready),
                            Cell::state(&state, health),
                            Cell::text(p.restarts().to_string()),
                            Cell::text(node),
                        ],
                        vec![
                            property("Ready", ready),
                            property("Restarts", p.restarts().to_string()),
                            property("Node", node),
                            property("Image", images),
                        ],
                        p.owner_references.as_deref(),
                        &p.labels,
                        reason,
                    );

                    row.security = p.security.clone();
                    if let Some(account) = &p.service_account {
                        row.details.push(property("Service account", account));
                    }

                    if let Some(conditions) = &p.conditions {
                        row.details.push(property(
                            "Conditions",
                            k8s_openapi::serde_json::to_string(conditions).unwrap_or_default(),
                        ));
                    }

                    for c in p.containers.as_deref().unwrap_or_default() {
                        for (label, quantities) in [
                            ("requests", c.resources.as_ref().and_then(|r| r.requests.as_ref())),
                            ("limits", c.resources.as_ref().and_then(|r| r.limits.as_ref())),
                        ] {
                            for key in ["cpu", "memory"] {
                                let value = quantities
                                    .and_then(|m| m.get(key))
                                    .map(|q| q.0.as_str())
                                    .unwrap_or("Not specified");
                                row.details.push(property(
                                    &format!(
                                        "{} {} {}",
                                        c.name,
                                        if key == "cpu" { "CPU" } else { "memory" },
                                        label
                                    ),
                                    value,
                                ));
                            }
                        }
                    }
                    row
                })
                .collect(),
            ObjectType::Deployments(items) => items
                .iter()
                .map(|d| {
                    let desired = d.replica_status.desired;
                    let ready = d.replica_status.ready;
                    let health = if matches!(
                        d.rollout.status,
                        crate::model::resource::DeploymentHealth::Degraded
                    ) {
                        Health::Err
                    } else if desired == ready {
                        Health::Ok
                    } else {
                        Health::Warn
                    };
                    let status = if desired == 0 {
                        "Scaled to zero"
                    } else if health == Health::Err {
                        "Degraded"
                    } else if desired == ready {
                        "Ready"
                    } else {
                        "Progressing"
                    };

                    let ratio = format!("{ready} / {desired}");
                    let images = d.images.join(", ");
                    Row::new(
                        resource(
                            Kind::Deployment,
                            &d.uid,
                            &d.name,
                            Some(&d.namespace),
                            &d.resource_version,
                        ),
                        &d.creation_time,
                        status.into(),
                        Some(health),
                        vec![Cell::state(&ratio, health), Cell::text(&images)],
                        vec![
                            property("Ready", ratio),
                            property("Image", images),
                            property("Available", d.replica_status.available.to_string()),
                            property("Updated", d.replica_status.updated.to_string()),
                            property("Strategy", format!("{:?}", d.rollout.strategy)),
                            property("Selector", d.rollout.selector.clone()),
                        ],
                        d.owner_references.as_deref(),
                        &d.labels,
                        None,
                    )
                })
                .collect(),
            ObjectType::StatefulSets(items) => items
                .iter()
                .map(|s| {
                    let images = s.image.join(", ");
                    let (state, readiness, health) = match &s.replica_status {
                        Some(replicas)
                            if replicas.ready == replicas.desired
                                && replicas.current == replicas.desired =>
                        {
                            (
                                if replicas.desired == 0 {
                                    "Scaled to zero"
                                } else {
                                    "Ready"
                                },
                                format!("{} / {}", replicas.ready, replicas.desired),
                                Some(Health::Ok),
                            )
                        },
                        Some(replicas) => (
                            "Progressing",
                            format!("{} / {}", replicas.ready, replicas.desired),
                            Some(Health::Warn),
                        ),
                        None => ("Unknown", "Not observed".into(), None),
                    };

                    let mut details =
                        vec![property("Ready", &readiness), property("Image", &images)];
                    if let Some(status) = &s.replica_status {
                        details.push(property("Current replicas", status.current.to_string()));
                        details.push(property("Updated replicas", status.updated.to_string()));
                    }

                    Row::new(
                        resource(
                            Kind::StatefulSet,
                            &s.uid,
                            &s.name,
                            s.namespace.as_deref(),
                            &s.resource_version,
                        ),
                        &s.creation_time,
                        state.into(),
                        health,
                        vec![Cell { text: readiness, tone: health }, Cell::text(images)],
                        details,
                        s.owner_references.as_deref(),
                        &s.labels,
                        None,
                    )
                })
                .collect(),
            ObjectType::DaemonSets(items) => items
                .iter()
                .map(|s| {
                    let scheduled = s
                        .status
                        .as_ref()
                        .map(|st| {
                            format!("{} / {}", st.current_num_scheduled, st.desired_num_scheduled)
                        })
                        .unwrap_or_else(|| "—".into());

                    let images = s.image.join(", ");
                    let ready = s
                        .status
                        .as_ref()
                        .and_then(|status| {
                            status
                                .ready
                                .map(|ready| format!("{ready} / {}", status.desired_num_scheduled))
                        })
                        .unwrap_or_else(|| "Not observed".into());

                    let health = s.status.as_ref().and_then(|status| {
                        if status.current_num_scheduled != status.desired_num_scheduled {
                            Some(Health::Warn)
                        } else {
                            status.ready.map(|ready| {
                                if ready == status.desired_num_scheduled {
                                    Health::Ok
                                } else {
                                    Health::Warn
                                }
                            })
                        }
                    });

                    let status = match health {
                        Some(Health::Ok) => "Ready",
                        Some(Health::Warn) => "Progressing",
                        _ => "Unknown",
                    };

                    let mut details = vec![
                        property("Scheduled", &scheduled),
                        property("Ready", &ready),
                        property("Image", &images),
                    ];

                    if let Some(available) = s.status.as_ref().and_then(|status| status.available) {
                        details.push(property("Available", available.to_string()));
                    }

                    Row::new(
                        resource(
                            Kind::DaemonSet,
                            &s.uid,
                            &s.name,
                            Some(&s.namespace),
                            &s.resource_version,
                        ),
                        &s.creation_time,
                        status.into(),
                        health,
                        vec![
                            Cell::text(scheduled),
                            Cell { text: ready, tone: health },
                            Cell::text(images),
                        ],
                        details,
                        s.owner_references.as_deref(),
                        &s.labels,
                        None,
                    )
                })
                .collect(),
            ObjectType::CronJobs(items) => items
                .iter()
                .map(|s| {
                    let status = if s.suspend { "Suspended" } else { "Enabled" };
                    Row::new(
                        resource(
                            Kind::CronJob,
                            &s.uid,
                            &s.name,
                            s.namespace.as_deref(),
                            &s.resource_version,
                        ),
                        &s.creation_time,
                        status.into(),
                        None,
                        vec![
                            Cell::text(&s.schedule),
                            Cell::text(status),
                            Cell::text(s.active.to_string()),
                        ],
                        vec![
                            property("Schedule", s.schedule.clone()),
                            property("Active jobs", s.active.to_string()),
                            property("Last schedule", s.last_schedule.clone()),
                        ],
                        s.owner_references.as_deref(),
                        &s.labels,
                        None,
                    )
                })
                .collect(),
            ObjectType::Nodes(items) => items
                .iter()
                .map(|n| {
                    let state = n.status.as_ref();
                    let health = if n.status == crate::model::resource::NodeStatus::Ready {
                        Health::Ok
                    } else {
                        Health::Warn
                    };

                    let roles = n.roles.as_deref().unwrap_or_default().join(", ");
                    let version = or_dash(n.kubelet_version.as_deref());
                    let mut details = vec![
                        property("Roles", &roles),
                        property("Kubernetes", version),
                        property("Allocatable CPU", &n.node_capacity.cpu.alloc),
                        property("Allocatable memory", &n.node_capacity.memory.alloc),
                        property(
                            "Internal IP",
                            n.internal_ip.as_deref().unwrap_or_default().join(", "),
                        ),
                        property(
                            "Unschedulable",
                            n.unschedulable.map_or("Unknown".into(), |v| v.to_string()),
                        ),
                    ];

                    if let Some(info) = &n.sys_info {
                        details.push(property("OS", &info.os));
                        details.push(property("Architecture", &info.arch));
                    }

                    details.push(property("Capacity CPU", &n.node_capacity.cpu.cap));
                    details.push(property("Capacity memory", &n.node_capacity.memory.cap));

                    if let Some(conditions) = &n.conditions {
                        details.push(property(
                            "Conditions",
                            k8s_openapi::serde_json::to_string(conditions).unwrap_or_default(),
                        ));
                    }

                    if let Some(taints) = &n.taints {
                        details.push(property("Taints", format!("{taints:#?}")));
                    }

                    Row::new(
                        resource(Kind::Node, &n.uid, &n.name, None, &n.resource_version),
                        &n.creation_time,
                        state.into(),
                        Some(health),
                        vec![
                            Cell::state(state, health),
                            Cell::text(&roles),
                            Cell::text(version),
                            Cell::text(&n.node_capacity.cpu.alloc),
                            Cell::text(&n.node_capacity.memory.alloc),
                        ],
                        details,
                        n.owner_references.as_deref(),
                        &n.labels,
                        None,
                    )
                })
                .collect(),
            ObjectType::Namespaces(items) => items
                .iter()
                .map(|n| {
                    let state = or_dash(n.status.as_deref());
                    let health = if state == "Active" {
                        Health::Ok
                    } else {
                        Health::Warn
                    };
                    Row::new(
                        resource(Kind::Namespace, &n.uid, &n.name, None, &n.resource_version),
                        &n.creation_time,
                        state.into(),
                        Some(health),
                        vec![Cell::state(state, health)],
                        vec![],
                        n.owner_references.as_deref(),
                        &n.labels,
                        None,
                    )
                })
                .collect(),
            _ => {
                log::warn!(
                    "Unsupported typed catalog snapshot for {}; expected ExtraResource",
                    kind.as_str()
                );
                return;
            },
        };

        self.uid_index.retain(|_, (existing, _)| existing != &kind);
        let mut counts = BTreeMap::new();
        for (index, row) in rows.iter().enumerate() {
            self.uid_index.insert(row.resource.uid.clone(), (kind.clone(), index));
            if let Some(namespace) = row.resource.namespace.as_deref() {
                *counts.entry(namespace.to_owned()).or_insert(0) += 1;
            }
        }

        self.counts.insert(kind.clone(), counts);
        if kind == Kind::Namespace {
            self.namespaces = rows.iter().map(|row| row.resource.name.clone()).collect();
            self.namespaces.sort();
            self.namespaces.dedup();
        }

        self.rows.insert(kind, rows);
        self.matching_cache.get_mut().take();
        self.overview_cache.get_mut().take();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn overview(&self, scope: Option<&str>, context: &str) -> Overview {
        if let Some((namespace, cached_context, overview)) = self.overview_cache.borrow().as_ref() {
            if namespace.as_deref() == scope && cached_context == context {
                return overview.clone();
            }
        }

        let rows = self.rows.values().flatten().filter(|r| r.in_scope(scope));
        let mut o = Overview {
            selected_context: context.into(),
            ..Default::default()
        };

        for r in rows {
            o.total_resources += 1;
            o.total_pods += (r.resource.kind == Kind::Pod) as u64;
            o.total_namespaces += (r.resource.kind == Kind::Namespace) as u32;
            o.need_attention += r.attention() as u32;
        }

        self.overview_cache.replace(Some((
            scope.map(str::to_owned),
            context.to_owned(),
            o.clone(),
        )));
        o
    }

    fn matching<'a>(&'a self, view: View, scope: Option<&str>, filter: &Query) -> MatchingRows<'a> {
        let mut cache = self.matching_cache.borrow_mut();
        let valid = cache.as_ref().is_some_and(|cached| {
            cached.view == view
                && cached.namespace.as_deref() == scope
                && cached.search == filter.search
                && cached.exact == filter.exact
                && cached.state == filter.state
                && cached.sort == filter.sort
        });

        if !valid {
            let kind = view_kind(view);
            let text = filter.search.trim().to_lowercase();
            let exact = filter.exact.trim();
            let mut matches = Vec::new();
            for (row_kind, rows) in &self.rows {
                if kind.as_ref().is_some_and(|kind| kind != row_kind) {
                    continue;
                }
                for (index, row) in rows.iter().enumerate() {
                    if !kind.as_ref().is_some_and(Kind::is_cluster_scoped) && !row.in_scope(scope) {
                        continue;
                    }
                    if (!text.is_empty() && !row.search.contains(&text))
                        || (!exact.is_empty() && row.resource.name != exact)
                    {
                        continue;
                    }
                    let matches_state = match filter.state {
                        StateFilter::All => true,
                        StateFilter::Attention => row.attention(),
                        StateFilter::Healthy => row.health == Some(Health::Ok),
                        StateFilter::Running => row.state == "Running",
                        StateFilter::Pending => row.state == "Pending",
                        StateFilter::Failed => {
                            row.state == "Failed" || row.health == Some(Health::Err)
                        },
                    };
                    if matches_state {
                        matches.push((row_kind.clone(), index));
                    }
                }
            }

            matches.sort_by(|(ak, ai), (bk, bi)| {
                let a = &self.rows[ak][*ai];
                let b = &self.rows[bk][*bi];
                let order = match filter.sort {
                    ResourceSort::NameDesc => b.resource.name.cmp(&a.resource.name),
                    ResourceSort::AgeAsc => b.created.cmp(&a.created),
                    ResourceSort::AgeDesc => a.created.cmp(&b.created),
                    _ => a.resource.name.cmp(&b.resource.name),
                };
                order.then_with(|| a.resource.uid.cmp(&b.resource.uid))
            });

            let mut groups = BTreeMap::<Kind, GroupMatch>::new();
            for (kind, index) in &matches {
                let group = groups.entry(kind.clone()).or_default();
                group.count += 1;
                if group.preview.len() < 5 {
                    group.preview.push(*index);
                }
            }

            *cache = Some(MatchingCache {
                view,
                namespace: scope.map(str::to_owned),
                search: filter.search.clone(),
                exact: filter.exact.clone(),
                state: filter.state,
                sort: filter.sort.clone(),
                indices: Arc::new(matches),
                groups: Arc::new(groups),
            });
        }

        let cached = cache.as_ref().expect("matching cache populated");
        MatchingRows {
            catalog: self,
            indices: Arc::clone(&cached.indices),
            groups: Arc::clone(&cached.groups),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StateFilter {
    #[default]
    All,
    Attention,
    Healthy,
    Running,
    Pending,
    Failed,
}

impl StateFilter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Attention,
        Self::Healthy,
        Self::Running,
        Self::Pending,
        Self::Failed,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::All => "All states",
            Self::Attention => "Needs attention",
            Self::Healthy => "Healthy",
            Self::Running => "Running",
            Self::Pending => "Pending",
            Self::Failed => "Failed / error",
        }
    }
}

const RESOURCE_PAGE_SIZE: usize = 50;
const RESOURCE_ROW_HEIGHT: f32 = 32.0;

#[derive(Clone)]
struct ScrollAnchor {
    revision: u64,
    uid: String,
    row: usize,
    offset: f32,
    page: usize,
    search: String,
    exact: String,
    state: StateFilter,
    sort: ResourceSort,
}

impl ScrollAnchor {
    fn matches(&self, query: &Query) -> bool {
        self.page == query.page
            && self.search == query.search
            && self.exact == query.exact
            && self.state == query.state
            && self.sort == query.sort
    }
}

#[derive(Clone, Default)]
pub struct Query {
    search: String,
    exact: String,
    state: StateFilter,
    sort: ResourceSort,
    page: usize,
    pub scroll_to_selection: bool,
    anchor: Option<ScrollAnchor>,
}

impl Query {
    pub fn reveal(&mut self, catalog: &Catalog, view: View, namespace: Option<&str>, uid: &str) {
        if !catalog
            .matching(view, namespace, self)
            .iter()
            .any(|row| row.resource.uid == uid)
        {
            self.search.clear();
            self.exact.clear();
            self.state = StateFilter::All;
        }
        if let Some(index) = catalog
            .matching(view, namespace, self)
            .iter()
            .position(|row| row.resource.uid == uid)
        {
            self.page = index / RESOURCE_PAGE_SIZE;
            self.scroll_to_selection = true;
        }
    }

    pub fn reset(&mut self) {
        *self = Self {
            sort: ResourceSort::NameAsc,
            ..Default::default()
        }
    }
}

#[derive(Default)]
pub struct Actions {
    pub overview_jump: bool,
    pub select: Option<String>,
    pub inspect: bool,
    pub expand: bool,
    pub logs: Option<ResourceRef>,
    pub history: bool,
    pub retention: bool,
    pub toggle_inspector: bool,
    pub count: usize,
    pub back: bool,
    pub forward: bool,
}

fn button(ui: &mut Ui, _t: &OvTheme, text: &str) -> egui::Response {
    super::components::action(ui, text, super::components::CONTROL_HEIGHT)
}

fn label(ui: &mut Ui, t: &OvTheme, text: &str) {
    ui.label(RichText::new(text).size(10.0).color(t.muted));
}

fn field(ui: &mut Ui, t: &OvTheme, title: &str, width: f32, content: impl FnOnce(&mut Ui)) {
    let (_, rect) = ui.allocate_space(Vec2::new(width, 48.0));
    crate::ui::layout::region(ui, title, rect, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add(egui::Label::new(RichText::new(title).size(11.0).color(t.muted)).truncate());
        content(ui);
    });
}

fn kind_combo(ui: &mut Ui, view: &mut View, width: f32) {
    let text = view_kind(*view).as_ref().map(kind_label).unwrap_or("Overview · all kinds");
    super::components::combo("workspace_kind")
        .width(width)
        .selected_text(crate::ui::layout::short_label(text, ((width / 7.0) as usize).max(4)))
        .show_ui(ui, |ui| {
            ui.selectable_value(view, View::Overview, "Overview · all kinds");
            for k in &KINDS {
                ui.selectable_value(view, kind_view(k), kind_label(k));
            }
        });
}

fn caption(ui: &mut Ui, t: &OvTheme, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(t.muted));
}

pub fn show(
    ui: &mut Ui,
    t: &OvTheme,
    catalog: &Catalog,
    view: &mut ViewState,
    q: &mut Query,
    selected: Option<&str>,
    context: &str,
    keyboard: bool,
    can_back: bool,
    can_forward: bool,
) -> Actions {
    let mut out = Actions::default();
    ui.spacing_mut().item_spacing = Vec2::new(7.0, 4.0);
    ui.add_space(18.0);

    let title = view_kind(view.view)
        .as_ref()
        .map(kind_label)
        .unwrap_or(view.selected_namespace.as_deref().unwrap_or("Overview"))
        .to_owned();

    let narrow = ui.available_width() < 670.0;

    let toolbar = |ui: &mut Ui, out: &mut Actions| {
        if button(ui, t, "Live").on_hover_text("Browse historical observations").clicked() {
            out.history = true;
        }
        if button(ui, t, "Retention policy").clicked() {
            out.retention = true;
        }
        if super::components::navigation_arrow(ui, can_back, false).clicked() {
            out.back = true;
        }
        if super::components::navigation_arrow(ui, can_forward, true).clicked() {
            out.forward = true;
        }
        if button(ui, t, "Inspector").clicked() {
            out.toggle_inspector = true;
        }
    };

    if narrow {
        ui.add(
            egui::Label::new(RichText::new(&title).size(23.0).strong().color(t.title)).truncate(),
        );
        ui.horizontal_wrapped(|ui| toolbar(ui, &mut out));
    } else {
        let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), 34.0));
        let toolbar_width = 360.0_f32.min(rect.width() * 0.64);
        let split = rect.right() - toolbar_width;
        let heading = egui::Rect::from_min_max(rect.min, egui::pos2(split - 8.0, rect.bottom()));
        let actions = egui::Rect::from_min_max(egui::pos2(split, rect.top()), rect.max);
        crate::ui::layout::region(ui, "collection_heading", heading, |ui| {
            ui.add(
                egui::Label::new(RichText::new(&title).size(23.0).strong().color(t.title))
                    .truncate(),
            );
        });
        crate::ui::layout::region(ui, "collection_toolbar", actions, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, t, "Inspector").clicked() {
                    out.toggle_inspector = true;
                }
                if super::components::navigation_arrow(ui, can_forward, true).clicked() {
                    out.forward = true;
                }
                if super::components::navigation_arrow(ui, can_back, false).clicked() {
                    out.back = true;
                }
                if button(ui, t, "Retention policy").clicked() {
                    out.retention = true;
                }
                if button(ui, t, "Live").on_hover_text("Browse historical observations").clicked() {
                    out.history = true;
                }
            });
        });
    }

    ui.add_space(4.0);
    let mut overview = catalog.overview(view.selected_namespace.as_deref(), context);
    if overview.overview_ui(ui, t) {
        q.state = StateFilter::Attention;
        q.page = 0;
    }
    ui.add_space(8.0);

    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 32.0;
        ui.horizontal(|ui| {
            let sort_width = 155.0_f32.min(ui.available_width() * 0.38);
            let w = (ui.available_width() - sort_width - 8.0).max(48.0);
            let r = ui.add_sized(
                [w, 32.0],
                egui::TextEdit::singleline(&mut q.search)
                    .hint_text("Name, state, node, owner…")
                    .background_color(t.card_bg)
                    .margin(Margin::symmetric(10, 7)),
            );
            if r.changed() {
                q.page = 0;
            }
            if keyboard
                && !ui.ctx().egui_wants_keyboard_input()
                && ui.input(|i| !i.modifiers.any() && i.key_pressed(egui::Key::Slash))
            {
                r.request_focus();
            }
            let label = q.sort.to_string();
            super::components::combo("collection_sort")
                .width(sort_width - 8.0)
                .selected_text(label.trim())
                .show_ui(ui, |ui| {
                    for sort in [
                        ResourceSort::NameAsc,
                        ResourceSort::NameDesc,
                        ResourceSort::AgeAsc,
                        ResourceSort::AgeDesc,
                    ] {
                        let label = sort.to_string();
                        if ui.selectable_value(&mut q.sort, sort, label.trim()).changed() {
                            q.page = 0;
                        }
                    }
                });
        });
    });

    ui.add_space(1.0);
    ui.separator();
    ui.add_space(1.0);

    let original_view = view.view;
    let original_state = q.state;

    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 29.0;
        let available = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        let inline_reset = available >= 4.0 * 145.0 + 54.0 + 4.0 * gap;
        let cols = if inline_reset {
            4
        } else {
            crate::ui::layout::responsive_columns(available, 4, 145.0, gap)
        };
        let reset_width = if inline_reset {
            54.0 + ui.spacing().item_spacing.x
        } else {
            0.0
        };

        let width = ((available - reset_width - (cols - 1) as f32 * ui.spacing().item_spacing.x)
            / cols as f32)
            .max(1.0);

        for start in (0..4).step_by(cols) {
            ui.horizontal(|ui| {
                for index in start..(start + cols).min(4) {
                    match index {
                        0 => field(ui, t, "Kind", width, |ui| {
                            kind_combo(ui, &mut view.view, (width - 18.0).max(1.0))
                        }),
                        1 => field(ui, t, "Name (exact)", width, |ui| {
                            if ui
                                .add_sized(
                                    [width, 29.0],
                                    egui::TextEdit::singleline(&mut q.exact)
                                        .hint_text("Any name")
                                        .horizontal_align(egui::Align::LEFT)
                                        .vertical_align(egui::Align::Center)
                                        .background_color(t.card_bg),
                                )
                                .changed()
                            {
                                q.page = 0;
                            }
                        }),
                        2 => field(ui, t, "Filter", width, |ui| {
                            super::components::combo("collection_state")
                                .width((width - 18.0).max(1.0))
                                .selected_text(q.state.label())
                                .show_ui(ui, |ui| {
                                    for state in StateFilter::ALL {
                                        ui.selectable_value(&mut q.state, state, state.label());
                                    }
                                });
                        }),
                        _ => field(ui, t, "At time (UTC)", width, |ui| {
                            if super::components::dropdown_button(ui, "Live", width).clicked() {
                                out.history = true;
                            }
                        }),
                    }
                }
                if inline_reset {
                    field(ui, t, " ", 54.0, |ui| {
                        if ui
                            .add_sized([54.0, 29.0], egui::Button::new("Reset"))
                            .on_hover_text("Reset filters")
                            .clicked()
                        {
                            q.reset();
                        }
                    });
                }
            });
        }

        if !inline_reset && button(ui, t, "Reset filters").clicked() {
            q.reset();
        }
    });

    if original_view != view.view || original_state != q.state {
        q.page = 0;
    }

    let rows = catalog.matching(view.view, view.selected_namespace.as_deref(), q);
    out.count = rows.len();
    let active_kind = view_kind(view.view);
    let mut expand_all = None;

    if active_kind.is_none() && !rows.is_empty() {
        ui.horizontal(|ui| {
            if button(ui, t, "Expand all").clicked() {
                expand_all = Some(true);
            }
            if button(ui, t, "Collapse all").clicked() {
                expand_all = Some(false);
            }
        });
    }

    let page_size = RESOURCE_PAGE_SIZE;
    let pages = rows.len().div_ceil(page_size).max(1);
    q.page = q.page.min(pages - 1);

    if keyboard && !ui.ctx().egui_wants_keyboard_input() && !rows.is_empty() {
        let step = ui.input(|i| {
            if i.modifiers.alt || i.modifiers.ctrl || i.modifiers.command {
                return 0;
            }
            (i.key_pressed(egui::Key::J) || i.key_pressed(egui::Key::ArrowDown)) as i32
                - (i.key_pressed(egui::Key::K) || i.key_pressed(egui::Key::ArrowUp)) as i32
        });

        if step != 0 {
            let visible: Vec<_> = if active_kind.is_some() {
                rows.iter().collect()
            } else {
                KINDS
                    .iter()
                    .filter(|kind| {
                        if let Some(value) = expand_all {
                            return value;
                        }
                        overview_section_open(
                            ui,
                            catalog,
                            &rows,
                            kind,
                            selected,
                            context,
                            view.selected_namespace.as_deref(),
                        )
                    })
                    .flat_map(|kind| rows.preview(kind))
                    .collect()
            };

            if !visible.is_empty() {
                let pos =
                    selected.and_then(|uid| visible.iter().position(|r| r.resource.uid == uid));
                let i = match pos {
                    Some(pos) => (pos as i32 + step).clamp(0, visible.len() as i32 - 1) as usize,
                    None if step < 0 => visible.len() - 1,
                    None => 0,
                };
                out.select = Some(visible[i].resource.uid.clone());
                if active_kind.is_some() {
                    q.page = i / page_size;
                }
                q.scroll_to_selection = true;
            }
        }

        if ui.input(|i| !i.modifiers.any() && i.key_pressed(egui::Key::Enter)) && selected.is_some()
        {
            out.toggle_inspector = true;
        }
    }

    if rows.is_empty() {
        q.anchor = None;
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            caption(ui, t, "No matching resources in scope.");
            caption(ui, t, "Adjust the query or namespace selector.");
        });
        return out;
    }

    let footer_h = if active_kind.is_some() && pages > 1 {
        38.0
    } else {
        0.0
    };
    let max_h = (ui.available_height() - footer_h).max(0.0);
    let mut jump = None;
    let next_selection = out.select.clone();
    let selected = next_selection.as_deref().or(selected);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("collection_scroll", context, view.view, view.selected_namespace.clone(), q.page))
        .max_height(max_h)
        .auto_shrink([false, false]);

    // A resource update must not shift the row being read if its position
    // changed above the visible viewport. Apply only for the same page/query.
    if active_kind.is_some() && !q.scroll_to_selection {
        if let Some(anchor) = q.anchor.as_ref().filter(|a| {
            a.matches(q) && a.revision != catalog.revision() && a.offset > RESOURCE_ROW_HEIGHT
        }) {
            let first = q.page * page_size;
            let page = rows.page(first, page_size);
            if let Some(row) = page.iter().position(|item| item.resource.uid == anchor.uid) {
                let offset = anchor.offset + (row as f32 - anchor.row as f32) * RESOURCE_ROW_HEIGHT;
                scroll = scroll.vertical_scroll_offset(offset.max(0.0));
            }
        }
    }

    let output = scroll.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        if let Some(kind) = &active_kind {
            let page = rows.page(q.page * page_size, page_size);
            Frame::NONE
                .fill(t.card_bg)
                .stroke(Stroke::new(1.0, t.card_border))
                .corner_radius(4)
                .show(ui, |ui| {
                    table(ui, t, kind, &page, selected, q, &mut out);
                });
        } else {
            for kind in &KINDS {
                let id = overview_section_id(context, view.selected_namespace.as_deref(), kind);
                if let Some(value) = expand_all {
                    ui.ctx().data_mut(|data| data.insert_temp(id, value));
                }
                let Some(group) = rows.groups.get(kind) else {
                    continue;
                };
                let mut open = overview_section_open(
                    ui,
                    catalog,
                    &rows,
                    kind,
                    selected,
                    context,
                    view.selected_namespace.as_deref(),
                );
                if let Some(value) = expand_all {
                    open = value;
                }
                Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.card_border))
                    .corner_radius(4)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if super::components::disclosure_header(
                            ui,
                            t,
                            id.with("header"),
                            kind_label(kind),
                            Some(group.count),
                            &mut open,
                            Some("View all"),
                            false,
                        ) {
                            jump = Some(kind_view(kind));
                        }
                        if open {
                            let items = rows.preview(kind);
                            table(ui, t, kind, &items, selected, q, &mut out);
                        }
                    });
                ui.ctx().data_mut(|data| data.insert_temp(id, open));
            }
        }
    });

    if active_kind.is_some() {
        let first = q.page * page_size;
        let page = rows.page(first, page_size);
        let offset = output.state.offset.y;
        let row = ((offset - 34.0).max(0.0) / RESOURCE_ROW_HEIGHT) as usize;
        q.anchor = page.get(row.min(page.len().saturating_sub(1))).map(|item| ScrollAnchor {
            revision: catalog.revision(),
            uid: item.resource.uid.clone(),
            row: row.min(page.len().saturating_sub(1)),
            offset,
            page: q.page,
            search: q.search.clone(),
            exact: q.exact.clone(),
            state: q.state,
            sort: q.sort.clone(),
        });
    } else {
        q.anchor = None;
    }

    if let Some(kind) = jump {
        view.view = kind;
        q.page = 0;
        q.anchor = None;
        q.scroll_to_selection = false;
        out.overview_jump = true;
    }

    if active_kind.is_some() && pages > 1 {
        Frame::NONE
            .fill(t.card_bg)
            .stroke(Stroke::new(1.0, t.card_border))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    caption(
                        ui,
                        t,
                        &format!(
                            "{}–{} of {}",
                            q.page * page_size + 1,
                            (q.page * page_size + page_size).min(rows.len()),
                            rows.len()
                        ),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(q.page + 1 < pages, egui::Button::new("Next")).clicked() {
                            q.page += 1;
                        }
                        caption(ui, t, &format!("{} / {pages}", q.page + 1));
                        if ui.add_enabled(q.page > 0, egui::Button::new("Previous")).clicked() {
                            q.page -= 1;
                        }
                    });
                });
            });
    }
    out
}

fn overview_section_id(context: &str, namespace: Option<&str>, kind: &Kind) -> egui::Id {
    egui::Id::new(("resource_section", context, namespace, kind.as_str()))
}

fn overview_section_open(
    ui: &Ui,
    catalog: &Catalog,
    rows: &MatchingRows<'_>,
    kind: &Kind,
    selected: Option<&str>,
    context: &str,
    namespace: Option<&str>,
) -> bool {
    // The salt is independent of the scroll area's child UI so keyboard and
    // pointer navigation read the same disclosure state.
    let id = overview_section_id(context, namespace, kind);
    ui.ctx().data(|data| data.get_temp::<bool>(id)).unwrap_or_else(|| {
        matches!(kind, Kind::Pod | Kind::Deployment)
            || selected.is_some_and(|uid| {
                catalog.get(uid).is_some_and(|row| row.resource.kind == *kind)
                    && rows.iter().any(|row| row.resource.uid == uid)
            })
    })
}

fn columns(kind: &Kind) -> &'static [(&'static str, f32)] {
    match kind {
        Kind::Pod => &[
            ("Name", 0.28),
            ("Ready", 0.09),
            ("Status", 0.20),
            ("Restarts", 0.10),
            ("Node", 0.15),
            ("Age", 0.10),
            ("", 0.08),
        ],
        Kind::Deployment | Kind::StatefulSet => {
            &[("Name", 0.35), ("Ready", 0.12), ("Image", 0.36), ("Age", 0.17)]
        },
        Kind::DaemonSet => &[
            ("Name", 0.30),
            ("Scheduled", 0.13),
            ("Ready", 0.13),
            ("Image", 0.29),
            ("Age", 0.15),
        ],
        Kind::CronJob => &[
            ("Name", 0.35),
            ("Schedule", 0.25),
            ("State", 0.16),
            ("Active", 0.12),
            ("Age", 0.12),
        ],
        Kind::ReplicaSet => {
            &[("Name", 0.45), ("Ready / desired", 0.23), ("Replicas", 0.17), ("Age", 0.15)]
        },
        Kind::Job => &[
            ("Name", 0.38),
            ("State", 0.20),
            ("Succeeded", 0.15),
            ("Active", 0.12),
            ("Age", 0.15),
        ],
        Kind::Service => &[
            ("Name", 0.27),
            ("Type", 0.16),
            ("Cluster IP", 0.19),
            ("Ports", 0.24),
            ("Age", 0.14),
        ],
        Kind::Ingress => &[("Name", 0.32), ("Class", 0.18), ("Hosts", 0.35), ("Age", 0.15)],
        Kind::NetworkPolicy => {
            &[("Name", 0.38), ("Types", 0.18), ("Pod selector", 0.29), ("Age", 0.15)]
        },
        Kind::ConfigMap => &[("Name", 0.58), ("Keys", 0.27), ("Age", 0.15)],
        Kind::Secret => &[("Name", 0.58), ("Visibility", 0.27), ("Age", 0.15)],
        Kind::PersistentVolumeClaim => &[
            ("Name", 0.32),
            ("Phase", 0.16),
            ("Storage class", 0.23),
            ("Requested", 0.14),
            ("Age", 0.15),
        ],
        Kind::ServiceAccount => &[("Name", 0.55), ("Image pull secrets", 0.30), ("Age", 0.15)],
        Kind::PersistentVolume => &[
            ("Name", 0.37),
            ("Phase", 0.15),
            ("Capacity", 0.15),
            ("Storage class", 0.18),
            ("Age", 0.15),
        ],
        Kind::StorageClass => {
            &[("Name", 0.30), ("Provisioner", 0.33), ("Binding mode", 0.22), ("Age", 0.15)]
        },
        Kind::Role | Kind::ClusterRole => &[("Name", 0.60), ("Rules", 0.25), ("Age", 0.15)],
        Kind::RoleBinding | Kind::ClusterRoleBinding => {
            &[("Name", 0.40), ("Role", 0.30), ("Subjects", 0.15), ("Age", 0.15)]
        },
        Kind::Node => &[
            ("Name", 0.22),
            ("Status", 0.13),
            ("Roles", 0.16),
            ("Version", 0.16),
            ("CPU", 0.10),
            ("Memory", 0.13),
            ("Age", 0.10),
        ],
        _ => &[("Name", 0.58), ("Status", 0.27), ("Age", 0.15)],
    }
}

fn table(
    ui: &mut Ui,
    t: &OvTheme,
    kind: &Kind,
    rows: &[&Row],
    selected: Option<&str>,
    q: &mut Query,
    out: &mut Actions,
) {
    let width = ui.available_width().max(if *kind == Kind::Pod || *kind == Kind::Node {
        680.0
    } else {
        440.0
    });

    let cols = columns(kind);
    egui::ScrollArea::horizontal()
        .id_salt(("resource_table", kind.as_str()))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_min_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (header, _) = ui.allocate_exact_size(Vec2::new(width, 33.0), Sense::hover());
            ui.painter().rect_filled(header, 0, t.background());

            let mut x = header.left();
            for (name, fraction) in cols {
                let w = width * fraction;
                let clip = egui::Rect::from_min_size(
                    egui::pos2(x, header.top()),
                    Vec2::new(w, header.height()),
                );
                ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
                    egui::pos2(x + 12.0, header.center().y),
                    Align2::LEFT_CENTER,
                    *name,
                    FontId::proportional(11.0),
                    t.muted,
                );
                x += w;
            }

            ui.painter()
                .hline(header.x_range(), header.bottom(), Stroke::new(1.0, t.card_border));

            for row in rows {
                ui.push_id(&row.resource.uid, |ui| {
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(width, RESOURCE_ROW_HEIGHT), Sense::click());
                    let is_selected = selected == Some(row.resource.uid.as_str());
                    if !ui.clip_rect().intersects(rect) && !(q.scroll_to_selection && is_selected) {
                        return;
                    }

                    ui.painter().rect_filled(
                        rect,
                        0,
                        if is_selected {
                            t.selection
                        } else if response.hovered() {
                            t.raised
                        } else {
                            t.card_bg
                        },
                    );

                    if is_selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())),
                            0,
                            t.accent,
                        );
                    }

                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom(),
                        Stroke::new(1.0, t.card_border.gamma_multiply(0.6)),
                    );

                    let age = row.age();
                    let cells = std::iter::once((row.resource.name.as_str(), None))
                        .chain(row.cells.iter().map(|cell| (cell.text.as_str(), cell.tone)))
                        .chain(std::iter::once((age.as_str(), None)));
                    let mut x = rect.left();

                    let pointer = ui.input(|input| input.pointer.hover_pos());
                    let mut tooltip = None;

                    for ((text, tone), (label, fraction)) in cells.zip(cols.iter()) {
                        let w = width * fraction;
                        let clip = egui::Rect::from_min_size(
                            egui::pos2(x + 10.0, rect.top()),
                            Vec2::new((w - 18.0).max(0.0), rect.height()),
                        );

                        let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
                        let mut tx = x + 12.0;
                        let (font, color) = if let Some(health) = tone {
                            let color = health.color(t);
                            p.circle_filled(egui::pos2(tx + 3.0, rect.center().y), 3.0, color);
                            tx += 12.0;
                            (
                                FontId::proportional(12.0),
                                if health == Health::Ok { t.value } else { color },
                            )
                        } else {
                            (FontId::monospace(12.0), t.value)
                        };

                        let galley = p.layout_no_wrap(text.to_owned(), font, color);
                        let clipped = galley.size().x > (clip.right() - tx).max(0.0);
                        if pointer
                            .is_some_and(|pos| clip.contains(pos) && ui.clip_rect().contains(pos))
                        {
                            if *label == "Name" {
                                // Namespace is not shown as a column, so this adds context.
                                tooltip = match (clipped, row.resource.namespace.as_deref()) {
                                    (true, Some(ns)) => Some(format!("{} / {}", ns, text)),
                                    (true, None) => Some(text.to_owned()),
                                    (false, Some(ns)) => Some(format!("Namespace: {ns}")),
                                    (false, None) => None,
                                };
                            } else if clipped {
                                tooltip = Some(format!("{label}: {text}"));
                            }
                        }

                        p.galley(
                            egui::pos2(tx, rect.center().y - galley.size().y / 2.0),
                            galley,
                            color,
                        );
                        x += w;
                    }

                    let mut log_clicked = false;
                    if *kind == Kind::Pod
                        && (ui.input(|i| {
                            i.pointer
                                .hover_pos()
                                .is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p))
                        }) || is_selected)
                    {
                        let r = egui::Rect::from_center_size(
                            egui::pos2(rect.right() - width * 0.04, rect.center().y),
                            Vec2::new((width * 0.08 - 6.0).min(48.0).max(1.0), 22.0),
                        );
                        let res = ui.interact(r, ui.id().with("logs"), Sense::click());
                        ui.painter().rect_filled(r, 2, t.card_bg);
                        ui.painter().rect_stroke(
                            r,
                            2,
                            Stroke::new(1.0, t.card_border),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            "Logs",
                            FontId::proportional(10.0),
                            t.link(),
                        );
                        if res.clicked() {
                            out.logs = Some(row.resource.clone());
                            out.select = Some(row.resource.uid.clone());
                            out.inspect = true;
                            log_clicked = true;
                        }
                    }

                    if !log_clicked {
                        if response.double_clicked() {
                            out.select = Some(row.resource.uid.clone());
                            out.inspect = true;
                            out.expand = true;
                        } else if response.clicked() {
                            out.select = Some(row.resource.uid.clone());
                            out.inspect = true;
                        }
                    }

                    if q.scroll_to_selection && is_selected {
                        response.scroll_to_me(Some(Align::Center));
                        q.scroll_to_selection = false;
                    }

                    response.context_menu(|ui| {
                        for (label, value) in [
                            ("Copy name", Some(row.resource.name.as_str())),
                            ("Copy namespace", row.resource.namespace.as_deref()),
                            ("Copy UID", Some(row.resource.uid.as_str())),
                            ("Copy resource version", row.resource.resource_version.as_deref()),
                        ] {
                            if let Some(value) = value.filter(|v| !v.is_empty()) {
                                if ui.button(label).clicked() {
                                    ui.ctx().copy_text(value.to_owned());
                                    ui.close();
                                }
                            }
                        }

                        for ((text, _), (label, _)) in
                            std::iter::once((row.resource.name.as_str(), None))
                                .chain(row.cells.iter().map(|cell| (cell.text.as_str(), cell.tone)))
                                .chain(std::iter::once((age.as_str(), None)))
                                .zip(cols.iter())
                        {
                            // Keep all useful columns available even after the pointer enters the menu.
                            if !matches!(*label, "Name" | "Namespace" | "UID" | "Resource version")
                                && !text.is_empty()
                                && ui.button(format!("Copy {label}")).clicked()
                            {
                                ui.ctx().copy_text(text.to_owned());
                                ui.close();
                            }
                        }
                    });

                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if let Some(tooltip) = tooltip {
                        response.on_hover_text(tooltip);
                    }
                });
            }
        });
}
