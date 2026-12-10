use crate::{
    activity::{ContainerTarget, RawLog, ResourceKind, ResourceRef},
    cluster::init::{compress_object, decompress_object},
    db::history,
};
use rusqlite::{Connection, TransactionBehavior, params};
use std::collections::{HashMap, HashSet};

const MIB: i64 = 1024 * 1024;
const DAY: i64 = 86_400_000;

pub const BATCH_PAGE: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub enabled: bool,
    pub days: i64,
    pub pod_mib: i64,
    pub total_mib: i64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: true,
            days: 3,
            pod_mib: 100,
            total_mib: 1024,
        }
    }
}

impl Policy {
    fn validate(self) -> anyhow::Result<()> {
        anyhow::ensure!(
            (1..=365).contains(&self.days)
                && (1..=10240).contains(&self.pod_mib)
                && (1..=102400).contains(&self.total_mib)
                && self.pod_mib <= self.total_mib,
            "Invalid raw-log retention limits"
        );

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Manual {
    pub uid: String,
    pub container: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub kind: ResourceKind,
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub policy: Policy,
    pub manual: HashSet<Manual>,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub struct PodChoice {
    pub uid: String,
    pub namespace: String,
    pub name: String,
    pub containers: Vec<String>,
    pub status: String,
    pub owner: String,
}

#[derive(Debug, Clone)]
pub struct StreamStatus {
    pub uid: String,
    pub namespace: String,
    pub pod: String,
    pub container: String,
    pub state: String,
}

#[derive(Debug, Clone, Default)]
pub struct View {
    pub available: bool,
    pub synchronized: bool,
    pub config: Config,
    pub pods: Vec<PodChoice>,
    pub workloads: Vec<ResourceRef>,
    pub streams: Vec<StreamStatus>,
    pub matches: HashMap<i64, Vec<String>>,
    pub discovery_error: String,
    pub bytes: i64,
    pub lines: i64,
}

#[derive(Debug, Clone, Default)]
pub struct LogQuery {
    pub namespace: String,
    pub pod: String,
    pub container: String,
    pub uid: String,
    pub before: Option<i64>,
    pub from: Option<i64>,
    pub until: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Batch {
    pub id: i64,
    pub uid: String,
    pub namespace: String,
    pub pod: String,
    pub container: String,
    pub container_id: Option<String>,
    pub logs: Vec<RawLog>,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub batches: Vec<Batch>,
    pub next: Option<i64>,
    pub anchor: i64,
}

#[derive(Debug)]
pub enum Action {
    View,
    Manual { targets: Vec<Manual>, start: bool },
    AddRule(ResourceRef),
    ToggleRule { id: i64, enabled: bool },
    DeleteRule(i64),
    Policy(Policy),
    Logs(LogQuery),
}

#[derive(Debug)]
pub enum Response {
    View(View),
    Logs(Page),
    Saved,
}

pub fn init(db: &Connection) -> anyhow::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS capture_policy(singleton INTEGER PRIMARY KEY CHECK(singleton=1), enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), days INTEGER NOT NULL CHECK(days BETWEEN 1 AND 365), pod_mib INTEGER NOT NULL CHECK(pod_mib>0), total_mib INTEGER NOT NULL CHECK(total_mib>=pod_mib));
        INSERT OR IGNORE INTO capture_policy VALUES(1,1,3,100,1024);
        CREATE TABLE IF NOT EXISTS capture_manual(cluster_id INTEGER NOT NULL, pod_uid TEXT NOT NULL, container_name TEXT NOT NULL, PRIMARY KEY(cluster_id,pod_uid,container_name));
        CREATE TABLE IF NOT EXISTS capture_rules(id INTEGER PRIMARY KEY AUTOINCREMENT, cluster_id INTEGER NOT NULL, kind TEXT NOT NULL, owner_uid TEXT NOT NULL, namespace TEXT NOT NULL, name TEXT NOT NULL, enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), UNIQUE(cluster_id,kind,owner_uid));
        CREATE TABLE IF NOT EXISTS capture_sequence(singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_id INTEGER NOT NULL);
        INSERT OR IGNORE INTO capture_sequence SELECT 1, COALESCE(MAX(id),0) FROM log_batches;",
    )?;

    for column in ["namespace", "pod_name", "captured_at"] {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('log_batches') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;

        if !exists {
            let ty = if column == "captured_at" {
                "INTEGER"
            } else {
                "TEXT"
            };

            db.execute_batch(&format!("ALTER TABLE log_batches ADD COLUMN {column} {ty}"))?;
        }
    }

    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_capture_time ON log_batches(captured_at,id) WHERE captured_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_capture_scope ON log_batches(cluster_id,id DESC) WHERE captured_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_capture_namespace ON log_batches(cluster_id,namespace,id DESC) WHERE captured_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_capture_pod ON log_batches(cluster_id,pod_uid,id DESC) WHERE captured_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_capture_id ON log_batches(id) WHERE captured_at IS NOT NULL;
        CREATE TABLE IF NOT EXISTS capture_usage(cluster_id INTEGER NOT NULL,pod_uid TEXT NOT NULL,bytes INTEGER NOT NULL,lines INTEGER NOT NULL,PRIMARY KEY(cluster_id,pod_uid));
        CREATE TABLE IF NOT EXISTS capture_totals(singleton INTEGER PRIMARY KEY CHECK(singleton=1),bytes INTEGER NOT NULL);
        INSERT OR IGNORE INTO capture_totals VALUES(1,0);
        CREATE TRIGGER IF NOT EXISTS capture_usage_insert AFTER INSERT ON log_batches WHEN NEW.captured_at IS NOT NULL BEGIN
            INSERT INTO capture_usage VALUES(NEW.cluster_id,NEW.pod_uid,length(NEW.data),NEW.line_count) ON CONFLICT(cluster_id,pod_uid) DO UPDATE SET bytes=bytes+excluded.bytes,lines=lines+excluded.lines;
            UPDATE capture_totals SET bytes=bytes+length(NEW.data) WHERE singleton=1;
        END;
        CREATE TRIGGER IF NOT EXISTS capture_usage_delete AFTER DELETE ON log_batches WHEN OLD.captured_at IS NOT NULL BEGIN
            UPDATE capture_usage SET bytes=bytes-length(OLD.data),lines=lines-OLD.line_count WHERE cluster_id=OLD.cluster_id AND pod_uid=OLD.pod_uid;
            DELETE FROM capture_usage WHERE cluster_id=OLD.cluster_id AND pod_uid=OLD.pod_uid AND lines<=0;
            UPDATE capture_totals SET bytes=bytes-length(OLD.data) WHERE singleton=1;
        END;",
    )?;

    db.execute_batch(
        "BEGIN IMMEDIATE;
        DELETE FROM capture_usage;
        INSERT INTO capture_usage SELECT cluster_id,pod_uid,SUM(length(data)),SUM(line_count) FROM log_batches WHERE captured_at IS NOT NULL GROUP BY cluster_id,pod_uid;
        UPDATE capture_totals SET bytes=(SELECT COALESCE(SUM(bytes),0) FROM capture_usage) WHERE singleton=1;
        COMMIT;",
    )?;

    Ok(())
}

pub fn policy(db: &Connection) -> rusqlite::Result<Policy> {
    db.query_row(
        "SELECT enabled,days,pod_mib,total_mib FROM capture_policy WHERE singleton=1",
        [],
        |r| {
            Ok(Policy {
                enabled: r.get(0)?,
                days: r.get(1)?,
                pod_mib: r.get(2)?,
                total_mib: r.get(3)?,
            })
        },
    )
}

pub fn config(db: &Connection, cluster: i64) -> anyhow::Result<Config> {
    let mut c = Config {
        policy: policy(db)?,
        ..Default::default()
    };

    let mut stmt =
        db.prepare("SELECT pod_uid,container_name FROM capture_manual WHERE cluster_id=?1")?;

    c.manual = stmt
        .query_map([cluster], |r| {
            Ok(Manual {
                uid: r.get(0)?,
                container: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut stmt = db.prepare("SELECT id,kind,owner_uid,namespace,name,enabled FROM capture_rules WHERE cluster_id=?1 ORDER BY id")?;

    c.rules = stmt
        .query_map([cluster], |r| {
            Ok(Rule {
                id: r.get(0)?,
                kind: r.get(1)?,
                uid: r.get(2)?,
                namespace: r.get(3)?,
                name: r.get(4)?,
                enabled: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    Ok(c)
}

pub fn manual(
    db: &mut Connection,
    cluster: i64,
    targets: &[Manual],
    start: bool,
) -> anyhow::Result<()> {
    let tx = db.transaction()?;

    for t in targets {
        if start {
            tx.execute(
                "INSERT OR IGNORE INTO capture_manual VALUES(?1,?2,?3)",
                params![cluster, t.uid, t.container],
            )?;
        } else {
            tx.execute(
                "DELETE FROM capture_manual WHERE cluster_id=?1 AND pod_uid=?2 AND container_name=?3",
                params![cluster, t.uid, t.container],
            )?;
        }
    }

    tx.commit()?;

    Ok(())
}

pub fn add_rule(db: &Connection, cluster: i64, r: &ResourceRef) -> anyhow::Result<()> {
    anyhow::ensure!(
        matches!(
            r.kind,
            ResourceKind::Deployment
                | ResourceKind::StatefulSet
                | ResourceKind::DaemonSet
                | ResourceKind::CronJob
        ),
        "Unsupported workload kind"
    );

    let ns = r
        .namespace
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Workload namespace is missing"))?;

    db.execute(
        "INSERT INTO capture_rules(cluster_id,kind,owner_uid,namespace,name,enabled) VALUES(?1,?2,?3,?4,?5,0)",
        params![cluster, r.kind, r.uid, ns, r.name],
    )?;

    Ok(())
}

pub fn toggle_rule(db: &Connection, cluster: i64, id: i64, enabled: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        db.execute(
            "UPDATE capture_rules SET enabled=?1 WHERE cluster_id=?2 AND id=?3",
            params![enabled, cluster, id]
        )? == 1,
        "Rule not found"
    );

    Ok(())
}

pub fn delete_rule(db: &Connection, cluster: i64, id: i64) -> anyhow::Result<()> {
    anyhow::ensure!(
        db.execute(
            "DELETE FROM capture_rules WHERE cluster_id=?1 AND id=?2",
            params![cluster, id]
        )? == 1,
        "Rule not found"
    );

    Ok(())
}

pub fn remove_absent(
    db: &mut Connection,
    cluster: i64,
    pods: &[crate::model::resource::Pod],
) -> anyhow::Result<()> {
    let present: HashSet<_> = pods
        .iter()
        .filter(|p| !matches!(p.status.as_deref(), Some("Succeeded" | "Failed")))
        .flat_map(|p| {
            p.containers
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(move |c| (p.uid.as_str(), c.name.as_str()))
        })
        .collect();

    let stale: Vec<_> = config(db, cluster)?
        .manual
        .into_iter()
        .filter(|m| !present.contains(&(m.uid.as_str(), m.container.as_str())))
        .collect();

    if !stale.is_empty() {
        manual(db, cluster, &stale, false)?;
    }

    Ok(())
}

pub fn save_policy(db: &mut Connection, p: Policy) -> anyhow::Result<()> {
    p.validate()?;

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    tx.execute(
        "UPDATE capture_policy SET enabled=?1,days=?2,pod_mib=?3,total_mib=?4 WHERE singleton=1",
        params![p.enabled, p.days, p.pod_mib, p.total_mib],
    )?;

    prune_inner(&tx, p, history::now())?;

    tx.commit()?;

    Ok(())
}

fn prune_inner(db: &Connection, p: Policy, at: i64) -> anyhow::Result<()> {
    db.execute(
        "DELETE FROM log_batches WHERE captured_at IS NOT NULL AND captured_at < ?1",
        [at - p.days * DAY],
    )?;

    db.execute(
        "DELETE FROM log_batches WHERE id IN (SELECT id FROM (SELECT id,SUM(length(data)) OVER(PARTITION BY cluster_id,pod_uid ORDER BY id DESC ROWS UNBOUNDED PRECEDING) AS used FROM log_batches WHERE captured_at IS NOT NULL) WHERE used>?1)",
        [p.pod_mib * MIB],
    )?;

    db.execute(
        "DELETE FROM log_batches WHERE id IN (SELECT id FROM (SELECT id,SUM(length(data)) OVER(ORDER BY id DESC ROWS UNBOUNDED PRECEDING) AS used FROM log_batches WHERE captured_at IS NOT NULL) WHERE used>?1)",
        [p.total_mib * MIB],
    )?;

    Ok(())
}

pub fn prune(db: &mut Connection) -> anyhow::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let p = policy(&tx)?;

    prune_inner(&tx, p, history::now())?;

    tx.commit()?;

    Ok(())
}

pub fn stats(db: &Connection, cluster: i64) -> rusqlite::Result<(i64, i64)> {
    db.query_row(
        "SELECT COALESCE(SUM(bytes),0),COALESCE(SUM(lines),0) FROM capture_usage WHERE cluster_id=?1",
        [cluster],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

pub(crate) fn write(
    db: &mut Connection,
    target: &ContainerTarget,
    restart: i32,
    logs: &[RawLog],
) -> anyhow::Result<()> {
    if logs.is_empty() {
        return Ok(());
    }

    let data = compress_object(logs)?;
    let first = logs.iter().map(|l| l.timestamp).min().unwrap();
    let last = logs.iter().map(|l| l.timestamp).max().unwrap();

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let p = policy(&tx)?;

    anyhow::ensure!(
        p.enabled && history::enabled(&tx, target.cluster_id)?,
        "Raw-log capture is disabled or cluster identity is unverified"
    );

    tx.execute(
        "UPDATE capture_sequence SET last_id=MAX(last_id,(SELECT COALESCE(MAX(id),0) FROM log_batches))+1 WHERE singleton=1",
        [],
    )?;

    tx.execute(
        "INSERT INTO log_batches(id,cluster_id,pod_uid,container_name,container_id,restart_count,first_timestamp,last_timestamp,line_count,data,namespace,pod_name,captured_at) SELECT last_id,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12 FROM capture_sequence WHERE singleton=1",
        params![
            target.cluster_id,
            target.pod_uid,
            target.container_name,
            target.container_id,
            restart,
            first,
            last,
            logs.len() as i64,
            data,
            target.namespace,
            target.pod_name,
            history::now()
        ],
    )?;

    loop {
        let bytes: i64 = tx.query_row(
            "SELECT COALESCE((SELECT bytes FROM capture_usage WHERE cluster_id=?1 AND pod_uid=?2),0)",
            params![target.cluster_id, target.pod_uid],
            |r| r.get(0),
        )?;

        if bytes <= p.pod_mib * MIB {
            break;
        }

        anyhow::ensure!(
            tx.execute(
                "DELETE FROM log_batches WHERE id=(SELECT id FROM log_batches WHERE cluster_id=?1 AND pod_uid=?2 AND captured_at IS NOT NULL ORDER BY id LIMIT 1)",
                params![target.cluster_id, target.pod_uid]
            )? == 1,
            "Capture usage counter mismatch"
        );
    }

    loop {
        let bytes: i64 = tx.query_row(
            "SELECT bytes FROM capture_totals WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;

        if bytes <= p.total_mib * MIB {
            break;
        }

        anyhow::ensure!(
            tx.execute(
                "DELETE FROM log_batches WHERE id=(SELECT id FROM log_batches WHERE captured_at IS NOT NULL ORDER BY id LIMIT 1)",
                []
            )? == 1,
            "Capture total counter mismatch"
        );
    }

    tx.commit()?;

    Ok(())
}

pub fn query(db: &Connection, cluster: i64, q: &LogQuery) -> anyhow::Result<Page> {
    anyhow::ensure!(
        history::enabled(db, cluster)?,
        "Cluster identity is unverified"
    );

    anyhow::ensure!(
        !matches!((q.from, q.until), (Some(a), Some(b)) if a > b),
        "Start time is after end time"
    );

    let mut stmt = db.prepare("SELECT id,pod_uid,namespace,pod_name,container_name,container_id,data FROM log_batches WHERE cluster_id=?1 AND captured_at IS NOT NULL AND (?2='' OR namespace=?2) AND (?3='' OR instr(lower(pod_name),lower(?3))>0) AND (?4='' OR container_name=?4) AND (?5='' OR pod_uid=?5) AND (?6 IS NULL OR id<?6) AND (?7 IS NULL OR last_timestamp>=?7) AND (?8 IS NULL OR first_timestamp<=?8) ORDER BY id DESC LIMIT ?9")?;

    let anchor = match q.before {
        Some(id) => id,
        None => {
            let last: i64 = db.query_row(
                "SELECT last_id FROM capture_sequence WHERE singleton=1",
                [],
                |r| r.get(0),
            )?;

            last.checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("Capture ID overflow"))?
        }
    };

    let mut rows = stmt.query(params![
        cluster,
        q.namespace,
        q.pod,
        q.container,
        q.uid,
        anchor,
        q.from,
        q.until,
        (BATCH_PAGE + 1) as i64
    ])?;

    let mut page = Page {
        anchor,
        ..Default::default()
    };

    while let Some(r) = rows.next()? {
        if page.batches.len() == BATCH_PAGE {
            page.next = page.batches.last().map(|b| b.id);
            break;
        }

        let data: Vec<u8> = r.get(6)?;

        page.batches.push(Batch {
            id: r.get(0)?,
            uid: r.get(1)?,
            namespace: r.get(2)?,
            pod: r.get(3)?,
            container: r.get(4)?,
            container_id: r.get(5)?,
            logs: {
                let mut logs: Vec<RawLog> = decompress_object(&data)?;

                logs.retain(|l| {
                    q.from.is_none_or(|at| l.timestamp >= at)
                        && q.until.is_none_or(|at| l.timestamp <= at)
                });

                logs
            },
        });
    }

    Ok(page)
}
