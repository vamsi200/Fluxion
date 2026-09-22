#[derive(PartialEq, Clone, Copy, Default)]
pub enum SetupView {
    #[default]
    Boot,
    ConfigSource,
    ContextSelection,
    Main,
}

#[derive(Clone, Copy, PartialEq)]
pub enum BootStep {
    Kubeconfig,
    Cluster,
    Resources,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigLoadType {
    Local,
    LoadFromEnv,
    LoadFromFile(String),
    LoadFromYaml(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConfigState {
    ClusterFound,
    LoadingClusterResources,
    LoadedClusterResources,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Copy)]
pub enum SelectedLogType {
    Local,
    LoadFromEnv,
    LoadFromFile,
    LoadFromYaml,
}
