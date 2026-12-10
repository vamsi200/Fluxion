use crate::{
    activity::{ContainerTarget, RawLog, ResourceKind, ResourceRef},
    app::state::ObjectType,
    db::{
        capture::{self, Action, Config, Manual, PodChoice, Rule, StreamStatus},
        history,
    },
    model::resource::Pod,
};
use futures::{AsyncBufReadExt, StreamExt};
use k8s_openapi::{
    api::{apps::v1::ReplicaSet, batch::v1::Job, core::v1::Pod as KubePod},
    apimachinery::pkg::apis::meta::v1::OwnerReference,
    jiff::Timestamp,
};
use kube::{Api, Client, api::LogParams};
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::watch, task::JoinHandle};

type DbPool = Pool<SqliteConnectionManager>;

const MAX_STREAMS: usize = 32;
const MAX_LINE: usize = 1024 * 1024;
const MAX_BATCH_BYTES: usize = 256 * 1024;
const DISCOVERY_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Target {
    source: ContainerTarget,
    restart: i32,
    owner: Option<(String, String)>,
}

fn eligible(pod: &Pod, cluster: i64) -> Vec<Target> {
    if matches!(pod.status.as_deref(), Some("Succeeded" | "Failed")) {
        return vec![];
    }

    let Some(statuses) = pod
        .pod_status
        .as_ref()
        .and_then(|s| s.container_statuses.as_ref())
    else {
        return vec![];
    };

    pod.containers
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|c| {
            let s = statuses.iter().find(|s| s.name == c.name)?;

            if s.state.as_ref().and_then(|s| s.running.as_ref()).is_none() {
                return None;
            }

            let id = s.container_id.clone().filter(|s| !s.is_empty())?;

            Some(Target {
                source: ContainerTarget {
                    cluster_id: cluster,
                    namespace: pod.namespace.clone(),
                    pod_uid: pod.uid.clone(),
                    pod_name: pod.name.clone(),
                    container_name: c.name.clone(),
                    container_id: Some(id),
                },
                restart: s.restart_count,
                owner: controller(pod.owner_references.as_deref())
                    .map(|o| (o.kind.clone(), o.uid.clone())),
            })
        })
        .collect()
}

pub fn pod_choices(pods: &[Pod]) -> Vec<PodChoice> {
    let mut out: Vec<_> = pods
        .iter()
        .filter(|p| !matches!(p.status.as_deref(), Some("Succeeded" | "Failed")))
        .map(|p| PodChoice {
            uid: p.uid.clone(),
            namespace: p.namespace.clone(),
            name: p.name.clone(),
            containers: p
                .containers
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            status: p.status.clone().unwrap_or_else(|| "Unknown".into()),
            owner: controller(p.owner_references.as_deref())
                .map(|o| format!("{} {}", o.kind, o.name))
                .unwrap_or_default(),
        })
        .collect();

    out.sort_by(|a, b| (&a.namespace, &a.name, &a.uid).cmp(&(&b.namespace, &b.name, &b.uid)));

    out
}

pub fn workloads(snapshots: &HashMap<ResourceKind, ObjectType>) -> Vec<ResourceRef> {
    let mut out = vec![];

    macro_rules! push {
        ($objects: expr, $kind: expr, $ns: expr) => {
            for obj in $objects.iter() {
                if let Some(ns) = ($ns)(obj) {
                    out.push(ResourceRef {
                        kind: $kind,
                        uid: obj.uid.clone(),
                        namespace: Some(ns),
                        name: obj.name.clone(),
                        resource_version: obj.resource_version.clone(),
                    });
                }
            }
        };
    }

    for objects in snapshots.values() {
        match objects {
            ObjectType::Deployments(v) => push!(
                v,
                ResourceKind::Deployment,
                |o: &crate::model::resource::Deployment| Some(o.namespace.clone())
            ),
            ObjectType::StatefulSets(v) => push!(
                v,
                ResourceKind::StatefulSet,
                |o: &crate::model::resource::StatefulSet| o.namespace.clone()
            ),
            ObjectType::DaemonSets(v) => push!(
                v,
                ResourceKind::DaemonSet,
                |o: &crate::model::resource::DaemonSet| Some(o.namespace.clone())
            ),
            ObjectType::CronJobs(v) => push!(
                v,
                ResourceKind::CronJob,
                |o: &crate::model::resource::CronJob| o.namespace.clone()
            ),
            _ => {}
        }
    }

    out.sort_by(|a, b| {
        (&a.namespace, &a.kind, &a.name, &a.uid).cmp(&(&b.namespace, &b.kind, &b.name, &b.uid))
    });

    out
}

fn controller(owners: Option<&[OwnerReference]>) -> Option<&OwnerReference> {
    owners
        .unwrap_or_default()
        .iter()
        .find(|o| o.controller == Some(true))
}

fn rule_matches(r: &Rule, ns: &str, owner: &OwnerReference) -> bool {
    r.namespace == ns && r.kind.as_str() == owner.kind && r.uid == owner.uid
}

#[derive(Default)]
struct Discovery {
    desired: HashSet<Target>,
    matches: HashMap<i64, Vec<String>>,
    error: String,
}

async fn parent(
    client: &Client,
    ns: &str,
    o: &OwnerReference,
) -> anyhow::Result<Option<OwnerReference>> {
    let meta = match o.kind.as_str() {
        "ReplicaSet" => {
            Api::<ReplicaSet>::namespaced(client.clone(), ns)
                .get(&o.name)
                .await?
                .metadata
        }
        "Job" => {
            Api::<Job>::namespaced(client.clone(), ns)
                .get(&o.name)
                .await?
                .metadata
        }
        _ => return Ok(None),
    };

    anyhow::ensure!(
        meta.uid.as_deref() == Some(o.uid.as_str()),
        "Owner UID changed"
    );

    Ok(controller(meta.owner_references.as_deref()).cloned())
}

async fn discover(client: Client, cluster: i64, pods: Arc<Vec<Pod>>, config: Config) -> Discovery {
    let mut out = Discovery::default();
    let deadline = Instant::now() + Duration::from_secs(9);
    let mut parents: HashMap<(String, String, String), Option<OwnerReference>> = HashMap::new();

    for r in &config.rules {
        out.matches.insert(r.id, vec![]);
    }

    for pod in pods.iter() {
        if matches!(pod.status.as_deref(), Some("Succeeded" | "Failed")) {
            continue;
        }

        let mut enabled_rule = false;

        if let Some(owner) = controller(pod.owner_references.as_deref()) {
            let direct = config
                .rules
                .iter()
                .filter(|r| rule_matches(r, &pod.namespace, owner));

            for r in direct {
                out.matches.entry(r.id).or_default().push(pod.uid.clone());
                enabled_rule |= r.enabled;
            }

            let parent_kind = match owner.kind.as_str() {
                "ReplicaSet" => Some(ResourceKind::Deployment),
                "Job" => Some(ResourceKind::CronJob),
                _ => None,
            };

            if parent_kind.as_ref().is_some_and(|kind| {
                config
                    .rules
                    .iter()
                    .any(|r| &r.kind == kind && r.namespace == pod.namespace)
            }) {
                let key = (pod.namespace.clone(), owner.kind.clone(), owner.uid.clone());

                if !parents.contains_key(&key) {
                    let budget = deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_secs(2));

                    let p =
                        tokio::time::timeout(budget, parent(&client, &pod.namespace, owner)).await;

                    let p = match p {
                        Ok(Ok(p)) => p,
                        Ok(Err(e)) => {
                            out.error = format!(
                                "Owner lookup failed for {}/{}: {e}",
                                pod.namespace, owner.name
                            );
                            None
                        }
                        Err(_) => {
                            out.error =
                                "Owner lookup timed out; affected rules are not applied".into();
                            None
                        }
                    };

                    parents.insert(key.clone(), p);
                }

                if let Some(Some(p)) = parents.get(&key) {
                    for r in config
                        .rules
                        .iter()
                        .filter(|r| rule_matches(r, &pod.namespace, p))
                    {
                        out.matches.entry(r.id).or_default().push(pod.uid.clone());
                        enabled_rule |= r.enabled;
                    }
                }
            }
        }

        if config.policy.enabled {
            for t in eligible(pod, cluster) {
                if enabled_rule
                    || config.manual.contains(&Manual {
                        uid: pod.uid.clone(),
                        container: t.source.container_name.clone(),
                    })
                {
                    out.desired.insert(t);
                }
            }
        }
    }

    out
}

struct Worker {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
    state: Arc<Mutex<String>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Lookup(JoinHandle<Discovery>);

impl Drop for Lookup {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Default)]
pub struct Supervisor {
    workers: HashMap<Target, Worker>,
    lookup: Option<Lookup>,
    last: Option<Instant>,
    pub matches: HashMap<i64, Vec<String>>,
    pub error: String,
    queued: Vec<Target>,
    last_pods: Option<Arc<Vec<Pod>>>,
    live: HashSet<Target>,
}

impl Supervisor {
    pub fn status(&self) -> Vec<StreamStatus> {
        let row = |t: &Target, state: String| StreamStatus {
            uid: t.source.pod_uid.clone(),
            namespace: t.source.namespace.clone(),
            pod: t.source.pod_name.clone(),
            container: t.source.container_name.clone(),
            state,
        };

        let mut out: Vec<_> = self
            .workers
            .iter()
            .map(|(t, w)| {
                row(
                    t,
                    w.state
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_else(|_| "Status unavailable".into()),
                )
            })
            .chain(
                self.queued
                    .iter()
                    .map(|t| row(t, "Queued · stream limit".into())),
            )
            .collect();

        out.sort_by(|a, b| {
            (&a.namespace, &a.pod, &a.container).cmp(&(&b.namespace, &b.pod, &b.container))
        });

        out
    }

    async fn stop_where(&mut self, mut predicate: impl FnMut(&Target) -> bool) {
        let keys: Vec<_> = self
            .workers
            .keys()
            .filter(|t| predicate(t))
            .cloned()
            .collect();

        let mut old = vec![];

        for key in keys {
            if let Some(w) = self.workers.remove(&key) {
                let _ = w.stop.send(true);
                old.push(w);
            }
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);

        for mut w in old {
            if tokio::time::timeout_at(deadline, &mut w.task)
                .await
                .is_err()
            {
                w.task.abort();
                let _ = (&mut w.task).await;
            }
        }
    }

    pub async fn stop(&mut self) {
        self.lookup = None;
        self.stop_where(|_| true).await;
        self.matches.clear();
        self.queued.clear();
        self.error.clear();
        self.last = None;
        self.last_pods = None;
        self.live.clear();
    }

    pub async fn prepare_change(&mut self, action: &Action) {
        self.lookup = None;
        self.last = None;
        self.queued.clear();

        match action {
            Action::Manual {
                targets,
                start: false,
            } => {
                let keys: HashSet<_> = targets.iter().cloned().collect();

                self.stop_where(|t| {
                    keys.contains(&Manual {
                        uid: t.source.pod_uid.clone(),
                        container: t.source.container_name.clone(),
                    })
                })
                .await;
            }
            Action::ToggleRule { id, enabled: false } | Action::DeleteRule(id) => {
                let uids: HashSet<_> = self
                    .matches
                    .get(id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .collect();

                self.stop_where(|t| uids.contains(&t.source.pod_uid)).await;
            }
            Action::Policy(p) if !p.enabled => self.stop_where(|_| true).await,
            _ => {}
        }
    }

    pub async fn tick(
        &mut self,
        client: &Client,
        cluster: i64,
        pods: Arc<Vec<Pod>>,
        config: &Config,
        pool: &DbPool,
    ) {
        if config.rules.is_empty() && config.manual.is_empty() {
            if !self.workers.is_empty() || self.lookup.is_some() || !self.queued.is_empty() {
                self.stop().await;
            }
            return;
        }

        if self
            .last_pods
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &pods))
        {
            let live: HashSet<_> = pods.iter().flat_map(|p| eligible(p, cluster)).collect();

            self.stop_where(|t| !live.contains(t)).await;
            self.queued.retain(|t| live.contains(t));
            self.live = live;
            self.last_pods = Some(pods.clone());
        }

        let finished: HashSet<_> = self
            .workers
            .iter()
            .filter(|(_, w)| w.task.is_finished())
            .map(|(t, _)| t.clone())
            .collect();

        if !finished.is_empty() {
            self.stop_where(|t| finished.contains(t)).await;
            self.error = "A capture task ended unexpectedly; retrying reconciliation".into();
        }

        if !config.policy.enabled {
            self.stop_where(|_| true).await;
        }

        if self.lookup.as_ref().is_some_and(|l| l.0.is_finished()) {
            let mut job = self.lookup.take().unwrap();

            match (&mut job.0).await {
                Ok(mut result) => {
                    result
                        .desired
                        .retain(|t| self.live.contains(t) && config.policy.enabled);
                    self.matches = result.matches;
                    self.error = result.error;
                    self.stop_where(|t| !result.desired.contains(t)).await;

                    let mut missing: Vec<_> = result
                        .desired
                        .into_iter()
                        .filter(|t| !self.workers.contains_key(t))
                        .collect();

                    missing.sort_by(|a, b| {
                        (
                            &a.source.namespace,
                            &a.source.pod_name,
                            &a.source.container_name,
                            &a.source.pod_uid,
                        )
                            .cmp(&(
                                &b.source.namespace,
                                &b.source.pod_name,
                                &b.source.container_name,
                                &b.source.pod_uid,
                            ))
                    });

                    self.queued.clear();

                    for t in missing {
                        if self.workers.len() >= MAX_STREAMS {
                            self.queued.push(t);
                            continue;
                        }

                        self.workers
                            .insert(t.clone(), spawn_worker(client.clone(), pool.clone(), t));
                    }
                }
                Err(e) => {
                    self.error = format!("Capture discovery cancelled: {e}");
                    self.stop_where(|_| true).await;
                    self.matches.clear();
                    self.queued.clear();
                }
            }
        }

        if self.lookup.is_none() && self.last.is_none_or(|t| t.elapsed() >= DISCOVERY_INTERVAL) {
            self.last = Some(Instant::now());

            if config.rules.is_empty() && config.manual.is_empty() {
                return;
            }

            let client = client.clone();
            let config = config.clone();

            self.lookup = Some(Lookup(tokio::spawn(async move {
                match tokio::time::timeout(
                    Duration::from_secs(12),
                    discover(client, cluster, pods, config),
                )
                .await
                {
                    Ok(r) => r,
                    Err(_) => Discovery {
                        error:
                            "Owner discovery timed out; capture suspended until next reconciliation"
                                .into(),
                        ..Default::default()
                    },
                }
            })));
        }
    }
}

fn status(state: &Mutex<String>, value: impl Into<String>) {
    if let Ok(mut s) = state.lock() {
        *s = value.into();
    }
}

fn activity(pool: &DbPool, t: &Target, category: &str, detail: &str) {
    let result = (|| -> anyhow::Result<()> {
        let db = pool.get_timeout(Duration::from_millis(500))?;
        let previous: i64 = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;

        db.busy_timeout(Duration::from_millis(500))?;

        let result = db.execute(
            "INSERT INTO history_activity(cluster_id,observed_at,category,kind,uid,namespace,name,detail) VALUES(?1,?2,?3,'Pod',?4,?5,?6,?7)",
            rusqlite::params![
                t.source.cluster_id,
                history::now(),
                category,
                t.source.pod_uid,
                t.source.namespace,
                t.source.pod_name,
                format!("{}: {detail}", t.source.container_name)
            ],
        );

        let _ = db.busy_timeout(Duration::from_millis(previous.max(0) as u64));

        result?;

        Ok(())
    })();

    if let Err(e) = result {
        log::warn!("Capture activity write failed: {e}");
    }
}

fn flush(pool: &DbPool, t: &Target, logs: &mut Vec<RawLog>) -> anyhow::Result<()> {
    if logs.is_empty() {
        return Ok(());
    }

    let mut db = pool.get_timeout(Duration::from_millis(500))?;
    let previous: i64 = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;

    db.busy_timeout(Duration::from_millis(500))?;

    let result = capture::write(&mut db, &t.source, t.restart, logs);

    let _ = db.busy_timeout(Duration::from_millis(previous.max(0) as u64));

    result?;

    logs.clear();

    Ok(())
}

async fn validate(api: &Api<KubePod>, t: &Target) -> anyhow::Result<()> {
    let p = api.get(&t.source.pod_name).await?;

    anyhow::ensure!(
        p.metadata.uid.as_deref() == Some(t.source.pod_uid.as_str()),
        "Pod UID changed"
    );
    anyhow::ensure!(
        controller(p.metadata.owner_references.as_deref()).map(|o| (o.kind.clone(), o.uid.clone()))
            == t.owner,
        "Pod controller changed"
    );

    let s = p
        .status
        .as_ref()
        .and_then(|s| s.container_statuses.as_ref())
        .and_then(|ss| ss.iter().find(|s| s.name == t.source.container_name));

    anyhow::ensure!(
        s.is_some_and(|s| s.container_id == t.source.container_id
            && s.restart_count == t.restart
            && s.state.as_ref().and_then(|s| s.running.as_ref()).is_some()),
        "Container instance changed"
    );

    Ok(())
}

async fn stream_once(
    client: &Client,
    pool: &DbPool,
    t: &Target,
    stop: &mut watch::Receiver<bool>,
    state: &Mutex<String>,
) -> anyhow::Result<()> {
    let api = Api::<KubePod>::namespaced(client.clone(), &t.source.namespace);

    let start = chrono::Utc::now();

    let params = LogParams {
        follow: true,
        timestamps: true,
        container: Some(t.source.container_name.clone()),
        since_time: Some(Timestamp::from_millisecond(start.timestamp_millis())?),
        ..Default::default()
    };

    let open = async {
        validate(&api, t).await?;

        let stream = api.log_stream(&t.source.pod_name, &params).await?;

        validate(&api, t).await?;

        Ok::<_, anyhow::Error>(stream)
    };

    let stream = tokio::select! {
        _ = stop.changed() => return Ok(()),
        r = tokio::time::timeout(Duration::from_secs(15), open) => r??,
    };

    status(state, "Capturing");

    let mut lines = stream.lines();
    let mut buffer = Vec::new();
    let mut bytes = 0usize;
    let mut skipped = 0u64;
    let mut last_report = Instant::now();

    let mut tick = tokio::time::interval(Duration::from_millis(250));

    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let outcome = loop {
        tokio::select! {
            biased;
            _ = stop.changed() => break Ok(()),
            _ = tick.tick() => {
                flush(pool, t, &mut buffer)?;
                bytes = 0;

                if skipped > 0 && last_report.elapsed() >= Duration::from_secs(5) {
                    activity(
                        pool,
                        t,
                        "capture_gap",
                        &format!("Skipped {skipped} oversized or untimestamped log lines"),
                    );
                    skipped = 0;
                    last_report = Instant::now();
                }
            },
            line = lines.next() => match line {
                Some(Ok(line)) => {
                    if line.len() > MAX_LINE {
                        skipped += 1;
                        continue;
                    }

                    let Some(ts) = line
                        .split_once(' ')
                        .and_then(|(prefix, _)| chrono::DateTime::parse_from_rfc3339(prefix).ok())
                    else {
                        skipped += 1;
                        continue;
                    };

                    if ts.with_timezone(&chrono::Utc) < start {
                        continue;
                    }

                    if bytes + line.len() > MAX_BATCH_BYTES {
                        flush(pool, t, &mut buffer)?;
                        bytes = 0;
                    }

                    bytes += line.len();

                    buffer.push(RawLog {
                        timestamp: ts.timestamp_millis(),
                        message: line,
                    });

                    if buffer.len() >= crate::LOG_BATCH_SIZE || bytes >= MAX_BATCH_BYTES {
                        flush(pool, t, &mut buffer)?;
                        bytes = 0;
                    }
                }
                Some(Err(e)) => break Err(anyhow::anyhow!("Log stream failed: {e}")),
                None => break Err(anyhow::anyhow!("Log stream closed")),
            }
        }
    };

    flush(pool, t, &mut buffer)?;

    if skipped > 0 {
        activity(
            pool,
            t,
            "capture_gap",
            &format!("Skipped {skipped} oversized or untimestamped log lines"),
        );
    }

    outcome
}

fn spawn_worker(client: Client, pool: DbPool, t: Target) -> Worker {
    let (stop, mut rx) = watch::channel(false);
    let state = Arc::new(Mutex::new("Connecting".into()));
    let state_task = state.clone();

    let task = tokio::spawn(async move {
        activity(
            &pool,
            &t,
            "capture_start",
            "Explicit capture stream scheduled",
        );

        while !*rx.borrow() {
            status(&state_task, "Connecting");

            if let Err(e) = stream_once(&client, &pool, &t, &mut rx, &state_task).await {
                status(&state_task, format!("Retrying: {e}"));
                activity(
                    &pool,
                    &t,
                    "capture_gap",
                    &format!("Capture interrupted: {e}"),
                );
            }

            if *rx.borrow() {
                break;
            }

            tokio::select! {
                _ = rx.changed() => {},
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }

        status(&state_task, "Stopped");
        activity(&pool, &t, "capture_stop", "Capture stream stopped");
    });

    Worker { stop, task, state }
}
