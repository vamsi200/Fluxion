#![allow(unused)]
use r2d2::PooledConnection;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, fallible_streaming_iterator::FallibleStreamingIterator};
use std::path::Path;

pub fn create_log_table(connection: &Connection) -> anyhow::Result<()> {
    //NOTE: to self, except journal_mode all of them need to called per connection
    connection.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA temp_store = MEMORY;

        CREATE TABLE IF NOT EXISTS log_batches (
            id INTEGER PRIMARY KEY,

            cluster_id INTEGER NOT NULL,
            pod_uid TEXT NOT NULL,
            container_name TEXT NOT NULL,

            container_id TEXT,
            restart_count INTEGER,

            first_timestamp INTEGER NOT NULL,
            last_timestamp INTEGER NOT NULL,

            line_count INTEGER NOT NULL,
            data BLOB NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_log_batches_resource
        ON log_batches (
            cluster_id,
            pod_uid,
            container_name,
            id
        );

        CREATE TABLE IF NOT EXISTS live_logs (
            id INTEGER PRIMARY KEY,
            session_id TEXT NOT NULL,
            pod_uid TEXT NOT NULL,
            container_name TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            message BLOB NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_live_logs_session
            ON live_logs(session_id, id);",
    )?;

    let has_name: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('live_logs') WHERE name = 'pod_name')",
        [],
        |row| row.get(0),
    )?;
    if !has_name {
        connection.execute_batch("ALTER TABLE live_logs ADD COLUMN pod_name TEXT")?;
    }
    connection.execute_batch("CREATE INDEX IF NOT EXISTS idx_live_logs_container ON live_logs(session_id, container_name, id)")?;
    Ok(())
}
