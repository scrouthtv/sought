//! Bridge between persisted locators and the GUI-free runtime mount registry.
use crate::{SavedLocation, SavedRoot};
use sought_fs::RequestContext;
use sought_fs::mounts::{
    AccessScope, LayerSpec, Location, MountError, MountErrorKind, MountRegistry, MountResult,
    ProbeBudget, RootSource, RootSpec,
};

impl SavedLocation {
    /// Resolve on a worker. Restoring a saved locator always uses ordinary access.
    /// The caller supplies the identity of the current provider account when applicable.
    pub fn resolve_live(
        &self,
        registry: &MountRegistry,
        principal: &str,
        context: &RequestContext,
    ) -> MountResult<Location> {
        context.check_cancelled()?;
        let unavailable = || {
            MountError::new(
                MountErrorKind::InvalidPath,
                "Saved location is unavailable on this system",
            )
        };
        let Self::Mounted { root, layers, path } = self else {
            return self
                .local_path()
                .map(|path| registry.local(path))
                .ok_or_else(unavailable);
        };
        let mut access = AccessScope::ordinary(principal);
        let mut location = match root {
            SavedRoot::Local { path } => {
                access = AccessScope::default();
                registry.local(path.to_path().ok_or_else(unavailable)?)
            }
            SavedRoot::Remote {
                provider,
                connection_id,
            } => registry
                .open_root(
                    provider,
                    &RootSpec {
                        source: RootSource::Remote(connection_id.clone()),
                        snapshot: None,
                        options: Vec::new(),
                    },
                    &access,
                    context,
                )?
                .root(),
            SavedRoot::Device {
                provider,
                device_id,
            } => registry
                .open_root(
                    provider,
                    &RootSpec {
                        source: RootSource::Device(device_id.clone()),
                        snapshot: None,
                        options: Vec::new(),
                    },
                    &access,
                    context,
                )?
                .root(),
        };
        for layer in layers {
            let source = location
                .mount
                .resolve_path(&location.path, &layer.source.components)?;
            let entry = Location {
                mount: location.mount,
                path: source,
            }
            .entry_ref(context)?;
            if layer
                .entry_id
                .as_deref()
                .is_some_and(|id| id != entry.id().0.as_ref())
            {
                return Err(MountError::new(
                    MountErrorKind::SourceChanged,
                    "Saved mount backing identity changed",
                ));
            }
            let pipeline: Vec<_> = layer
                .transforms
                .iter()
                .chain(std::iter::once(&layer.provider))
                .map(|provider| LayerSpec {
                    provider: provider.clone(),
                    options: Vec::new(),
                })
                .collect();
            location = registry
                .open_layer(&entry, &pipeline, &access, ProbeBudget::default(), context)?
                .root();
        }
        location.path = location
            .mount
            .resolve_path(&location.path, &path.components)?;
        Ok(location)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NativePath, SavedLayer, SavedPath};
    use sought_fs::MockFs;
    use sought_fs::mounts::{
        LayerBytes, LayerOutput, MountNamespace, ProbeData, ProbeResult, VfsProvider,
    };
    use std::path::Path;
    use std::sync::Arc;

    struct Fixture;

    impl VfsProvider for Fixture {
        fn id(&self) -> &str {
            "fixture"
        }

        fn probe(&self, data: &ProbeData<'_>) -> ProbeResult {
            if data.name == "fixture.archive" {
                ProbeResult::Match
            } else {
                ProbeResult::NoMatch
            }
        }

        fn open_layer(
            &self,
            _: Arc<dyn LayerBytes>,
            _: &[Arc<dyn LayerBytes>],
            _: &[u8],
            _: &AccessScope,
            _: &RequestContext,
        ) -> MountResult<LayerOutput> {
            let fs = MockFs::new(false);
            fs.add_file(Path::new("/inner"), b"content".to_vec());
            Ok(LayerOutput::Namespace(MountNamespace {
                fs: Arc::new(fs),
                root: "/".into(),
            }))
        }
    }

    #[test]
    fn mounted_saved_locator_resolves_through_the_injected_registry() {
        let local = Arc::new(MockFs::new(false));
        local.add_file(Path::new("/fixture.archive"), b"archive".to_vec());
        let mut registry = MountRegistry::new(local);
        registry.register(Arc::new(Fixture)).unwrap();
        let ctx = RequestContext::default();
        let backing = registry
            .local("/fixture.archive".into())
            .entry_ref(&ctx)
            .unwrap();
        let saved = SavedLocation::Mounted {
            root: SavedRoot::Local {
                path: NativePath::Text("/".into()),
            },
            layers: vec![SavedLayer {
                provider: "fixture".into(),
                transforms: vec![],
                source: SavedPath {
                    components: vec![b"fixture.archive".to_vec()],
                },
                entry_id: Some(backing.id().0.to_vec()),
            }],
            path: SavedPath {
                components: vec![b"inner".to_vec()],
            },
        };
        let a = saved
            .resolve_live(&registry, "ignored-for-local", &ctx)
            .unwrap();
        let b = saved.resolve_live(&registry, "", &ctx).unwrap();
        assert_eq!(a.mount.id(), b.mount.id());
        assert!(a.mount.filesystem(&ctx).unwrap().exists(&a.path));
    }
}
