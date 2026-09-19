#![allow(unused)]

use std::{
    env::{self, home_dir},
    fs::File,
    io::Read,
    path::PathBuf,
    sync::LazyLock,
};

use anyhow::Context;
use kube::{
    Client, Config,
    config::{KubeConfigOptions, Kubeconfig},
};
use project_dirs::ProjectDirs;

use crate::state::ConfigLoadType;

pub static PROJECT_NAME: LazyLock<String> =
    LazyLock::new(|| env!("CARGO_CRATE_NAME").to_uppercase().to_string());

#[derive(Debug, Clone, Default)]
pub struct InitConfig {
    pub config_paths: Vec<String>,
    pub context_names: Vec<String>,
    pub versions: Vec<String>,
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

        let config = Config::from_custom_kubeconfig(config.clone(), &options).await?;
        let client = Client::try_from(config)?;
        let version = client.apiserver_version().await?.git_version;

        context_names.push(context.name.clone());
        versions.push(version);
    }

    init_config.context_names = context_names;
    init_config.versions = versions;

    Ok(())
}

pub async fn get_kube_contexts(config_load_type: ConfigLoadType) -> anyhow::Result<InitConfig> {
    let mut init_config = InitConfig::default();

    let config = match config_load_type {
        ConfigLoadType::Local => {
            let config = Kubeconfig::read()?;

            let path = home_dir()
                .expect("home directory not found")
                .join(".kube")
                .join("config");

            init_config
                .config_paths
                .push(path.to_string_lossy().to_string());

            build_init_config(&config, &mut init_config).await?;

            init_config
        }

        ConfigLoadType::LoadFromEnv => {
            let config = Kubeconfig::from_env()?;
            let value = std::env::var("KUBECONFIG")?;
            let paths = std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .map(|x| x.to_string_lossy().to_string())
                .collect::<Vec<_>>();

            if let Some(config) = config {
                init_config.config_paths = paths;
                build_init_config(&config, &mut init_config).await?;
            }
            init_config
        }

        ConfigLoadType::LoadFromFile(path) => {
            let config = Kubeconfig::read_from(&path)?;
            let mut paths = Vec::new();

            paths.push(path);

            build_init_config(&config, &mut init_config).await?;
            init_config.config_paths = paths;

            init_config
        }

        ConfigLoadType::LoadFromYaml(text) => {
            let config = Kubeconfig::from_yaml(&text)?;
            build_init_config(&config, &mut init_config).await?;
            init_config
        }
    };

    Ok(config)
}
