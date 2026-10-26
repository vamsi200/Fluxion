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
        ",
    )?;

    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS logs {
        id INTEGER PRIMARY KEY,
        context TEXT NOT NULL UNIQUE,
        uid TEXT NOT NULL,
        logs BLOB NOT NULL,
    }",
    )?;

    Ok(())
}
