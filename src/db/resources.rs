#![allow(unused)]
use std::path::Path;

use r2d2::PooledConnection;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::Connection;

pub fn create_tables(connection: &Connection) -> anyhow::Result<()> {
    // for performance
    //NOTE: to self, except journal_mode all of them need to called per connection
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;",
    )?;

    connection.execute(
        "CREATE TABLE IF NOT EXISTS clusters (
    id      INTEGER PRIMARY KEY,
    context TEXT NOT NULL UNIQUE
);",
        (),
    )?;

    // cluster_id is basically context's number
    connection.execute(
        "CREATE TABLE IF NOT EXISTS resources (
        cluster_id          INTEGER NOT NULL,
        uid                 TEXT NOT NULL,
        group_name          TEXT NOT NULL,
        version             TEXT NOT NULL,
        kind                TEXT NOT NULL,
        namespace           TEXT,
        name                TEXT NOT NULL,
        resource_version    TEXT,
        data_blob           BLOB NOT NULL,
        created_at          INTEGER NOT NULL,
        updated_at          INTEGER NOT NULL,
        labels_json         TEXT,
        search_text         TEXT NOT NULL DEFAULT '',
        last_batch_id       INTEGER,
        PRIMARY KEY (cluster_id, uid),
        FOREIGN KEY (cluster_id) REFERENCES clusters(id)
    )",
        (),
    )?;

    connection.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_resources_gvk_ns_name ON resources(kind, namespace, name);
     CREATE INDEX IF NOT EXISTS idx_resources_ns_kind ON resources(namespace, kind);
     CREATE INDEX IF NOT EXISTS idx_resources_batch ON resources(last_batch_id);",
    )?;

    // source is just whether its from a list or watch
    connection.execute(
        "CREATE TABLE IF NOT EXISTS ingestion_batches (
    batch_id      INTEGER PRIMARY KEY,
    source        TEXT NOT NULL,
    started_at    INTEGER NOT NULL,
    completed_at  INTEGER,
    item_count    INTEGER DEFAULT 0
);",
        (),
    )?;

    // event_type here is WatchEvent enum
    // batch_id will be set to NULL if event_type is DELETED??
    connection.execute(
        "
    CREATE TABLE IF NOT EXISTS resource_history (
        event_id          INTEGER PRIMARY KEY AUTOINCREMENT,
        cluster_id        INTEGER NOT NULL,
        uid               TEXT NOT NULL,
        kind              TEXT NOT NULL,
        namespace         TEXT,
        name              TEXT NOT NULL,
        event_type        TEXT NOT NULL,
        observed_at       INTEGER NOT NULL,
        resource_version  TEXT,
        data_blob         BLOB NOT NULL,
        is_snapshot       BOOLEAN NOT NULL DEFAULT 0
    );
    ",
        (),
    )?;

    connection.execute_batch(
    "CREATE INDEX IF NOT EXISTS idx_history_time_uid ON resource_history(cluster_id, uid, observed_at DESC);
     CREATE INDEX IF NOT EXISTS idx_history_range_kind ON resource_history(cluster_id, observed_at, kind, namespace);",
)?;

    // search_text will be joined from SearchData's struct
    connection.execute(
        "CREATE VIRTUAL TABLE IF NOT EXISTS fts_resources USING fts5(
    uid UNINDEXED,
    search_text,
    content='resources',
    content_rowid='rowid'
);",
        (),
    )?;

    connection.execute(
        "CREATE TRIGGER IF NOT EXISTS resources_fts_insert AFTER INSERT ON resources BEGIN
    INSERT INTO fts_resources(rowid, uid, search_text)
    VALUES (new.rowid, new.uid, new.search_text);
END;",
        (),
    )?;

    connection.execute(
        "CREATE TRIGGER IF NOT EXISTS resources_fts_delete AFTER DELETE ON resources BEGIN
    INSERT INTO fts_resources(fts_resources, rowid, uid, search_text)
    VALUES('delete', old.rowid, old.uid, old.search_text);
END;",
        (),
    )?;

    connection.execute(
        "CREATE TRIGGER IF NOT EXISTS resources_fts_update AFTER UPDATE ON resources BEGIN
    INSERT INTO fts_resources(fts_resources, rowid, uid, search_text)
    VALUES('delete', old.rowid, old.uid, old.search_text);
    INSERT INTO fts_resources(rowid, uid, search_text)
    VALUES (new.rowid, new.uid, new.search_text);
END;",
        (),
    )?;

    connection.execute(
        "CREATE TABLE IF NOT EXISTS resource_relationships (
    cluster_id INTEGER NOT NULL,
    source_uid TEXT NOT NULL,
    target_uid TEXT NOT NULL,
    relation_kind TEXT NOT NULL,

    PRIMARY KEY (
        cluster_id,
        source_uid,
        target_uid,
        relation_kind
    )
);
",
        (),
    )?;

    connection.execute(
        "CREATE INDEX IF NOT EXISTS idx_relationship_target
ON resource_relationships(cluster_id, target_uid);",
        (),
    )?;

    Ok(())
}

pub fn clear_session_data(connection: &mut Connection) -> anyhow::Result<()> {
    let tx = connection.transaction()?;

    tx.execute_batch(
        "DELETE FROM resource_relationships;
         DELETE FROM resources;
         DELETE FROM ingestion_batches;",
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
