use crate::{
    activity::{ResourceKind, ResourceRef},
    cluster::search::{SearchData, Searchable},
    impl_search_item,
    ui::cmd_palette::SearchItem,
};
use k8s_openapi::{
    apimachinery::pkg::apis::meta::v1::{OwnerReference, Time},
    serde_json::{self, Value},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraResource {
    pub kind: ResourceKind,
    pub uid: String,
    pub name: String,
    pub namespace: Option<String>,
    pub resource_version: Option<String>,
    pub creation_time: Option<Time>,
    pub owners: Vec<OwnerReference>,
    pub summary: String,
    pub details: Vec<(String, String)>,
}

impl Searchable for ExtraResource {
    fn search_data(&self) -> SearchData {
        let mut terms = vec![self.name.clone(), self.summary.clone()];
        terms.extend(self.owners.iter().map(|owner| owner.name.clone()));
        terms.extend(self.details.iter().map(|(_, value)| value.clone()));
        SearchData {
            resource: ResourceRef {
                kind: self.kind.clone(),
                namespace: self.namespace.clone(),
                name: self.name.clone(),
                uid: self.uid.clone(),
                resource_version: self.resource_version.clone(),
            },
            terms,
        }
    }
}

impl ExtraResource {
    impl_search_item!();

    fn from_value(kind: ResourceKind, value: Value) -> anyhow::Result<Self> {
        let m = &value["metadata"];
        let required = |key: &str| {
            m[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("Missing metadata.{key}"))
        };
        let uid = required("uid")?;
        let name = required("name")?;
        let namespace = m["namespace"].as_str().map(str::to_owned);
        anyhow::ensure!(namespace.is_some() || kind.is_cluster_scoped(), "Missing namespace");
        let mut details = Vec::new();
        let mut field = |label: &str, pointer: &str| {
            if let Some(v) = value.pointer(pointer).filter(|v| !v.is_null()) {
                details.push((
                    label.to_owned(),
                    v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()),
                ));
            }
        };
        use ResourceKind::*;
        match kind {
            ReplicaSet => {
                field("Replicas", "/status/replicas");
                field("Ready", "/status/readyReplicas");
                field("Desired", "/spec/replicas");
            },
            Job => {
                field("Active", "/status/active");
                field("Succeeded", "/status/succeeded");
                field("Failed", "/status/failed");
                field("Completions", "/spec/completions");
                let conditions = value.pointer("/status/conditions").and_then(Value::as_array);
                let state = ["Failed", "Complete", "Suspended"]
                    .into_iter()
                    .find(|kind| {
                        conditions.is_some_and(|cs| {
                            cs.iter().any(|c| {
                                c["type"].as_str() == Some(*kind)
                                    && c["status"].as_str() == Some("True")
                            })
                        })
                    })
                    .unwrap_or_else(|| {
                        if value.pointer("/status/active").and_then(Value::as_i64).unwrap_or(0) > 0
                        {
                            "Active"
                        } else {
                            "Observed"
                        }
                    });
                details.insert(0, ("State".into(), state.into()));
            },
            Service => {
                field("Type", "/spec/type");
                field("Cluster IP", "/spec/clusterIP");
                field("Ports", "/spec/ports");
                field("Selector", "/spec/selector");
            },
            Ingress => {
                field("Class", "/spec/ingressClassName");
                field("Rules", "/spec/rules");
                let mut hosts = Vec::new();
                let mut services = Vec::new();
                if let Some(rules) = value.pointer("/spec/rules").and_then(Value::as_array) {
                    for rule in rules {
                        if let Some(host) = rule["host"].as_str() {
                            hosts.push(host);
                        }
                        if let Some(paths) = rule.pointer("/http/paths").and_then(Value::as_array) {
                            for path in paths {
                                if let Some(name) =
                                    path.pointer("/backend/service/name").and_then(Value::as_str)
                                {
                                    services.push(name);
                                }
                            }
                        }
                    }
                }
                if let Some(name) =
                    value.pointer("/spec/defaultBackend/service/name").and_then(Value::as_str)
                {
                    services.push(name);
                }
                services.sort_unstable();
                services.dedup();
                details.push(("Hosts".into(), hosts.join(", ")));
                details.push(("Backend services".into(), serde_json::to_string(&services)?));
            },
            NetworkPolicy => {
                field("Policy types", "/spec/policyTypes");
                field("Pod selector", "/spec/podSelector");
            },
            PersistentVolumeClaim => {
                field("Phase", "/status/phase");
                field("Storage class", "/spec/storageClassName");
                field("Requested storage", "/spec/resources/requests/storage");
                field("Capacity", "/status/capacity/storage");
                field("Volume", "/spec/volumeName");
            },
            ConfigMap => {
                field("Type", "/type");
                let count = ["data", "binaryData"]
                    .iter()
                    .map(|k| value[*k].as_object().map_or(0, |m| m.len()))
                    .sum::<usize>();
                details.push(("Key count".into(), count.to_string()));
            },
            Secret => {
                details.push(("Visibility".into(), "Metadata only".into()));
            },
            ServiceAccount => {
                field("Automount service account token", "/automountServiceAccountToken");
                let count = value["imagePullSecrets"].as_array().map_or(0, Vec::len);
                details.push(("Image pull secret references".into(), count.to_string()));
            },
            PersistentVolume => {
                field("Phase", "/status/phase");
                field("Capacity", "/spec/capacity/storage");
                field("Storage class", "/spec/storageClassName");
                field("Reclaim policy", "/spec/persistentVolumeReclaimPolicy");
                field("Access modes", "/spec/accessModes");
                field("Claim namespace", "/spec/claimRef/namespace");
                field("Claim name", "/spec/claimRef/name");
                field("Claim UID", "/spec/claimRef/uid");
            },
            StorageClass => {
                field("Provisioner", "/provisioner");
                field("Reclaim policy", "/reclaimPolicy");
                field("Binding mode", "/volumeBindingMode");
                field("Allow expansion", "/allowVolumeExpansion");
            },
            Role | ClusterRole => {
                field("Rules", "/rules");
                let count = value["rules"].as_array().map_or(0, Vec::len);
                details.insert(0, ("Rule count".into(), count.to_string()));
            },
            RoleBinding | ClusterRoleBinding => {
                field("Role kind", "/roleRef/kind");
                field("Role name", "/roleRef/name");
                field("Subjects", "/subjects");
                let count = value["subjects"].as_array().map_or(0, Vec::len);
                details.push(("Subject count".into(), count.to_string()));
            },
            _ => anyhow::bail!("Unsupported summary kind"),
        }
        let summary = details
            .first()
            .map(|(k, v)| format!("{k}: {v}"))
            .unwrap_or_else(|| "Observed".into());
        let creation_time = if m["creationTimestamp"].is_null() {
            None
        } else {
            Some(serde_json::from_value(m["creationTimestamp"].clone())?)
        };
        let owners = if m["ownerReferences"].is_null() {
            vec![]
        } else {
            serde_json::from_value(m["ownerReferences"].clone())?
        };
        Ok(Self {
            kind,
            uid,
            name,
            namespace,
            resource_version: m["resourceVersion"].as_str().map(str::to_owned),
            creation_time,
            owners,
            summary,
            details,
        })
    }
}

macro_rules! convert {
    ($ty: ty,
        $kind: ident) => {
        impl TryFrom<$ty> for ExtraResource {
            type Error = anyhow::Error;
            fn try_from(v: $ty) -> anyhow::Result<Self> {
                Self::from_value(ResourceKind::$kind, serde_json::to_value(v)?)
            }
        }
    };
}

convert!(k8s_openapi::api::apps::v1::ReplicaSet, ReplicaSet);
convert!(k8s_openapi::api::batch::v1::Job, Job);
convert!(k8s_openapi::api::core::v1::Service, Service);
convert!(k8s_openapi::api::networking::v1::Ingress, Ingress);
convert!(k8s_openapi::api::networking::v1::NetworkPolicy, NetworkPolicy);
convert!(k8s_openapi::api::core::v1::ConfigMap, ConfigMap);

impl TryFrom<kube::api::PartialObjectMeta<k8s_openapi::api::core::v1::Secret>> for ExtraResource {
    type Error = anyhow::Error;
    fn try_from(
        v: kube::api::PartialObjectMeta<k8s_openapi::api::core::v1::Secret>,
    ) -> anyhow::Result<Self> {
        Self::from_value(
            ResourceKind::Secret,
            serde_json::json!({
                "metadata": v.metadata
            }),
        )
    }
}

convert!(k8s_openapi::api::core::v1::PersistentVolumeClaim, PersistentVolumeClaim);
convert!(k8s_openapi::api::core::v1::ServiceAccount, ServiceAccount);
convert!(k8s_openapi::api::core::v1::PersistentVolume, PersistentVolume);
convert!(k8s_openapi::api::storage::v1::StorageClass, StorageClass);
convert!(k8s_openapi::api::rbac::v1::Role, Role);
convert!(k8s_openapi::api::rbac::v1::RoleBinding, RoleBinding);
convert!(k8s_openapi::api::rbac::v1::ClusterRole, ClusterRole);
convert!(k8s_openapi::api::rbac::v1::ClusterRoleBinding, ClusterRoleBinding);
