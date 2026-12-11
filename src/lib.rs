#![allow(non_snake_case)]

use std::{path::PathBuf, sync::LazyLock, time::Duration};

use directories::ProjectDirs;

pub mod activity;
pub mod app;
pub mod cluster;
pub mod db;
pub mod error;
pub mod macros;
pub mod model;
pub mod record_cmds;
pub mod setup;
pub mod ui;

pub const BATCH_LIST_LIMIT: u32 = 5;
pub const SEARCH_RESULT_LIMIT: i64 = 20;
pub const MEMORY_BATCH_LIMIT: i64 = 3;
pub const ROWS_PER_PAGE: i64 = 25;
pub const PREVIEW_LIMIT: usize = 10;
pub const HIGHLIGHT: Duration = Duration::from_secs(3);

// Max logs in one compressed sqlite blob
pub const LOG_BATCH_SIZE: usize = 128;

// Max no.of logs the UI displays at once
pub const MAX_LOGS_PER_PAGE: usize = 10;

// Max time buffered logs wait before being flushed
pub const LOG_FLUSH_INTERVAL: Duration = Duration::from_millis(250);

pub const OVERVIEW_TABLE_SIZE: usize = 5;

pub static PROJECT_DIRS: LazyLock<ProjectDirs> = LazyLock::new(|| {
    ProjectDirs::from("", "", env!("CARGO_PKG_NAME"))
        .expect("failed to determine project directories")
});

pub static CONFIG_PATH: LazyLock<PathBuf> =
    LazyLock::new(|| PROJECT_DIRS.config_dir().join("config.toml"));

pub static DB_PATH: LazyLock<PathBuf> =
    LazyLock::new(|| PROJECT_DIRS.data_dir().join("fluxion.db"));

pub fn init_dirs() -> anyhow::Result<()> {
    std::fs::create_dir_all(PROJECT_DIRS.config_dir())?;
    std::fs::create_dir_all(PROJECT_DIRS.data_dir())?;

    Ok(())
}
