#![allow(unused)]
use std::path::Path;

use r2d2::PooledConnection;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, fallible_streaming_iterator::FallibleStreamingIterator};

pub fn create_tables(connection: &Connection) -> anyhow::Result<()> {
    //NOTE: to self, except journal_mode all of them need to called per connection
    connection.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA temp_store = MEMORY;
        ",
    )?;

    // Clusters
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS clusters (
            id      INTEGER PRIMARY KEY,
            context TEXT NOT NULL UNIQUE
        );
        ",
    )?;

    // Current Kubernetes resources
    // cluster_id is basically context's number
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS resources (
            cluster_id       INTEGER NOT NULL,
            uid              TEXT NOT NULL,
            group_name       TEXT NOT NULL,
            version          TEXT NOT NULL,
            kind             TEXT NOT NULL,
            namespace        TEXT,
            name             TEXT NOT NULL,
            resource_version TEXT,
            data_blob        BLOB NOT NULL,
            created_at       INTEGER NOT NULL,
            updated_at       INTEGER NOT NULL,
            labels_json      TEXT,
            search_text      TEXT NOT NULL DEFAULT '',

            PRIMARY KEY (cluster_id, uid),

            FOREIGN KEY (cluster_id)
                REFERENCES clusters(id)
        );

        -- Primary listing index: name ASC, uid ASC
        CREATE INDEX IF NOT EXISTS idx_resources_list
        ON resources (
            cluster_id,
            kind,
            namespace,
            name,
            uid
        );

        -- Sorting by last update
        CREATE INDEX IF NOT EXISTS idx_resources_updated
        ON resources (
            cluster_id,
            kind,
            namespace,
            updated_at DESC,
            uid
        );

        -- Cluster-wide resource lookups
        CREATE INDEX IF NOT EXISTS idx_resources_kind
        ON resources (
            cluster_id,
            kind
        );
        ",
    )?;

    // Additive migration for databases created by older versions.
    for (column, definition) in [("pod_status", "TEXT"), ("object_created_at", "INTEGER")] {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('resources') WHERE name = ?1)",
            [column],
            |row| row.get(0),
        )?;
        if !exists {
            connection.execute_batch(&format!(
                "ALTER TABLE resources ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    connection.execute_batch("
        CREATE INDEX IF NOT EXISTS idx_resources_status ON resources(cluster_id, kind, namespace, pod_status, name, uid);
        CREATE INDEX IF NOT EXISTS idx_resources_age ON resources(cluster_id, kind, namespace, object_created_at, uid);
    ")?;

    // Persistent resource history
    // event_type here is WatchEvent enum
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS resource_history (
            event_id         INTEGER PRIMARY KEY AUTOINCREMENT,
            cluster_id       INTEGER NOT NULL,
            uid              TEXT NOT NULL,
            kind             TEXT NOT NULL,
            namespace        TEXT,
            name             TEXT NOT NULL,
            event_type       TEXT NOT NULL,
            observed_at      INTEGER NOT NULL,
            resource_version TEXT,
            data_blob        BLOB NOT NULL,
            is_snapshot      BOOLEAN NOT NULL DEFAULT 0
        );

        CREATE INDEX IF NOT EXISTS idx_history_time_uid
        ON resource_history (
            cluster_id,
            uid,
            observed_at DESC
        );

        CREATE INDEX IF NOT EXISTS idx_history_range_kind
        ON resource_history (
            cluster_id,
            observed_at,
            kind,
            namespace
        );
        ",
    )?;

    crate::db::history::init(connection)?;

    // Full-text search
    connection.execute_batch(
        "
        CREATE VIRTUAL TABLE IF NOT EXISTS fts_resources
        USING fts5(
            uid UNINDEXED,
            search_text,
            content='resources',
            content_rowid='rowid'
        );

        CREATE TRIGGER IF NOT EXISTS resources_fts_insert
        AFTER INSERT ON resources
        BEGIN
            INSERT INTO fts_resources (
                rowid,
                uid,
                search_text
            )
            VALUES (
                new.rowid,
                new.uid,
                new.search_text
            );
        END;

        CREATE TRIGGER IF NOT EXISTS resources_fts_delete
        AFTER DELETE ON resources
        BEGIN
            INSERT INTO fts_resources (
                fts_resources,
                rowid,
                uid,
                search_text
            )
            VALUES (
                'delete',
                old.rowid,
                old.uid,
                old.search_text
            );
        END;

        CREATE TRIGGER IF NOT EXISTS resources_fts_update
        AFTER UPDATE ON resources
        BEGIN
            INSERT INTO fts_resources (
                fts_resources,
                rowid,
                uid,
                search_text
            )
            VALUES (
                'delete',
                old.rowid,
                old.uid,
                old.search_text
            );

            INSERT INTO fts_resources (
                rowid,
                uid,
                search_text
            )
            VALUES (
                new.rowid,
                new.uid,
                new.search_text
            );
        END;
        ",
    )?;

    // Resource relationships
    connection.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS resource_relationships (
            cluster_id    INTEGER NOT NULL,
            source_uid    TEXT NOT NULL,
            target_uid    TEXT NOT NULL,
            relation_kind TEXT NOT NULL,

            PRIMARY KEY (
                cluster_id,
                source_uid,
                target_uid,
                relation_kind
            )
        );

        -- Reverse relationship lookup
        CREATE INDEX IF NOT EXISTS idx_relationship_target
        ON resource_relationships (
            cluster_id,
            target_uid
        );
        ",
    )?;

    Ok(())
}

pub fn delete_tables(connection: &mut Connection) -> anyhow::Result<()> {
    let tx = connection.transaction()?;

    tx.execute_batch(
        "
        DROP TRIGGER IF EXISTS resources_fts_insert;
        DROP TRIGGER IF EXISTS resources_fts_delete;
        DROP TRIGGER IF EXISTS resources_fts_update;

        DROP TABLE IF EXISTS resource_relationships;
        DROP TABLE IF EXISTS fts_resources;
        DROP TABLE IF EXISTS history_activity;
        DROP TABLE IF EXISTS history_policy;
        DROP TABLE IF EXISTS history_bounds;
        DROP TABLE IF EXISTS history_clusters;
        DROP TABLE IF EXISTS resource_history;
        DROP TABLE IF EXISTS resources;
        DROP TABLE IF EXISTS ingestion_batches;
        DROP TABLE IF EXISTS clusters;
        ",
    )?;

    tx.commit()?;
    Ok(())
}

pub fn clear_session_data(connection: &mut Connection) -> anyhow::Result<()> {
    let tx = connection.transaction()?;

    //NOTE: resources deletion could be expensive on big clusters
    tx.execute_batch(
        "
        DELETE FROM resource_relationships;
        DELETE FROM resources;
        DELETE FROM live_logs;
        ",
    )?;

    tx.commit()?;
    Ok(())
}

pub fn init_db(mut connection: PooledConnection<SqliteConnectionManager>) -> anyhow::Result<()> {
    create_tables(&connection)?;
    clear_session_data(&mut connection)?;

    Ok(())
}

pub fn get_stuff(path: &Path) -> anyhow::Result<()> {
    let connection = Connection::open(path)?;
    let mut stmt = connection.prepare("SELECT kind, data_blob from resources")?;

    let mut rows = stmt.query([])?;

    while let Some(row) = rows.next()? {
        println!("{row:?}");
    }

    Ok(())
}
