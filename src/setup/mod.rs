#![allow(unused)]

use std::{
    fs::{File, OpenOptions, create_dir, exists},
    io::{Read, Write},
    path::PathBuf,
    sync::LazyLock,
};

use anyhow::Context;
use kube::{
    Client,
    config::{KubeConfigOptions, Kubeconfig},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::{
    CONFIG_PATH,
    app::state::{AppEvent, ObjectType},
    record_cmds::KubectlCommand,
};

mod boot;
mod config_source;
mod context_selection;
mod presentation;
pub mod state;

pub use boot::BootApp;
pub use config_source::ConfigSourceApp;
pub use context_selection::{ContextSelectionApp, ContextSelectionResult};
pub use state::{BootStep, ConfigLoadType, SetupView};

pub fn write_init_config(config: &Config) -> anyhow::Result<()> {
    let config_path = CONFIG_PATH.as_path();
    let value = toml::to_string(config)?;

    // Write beside the destination, then replace it without truncating the old file.
    // Unix files are created with owner-only permissions; Windows inherits the
    // per-user configuration directory's ACL.

    let temporary = config_path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> anyhow::Result<()> {
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options.open(&temporary)?;
        file.write_all(value.as_bytes())?;
        file.sync_all()?;

        drop(file);

        std::fs::rename(&temporary, config_path)?;

        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

pub fn get_init_config() -> anyhow::Result<Config> {
    let config_path = CONFIG_PATH.as_path();
    let mut file = OpenOptions::new().read(true).open(config_path)?;
    let mut buf = String::new();

    file.read_to_string(&mut buf)?;

    let config: Config = toml::from_str(&buf)?;
    Ok(config)
}

#[derive(Debug, Clone)]
pub struct ConstructConfig {
    pub discovered_config: DiscoveredConfig,
    pub selected_context: String,
}

pub fn construct_config(config: ConstructConfig) -> anyhow::Result<Config> {
    let mut contexts = Vec::new();
    config
        .discovered_config
        .init
        .contexts
        .iter()
        .for_each(|ci| contexts.push(ci.name.clone()));

    Ok(Config {
        config: ClusterConfig {
            source: config.discovered_config.source,
            contexts,
            selected_context: Some(config.selected_context),
        },
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct InitConfig {
    pub config_paths: Vec<String>,
    pub contexts: Vec<ContextInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContextInfo {
    pub name: String,
    pub context_status: ContextStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextStatus {
    Connected { version: String },
    Unreachable,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    pub config: ClusterConfig,
}

impl Config {
    pub fn cluster_name(&self) -> anyhow::Result<Vec<String>> {
        // Read the configured source again: the saved list is only a discovery snapshot.
        let mut names: Vec<String> = self
            .load_kubeconfig()?
            .contexts
            .into_iter()
            .map(|context| context.name)
            .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    pub async fn clusters(&self) -> anyhow::Result<Vec<Cluster>> {
        let kubeconfig = self.load_kubeconfig()?;
        let mut clusters = Vec::new();

        for context_name in &self.config.contexts {
            let options = KubeConfigOptions {
                context: Some(context_name.clone()),
                ..Default::default()
            };

            let config = kube::Config::from_custom_kubeconfig(kubeconfig.clone(), &options).await?;

            let client = Client::try_from(config)?;

            clusters.push(Cluster { context: context_name.clone(), client });
        }

        Ok(clusters)
    }

    pub async fn selected_cluster(&self) -> anyhow::Result<Cluster> {
        let context =
            self.config.selected_context.clone().context("No selected Kubernetes context")?;
        let options = KubeConfigOptions {
            context: Some(context.clone()),
            ..Default::default()
        };
        let config =
            kube::Config::from_custom_kubeconfig(self.load_kubeconfig()?, &options).await?;
        Ok(Cluster {
            context,
            client: Client::try_from(config)?,
        })
    }

    fn load_kubeconfig(&self) -> anyhow::Result<Kubeconfig> {
        match &self.config.source {
            ConfigSource::Local => Ok(Kubeconfig::read_from(default_kubeconfig_path()?)?),

            ConfigSource::Env => Kubeconfig::from_env()?
                .ok_or_else(|| anyhow::anyhow!("env:KUBECONFIG did not provide a kubeconfig")),

            ConfigSource::File { path } => Ok(Kubeconfig::read_from(path)?),

            ConfigSource::Inline { kubeconfig } => Ok(Kubeconfig::from_yaml(kubeconfig)?),
        }
    }
}

#[derive(Clone)]
pub struct Cluster {
    pub context: String,
    pub client: kube::Client,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClusterConfig {
    pub source: ConfigSource,
    pub contexts: Vec<String>,
    pub selected_context: Option<String>,
}

impl From<ConfigLoadType> for ConfigSource {
    fn from(value: ConfigLoadType) -> Self {
        match value {
            ConfigLoadType::Local => ConfigSource::Local,

            ConfigLoadType::LoadFromEnv => ConfigSource::Env,

            ConfigLoadType::LoadFromFile(path) => ConfigSource::File { path: PathBuf::from(path) },

            ConfigLoadType::LoadFromYaml(kubeconfig) => ConfigSource::Inline { kubeconfig },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DiscoveredConfig {
    pub source: ConfigSource,
    pub init: InitConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigSource {
    #[default]
    Local,
    Env,
    File {
        path: PathBuf,
    },
    Inline {
        kubeconfig: String,
    },
}

async fn build_context_info(config: &Kubeconfig) -> anyhow::Result<Vec<ContextInfo>> {
    let mut contexts = Vec::with_capacity(config.contexts.len());

    for context in &config.contexts {
        let options = KubeConfigOptions {
            context: Some(context.name.clone()),
            ..Default::default()
        };

        let probe = async {
            let kube_config =
                kube::Config::from_custom_kubeconfig(config.clone(), &options).await?;
            let client = Client::try_from(kube_config)?;
            Ok::<_, anyhow::Error>(client.apiserver_version().await?.git_version)
        };
        let context_status =
            match tokio::time::timeout(std::time::Duration::from_secs(5), probe).await {
                Ok(Ok(version)) => ContextStatus::Connected { version },
                _ => ContextStatus::Unreachable,
            };

        contexts.push(ContextInfo {
            name: context.name.clone(),
            context_status,
        });
    }

    Ok(contexts)
}

fn default_kubeconfig_path() -> anyhow::Result<PathBuf> {
    let dirs = directories::BaseDirs::new().context("Unable to determine user home directory")?;
    Ok(dirs.home_dir().join(".kube").join("config"))
}

pub async fn get_kube_contexts(
    config_load_type: ConfigLoadType,
) -> anyhow::Result<DiscoveredConfig> {
    let source = config_load_type.clone().into();

    let (config, config_paths) = match config_load_type {
        ConfigLoadType::Local => {
            let path = default_kubeconfig_path()?;
            let config = Kubeconfig::read_from(&path)?;

            (config, vec![path.to_string_lossy().into_owned()])
        },

        ConfigLoadType::LoadFromEnv => {
            let config = Kubeconfig::from_env()?
                .ok_or_else(|| anyhow::anyhow!("No kubeconfig found in KUBECONFIG"))?;

            let value = std::env::var_os("KUBECONFIG").context("KUBECONFIG is not set")?;

            let paths = std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_string_lossy().into_owned())
                .collect();

            (config, paths)
        },

        ConfigLoadType::LoadFromFile(path) => {
            let config = Kubeconfig::read_from(&path)?;

            (config, vec![path])
        },

        ConfigLoadType::LoadFromYaml(text) => {
            let config = Kubeconfig::from_yaml(&text)?;

            (config, Vec::new())
        },
    };

    let contexts = build_context_info(&config).await?;

    Ok(DiscoveredConfig {
        source,
        init: InitConfig { config_paths, contexts },
    })
}

#[derive(Clone, Debug)]
pub struct ConnectedContext {
    pub context_id: i64,
    pub context_name: String,
}

pub fn get_or_create_cluster_id(connection: &Connection, context: &str) -> rusqlite::Result<i64> {
    connection.execute(
        "INSERT INTO clusters (context) VALUES (?1)
         ON CONFLICT(context) DO NOTHING",
        [context],
    )?;

    connection.query_row("SELECT id FROM clusters WHERE context = ?1", [context], |row| row.get(0))
}
