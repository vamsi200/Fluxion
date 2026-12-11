use crate::{activity::ResourceKind, app::state::ObjectType};
use rusqlite::{Connection, OptionalExtension, params};

pub const PAGE_SIZE: i64 = 50;
const DAY: i64 = 86_400_000;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn init(db: &Connection) -> anyhow::Result<()> {
    db.execute_batch("
        CREATE TABLE IF NOT EXISTS history_clusters (
            cluster_id INTEGER PRIMARY KEY REFERENCES clusters(id),
            identity TEXT NOT NULL UNIQUE, context_name TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS history_activity (
            id INTEGER PRIMARY KEY AUTOINCREMENT, cluster_id INTEGER NOT NULL,
            observed_at INTEGER NOT NULL, category TEXT NOT NULL,
            kind TEXT, uid TEXT, namespace TEXT, name TEXT, detail TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_activity_time ON history_activity(cluster_id, observed_at DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_history_head ON resource_history(cluster_id, uid, event_id DESC);
        CREATE INDEX IF NOT EXISTS idx_history_asof ON resource_history(cluster_id, uid, observed_at DESC, event_id DESC);
        CREATE INDEX IF NOT EXISTS idx_activity_coverage ON history_activity(cluster_id, category, kind, observed_at DESC, id DESC);
        CREATE TABLE IF NOT EXISTS history_policy (
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            resource_days INTEGER NOT NULL CHECK(resource_days BETWEEN 1 AND 3650),
            activity_days INTEGER NOT NULL CHECK(activity_days BETWEEN 1 AND 3650)
        );
        INSERT OR IGNORE INTO history_policy VALUES(1,30,90);
        CREATE TABLE IF NOT EXISTS history_bounds (
            singleton INTEGER PRIMARY KEY CHECK(singleton=1), resource_floor INTEGER NOT NULL, activity_floor INTEGER NOT NULL
        );
        INSERT OR IGNORE INTO history_bounds VALUES(1,0,0);
    ")?;
    Ok(())
}

pub fn register(db: &mut Connection, context: &str, namespace_uid: &str) -> anyhow::Result<i64> {
    anyhow::ensure!(!namespace_uid.is_empty(), "Missing cluster identity UID");
    let identity = format!("{}:{}:{}", context.len(), context, namespace_uid);
    let tx = db.transaction()?;

    let existing: Option<i64> = tx
        .query_row("SELECT cluster_id FROM history_clusters WHERE identity=?1", [&identity], |r| {
            r.get(0)
        })
        .optional()?;

    let id = match existing {
        Some(id) => id,
        None => {
            let key = format!("fluxion-history:{}", uuid::Uuid::new_v4());
            tx.execute("INSERT INTO clusters(context) VALUES(?1)", [&key])?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO history_clusters VALUES(?1,?2,?3)",
                params![id, identity, context],
            )?;
            id
        },
    };

    tx.commit()?;
    Ok(id)
}

pub fn enabled(db: &Connection, cluster: i64) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM history_clusters WHERE cluster_id=?1)",
        [cluster],
        |r| r.get(0),
    )
}

pub fn activity(
    db: &Connection,
    cluster: i64,
    category: &str,
    kind: Option<&ResourceKind>,
    detail: &str,
) -> anyhow::Result<()> {
    if enabled(db, cluster)? {
        db.execute("INSERT INTO history_activity(cluster_id,observed_at,category,kind,detail) VALUES(?1,?2,?3,?4,?5)",
        params![cluster, now(), category, kind, detail])?;
    }
    Ok(())
}

pub fn operation(
    db: &Connection,
    cluster: i64,
    resource: &crate::activity::ResourceRef,
    detail: &str,
) -> anyhow::Result<()> {
    if enabled(db, cluster)? {
        db.execute("INSERT INTO history_activity(cluster_id,observed_at,category,kind,uid,namespace,name,detail) VALUES(?1,?2,'operation',?3,?4,?5,?6,?7)",
        params![cluster, now(), resource.kind, resource.uid, resource.namespace, resource.name, detail])?;
    }

    Ok(())
}

pub fn record_one(
    db: &Connection,
    cluster: i64,
    uid: &str,
    source: &str,
    at: i64,
) -> anyhow::Result<()> {
    let changed = db.execute("INSERT INTO resource_history(cluster_id,uid,kind,namespace,name,event_type,observed_at,resource_version,data_blob,is_snapshot)
        SELECT r.cluster_id,r.uid,r.kind,r.namespace,r.name,
          CASE WHEN h.event_id IS NULL OR h.event_type='deleted' OR h.event_type='missing' THEN
            CASE WHEN ?3='added' THEN 'added' ELSE 'observed' END
          ELSE 'modified' END,
          ?4,r.resource_version,r.data_blob,?3='snapshot'
        FROM resources r LEFT JOIN resource_history h ON h.event_id=(SELECT event_id FROM resource_history WHERE cluster_id=r.cluster_id AND uid=r.uid ORDER BY event_id DESC LIMIT 1)
        WHERE r.cluster_id=?1 AND r.uid=?2 AND (h.event_id IS NULL OR h.event_type IN ('deleted','missing') OR
          (r.resource_version IS NOT h.resource_version) OR (r.resource_version IS NULL AND r.data_blob IS NOT h.data_blob))", params![cluster,uid,source,at])?;

    if changed != 0 {
        revision_activity(db)?;
    }

    Ok(())
}

fn revision_activity(db: &Connection) -> anyhow::Result<()> {
    let event = db.last_insert_rowid();
    db.execute("INSERT INTO history_activity(cluster_id,observed_at,category,kind,uid,namespace,name,detail)
        SELECT cluster_id,observed_at,event_type,kind,uid,namespace,name,
          CASE WHEN event_type='missing' THEN 'Absent from complete relist; deletion time unknown'
               WHEN is_snapshot THEN 'Observed during LIST reconciliation' ELSE 'Observed watch change' END
        FROM resource_history WHERE event_id=?1", [event])?;
    Ok(())
}

pub fn tombstone(
    db: &Connection,
    cluster: i64,
    uid: &str,
    event: &str,
    at: i64,
) -> anyhow::Result<()> {
    let changed = db.execute("INSERT INTO resource_history(cluster_id,uid,kind,namespace,name,event_type,observed_at,resource_version,data_blob,is_snapshot)
        SELECT cluster_id,uid,kind,namespace,name,?3,?4,resource_version,data_blob,?3='missing'
        FROM resource_history WHERE event_id=(SELECT event_id FROM resource_history WHERE cluster_id=?1 AND uid=?2 ORDER BY event_id DESC LIMIT 1)
        AND event_type NOT IN ('deleted','missing')", params![cluster,uid,event,at])?;
    if changed != 0 {
        revision_activity(db)?;
    }
    Ok(())
}

pub fn record_objects(
    db: &Connection,
    cluster: i64,
    objects: &ObjectType,
    source: &str,
    at: i64,
) -> anyhow::Result<()> {
    if !enabled(db, cluster)? {
        return Ok(());
    }

    macro_rules! record {
        ($items: expr) => {
            for item in $items.iter() {
                record_one(db, cluster, &item.uid, source, at)?;
            }
        };
    }

    match objects {
        ObjectType::Extra(v) => {
            record!(v);
        },
        ObjectType::Pods(v) => {
            record!(v);
        },
        ObjectType::Nodes(v) => {
            record!(v);
        },
        ObjectType::Namespaces(v) => {
            record!(v);
        },
        ObjectType::Deployments(v) => {
            record!(v);
        },
        ObjectType::StatefulSets(v) => {
            record!(v);
        },
        ObjectType::DaemonSets(v) => {
            record!(v);
        },
        ObjectType::CronJobs(v) => {
            record!(v);
        },
        ObjectType::Ingresses(v) => record!(v),
        ObjectType::NetworkPolicies(v) => record!(v),
        ObjectType::ConfigMaps(v) => record!(v),
        ObjectType::Secrets(v) => record!(v),
        ObjectType::ServiceAccounts(v) => record!(v),
        ObjectType::NetworkServices(v) => record!(v),
        ObjectType::PersistentVolumes(v) => record!(v),
        ObjectType::StorageClasses(v) => record!(v),
        ObjectType::Roles(v) => record!(v),
        ObjectType::RoleBindings(v) => record!(v),
        ObjectType::ClusterRoles(v) => record!(v),
        ObjectType::ClusterRoleBindings(v) => record!(v),
        ObjectType::ReplicaSets(v) => record!(v),
    }
    Ok(())
}

pub fn reconcile_missing(
    db: &Connection,
    cluster: i64,
    kind: &ResourceKind,
    at: i64,
) -> anyhow::Result<()> {
    if !enabled(db, cluster)? {
        return Ok(());
    }

    let mut stmt = db.prepare("SELECT h.uid FROM resource_history h WHERE h.cluster_id=?1 AND h.kind=?2
        AND h.event_id=(SELECT event_id FROM resource_history WHERE cluster_id=h.cluster_id AND uid=h.uid ORDER BY event_id DESC LIMIT 1)
        AND h.event_type NOT IN ('deleted','missing') AND NOT EXISTS(SELECT 1 FROM resources r WHERE r.cluster_id=h.cluster_id AND r.uid=h.uid)")?;

    let uids = stmt
        .query_map(params![cluster, kind], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    drop(stmt);

    for uid in uids {
        tombstone(db, cluster, &uid, "missing", at)?;
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub resource_days: u32,
    pub activity_days: u32,
}

impl Default for Policy {
    fn default() -> Self {
        Self { resource_days: 30, activity_days: 90 }
    }
}

pub fn policy(db: &Connection) -> rusqlite::Result<Policy> {
    db.query_row(
        "SELECT resource_days,activity_days FROM history_policy WHERE singleton=1",
        [],
        |r| {
            Ok(Policy {
                resource_days: r.get(0)?,
                activity_days: r.get(1)?,
            })
        },
    )
}

pub fn set_policy(db: &Connection, p: Policy) -> anyhow::Result<()> {
    anyhow::ensure!(
        (1..=3650).contains(&p.resource_days) && (1..=3650).contains(&p.activity_days),
        "Retention must be 1–3650 days"
    );
    db.execute(
        "UPDATE history_policy SET resource_days=?1,activity_days=?2 WHERE singleton=1",
        params![p.resource_days, p.activity_days],
    )?;
    Ok(())
}

pub fn prune(db: &mut Connection, at: i64) -> anyhow::Result<()> {
    let tx = db.transaction()?;
    prune_inner(&tx, at)?;
    tx.commit()?;
    Ok(())
}

pub fn save_and_prune(db: &mut Connection, p: Policy, at: i64) -> anyhow::Result<()> {
    let tx = db.transaction()?;
    set_policy(&tx, p)?;
    prune_inner(&tx, at)?;
    tx.commit()?;
    Ok(())
}

fn prune_inner(tx: &Connection, at: i64) -> anyhow::Result<()> {
    let p = policy(tx)?;
    tx.execute("UPDATE history_bounds SET resource_floor=max(resource_floor,?1),activity_floor=max(activity_floor,?2) WHERE singleton=1",
                                                params![at-i64::from(p.resource_days)*DAY,
                                                    at-i64::from(p.activity_days)*DAY])?;
    tx.execute("DELETE FROM resource_history WHERE cluster_id IN (SELECT cluster_id FROM history_clusters)
        AND observed_at < ?1 AND event_id NOT IN (
          SELECT MAX(event_id) FROM resource_history WHERE observed_at < ?1
          AND cluster_id IN (SELECT cluster_id FROM history_clusters) GROUP BY cluster_id,uid
          HAVING MAX(event_id) IN (SELECT event_id FROM resource_history WHERE event_type NOT IN ('deleted','missing')))", [at-i64::from(p.resource_days)*DAY])?;
    tx.execute(
        "DELETE FROM history_activity WHERE observed_at < ?1",
        [at - i64::from(p.activity_days) * DAY],
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub at: i64,
    pub uid: String,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub event: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub at: i64,
    pub category: String,
    pub kind: Option<String>,
    pub namespace: Option<String>,
    pub name: Option<String>,
    pub detail: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub cluster: i64,
    pub at: i64,
    pub kind: String,
    pub namespace: String,
    pub search: String,
    pub page: i64,
    pub mode: Mode,
    pub uid: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    State,
    Revisions,
    Activities,
}
#[derive(Debug, Clone)]
pub struct Page {
    pub rows: Vec<Row>,
    pub activities: Vec<Activity>,
    pub more: bool,
    pub policy: Policy,
    pub available: bool,
    pub coverage: String,
}

pub fn floor(db: &Connection, mode: Mode) -> anyhow::Result<i64> {
    let p = policy(db)?;

    let (resource, activity): (i64, i64) = db.query_row(
        "SELECT resource_floor,activity_floor FROM history_bounds WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    Ok(if mode == Mode::Activities {
        activity.max(now() - i64::from(p.activity_days) * DAY)
    } else {
        resource.max(now() - i64::from(p.resource_days) * DAY)
    })
}

fn coverage(db: &Connection, cluster: i64, at: i64) -> anyhow::Result<String> {
    let session: Option<(String, i64)> = db.query_row("SELECT category,id FROM history_activity WHERE cluster_id=?1 AND observed_at<=?2 AND (category IN ('session_start','session_end') OR (category='watch_gap' AND kind IS NULL)) ORDER BY observed_at DESC,id DESC LIMIT 1",
        params![cluster, at], |r|Ok((r.get(0)?, r.get(1)?))).optional()?;

    let Some((category, start)) = session else {
        return Ok("Coverage unknown: no retained session marker at this time".into());
    };

    if category == "session_end" {
        return Ok("Observation was stopped at this time".into());
    }

    let mut ready = 0;

    for kind in crate::activity::ResourceKind::all_resource_kinds() {
        let state: Option<String>=db.query_row("SELECT category FROM history_activity WHERE cluster_id=?1 AND observed_at<=?2 AND id>?3 AND kind=?4 AND category IN ('watch_ready','watch_gap') ORDER BY observed_at DESC,id DESC LIMIT 1", 
            params![cluster, at, start, kind], |r|r.get(0)).optional()?;

        if state.as_deref() == Some("watch_ready") {
            ready += 1;
        }
    }

    Ok(format!(
        "Last recorded watch status: {ready}/{} kinds ready (not proof of continuous coverage)",
        crate::cluster::watch::WATCH_COUNT
    ))
}

pub fn query(db: &Connection, q: &Request) -> anyhow::Result<Page> {
    let p = policy(db)?;
    let available = enabled(db, q.cluster)?;
    let mut page = Page {
        rows: vec![],
        activities: vec![],
        more: false,
        policy: p,
        available,
        coverage: String::new(),
    };

    if !available {
        return Ok(page);
    }

    let offset = q.page.clamp(0, 1_000_000) * PAGE_SIZE;
    let cutoff = floor(db, q.mode)?;

    anyhow::ensure!(q.at >= cutoff, "Requested time is outside the retained history window");

    anyhow::ensure!(q.at <= now(), "Requested time is in the future");

    page.coverage = coverage(db, q.cluster, q.at)?;
    if q.mode == Mode::Activities {
        let mut s = db.prepare("SELECT observed_at,category,kind,namespace,name,detail FROM history_activity WHERE cluster_id=?1 AND observed_at<=?2 AND observed_at>=?9 AND (?3='' OR kind=?3) AND (?4='' OR namespace=?4) AND (?5='' OR instr(lower(coalesce(name,'')||' '||category||' '||detail),lower(?5))>0) AND (?6 IS NULL OR uid=?6) ORDER BY observed_at DESC,id DESC LIMIT ?7 OFFSET ?8")?;
        page.activities = s
            .query_map(
                params![
                    q.cluster,
                    q.at,
                    q.kind,
                    q.namespace,
                    q.search,
                    q.uid,
                    PAGE_SIZE + 1,
                    offset,
                    cutoff
                ],
                |r| {
                    Ok(Activity {
                        at: r.get(0)?,
                        category: r.get(1)?,
                        kind: r.get(2)?,
                        namespace: r.get(3)?,
                        name: r.get(4)?,
                        detail: r.get(5)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        page.more = page.activities.len() > PAGE_SIZE as usize;
        page.activities.truncate(PAGE_SIZE as usize);
    } else {
        let state = if q.mode == Mode::State {
            "AND h.event_type NOT IN ('deleted','missing') AND h.event_id=(SELECT event_id FROM resource_history WHERE cluster_id=h.cluster_id AND uid=h.uid AND observed_at<=?2 ORDER BY observed_at DESC,event_id DESC LIMIT 1)"
        } else {
            "AND h.observed_at>=?9"
        };

        let sql = format!(
            "SELECT h.event_id,h.observed_at,h.uid,h.kind,h.namespace,h.name,h.event_type FROM resource_history h WHERE h.cluster_id=?1 AND h.observed_at<=?2 AND (?3='' OR h.kind=?3) AND (?4='' OR h.namespace=?4) AND (?5='' OR instr(lower(h.name),lower(?5))>0) AND (?6 IS NULL OR h.uid=?6) {state} ORDER BY h.observed_at DESC,h.event_id DESC LIMIT ?7 OFFSET ?8"
        );

        let mut s = db.prepare(&sql)?;
        let mut mapped = if q.mode == Mode::State {
            s.query(params![
                q.cluster,
                q.at,
                q.kind,
                q.namespace,
                q.search,
                q.uid,
                PAGE_SIZE + 1,
                offset
            ])?
        } else {
            s.query(params![
                q.cluster,
                q.at,
                q.kind,
                q.namespace,
                q.search,
                q.uid,
                PAGE_SIZE + 1,
                offset,
                cutoff
            ])?
        };

        while let Some(r) = mapped.next()? {
            page.rows.push(Row {
                id: r.get(0)?,
                at: r.get(1)?,
                uid: r.get(2)?,
                kind: r.get(3)?,
                namespace: r.get(4)?,
                name: r.get(5)?,
                event: r.get(6)?,
            });
        }
        page.more = page.rows.len() > PAGE_SIZE as usize;
        page.rows.truncate(PAGE_SIZE as usize);
    }

    Ok(page)
}

pub fn detail(db: &Connection, cluster: i64, id: i64) -> anyhow::Result<String> {
    anyhow::ensure!(enabled(db, cluster)?, "History unavailable for this context");

    let blob: Vec<u8> = db.query_row(
        "SELECT data_blob FROM resource_history WHERE cluster_id=?1 AND event_id=?2",
        params![cluster, id],
        |r| r.get(0),
    )?;

    let value: k8s_openapi::serde_json::Value = crate::cluster::init::decompress_object(&blob)?;
    Ok(k8s_openapi::serde_json::to_string_pretty(&value)?)
}
