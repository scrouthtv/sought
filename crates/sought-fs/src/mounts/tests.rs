use super::*;
use crate::MockFs;
use std::io::{self, Cursor, Read};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::thread;
use std::time::Instant;

struct Fixture {
    id: &'static str,
    signature: ProbeRead,
    status: ProbeResult,
    sibling: Option<&'static str>,
    transform: bool,
    opens: AtomicUsize,
}

impl Fixture {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            signature: ProbeRead { offset: 0, len: 2 },
            status: ProbeResult::Match,
            sibling: None,
            transform: false,
            opens: AtomicUsize::new(0),
        }
    }

    fn root() -> RootSpec {
        RootSpec {
            source: RootSource::Remote("fixture".into()),
            snapshot: None,
            options: vec![],
        }
    }

    fn namespace() -> MountNamespace {
        let fs = MockFs::new(false);
        fs.add_file(Path::new("/one"), b"OKok".to_vec());
        fs.add_file(Path::new("/two"), b"OKdata".to_vec());
        MountNamespace {
            fs: Arc::new(fs),
            root: PathBuf::from("/"),
        }
    }
}

impl VfsProvider for Fixture {
    fn id(&self) -> &str {
        self.id
    }

    fn discover_roots(&self, _: &AccessScope, _: &RequestContext) -> MountResult<Vec<RootSpec>> {
        Ok(vec![Self::root()])
    }

    fn open_root(
        &self,
        _: &RootSpec,
        _: &AccessScope,
        _: &RequestContext,
    ) -> MountResult<MountNamespace> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Self::namespace())
    }

    fn probe(&self, data: &ProbeData<'_>) -> ProbeResult {
        match data.sampled(self.signature) {
            Some(b"OK") => self.status,
            Some(_) => ProbeResult::NoMatch,
            None => ProbeResult::Need(self.signature),
        }
    }

    fn sibling_names(&self, _: &OsStr, _: &[u8]) -> MountResult<Vec<Vec<u8>>> {
        Ok(self
            .sibling
            .map(|name| name.as_bytes().to_vec())
            .into_iter()
            .collect())
    }

    fn open_layer(
        &self,
        primary: Arc<dyn LayerBytes>,
        siblings: &[Arc<dyn LayerBytes>],
        _: &[u8],
        _: &AccessScope,
        context: &RequestContext,
    ) -> MountResult<LayerOutput> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        let mut signature = [0; 2];
        primary
            .open(context)?
            .read_exact(&mut signature)
            .map_err(LookupError::from_io)?;
        for sibling in siblings {
            sibling
                .open(context)?
                .read_exact(&mut signature)
                .map_err(LookupError::from_io)?;
        }
        if self.transform {
            Ok(LayerOutput::Bytes {
                name: "decoded".into(),
                source: Arc::new(Decoded),
            })
        } else {
            Ok(LayerOutput::Namespace(Self::namespace()))
        }
    }
}

struct Decoded;

impl LayerBytes for Decoded {
    fn open(&self, _: &RequestContext) -> MountResult<Box<dyn Read + Send>> {
        Ok(Box::new(Cursor::new(b"OK")))
    }
}

fn pipeline(ids: &[&str]) -> Vec<LayerSpec> {
    ids.iter()
        .map(|id| LayerSpec {
            provider: (*id).into(),
            options: vec![],
        })
        .collect()
}

fn local_fixture() -> (Arc<MockFs>, MountRegistry) {
    let fs = Arc::new(MockFs::new(false));
    fs.add_file(Path::new("/one"), b"OKok".to_vec());
    fs.add_file(Path::new("/two"), b"OKdata".to_vec());
    let registry = MountRegistry::new(fs.clone());
    (fs, registry)
}

fn error<T>(result: MountResult<T>) -> MountErrorKind {
    result.err().expect("expected mount error").kind
}

#[test]
fn compatible_concurrent_root_opens_share_the_mount_and_index() {
    let (_, mut registry) = local_fixture();
    let fixture = Arc::new(Fixture::new("remote"));
    registry.register(fixture.clone()).unwrap();
    let context = RequestContext::default();
    let access = AccessScope::ordinary("alice");
    let roots = registry
        .discover_roots("remote", &access, &context)
        .unwrap();
    let root = &roots[0];
    let barrier = Barrier::new(2);
    let (a, b) = thread::scope(|scope| {
        let open = || {
            barrier.wait();
            registry
                .open_root("remote", root, &access, &context)
                .unwrap()
        };
        let worker = scope.spawn(open);
        (open(), worker.join().unwrap())
    });
    assert!(Arc::ptr_eq(&a, &b));
    assert!(Arc::ptr_eq(
        a.filesystem(&context).unwrap(),
        b.filesystem(&context).unwrap()
    ));
    assert_eq!(fixture.opens.load(Ordering::Relaxed), 1);

    for (root, access) in [
        (root.clone(), AccessScope::ordinary("bob")),
        (
            RootSpec {
                snapshot: Some("old".into()),
                ..root.clone()
            },
            access.clone(),
        ),
        (
            RootSpec {
                options: vec![1],
                ..root.clone()
            },
            access.clone(),
        ),
    ] {
        let other = registry
            .open_root("remote", &root, &access, &context)
            .unwrap();
        assert_ne!(other.id(), a.id());
    }
}

#[test]
fn grants_are_explicit_and_expire_even_when_mounts_or_readers_remain() {
    let (_, mut registry) = local_fixture();
    registry.register(Arc::new(Fixture::new("remote"))).unwrap();
    let context = RequestContext::default();
    let ordinary = AccessScope::ordinary("alice");
    let ordinary_root = registry
        .open_root("remote", &Fixture::root(), &ordinary, &context)
        .unwrap();
    let grant = MountGrant::new(Instant::now() + Duration::from_secs(30));
    let other_grant = MountGrant::new(Instant::now() + Duration::from_secs(30));
    let access = AccessScope::approved("alice", &grant);
    let other_access = AccessScope::approved("alice", &other_grant);
    let root = registry
        .open_root("remote", &Fixture::root(), &access, &context)
        .unwrap();
    let other_root = registry
        .open_root("remote", &Fixture::root(), &other_access, &context)
        .unwrap();
    assert_ne!(root.id(), ordinary_root.id());
    assert_ne!(root.id(), other_root.id());
    assert_eq!(
        error(root.filesystem(&context)),
        MountErrorKind::ScopeMismatch
    );
    let primary = Location {
        mount: root.clone(),
        path: "/one".into(),
    }
    .entry_ref(&context)
    .unwrap();
    let layers = pipeline(&["remote"]);
    assert_eq!(
        error(registry.open_layer(
            &primary,
            &layers,
            &ordinary,
            ProbeBudget::default(),
            &context
        )),
        MountErrorKind::ScopeMismatch
    );
    let layer = registry
        .open_layer(&primary, &layers, &access, ProbeBudget::default(), &context)
        .unwrap();
    let mut reader = EntryBytes(primary).open(&context).unwrap();
    drop(grant);
    assert_eq!(
        reader.read(&mut [0; 1]).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        error(layer.validate(&context)),
        MountErrorKind::AccessExpired
    );
    assert!(other_root.validate(&context).is_ok());
    let expired = MountGrant::new(Instant::now());
    assert_eq!(
        error(registry.open_root(
            "remote",
            &Fixture::root(),
            &AccessScope::approved("alice", &expired),
            &context
        )),
        MountErrorKind::AccessExpired
    );
}

#[test]
fn transform_pipeline_pins_every_volume_and_reopens_after_changes() {
    let (fs, mut registry) = local_fixture();
    let mut transform = Fixture::new("transform");
    transform.transform = true;
    transform.sibling = Some("two");
    let namespace = Arc::new(Fixture::new("namespace"));
    registry.register(Arc::new(transform)).unwrap();
    registry.register(namespace.clone()).unwrap();
    let context = RequestContext::default();
    let access = AccessScope::default();
    let budget = ProbeBudget::default();
    let path = registry.local("/one".into());
    let primary = path.entry_ref(&context).unwrap();
    let layers = pipeline(&["transform", "namespace"]);
    let a = registry
        .open_layer(&primary, &layers, &access, budget, &context)
        .unwrap();
    let b = registry
        .open_layer(&primary, &layers, &access, budget, &context)
        .unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(namespace.opens.load(Ordering::Relaxed), 1);
    fs.add_file(Path::new("/two"), b"OKupdated".to_vec());
    assert_eq!(error(a.validate(&context)), MountErrorKind::SourceChanged);
    let c = registry
        .open_layer(&primary, &layers, &access, budget, &context)
        .unwrap();
    assert_ne!(a.id(), c.id());
    fs.add_file(Path::new("/one"), b"OKchanged".to_vec());
    assert_eq!(error(c.validate(&context)), MountErrorKind::SourceChanged);
    let updated = path.entry_ref(&context).unwrap();
    assert_ne!(updated.revision(), primary.revision());
    let d = registry
        .open_layer(&updated, &layers, &access, budget, &context)
        .unwrap();
    assert_ne!(d.id(), c.id());
    assert_eq!(namespace.opens.load(Ordering::Relaxed), 3);
}

#[test]
fn bad_mount_candidates_leave_the_parent_usable() {
    let (_, mut registry) = local_fixture();
    registry.register(Arc::new(Fixture::new("a"))).unwrap();
    registry.register(Arc::new(Fixture::new("b"))).unwrap();
    assert_eq!(
        error(registry.register(Arc::new(Fixture::new("a")))),
        MountErrorKind::DuplicateProvider
    );
    let mut cycle = Fixture::new("cycle");
    cycle.sibling = Some("one");
    registry.register(Arc::new(cycle)).unwrap();
    let mut missing = Fixture::new("missing-sibling");
    missing.sibling = Some("three");
    registry.register(Arc::new(missing)).unwrap();
    let ctx = RequestContext::default();
    let access = AccessScope::default();
    let parent = registry.local("/one".into());
    let entry = parent.entry_ref(&ctx).unwrap();
    let budget = ProbeBudget { bytes: 2, reads: 1 };
    assert_eq!(
        error(registry.identify_layer(&entry, &access, budget, &ctx)),
        MountErrorKind::Ambiguous
    );
    let open = |provider, budget| {
        registry.open_layer(&entry, &pipeline(&[provider]), &access, budget, &ctx)
    };
    assert_eq!(error(open("none", budget)), MountErrorKind::MissingProvider);
    assert_eq!(error(open("cycle", budget)), MountErrorKind::Cycle);
    assert_eq!(
        error(open("missing-sibling", budget)),
        MountErrorKind::MissingVolume
    );
    assert_eq!(
        error(open("a", ProbeBudget { bytes: 1, reads: 1 })),
        MountErrorKind::ProbeBudget
    );
    assert!(parent.mount.filesystem(&ctx).unwrap().exists(&parent.path));
    assert!(open("a", budget).is_ok());
}

#[test]
fn range_probe_states_and_transform_depth_are_explicit() {
    let (_, mut registry) = local_fixture();
    for (id, status) in [
        ("locked", ProbeResult::Locked),
        ("corrupt", ProbeResult::Corrupt),
        ("method", ProbeResult::UnsupportedMethod),
    ] {
        registry
            .register(Arc::new(Fixture {
                status,
                ..Fixture::new(id)
            }))
            .unwrap();
    }
    let range = ProbeRead { offset: 1, len: 2 };
    registry
        .register(Arc::new(Fixture {
            signature: range,
            ..Fixture::new("range")
        }))
        .unwrap();
    let ctx = RequestContext::default();
    let entry = registry.local("/one".into()).entry_ref(&ctx).unwrap();
    let access = AccessScope::default();
    for (id, kind) in [
        ("locked", MountErrorKind::Locked),
        ("corrupt", MountErrorKind::Corrupt),
        ("method", MountErrorKind::UnsupportedMethod),
        ("range", MountErrorKind::NoMatch),
    ] {
        assert_eq!(
            error(registry.open_layer(
                &entry,
                &pipeline(&[id]),
                &access,
                ProbeBudget::default(),
                &ctx
            )),
            kind
        );
    }
    let mut probe = ProbeSession {
        budget: ProbeBudget::default(),
        samples: Vec::new(),
    };
    assert_eq!(
        probe
            .probe(
                registry.provider("range").unwrap().as_ref(),
                OsStr::new("one"),
                &Decoded,
                &ctx
            )
            .unwrap(),
        ProbeResult::Need(range)
    );
    assert_eq!(
        error(registry.open_layer(
            &entry,
            &pipeline(&["range"; 9]),
            &access,
            ProbeBudget::default(),
            &ctx
        )),
        MountErrorKind::Depth
    );
}

#[test]
fn a_provider_reentering_the_same_key_fails_without_leaving_a_reservation() {
    struct Reentrant {
        registry: Weak<MountRegistry>,
        nested: AtomicBool,
    }

    impl VfsProvider for Reentrant {
        fn id(&self) -> &str {
            "reentrant"
        }

        fn open_root(
            &self,
            root: &RootSpec,
            access: &AccessScope,
            context: &RequestContext,
        ) -> MountResult<MountNamespace> {
            if !self.nested.swap(true, Ordering::Relaxed) {
                self.registry
                    .upgrade()
                    .unwrap()
                    .open_root(self.id(), root, access, context)?;
            }
            Ok(Fixture::namespace())
        }
    }

    let registry = Arc::new_cyclic(|weak| {
        let (_, mut registry) = local_fixture();
        registry
            .register(Arc::new(Reentrant {
                registry: weak.clone(),
                nested: AtomicBool::new(false),
            }))
            .unwrap();
        registry
    });
    let context = RequestContext::default();
    let access = AccessScope::default();
    let root = Fixture::root();
    assert_eq!(
        error(registry.open_root("reentrant", &root, &access, &context)),
        MountErrorKind::Cycle
    );
    assert!(
        registry
            .open_root("reentrant", &root, &access, &context)
            .is_ok()
    );
}

#[test]
fn mount_io_errors_preserve_scope_expiry_and_cancellation() {
    let expired = MountError::new(MountErrorKind::AccessExpired, "expired");
    let wrapped = io::Error::new(io::ErrorKind::PermissionDenied, expired.clone());
    assert_eq!(MountError::from(wrapped), expired);

    let cancelled = LookupError::new(LookupErrorKind::Cancelled, "cancelled");
    assert_eq!(
        MountError::from(io::Error::other(cancelled)).kind,
        MountErrorKind::Lookup(LookupErrorKind::Cancelled)
    );
}

#[test]
fn weak_mount_cache_reopens_an_unused_namespace() {
    let (_, mut registry) = local_fixture();
    let fixture = Arc::new(Fixture::new("remote"));
    registry.register(fixture.clone()).unwrap();
    let root = Fixture::root();
    let access = AccessScope::default();
    let context = RequestContext::default();
    let first = registry
        .open_root("remote", &root, &access, &context)
        .unwrap();
    let old_id = first.id();
    let weak = Arc::downgrade(&first);
    drop(first);
    assert!(weak.upgrade().is_none());
    let reopened = registry
        .open_root("remote", &root, &access, &context)
        .unwrap();
    assert_ne!(reopened.id(), old_id);
    assert_eq!(fixture.opens.load(Ordering::Relaxed), 2);
}

#[test]
fn unsupported_range_leaves_budget_for_a_prefix_and_eof_is_shared() {
    use super::probe::ProbeSession;
    let context = RequestContext::default();
    let mut session = ProbeSession {
        budget: ProbeBudget { bytes: 8, reads: 1 },
        samples: Vec::new(),
    };
    let mut range = Fixture::new("range");
    range.signature = ProbeRead { offset: 4, len: 2 };
    assert_eq!(
        session
            .probe(&range, OsStr::new("entry"), &Decoded, &context)
            .unwrap(),
        ProbeResult::Need(range.signature)
    );
    let mut prefix = Fixture::new("prefix");
    prefix.signature.len = 4;
    assert_eq!(
        session
            .probe(&prefix, OsStr::new("entry"), &Decoded, &context)
            .unwrap(),
        ProbeResult::Match
    );
    prefix.signature.len = 8;
    assert_eq!(
        session
            .probe(&prefix, OsStr::new("entry"), &Decoded, &context)
            .unwrap(),
        ProbeResult::Match
    );
    assert_eq!(session.budget.reads, 0);
}

#[test]
fn layers_probe_and_find_siblings_using_the_backing_providers_path_rules() {
    struct CustomPaths;
    impl VfsProvider for CustomPaths {
        fn id(&self) -> &str {
            "custom-paths"
        }

        fn open_root(
            &self,
            _: &RootSpec,
            _: &AccessScope,
            _: &RequestContext,
        ) -> MountResult<MountNamespace> {
            let fs = MockFs::new(false);
            fs.add_file("/root|main", b"OK");
            fs.add_file("/root|sibling", b"OK");
            Ok(MountNamespace {
                fs: Arc::new(fs),
                root: "/root".into(),
            })
        }

        fn split_parent_and_name<'a>(&self, path: &'a Path) -> MountResult<(&'a Path, &'a OsStr)> {
            let (parent, name) = path
                .to_str()
                .and_then(|path| path.rsplit_once('|'))
                .ok_or_else(invalid_path)?;
            Ok((Path::new(parent), OsStr::new(name)))
        }

        fn resolve_path(&self, base: &Path, components: &[Vec<u8>]) -> MountResult<PathBuf> {
            let mut path = base.to_str().ok_or_else(invalid_path)?.to_owned();
            for component in components {
                path.push('|');
                path.push_str(std::str::from_utf8(component).map_err(|_| invalid_path())?);
            }
            Ok(path.into())
        }
    }

    struct NamedLayer(Fixture);
    impl VfsProvider for NamedLayer {
        fn id(&self) -> &str {
            self.0.id()
        }
        fn probe(&self, data: &ProbeData<'_>) -> ProbeResult {
            assert_eq!(data.name, "main");
            self.0.probe(data)
        }
        fn sibling_names(&self, name: &OsStr, options: &[u8]) -> MountResult<Vec<Vec<u8>>> {
            assert_eq!(name, "main");
            self.0.sibling_names(name, options)
        }
        fn open_layer(
            &self,
            primary: Arc<dyn LayerBytes>,
            siblings: &[Arc<dyn LayerBytes>],
            options: &[u8],
            access: &AccessScope,
            context: &RequestContext,
        ) -> MountResult<LayerOutput> {
            assert_eq!(siblings.len(), 1);
            self.0
                .open_layer(primary, siblings, options, access, context)
        }
    }

    let (_, mut registry) = local_fixture();
    registry.register(Arc::new(CustomPaths)).unwrap();
    registry
        .register(Arc::new(NamedLayer(Fixture {
            sibling: Some("sibling"),
            ..Fixture::new("layer")
        })))
        .unwrap();
    let access = AccessScope::default();
    let context = RequestContext::default();
    let mount = registry
        .open_root("custom-paths", &Fixture::root(), &access, &context)
        .unwrap();
    let entry = Location {
        mount,
        path: "/root|main".into(),
    }
    .entry_ref(&context)
    .unwrap();
    let budget = ProbeBudget::default();
    assert_eq!(
        registry
            .identify_layer(&entry, &access, budget, &context)
            .unwrap(),
        "layer"
    );
    assert!(
        registry
            .open_layer(&entry, &pipeline(&["layer"]), &access, budget, &context)
            .is_ok()
    );
}

#[test]
fn seekable_mount_backing_checks_scope_depth_and_revocation() {
    use crate::{MemoryScratch, SeekPolicy};

    let (_, registry) = local_fixture();
    let mut registry = registry.with_scratch_store(Arc::new(MemoryScratch));
    registry.register(Arc::new(Fixture::new("remote"))).unwrap();
    let context = RequestContext::default();
    let grant = MountGrant::new(Instant::now() + Duration::from_secs(30));
    let access = AccessScope::approved("alice", &grant);
    let root = registry
        .open_root("remote", &Fixture::root(), &access, &context)
        .unwrap();
    let entry = Location {
        mount: root,
        path: "/one".into(),
    }
    .entry_ref(&context)
    .unwrap();
    assert_eq!(
        error(registry.open_seekable_entry(
            &entry,
            &AccessScope::ordinary("alice"),
            SeekPolicy::default(),
            context.clone()
        )),
        MountErrorKind::ScopeMismatch,
    );
    let layer = registry
        .open_layer(
            &entry,
            &pipeline(&["remote"]),
            &access,
            ProbeBudget::default(),
            &context,
        )
        .unwrap();
    let nested = Location {
        mount: layer,
        path: "/one".into(),
    }
    .entry_ref(&context)
    .unwrap();
    assert_eq!(
        error(registry.open_seekable_entry(
            &nested,
            &access,
            SeekPolicy {
                max_depth: 0,
                ..Default::default()
            },
            context.clone()
        )),
        MountErrorKind::Lookup(LookupErrorKind::LimitExceeded),
    );
    let backing = registry
        .open_seekable_entry(&entry, &access, SeekPolicy::default(), context)
        .unwrap();
    let mut cached = backing.cursor(Default::default());
    cached.read_exact(&mut [0]).unwrap();
    grant.revoke();
    let failure = cached.read_exact(&mut [0]).unwrap_err();
    assert_eq!(
        failure
            .get_ref()
            .unwrap()
            .downcast_ref::<LookupError>()
            .unwrap()
            .kind,
        LookupErrorKind::PermissionDenied
    );
}

#[test]
fn seekable_mount_backing_detects_deleted_entries_on_the_next_fetch() {
    use crate::SeekPolicy;
    use std::io::{Seek, SeekFrom};

    let (fs, registry) = local_fixture();
    fs.add_file("/big", vec![7; 180_000]);
    let context = RequestContext::default();
    let entry = registry.local("/big".into()).entry_ref(&context).unwrap();
    let backing = registry
        .open_seekable_entry(
            &entry,
            &AccessScope::default(),
            SeekPolicy::default(),
            context,
        )
        .unwrap();
    let mut cursor = backing.cursor(Default::default());
    let mut first = [0];
    cursor.read_exact(&mut first).unwrap();
    assert_eq!(first, [7]);
    fs.remove_file(Path::new("/big")).unwrap();
    cursor.seek(SeekFrom::Start(100_000)).unwrap();
    let failure = cursor.read_exact(&mut first).unwrap_err();
    assert_eq!(
        failure
            .get_ref()
            .unwrap()
            .downcast_ref::<LookupError>()
            .unwrap()
            .kind,
        LookupErrorKind::SourceChanged
    );
    assert!(
        backing
            .cursor(Default::default())
            .read_exact(&mut first)
            .is_err()
    );
}
