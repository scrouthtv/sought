//! Runtime provider registry and backing graph. All provider calls may block.
use crate::{
    EntryId, EntryKind, FileSystem, LookupError, LookupErrorKind, RequestContext, Revision,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

mod access;
mod probe;

use access::ScopeKey;
pub use access::{AccessScope, MountGrant};
use probe::{EntryBytes, ProbeSession, probe_match};
pub use probe::{LayerBytes, ProbeBudget, ProbeData, ProbeRead, ProbeResult};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const MAX_MOUNT_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MountId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountErrorKind {
    MissingProvider,
    DuplicateProvider,
    Ambiguous,
    NoMatch,
    MoreData,
    Locked,
    Corrupt,
    MissingVolume,
    UnsupportedMethod,
    ProbeBudget,
    Cycle,
    Depth,
    InvalidPath,
    SourceChanged,
    UntrackableSource,
    AccessExpired,
    ScopeMismatch,
    Lookup(LookupErrorKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountError {
    pub kind: MountErrorKind,
    pub detail: String,
}

impl MountError {
    pub fn new(kind: MountErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

impl From<LookupError> for MountError {
    fn from(error: LookupError) -> Self {
        Self::new(MountErrorKind::Lookup(error.kind), error.detail)
    }
}

impl fmt::Display for MountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for MountError {}

impl From<std::io::Error> for MountError {
    fn from(error: std::io::Error) -> Self {
        if let Some(inner) = error.get_ref() {
            if let Some(error) = inner.downcast_ref::<Self>() {
                return error.clone();
            }
            if let Some(error) = inner.downcast_ref::<LookupError>() {
                return error.clone().into();
            }
        }
        LookupError::from_io(error).into()
    }
}

pub type MountResult<T> = Result<T, MountError>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RootSource {
    Remote(String),
    Device(String),
}

/// Provider-discovered locator. IDs and options are opaque non-secret values.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootSpec {
    pub source: RootSource,
    pub snapshot: Option<String>,
    pub options: Vec<u8>,
}

pub struct MountNamespace {
    pub fs: Arc<dyn FileSystem>,
    pub root: PathBuf,
}

#[derive(Clone)]
pub struct Location {
    pub mount: Arc<LiveMount>,
    pub path: PathBuf,
}

#[derive(Clone)]
pub struct EntryRef {
    location: Location,
    id: EntryId,
    revision: Revision,
}

impl EntryRef {
    pub fn location(&self) -> &Location {
        &self.location
    }

    pub fn id(&self) -> &EntryId {
        &self.id
    }

    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    fn key(&self) -> EntryKey {
        EntryKey {
            mount: self.location.mount.id,
            path: self.location.path.clone(),
            id: self.id.clone(),
            revision: self.revision.clone(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct EntryKey {
    mount: MountId,
    path: PathBuf,
    id: EntryId,
    revision: Revision,
}

pub struct LiveMount {
    id: MountId,
    namespace: MountNamespace,
    provider: Option<Arc<dyn VfsProvider>>,
    access: AccessScope,
    dependencies: Vec<EntryRef>,
    depth: usize,
}

impl LiveMount {
    pub fn id(&self) -> MountId {
        self.id
    }

    pub fn root(self: &Arc<Self>) -> Location {
        Location {
            mount: self.clone(),
            path: self.namespace.root.clone(),
        }
    }

    /// Check the entire backing chain before beginning work. Shared ancestors are validated once.
    pub fn validate(&self, context: &RequestContext) -> MountResult<()> {
        self.validate_chain(context, &mut HashSet::new())
    }

    fn validate_chain(
        &self,
        context: &RequestContext,
        checked: &mut HashSet<MountId>,
    ) -> MountResult<()> {
        if !checked.insert(self.id) {
            return Ok(());
        }
        self.access.check()?;
        context.check_cancelled()?;
        for entry in &self.dependencies {
            let parent = &entry.location.mount;
            parent.validate_chain(context, checked)?;
            if stamp(&parent.namespace.fs, &entry.location.path, context).map_err(|error| {
                match error.kind {
                    MountErrorKind::MissingVolume | MountErrorKind::UntrackableSource => {
                        source_changed()
                    }
                    _ => error,
                }
            })? != (entry.id.clone(), entry.revision.clone())
            {
                return Err(source_changed());
            }
        }
        self.access.check()?;
        Ok(())
    }

    /// Ordinary mounts can use current FileSystem consumers. Approved mounts require the
    /// authorizer's own operation boundary, including checks on already-open handles.
    pub fn filesystem(&self, context: &RequestContext) -> MountResult<&Arc<dyn FileSystem>> {
        self.validate(context)?;
        if self.access.is_approved() {
            return Err(MountError::new(
                MountErrorKind::ScopeMismatch,
                "Approved mount needs a scoped consumer",
            ));
        }
        Ok(&self.namespace.fs)
    }

    pub fn resolve_path(&self, base: &Path, components: &[Vec<u8>]) -> MountResult<PathBuf> {
        if let Some(provider) = &self.provider {
            provider.resolve_path(base, components)
        } else {
            resolve_native_path(base, components)
        }
    }

    /// Encode a path relative to the namespace root for a saved locator.
    pub fn relative_components(&self, path: &Path) -> MountResult<Vec<Vec<u8>>> {
        let mut path = path;
        let mut parts = Vec::new();
        while path != self.namespace.root {
            let (parent, name) = self.split_parent_and_name(path)?;
            if path == parent || parent.as_os_str().is_empty() {
                return Err(invalid_path());
            }
            parts.push(name.as_encoded_bytes().to_vec());
            path = parent;
        }
        parts.reverse();
        Ok(parts)
    }

    pub fn split_parent_and_name<'a>(&self, path: &'a Path) -> MountResult<(&'a Path, &'a OsStr)> {
        if let Some(provider) = &self.provider {
            provider.split_parent_and_name(path)
        } else {
            split_native_path(path)
        }
    }
}

impl Location {
    pub fn entry_ref(&self, context: &RequestContext) -> MountResult<EntryRef> {
        self.mount.validate(context)?;
        let (id, revision) = stamp(&self.mount.namespace.fs, &self.path, context)?;
        Ok(EntryRef {
            location: self.clone(),
            id,
            revision,
        })
    }
}

fn resolve_native_path(base: &Path, components: &[Vec<u8>]) -> MountResult<PathBuf> {
    let mut path = base.to_owned();
    for component in components {
        #[cfg(unix)]
        let name = {
            use std::os::unix::ffi::OsStrExt;
            OsStr::from_bytes(component)
        };
        #[cfg(not(unix))]
        let name = OsStr::new(std::str::from_utf8(component).map_err(|_| invalid_path())?);
        if component.contains(&0)
            || !matches!(Path::new(name).components().next(), Some(Component::Normal(piece)) if piece == name)
        {
            return Err(invalid_path());
        }
        path.push(name);
    }
    Ok(path)
}

fn split_native_path(path: &Path) -> MountResult<(&Path, &OsStr)> {
    Ok((
        path.parent().ok_or_else(invalid_path)?,
        path.file_name().ok_or_else(invalid_path)?,
    ))
}

fn invalid_path() -> MountError {
    MountError::new(
        MountErrorKind::InvalidPath,
        "Invalid provider path component",
    )
}

fn source_changed() -> MountError {
    MountError::new(MountErrorKind::SourceChanged, "Mount backing entry changed")
}

fn stamp(
    fs: &Arc<dyn FileSystem>,
    path: &Path,
    context: &RequestContext,
) -> MountResult<(EntryId, Revision)> {
    let entry = fs.lookup_metadata(path, context)?.ok_or_else(|| {
        MountError::new(
            MountErrorKind::MissingVolume,
            format!("Backing entry '{}' is missing", path.display()),
        )
    })?;
    if entry.kind == EntryKind::File && entry.flags.special.is_none() {
        if let (Some(id), Some(revision @ Revision::Validator(_))) = (entry.id, entry.revision) {
            return Ok((id, revision));
        }
        // Local and in-memory providers already expose a checked regular-file stamp.
        if let Some(stamp) = fs.move_source_stamp(path).map_err(|error| read_error(error.to_string()))?
            && !stamp.directory
        {
            let encode = |parts: Vec<u64>| parts.into_iter().flat_map(u64::to_le_bytes).collect();
            return Ok((
                EntryId(encode(stamp.identity)),
                Revision::Validator(encode(stamp.revision)),
            ));
        }
    }
    Err(MountError::new(
        MountErrorKind::UntrackableSource,
        "Mount backing needs a regular file with a reliable revision",
    ))
}

fn read_error(detail: String) -> MountError {
    MountError::new(MountErrorKind::Lookup(LookupErrorKind::Other), detail)
}

pub enum LayerOutput {
    Bytes {
        name: std::ffi::OsString,
        source: Arc<dyn LayerBytes>,
    },
    Namespace(MountNamespace),
}

pub trait VfsProvider: Send + Sync {
    fn id(&self) -> &str;

    /// Containers may opt into Enter. Hybrid documents remain available through
    /// the explicit mount action.
    fn open_by_default(&self) -> bool {
        false
    }

    fn discover_roots(
        &self,
        _access: &AccessScope,
        _context: &RequestContext,
    ) -> MountResult<Vec<RootSpec>> {
        Ok(Vec::new())
    }

    fn open_root(
        &self,
        _root: &RootSpec,
        _access: &AccessScope,
        _context: &RequestContext,
    ) -> MountResult<MountNamespace> {
        Err(unsupported())
    }

    /// Probing only sees the name and samples shared with other candidates for this stage.
    fn probe(&self, _data: &ProbeData<'_>) -> ProbeResult {
        ProbeResult::NoMatch
    }

    /// Optional sibling names for a multipart source. The registry resolves and pins them.
    fn sibling_names(&self, _name: &OsStr, _options: &[u8]) -> MountResult<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }

    fn open_layer(
        &self,
        _primary: Arc<dyn LayerBytes>,
        _siblings: &[Arc<dyn LayerBytes>],
        _options: &[u8],
        _access: &AccessScope,
        _context: &RequestContext,
    ) -> MountResult<LayerOutput> {
        Err(unsupported())
    }

    /// Split a backing entry in this namespace. Providers using a custom path
    /// encoding should implement this alongside `resolve_path`.
    fn split_parent_and_name<'a>(&self, path: &'a Path) -> MountResult<(&'a Path, &'a OsStr)> {
        split_native_path(path)
    }

    /// Decode components in this namespace. Providers can use a non-native encoding.
    fn resolve_path(&self, base: &Path, components: &[Vec<u8>]) -> MountResult<PathBuf> {
        resolve_native_path(base, components)
    }
}

fn unsupported() -> MountError {
    MountError::new(
        MountErrorKind::UnsupportedMethod,
        "Mount method unsupported",
    )
}

fn require_scope(mount: &LiveMount, access: &AccessScope) -> MountResult<()> {
    access.check()?;
    if mount.access.key() != access.key() {
        return Err(MountError::new(
            MountErrorKind::ScopeMismatch,
            "Layer access must match its backing namespace",
        ));
    }
    Ok(())
}

fn check_entry(entry: &EntryRef, context: &RequestContext) -> MountResult<()> {
    if entry.location.entry_ref(context)?.key() != entry.key() {
        return Err(source_changed());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LayerSpec {
    pub provider: String,
    pub options: Vec<u8>,
}

#[derive(PartialEq, Eq, Hash)]
enum OriginKey {
    Root(String, RootSpec),
    Layer(Vec<LayerSpec>, Vec<EntryKey>),
}

#[derive(PartialEq, Eq, Hash)]
struct MountKey {
    origin: OriginKey,
    access: ScopeKey,
}

#[derive(Default)]
struct MountSlot {
    state: Mutex<SlotState>,
    ready: Condvar,
}

#[derive(Default)]
struct SlotState {
    opening: bool,
    mount: Weak<LiveMount>,
}

thread_local! {
    static OPEN_DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct Opening<'a>(&'a MountSlot);

impl<'a> Opening<'a> {
    fn new(slot: &'a MountSlot) -> Self {
        OPEN_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Self(slot)
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().opening = false;
        self.0.ready.notify_all();
        OPEN_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

pub struct MountRegistry {
    local: Arc<LiveMount>,
    providers: HashMap<String, Arc<dyn VfsProvider>>,
    mounts: Mutex<HashMap<MountKey, Arc<MountSlot>>>,
    scratch: Option<Arc<dyn crate::ScratchStore>>,
}

impl MountRegistry {
    pub fn new(local: Arc<dyn FileSystem>) -> Self {
        Self {
            local: Arc::new(LiveMount {
                id: MountId(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
                namespace: MountNamespace {
                    fs: local,
                    // The local provider spans native volumes. Use local(path) for a concrete location.
                    root: PathBuf::from("/"),
                },
                provider: None,
                access: AccessScope::default(),
                dependencies: Vec::new(),
                depth: 0,
            }),
            providers: HashMap::new(),
            mounts: Mutex::new(HashMap::new()),
            scratch: None,
        }
    }

    pub fn has_providers(&self) -> bool {
        !self.providers.is_empty()
    }

    pub fn opens_by_default(&self, id: &str) -> bool {
        self.providers.get(id).is_some_and(|provider| provider.open_by_default())
    }

    pub fn with_scratch_store(mut self, scratch: Arc<dyn crate::ScratchStore>) -> Self {
        self.scratch = Some(scratch);
        self
    }

    /// Open a per-revision backing for an authorized parser request on a worker.
    /// The backing context governs its lifetime. Individual cursors use separate contexts.
    pub fn open_seekable_entry(
        &self,
        entry: &EntryRef,
        access: &AccessScope,
        mut policy: crate::SeekPolicy,
        context: RequestContext,
    ) -> MountResult<crate::SeekableBacking> {
        let mount = &entry.location.mount;
        require_scope(mount, access)?;
        check_entry(entry, &context)?;
        policy.depth = policy.depth.max(mount.depth.try_into().unwrap_or(u16::MAX));
        if policy.depth > policy.max_depth {
            return Err(LookupError::new(LookupErrorKind::LimitExceeded, "Seekable backing nesting limit exceeded").into());
        }
        let source = mount.namespace.fs.open_byte_source(&entry.location.path, None, &context)?;
        check_entry(entry, &context)?;
        let scope = mount.access.clone();
        let source = source.with_access_check(move || {
            scope.check().map_err(|error| LookupError::new(LookupErrorKind::PermissionDenied, error.to_string()))
        });
        let entry = entry.clone();
        let revision_check = Arc::new(move |validation: &RequestContext| {
            check_entry(&entry, validation).map_err(|error| match error.kind {
                MountErrorKind::Lookup(kind) => LookupError::new(kind, error.to_string()),
                MountErrorKind::AccessExpired => LookupError::new(LookupErrorKind::PermissionDenied, error.to_string()),
                _ => LookupError::new(LookupErrorKind::SourceChanged, error.to_string()),
            })
        });
        Ok(crate::SeekableBacking::new_checked(source, policy, self.scratch.clone(), context, Some(revision_check))?)
    }

    pub fn local(&self, path: PathBuf) -> Location {
        Location {
            mount: self.local.clone(),
            path,
        }
    }

    /// Host imports always use the one ordinary local namespace injected by the application.
    pub fn local_fs(&self) -> &Arc<dyn FileSystem> {
        &self.local.namespace.fs
    }

    pub fn register(&mut self, provider: Arc<dyn VfsProvider>) -> MountResult<()> {
        if self.providers.contains_key(provider.id()) {
            return Err(MountError::new(
                MountErrorKind::DuplicateProvider,
                format!("Provider '{}' already registered", provider.id()),
            ));
        }
        self.providers.insert(provider.id().to_owned(), provider);
        Ok(())
    }

    fn provider(&self, id: &str) -> MountResult<&Arc<dyn VfsProvider>> {
        self.providers.get(id).ok_or_else(|| {
            MountError::new(
                MountErrorKind::MissingProvider,
                format!("Provider '{id}' is unavailable"),
            )
        })
    }

    pub fn discover_roots(
        &self,
        provider: &str,
        access: &AccessScope,
        context: &RequestContext,
    ) -> MountResult<Vec<RootSpec>> {
        access.check()?;
        context.check_cancelled()?;
        let roots = self.provider(provider)?.discover_roots(access, context)?;
        access.check()?;
        context.check_cancelled()?;
        Ok(roots)
    }

    pub fn open_root(
        &self,
        provider_id: &str,
        root: &RootSpec,
        access: &AccessScope,
        context: &RequestContext,
    ) -> MountResult<Arc<LiveMount>> {
        let provider = self.provider(provider_id)?;
        let origin = OriginKey::Root(provider_id.to_owned(), root.clone());
        self.intern(origin, access, context, || {
            Ok((
                provider.open_root(root, access, context)?,
                provider.clone(),
                Vec::new(),
                0,
            ))
        })
    }

    /// Probe after an explicit open request. Directory listing never calls this method.
    pub fn identify_layer(
        &self,
        entry: &EntryRef,
        access: &AccessScope,
        budget: ProbeBudget,
        context: &RequestContext,
    ) -> MountResult<String> {
        require_scope(&entry.location.mount, access)?;
        check_entry(entry, context)?;
        let mut session = ProbeSession {
            budget,
            samples: Vec::new(),
        };
        let source = EntryBytes(entry.clone());
        let (_, name) = entry
            .location
            .mount
            .split_parent_and_name(&entry.location.path)?;
        let mut providers: Vec<_> = self.providers.values().collect();
        providers.sort_unstable_by_key(|provider| provider.id());
        let mut recognized = None;
        let mut need = None;
        for provider in providers {
            match session.probe(provider.as_ref(), name, &source, context)? {
                ProbeResult::NoMatch => (),
                ProbeResult::Need(request) => {
                    need = Some(request);
                }
                result => {
                    if recognized.replace((provider.id(), result)).is_some() {
                        return Err(MountError::new(
                            MountErrorKind::Ambiguous,
                            "Multiple providers recognize the source",
                        ));
                    }
                }
            }
        }
        check_entry(entry, context)?;
        if let Some((id, result)) = recognized {
            probe_match(result)?;
            Ok(id.to_owned())
        } else {
            probe_match(need.map_or(ProbeResult::NoMatch, ProbeResult::Need))?;
            unreachable!("No provider recognized the source");
        }
    }

    /// Open an explicit pipeline containing zero or more transforms and a final namespace.
    pub fn open_layer(
        &self,
        primary: &EntryRef,
        pipeline: &[LayerSpec],
        access: &AccessScope,
        mut budget: ProbeBudget,
        context: &RequestContext,
    ) -> MountResult<Arc<LiveMount>> {
        let parent = &primary.location.mount;
        require_scope(parent, access)?;
        check_entry(primary, context)?;
        let depth = parent.depth.saturating_add(pipeline.len());
        if pipeline.is_empty() || depth > MAX_MOUNT_DEPTH {
            return Err(MountError::new(
                MountErrorKind::Depth,
                "Invalid mount pipeline depth",
            ));
        }
        let (parent_path, name) = parent.split_parent_and_name(&primary.location.path)?;
        let mut entries = vec![primary.clone()];
        let mut stages = Vec::new();
        // Sibling references describe original volumes and must precede any transform.
        for (index, stage) in pipeline.iter().enumerate() {
            let provider = self.provider(&stage.provider)?;
            let siblings_start = entries.len();
            for sibling in provider.sibling_names(name, &stage.options)? {
                if index > 0 {
                    return Err(unsupported());
                }
                let path = parent.resolve_path(parent_path, &[sibling])?;
                let entry = Location {
                    mount: parent.clone(),
                    path,
                }
                .entry_ref(context)?;
                if entries.iter().any(|existing| existing.id == entry.id) {
                    return Err(MountError::new(
                        MountErrorKind::Cycle,
                        "Mount backing repeated as a sibling",
                    ));
                }
                entries.push(entry);
            }
            stages.push((provider, stage, siblings_start..entries.len()));
        }
        let origin = OriginKey::Layer(
            pipeline.to_owned(),
            entries.iter().map(EntryRef::key).collect(),
        );
        self.intern(origin, access, context, || {
            let mut source: Arc<dyn LayerBytes> = Arc::new(EntryBytes(primary.clone()));
            let mut name = name.to_owned();
            let last = stages.len() - 1;
            for (index, (provider, stage, siblings)) in stages.into_iter().enumerate() {
                let mut probe = ProbeSession {
                    budget,
                    samples: Vec::new(),
                };
                probe_match(probe.probe(provider.as_ref(), &name, source.as_ref(), context)?)?;
                budget = probe.budget;
                let siblings: Vec<Arc<dyn LayerBytes>> = entries[siblings]
                    .iter()
                    .cloned()
                    .map(|entry| Arc::new(EntryBytes(entry)) as Arc<dyn LayerBytes>)
                    .collect();
                match provider.open_layer(source, &siblings, &stage.options, access, context)? {
                    LayerOutput::Namespace(namespace) if index == last => {
                        return Ok((namespace, provider.clone(), entries, depth));
                    }
                    LayerOutput::Bytes {
                        name: next_name,
                        source: next_source,
                    } if index < last => {
                        source = next_source;
                        name = next_name;
                    }
                    _ => return Err(unsupported()),
                }
            }
            unreachable!("The final stage must produce a namespace");
        })
    }

    fn intern(
        &self,
        origin: OriginKey,
        access: &AccessScope,
        context: &RequestContext,
        create: impl FnOnce() -> MountResult<OpenedMount>,
    ) -> MountResult<Arc<LiveMount>> {
        access.check()?;
        context.check_cancelled()?;
        let slot = {
            let mut mounts = self.mounts.lock().unwrap();
            mounts.retain(|_, slot| {
                Arc::strong_count(slot) > 1 || slot.state.lock().unwrap().mount.strong_count() > 0
            });
            mounts
                .entry(MountKey {
                    origin,
                    access: access.key(),
                })
                .or_default()
                .clone()
        };
        let opening = loop {
            let mut state = slot.state.lock().unwrap();
            if let Some(mount) = state.mount.upgrade() {
                drop(state);
                mount.validate(context)?;
                return Ok(mount);
            }
            if !state.opening {
                state.opening = true;
                break Opening::new(&slot);
            }
            // A provider can open a different key synchronously, but it may not wait for an
            // already-opening key while holding a reservation because this can form a cycle.
            if OPEN_DEPTH.with(|depth| depth.get() > 0) {
                return Err(MountError::new(
                    MountErrorKind::Cycle,
                    "Reentrant mount wait",
                ));
            }
            drop(
                slot.ready
                    .wait_timeout(state, Duration::from_millis(25))
                    .unwrap(),
            );
            access.check()?;
            context.check_cancelled()?;
        };
        let (namespace, provider, dependencies, depth) = create()?;
        let mount = Arc::new(LiveMount {
            id: MountId(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            namespace,
            provider: Some(provider),
            access: access.clone(),
            dependencies,
            depth,
        });
        mount.validate(context)?;
        slot.state.lock().unwrap().mount = Arc::downgrade(&mount);
        drop(opening);
        Ok(mount)
    }
}

type OpenedMount = (MountNamespace, Arc<dyn VfsProvider>, Vec<EntryRef>, usize);

#[cfg(test)]
mod tests;
