#[macro_export]
macro_rules! fetch_batch {
    (
        $client:expr,
        $sender:expr,
        $k8s:ty,
        $resource:expr,
        $out:ty,
        $continue_token:expr
    ) => {{
        let command = KubectlCommand::get($resource);
        $sender.send(command).await?;

        let api = kube::Api::<$k8s>::all($client);

        let mut params = kube::api::ListParams::default().limit(BATCH_LIST_LIMIT);

        if let Some(token) = $continue_token {
            params = params.continue_token(token);
        }

        let list = api.list(&params).await?;

        let continue_token = list.metadata.continue_.clone();

        let objects = list
            .items
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?;

        Ok::<_, anyhow::Error>(ObjectBatch {
            objects,
            continue_token,
        })
    }};
}

#[macro_export]
macro_rules! fetch_all_namespaced {
    (
        $client:expr,
        $sender:expr,
        $k8s:ty,
        $resource:expr,
        $out:ty,
        $ns:expr,
        $continue_token:expr
    ) => {{
        let command = KubectlCommand::get($resource);
        $sender.send(command).await?;

        let api = kube::Api::<$k8s>::namespaced($client, $ns);

        let mut params = kube::api::ListParams::default().limit(BATCH_LIST_LIMIT);

        if let Some(token) = $continue_token {
            params = params.continue_token(token);
        }

        let list = api.list(&params).await?;

        let continue_token = list.metadata.continue_.clone();

        let objects = list
            .items
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?;

        Ok::<_, anyhow::Error>(ObjectBatch {
            objects,
            continue_token,
        })
    }};
}

#[macro_export]
macro_rules! fetch_names {
    ($client:expr, $ty:ty, $ns:expr) => {{
        let items: Vec<$ty> = $crate::fetch_all_namespaced!($client, $ty, $ty, $ns);
        Ok::<Vec<String>, anyhow::Error>(items.into_iter().map(|x| x.name_any()).collect())
    }};
}

#[macro_export]
macro_rules! impl_has_spec {
    ($ty:ty, $spec:ty) => {
        impl HasSpec for $ty {
            type Spec = $spec;
            fn spec(&self) -> Option<&Self::Spec> {
                self.spec.as_ref()
            }
            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                self.spec.as_mut()
            }
        }
    };
    (required $ty:ty, $spec:ty) => {
        impl HasSpec for $ty {
            type Spec = $spec;
            fn spec(&self) -> Option<&Self::Spec> {
                Some(&self.spec)
            }
            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                Some(&mut self.spec)
            }
        }
    };

    (direct $ty:ty) => {
        impl HasSpec for $ty {
            type Spec = Self;

            fn spec(&self) -> Option<&Self::Spec> {
                Some(self)
            }

            fn spec_mut(&mut self) -> Option<&mut Self::Spec> {
                Some(self)
            }
        }
    };
}

#[macro_export]
macro_rules! cluster_owner {
    ($client:expr, $ns:expr, $type:ty) => {{
        fetch_cluster_obj::<$type>($client, $ns)
            .await?
            .metadata
            .owner_references
    }};
}

#[macro_export]
macro_rules! namespaced_owner {
    ($client:expr, $ns:expr, $name:expr, $type:ty) => {{
        fetch_ns_obj::<$type>($client, $ns, $name)
            .await?
            .metadata
            .owner_references
    }};
}

#[macro_export]
macro_rules! fetch_by_name {
    ($fn_name:ident, $fetch_fn:ident, $type:ty) => {
        pub async fn $fn_name(
            client: Client,
            sender: CmdSender,
            uid: &str,
            continue_token: Option<&str>,
        ) -> anyhow::Result<Option<$type>> {
            let items = $fetch_fn(client, &sender, continue_token).await?;
            Ok(items.objects.iter().find(|x| x.uid == uid).cloned())
        }
    };
}

#[macro_export]
macro_rules! fetch_by_name_with_namespace {
    ($fn_name:ident, $fetch_fn:ident, $type:ty) => {
        pub async fn $fn_name(
            client: Client,
            sender: CmdSender,
            uid: &str,
            ns: &str,
            continue_token: Option<&str>,
        ) -> anyhow::Result<Option<$type>> {
            let items = $fetch_fn(client, ns, sender, continue_token).await?;
            Ok(items.objects.iter().find(|x| x.uid == uid).cloned())
        }
    };
}

#[macro_export]
macro_rules! get_image_generic {
    ($fn_name:ident, $value:ty) => {
        fn $fn_name(value: &$value) -> Vec<String> {
            let containers = value
                .spec
                .as_ref()
                .and_then(|s| s.template.spec.as_ref())
                .and_then(|s| Some(s.containers.clone()));

            let mut images = Vec::new();

            if let Some(containers) = containers {
                for container in containers {
                    if let Some(image) = container.image {
                        images.push(image);
                    }
                }
            }
            images
        }
    };
}

#[macro_export]
macro_rules! get_containers {
    ($value:expr) => {
        $value
            .spec
            .as_ref()
            .and_then(|s| Some(s.containers.clone()))
    };
}

#[macro_export]
macro_rules! kubectl_resources {
    ($($variant:ident), * $(,)?) => {

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum KubectlResource {
            $($variant,)*
        }

        impl fmt::Display for KubectlResource {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let value = match self {
                    $(Self::$variant => stringify!($variant), )*
                };
                write!(f, "{}", value.to_lowercase())
            }
        }
    };
}

#[macro_export]
macro_rules! impl_watch_template {
    ($client:expr, $sender:expr, $exit:expr, $api_type:ty, $resource_name:ident) => {{
        let watch_params = WatchParams::default();
        let api = Api::<$api_type>::all($client);
        let mut stream = api.watch(&watch_params, "0").await?.boxed();

        loop {
            tokio::select! {
                _ = $exit.changed() => break,
                Some(status) = stream.next() => {
                    match status {
                        Ok(kube::api::WatchEvent::Added(s)) => {
                            $sender.send(ResourceEvent::Added(ResourceObject::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Modified(s)) => {
                            $sender.send(ResourceEvent::Modified(ResourceObject::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Deleted(s)) => {
                            $sender.send(ResourceEvent::Deleted(ResourceObject::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Error(e)) => {
                            eprintln!("watch error: {e:?}");
                        }
                        Err(e) => {
                            eprintln!("stream error: {e:?}");
                            break; // or propagate
                        }

                        _ => {continue}
                    }
                }
            }
        }
    }};
}

#[macro_export]
macro_rules! object_condition {
    ($object:ty) => {
        pub fn get_object_condition(object: &$object) -> Option<Vec<Condition>> {
            object
                .status
                .as_ref()?
                .conditions
                .as_ref()
                .map(|conditions| {
                    conditions
                        .iter()
                        .map(|x| Condition {
                            type_: x.type_.clone(),
                            status: x.status.clone(),
                        })
                        .collect()
                })
        }
    };
}

#[macro_export]
macro_rules! object_taints {
    ($object:ty) => {
        pub fn get_object_taints(object: &$object) -> Option<Vec<Taint>> {
            object.spec.as_ref()?.taints.as_ref().map(|taints| {
                taints
                    .iter()
                    .map(|x| Taint {
                        key: x.key.clone(),
                        value: x.value.clone().unwrap_or_default(),
                        effect: x.effect.clone(),
                    })
                    .collect()
            })
        }
    };
}

#[macro_export]
macro_rules! impl_age {
    () => {
        pub fn age(&self) -> String {
            self.creation_time
                .as_ref()
                .and_then(|time| convert_time(time).ok())
                .unwrap_or_default()
        }
    };
}

#[macro_export]
macro_rules! build_search_item {
    ($client:expr, $kind:expr, $namespace:expr, $name:expr, $uid:expr) => {
        search_box_data(
            $client.clone(),
            OwnerRefData {
                resource_kind: $kind,
                namespace: $namespace,
                resource_name: $name,
                resource_uid: $uid,
            },
        )
        .await?
    };
}

#[macro_export]
macro_rules! paginate {
    (
        $client:expr,
        $sender:expr,
        $tx:expr,
        $fetch_fn:path,
        [$($ns_fn:path)?],
        $variant:path,
        $fetch_type:expr
    ) => {{
        let client = $client.clone();
        let sender = $sender.clone();
        let tx = $tx.clone();
        let fetch_type = $fetch_type.clone();

        async move {
            let scope = ResourceScope::from(&FetchType::Fetch);
            $(
                let scope = {
                    let _ = stringify!($ns_fn);
                    ResourceScope::from(&fetch_type)
                };
            )?

            let mut token: Option<String> = None;
            let mut page_idx = 0;

            loop {
                let result = match &fetch_type {
                    $(
                        FetchType::WithNamespaced(ns) => {
                            $ns_fn(
                                client.clone(),
                                ns.as_str(),
                                sender.clone(),
                                token.as_deref(),
                            ).await
                        }
                    )?
                    _ => {
                        $fetch_fn(client.clone(), &sender, token.as_deref()).await
                    }
                };

                let batch = match result {
                    Ok(batch) => batch,
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        break;
                    }
                };

                token = batch.continue_token;

                let object = ResourceBatch {
                    objects: $variant(Arc::new(batch.objects)),
                    page_idx,
                    scope: scope.clone(),
                };

                if tx.send(Ok(object)).await.is_err() {
                    break;
                }

                page_idx += 1;

                if token.as_deref().is_none_or(str::is_empty) {
                    break;
                }
            }
        }
    }};
}

#[macro_export]
macro_rules! api_info {
    ($ty:ty) => {{
        let dt = Default::default();

        (
            <$ty as kube::Resource>::group(&dt).into_owned(),
            <$ty as kube::Resource>::version(&dt).into_owned(),
        )
    }};
}

#[macro_export]
macro_rules! impl_search_item {
    () => {
        pub fn search_item(&self) -> SearchItem {
            let data = self.search_data();
            let object_name = self
                .owner_references
                .as_ref()
                .and_then(|refs| refs.iter().find(|owner| owner.controller == Some(true)))
                .map(|owner| owner.name.clone())
                .unwrap_or_else(|| self.name.clone());

            SearchItem {
                type_: data.resource.kind,
                uuid: data.resource.uid,
                resource_name: data.resource.name,
                object_name,
            }
        }
    };
}

#[macro_export]
macro_rules! convert_labels {
    () => {
        fn convert_labels(labels_map: &BTreeMap<String, String>) -> String {
            serde_json::to_string(labels_map).unwrap_or_default()
        }
    };
}

#[macro_export]
macro_rules! collect_objects {
    ($rows:expr, $kind:expr, $variant:path, $output:path) => {{
        let mut objects = Vec::new();

        while let Some(row) = $rows.next()? {
            let blob: Vec<u8> = row.get(0)?;

            match decompress_resource($kind.clone(), &blob)? {
                $variant(obj) => objects.push(obj),
                _ => anyhow::bail!("Unexpected resource type"),
            }
        }

        $output(Arc::new(objects))
    }};
}

#[macro_export]
macro_rules! render_panel_content {
    ($ui:expr, $t:expr, $pane:expr, $lines:expr, $ops:expr, $containers:expr, $terminal:expr) => {
        match $terminal {
            Some(session) => terminal_view($ui, $t, session),
            None => logs_content($ui, $t, $pane, $lines, $ops, $containers),
        }
    };
}
