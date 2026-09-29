use kube::Client;

use crate::activity::ResourceKind;

#[derive(Debug, Clone, PartialEq)]
pub struct SearchItem {
    pub type_: ResourceKind,
    pub resource_name: String,
    pub object_name: String, // Namespace/Node names
}

pub fn search_box(client: Client, resource_kind: ResourceKind) -> anyhow::Result<SearchItem> {
    todo!()
}
