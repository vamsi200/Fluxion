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
use project_dirs::{ProjectDirs, dir_utils::home_dir};
use serde::{Deserialize, Serialize};

use crate::{
    query::{fetch_deployments, fetch_namespaces, fetch_nodes, fetch_pods},
    record_cmds::KubectlCommand,
    state::{ConfigLoadType, ConfigState, Msg, ObjectType},
    ui::ContextSelectionResult,
};

pub static PROJECT_NAME: LazyLock<String> =
    LazyLock::new(|| env!("CARGO_CRATE_NAME").to_uppercase().to_string());

pub static CONFIG_DIR: LazyLock<PathBuf> = LazyLock::new(|| match get_config_dir() {
    Ok(config) => config.join("config.toml"),
    Err(e) => {
        eprintln!("{e}");
        std::process::exit(1);
    }
});

pub fn get_config_dir() -> anyhow::Result<PathBuf> {
    let home = home_dir().ok_or_else(|| anyhow::anyhow!("Failed to get user home dir"))?;

    let config_dir = home.join(".config").join(env!("CARGO_PKG_NAME"));
    if !exists(&config_dir)? {
        create_dir(&config_dir)?;
    }

    let config_dir_path = config_dir.to_path_buf();

    Ok(config_dir_path)
}

pub fn write_init_config(config: &Config) -> anyhow::Result<()> {
    let config_path = CONFIG_DIR.as_path();

    let value = toml::to_string(config)?;
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(config_path)?;

    file.write_all(value.as_bytes())?;

    Ok(())
}

pub fn get_init_config() -> anyhow::Result<Config> {
    let config_path = CONFIG_DIR.as_path();
    let mut file = OpenOptions::new().read(true).open(config_path)?;
    let mut buf = String::new();

    file.read_to_string(&mut buf)?;

    let config: Config = toml::from_str(&buf)?;
    Ok(config)
}

pub fn construct_config(
    discovered_config: DiscoveredConfig,
    selected_context: &str,
) -> anyhow::Result<Config> {
    Ok(Config {
        config: ClusterConfig {
            source: discovered_config.source,
            contexts: discovered_config.init.context_names,
            selected_context: Some(selected_context.to_string()),
        },
    })
}

pub async fn connect_to_cluster(
    tx: &tokio::sync::mpsc::Sender<ConfigState>,
) -> anyhow::Result<Cluster> {
    log::info!("reading config..");
    let config = get_init_config()?;
    let clusters = config.clusters().await?;
    let context_name = config.config.selected_context.unwrap();

    let out = clusters
        .iter()
        .find(|&x| x.context == context_name)
        .cloned();

    if out.is_none() {
        anyhow::bail!("failed to find context: {context_name}");
    }

    tx.send(ConfigState::ClusterFound).await?;

    Ok(out.unwrap())
}

async fn fetch_and_send<F, T>(
    fetch: F,
    msg_sender: &tokio::sync::mpsc::Sender<Msg>,
    object_type: impl Fn(T) -> ObjectType,
) where
    F: Future<Output = anyhow::Result<T>>,
    T: std::fmt::Debug,
{
    let result = fetch.await.unwrap();
    msg_sender
        .send(Msg::ObjectLoaded(object_type(result)))
        .await
        .unwrap();
}

pub async fn load_resources(
    client: Client,
    msg_p: tokio::sync::mpsc::Sender<Msg>,
    config_state_tx: tokio::sync::mpsc::Sender<ConfigState>,
    producer: tokio::sync::mpsc::Sender<KubectlCommand>,
) -> anyhow::Result<()> {
    tokio::task::spawn(async move {
        config_state_tx
            .send(ConfigState::LoadingClusterResources)
            .await
            .unwrap();
        tokio::join!(
            fetch_and_send(
                fetch_nodes(client.clone(), &producer),
                &msg_p,
                ObjectType::Nodes,
            ),
            fetch_and_send(
                fetch_pods(client.clone(), &producer),
                &msg_p,
                ObjectType::Pods,
            ),
            fetch_and_send(
                fetch_deployments(client.clone(), &producer),
                &msg_p,
                ObjectType::Deployments,
            ),
            fetch_and_send(
                fetch_namespaces(client, &producer),
                &msg_p,
                ObjectType::Namespaces,
            ),
        );

        config_state_tx
            .send(ConfigState::LoadedClusterResources)
            .await
            .unwrap();
        println!("sent the thinigs..");
    });

    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InitConfig {
    pub config_paths: Vec<String>,
    pub context_names: Vec<String>,
    pub versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    pub config: ClusterConfig,
}

impl Config {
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

            clusters.push(Cluster {
                context: context_name.clone(),
                client,
            });
        }

        Ok(clusters)
    }

    fn load_kubeconfig(&self) -> anyhow::Result<Kubeconfig> {
        match &self.config.source {
            ConfigSource::Local => Ok(Kubeconfig::read()?),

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

            ConfigLoadType::LoadFromFile(path) => ConfigSource::File {
                path: PathBuf::from(path),
            },

            ConfigLoadType::LoadFromYaml(kubeconfig) => ConfigSource::Inline { kubeconfig },
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveredConfig {
    pub source: ConfigSource,
    pub init: InitConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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

pub async fn build_init_config(
    config: &Kubeconfig,
    init_config: &mut InitConfig,
) -> anyhow::Result<()> {
    let mut context_names = Vec::new();
    let mut versions = Vec::new();

    for context in &config.contexts {
        let options = KubeConfigOptions {
            context: Some(context.name.clone()),
            ..Default::default()
        };

        let config = kube::Config::from_custom_kubeconfig(config.clone(), &options).await?;
        let client = Client::try_from(config)?;
        let version = client.apiserver_version().await?.git_version;

        context_names.push(context.name.clone());
        versions.push(version);
    }

    init_config.context_names = context_names;
    init_config.versions = versions;

    Ok(())
}

pub async fn get_kube_contexts(
    config_load_type: ConfigLoadType,
) -> anyhow::Result<DiscoveredConfig> {
    let source = config_load_type.clone().into();
    let mut init_config = InitConfig::default();

    match config_load_type {
        ConfigLoadType::Local => {
            let config = Kubeconfig::read()?;

            let home = home_dir().ok_or_else(|| anyhow::anyhow!("Failed to get user home dir"))?;

            let path = home.join(".kube").join("config");

            init_config
                .config_paths
                .push(path.to_string_lossy().to_string());

            build_init_config(&config, &mut init_config).await?;
        }

        ConfigLoadType::LoadFromEnv => {
            let config = Kubeconfig::from_env()?;

            let value = std::env::var("KUBECONFIG")?;

            let paths = std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_string_lossy().to_string())
                .collect::<Vec<_>>();

            init_config.config_paths = paths;

            if let Some(config) = config {
                build_init_config(&config, &mut init_config).await?;
            }
        }

        ConfigLoadType::LoadFromFile(path) => {
            let config = Kubeconfig::read_from(&path)?;

            init_config.config_paths.push(path);

            build_init_config(&config, &mut init_config).await?;
        }

        ConfigLoadType::LoadFromYaml(text) => {
            let config = Kubeconfig::from_yaml(&text)?;

            build_init_config(&config, &mut init_config).await?;
        }
    }

    Ok(DiscoveredConfig {
        source,
        init: init_config,
    })
}
