#[macro_export]
macro_rules! fetch_all {
    ($client:expr, $sender:expr, $k8s:ty, $resource:expr, $out:ty) => {{
        let command = KubectlCommand::get($resource);
        $sender.send(command).await?;
        let api = kube::Api::<$k8s>::all($client);
        let list = api.list(&kube::api::ListParams::default()).await?;

        list.into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?
    }};
}

#[macro_export]
macro_rules! fetch_all_namespaced {
    ($client:expr, $k8s:ty, $out:ty, $sender:expr, $resource:expr, $ns:expr) => {{
        let command = KubectlCommand::get($resource);
        $sender.send(command).await?;
        let api = kube::Api::<$k8s>::namespaced($client, $ns);
        let list = api.list(&kube::api::ListParams::default()).await?;
        list.into_iter()
            .map(TryInto::try_into)
            .collect::<Result<Vec<$out>, _>>()?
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
            name: &str,
        ) -> anyhow::Result<Option<$type>> {
            let items = $fetch_fn(client, &sender).await?;
            Ok(items.iter().find(|x| x.name == name).cloned())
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
                            $sender.send(ResourceEvent::Added(Resource::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Modified(s)) => {
                            $sender.send(ResourceEvent::Modified(Resource::$resource_name(s.try_into()?))).await?;
                        }
                        Ok(kube::api::WatchEvent::Deleted(s)) => {
                            $sender.send(ResourceEvent::Deleted(Resource::$resource_name(s.try_into()?))).await?;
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
macro_rules! send_object {
    (
        $object:expr,
        $namespace:expr,
        $index_tx:expr,
        $app_tx:expr => $object_type:expr,
        $db_tx:expr => $db_type:expr
    ) => {
        tokio::join!(
            fetch_and_send_index_object($object.clone(), $index_tx.clone(),),
            fetch_and_send(
                $object.clone(),
                $app_tx.clone(),
                $namespace.clone(),
                $object_type,
            ),
            fetch_and_send($object, $db_tx.clone(), $namespace, $db_type,),
        )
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
