use crate::{FsAction, FsError,
    CommitOutcome, EntryKind, ExpectedDestination, FileEntry, FileSystem, LookupErrorKind,
    RequestContext, RequestIntent, WriteDestination, split_name_ext,
};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

const FAST_COPY_MAX_BYTES: u64 = 64 * 1024 * 1024;
const CHUNK_SIZE: usize = 1024 * 1024;
static NEXT_OP_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_PROMPT_ID: AtomicU64 = AtomicU64::new(1);

/// Whether a background [`FileOperation`] is copying or moving entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOpKind {
    Copy,
    Move,
    Delete,
}

/// Lifecycle state of a background [`FileOperation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOpState {
    Running,
    Completed,
    CompletedWithRetainedSources(Vec<PathBuf>),
    Cancelled,
    CancelledWithPublishedItems {
        retained_sources: Vec<PathBuf>,
    },
    Failed(String),
    PublicationUnknown {
        destination: PathBuf,
        detail: String,
    },
}

/// User choice when a copy/move destination path already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictResolution {
    /// Replace the existing destination entry with the incoming one.
    Overwrite,
    /// Replace the existing destination entry only if it is older than the incoming one; otherwise skip.
    OverwriteOlder,
    /// Replace this and all subsequent conflicting entries.
    OverwriteAll,
    /// Leave the existing entry untouched and skip this incoming entry.
    Skip,
    /// Leave this and all subsequent conflicting entries untouched.
    SkipAll,
    /// Rename the incoming entry using ` (1)`, ` (2)`, ... suffix numbering.
    AutoRename,
    /// Abort the entire file operation.
    Cancel,
}

/// Information about a single destination collision awaiting user resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileConflict {
    pub kind: FileOpKind,
    pub src: FileEntry,
    pub dst: FileEntry,
}

/// Information about a single permission failure awaiting user decision mid-operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionPrompt {
    pub id: u64,
    pub op_kind: FileOpKind,
    pub action: FsAction,
    pub path: PathBuf,
    pub secondary_path: Option<PathBuf>,
    pub detail: String,
    pub os_message: String,
}

/// User choice when a copy, move, or delete operation hits a permission error.
#[derive(Clone)]
pub enum PermissionResolution {
    /// Retry only the failed item/step using the supplied elevated filesystem.
    ElevateSingle(Arc<dyn FileSystem>),
    /// Use the supplied elevated filesystem for this and all remaining steps of *this* operation.
    ElevateAllForOp(Arc<dyn FileSystem>),
    /// Leave the failed item untouched (preserving source on Move) and continue with remaining items.
    Skip,
    /// Abort the entire file operation.
    Cancel,
}

#[derive(Default)]
struct ConflictSlot {
    resolution: Option<ConflictResolution>,
}

#[derive(Default)]
struct PermissionSlot {
    resolution: Option<PermissionResolution>,
}

/// Increment or append a ` (N)` suffix to a filename stem.
///
/// Examples: `"report"` -> `"report (1)"`, `"report (1)"` -> `"report (2)"`.
fn increment_name_stem(stem: &str) -> String {
    if let Some(open_idx) = stem.rfind(" (")
        && stem.ends_with(')') {
            let num_str = &stem[open_idx + 2..stem.len() - 1];
            if !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit())
                && let Ok(n) = num_str.parse::<u64>() {
                    return format!("{} ({})", &stem[..open_idx], n + 1);
                }
        }
    format!("{stem} (1)")
}

/// Compute the next non-existing destination path using ` (1)`, ` (2)`, ... suffix numbering.
pub fn auto_rename_path(dst_fs: &dyn FileSystem, dest: &Path, is_dir: bool) -> PathBuf {
    auto_rename_candidates(dest, is_dir)
        .find(|candidate| !dst_fs.exists(candidate))
        .expect("auto-rename candidate iterator is unbounded")
}

fn auto_rename_candidates(dest: &Path, is_dir: bool) -> impl Iterator<Item = PathBuf> + '_ {
    let parent = dest.parent().unwrap_or_else(|| Path::new(""));
    let raw_name = dest.file_name().unwrap_or_default().to_string_lossy();
    let (mut stem, ext) = split_name_ext(&raw_name, is_dir);
    std::iter::from_fn(move || {
        stem = increment_name_stem(&stem);
        let name = if ext.is_empty() { stem.clone() } else { format!("{stem}.{ext}") };
        Some(parent.join(name))
    })
}

/// Point-in-time progress snapshot reported by [`FileOperation::progress`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOpProgress {
    pub kind: FileOpKind,
    pub current_item: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub state: FileOpState,
    pub conflict: Option<FileConflict>,
    pub permission_prompt: Option<PermissionPrompt>,
}

impl FileOpProgress {
    /// Completion ratio in `0.0..=1.0`, based on bytes when available or file count otherwise.
    pub fn fraction(&self) -> f32 {
        if self.bytes_total > 0 {
            (self.bytes_done as f32 / self.bytes_total as f32).clamp(0.0, 1.0)
        } else if self.files_total > 0 {
            (self.files_done as f32 / self.files_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Returns `true` once the operation has completed, been cancelled, or failed.
    pub fn is_finished(&self) -> bool {
        !matches!(self.state, FileOpState::Running)
    }
}

/// Handle to an asynchronous background file operation (copy or move).
#[derive(Clone)]
pub struct FileOperation {
    id: u64,
    progress: Arc<Mutex<FileOpProgress>>,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    conflict_sync: Arc<(Mutex<ConflictSlot>, Condvar)>,
    permission_sync: Arc<(Mutex<PermissionSlot>, Condvar)>,
    handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
}

impl FileOperation {
    pub fn id(&self) -> u64 { self.id }

    /// Return a cloned snapshot of the current progress.
    pub fn progress(&self) -> FileOpProgress {
        let mut snapshot = self.progress.lock().unwrap().clone();
        snapshot.bytes_done = self.bytes_done.load(Ordering::Relaxed);
        snapshot
    }

    /// Resolve a pending file conflict reported in [`FileOpProgress::conflict`].
    pub fn resolve_conflict(&self, resolution: ConflictResolution) {
        if resolution == ConflictResolution::Cancel {
            self.cancelled.store(true, Ordering::SeqCst);
        }
        let (lock, cvar) = &*self.conflict_sync;
        let mut slot = lock.lock().unwrap();
        slot.resolution = Some(resolution);
        {
            let mut guard = self.progress.lock().unwrap();
            guard.conflict = None;
        }
        cvar.notify_all();
    }

    /// Resolve the currently pending permission prompt only if its [`PermissionPrompt::id`] matches.
    ///
    /// Returns `true` if the prompt matched and the resolution was delivered.
    pub fn resolve_permission_for(&self, prompt_id: u64, resolution: PermissionResolution) -> bool {
        let (lock, cvar) = &*self.permission_sync;
        let mut slot = lock.lock().unwrap();
        let mut guard = self.progress.lock().unwrap();
        if guard.permission_prompt.as_ref().map(|p| p.id) != Some(prompt_id) {
            return false;
        }
        if matches!(resolution, PermissionResolution::Cancel) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
        slot.resolution = Some(resolution);
        guard.permission_prompt = None;
        drop(guard);
        cvar.notify_all();
        true
    }

    /// Signal both prompt waiters while holding their respective wait locks.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let (lock, wake) = &*self.conflict_sync;
        {
            let _slot = lock.lock().unwrap();
            wake.notify_all();
        }
        let (lock, wake) = &*self.permission_sync;
        let _slot = lock.lock().unwrap();
        wake.notify_all();
    }

    /// Returns `true` if the background thread has reached a terminal [`FileOpState`].
    pub fn is_finished(&self) -> bool {
        self.progress.lock().unwrap().is_finished()
    }

    /// Block the calling thread until the background worker finishes and return its final progress.
    pub fn wait(&self) -> FileOpProgress {
        let handle = self.handle.lock().unwrap().take();
        if let Some(h) = handle {
            let _ = h.join();
        }
        self.progress()
    }
}

/// Start a non-blocking copy of `sources` from `src_fs` into `dest_dir` on `dst_fs`.
///
/// Refuses to overwrite existing destinations and guards against copying a directory into itself.
pub fn start_copy(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Copy,
        src_fs,
        dst_fs,
        sources,
        OpTarget::IntoDir(dest_dir),
        false,
        false,
    )
}

/// Start a non-blocking copy that pauses and reports [`FileOpProgress::conflict`] on collisions.
pub fn start_copy_interactive(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Copy,
        src_fs,
        dst_fs,
        sources,
        OpTarget::IntoDir(dest_dir),
        true,
        false,
    )
}

/// Start a non-blocking clipboard paste copy:
/// - When `Arc::ptr_eq(&src_fs, &dst_fs)` and a source already lives in `dest_dir`,
///   automatically renames the copy via [`auto_rename_path`] (e.g. `report (1).txt`).
/// - For collisions in a different directory (or across different filesystems), pauses and
///   reports [`FileOpProgress::conflict`] using the standard interactive conflict protocol.
pub fn start_paste_copy_interactive(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Copy,
        src_fs,
        dst_fs,
        sources,
        OpTarget::IntoDir(dest_dir),
        true,
        true,
    )
}

/// Start a non-blocking copy of a single `source` to an exact destination path `dest_path`.
pub fn start_copy_to(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    source: PathBuf,
    dest_path: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Copy,
        src_fs,
        dst_fs,
        vec![source],
        OpTarget::ExactPath(dest_path),
        false,
        false,
    )
}

/// Start a non-blocking copy of a single `source` to an exact destination path `dest_path`,
/// pausing for conflict resolution if `dest_path` already exists.
pub fn start_copy_to_interactive(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    source: PathBuf,
    dest_path: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Copy,
        src_fs,
        dst_fs,
        vec![source],
        OpTarget::ExactPath(dest_path),
        true,
        false,
    )
}

/// Start a non-blocking move of `sources` from `src_fs` into `dest_dir` on `dst_fs`.
///
/// Uses [`FileSystem::try_rename_noreplace`] when `Arc::ptr_eq(&src_fs, &dst_fs)`, falling back to
/// chunked streaming copy + source removal on cross-device or inter-FS moves.
pub fn start_move(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Move,
        src_fs,
        dst_fs,
        sources,
        OpTarget::IntoDir(dest_dir),
        false,
        false,
    )
}

/// Start a non-blocking move that pauses and reports [`FileOpProgress::conflict`] on collisions.
pub fn start_move_interactive(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Move,
        src_fs,
        dst_fs,
        sources,
        OpTarget::IntoDir(dest_dir),
        true,
        false,
    )
}

/// Start a non-blocking move/rename of a single `source` to an exact destination path `dest_path`.
pub fn start_move_to(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    source: PathBuf,
    dest_path: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Move,
        src_fs,
        dst_fs,
        vec![source],
        OpTarget::ExactPath(dest_path),
        false,
        false,
    )
}

/// Start a non-blocking move/rename of a single `source` to an exact destination path `dest_path`,
/// pausing for conflict resolution if `dest_path` already exists.
pub fn start_move_to_interactive(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    source: PathBuf,
    dest_path: PathBuf,
) -> FileOperation {
    spawn_op(
        FileOpKind::Move,
        src_fs,
        dst_fs,
        vec![source],
        OpTarget::ExactPath(dest_path),
        true,
        false,
    )
}

/// Start a non-blocking interactive delete that pauses on [`FileOpProgress::permission_prompt`]
/// if any target fails with [`FsError::PermissionDenied`].
pub fn start_delete_interactive(
    fs: Arc<dyn FileSystem>,
    targets: Vec<PathBuf>,
) -> FileOperation {
    let files_total = targets.len();
    spawn_op_with_runner(
        FileOpKind::Delete,
        files_total,
        true,
        false,
        true,
        move |ctx| run_delete_operation(fs, targets, ctx),
    )
}

enum OpTarget {
    IntoDir(PathBuf),
    ExactPath(PathBuf),
}

fn spawn_op(
    kind: FileOpKind,
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    target: OpTarget,
    interactive: bool,
    auto_rename_same_dir: bool,
) -> FileOperation {
    let files_total = sources.len();
    let intra_fs = Arc::ptr_eq(&src_fs, &dst_fs);
    spawn_op_with_runner(kind, files_total, interactive, auto_rename_same_dir, intra_fs,
        move |ctx| run_operation(src_fs, dst_fs, sources, target, ctx))
}

fn spawn_op_with_runner(
    kind: FileOpKind,
    files_total: usize,
    interactive: bool,
    auto_rename_same_dir: bool,
    intra_fs: bool,
    runner: impl FnOnce(&mut OpContext<'_>) -> Result<(), TransferError> + Send + 'static,
) -> FileOperation {
    let progress = Arc::new(Mutex::new(FileOpProgress {
        kind,
        current_item: String::new(),
        files_done: 0,
        files_total,
        bytes_done: 0,
        bytes_total: 0,
        state: FileOpState::Running,
        conflict: None,
        permission_prompt: None,
    }));
    let bytes_done = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let conflict_sync = Arc::new((Mutex::new(ConflictSlot::default()), Condvar::new()));

    let p = Arc::clone(&progress);
    let bd = Arc::clone(&bytes_done);
    let c = Arc::clone(&cancelled);
    let cs = Arc::clone(&conflict_sync);
    let permission_sync = Arc::new((Mutex::new(PermissionSlot::default()), Condvar::new()));
    let ps = permission_sync.clone();
    let handle = thread::spawn(move || {
        let mut ctx = OpContext {
            kind,
            interactive,
            auto_rename_same_dir,
            intra_fs,
            skipped_move_sources: Vec::new(),
            move_cleanup_failures: Vec::new(),
            policy: None,
            progress: &p,
            bytes_done: &bd,
            cancelled: &c,
            conflict_sync: &cs,
            permission_sync: &ps,
            elevation: [None, None, None],
            request: RequestContext::new(RequestIntent::Transfer, Default::default())
                .with_cancellation(Arc::clone(&c)),
        };
        let result = runner(&mut ctx);
        let mut guard = p.lock().unwrap();
        guard.bytes_done = bd.load(Ordering::Relaxed);
        guard.conflict = None;
        guard.permission_prompt = None;
        guard.state = ctx.finish(result, guard.files_done);
    });

    FileOperation {
        id: NEXT_OP_ID.fetch_add(1, Ordering::Relaxed),
        progress,
        bytes_done,
        cancelled,
        conflict_sync,
        permission_sync,
        handle: Arc::new(Mutex::new(Some(handle))),
    }
}

struct OpContext<'a> {
    kind: FileOpKind,
    interactive: bool,
    auto_rename_same_dir: bool,
    intra_fs: bool,
    skipped_move_sources: Vec<PathBuf>,
    move_cleanup_failures: Vec<String>,
    policy: Option<ConflictResolution>,
    progress: &'a Arc<Mutex<FileOpProgress>>,
    bytes_done: &'a AtomicU64,
    cancelled: &'a AtomicBool,
    conflict_sync: &'a Arc<(Mutex<ConflictSlot>, Condvar)>,
    request: RequestContext,
    permission_sync: &'a Arc<(Mutex<PermissionSlot>, Condvar)>,
    elevation: [Option<Arc<dyn FileSystem>>; 3],
}

impl OpContext<'_> {
    fn resolve_permission_error(
        &mut self,
        err: FsError,
    ) -> Result<PermissionResolution, String> {
        let FsError::PermissionDenied {
            path,
            secondary_path,
            action,
            detail,
            os_message,
        } = err
        else {
            return Err(err.to_string());
        };

        if !self.interactive {
            return Err(detail);
        }

        let prompt = PermissionPrompt {
            id: NEXT_PROMPT_ID.fetch_add(1, Ordering::Relaxed),
            op_kind: self.kind,
            action,
            path,
            secondary_path,
            detail,
            os_message,
        };

        let (lock, cvar) = &**self.permission_sync;
        let mut slot = lock.lock().unwrap();
        slot.resolution = None;
        {
            let mut guard = self.progress.lock().unwrap();
            guard.permission_prompt = Some(prompt);
        }

        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                let mut guard = self.progress.lock().unwrap();
                guard.permission_prompt = None;
                return Ok(PermissionResolution::Cancel);
            }
            if let Some(res) = slot.resolution.take() {
                return Ok(res);
            }
            slot = cvar.wait(slot).unwrap();
        }
    }

    fn finish(mut self, result: Result<(), TransferError>, files_done: usize) -> FileOpState {
        match result {
            Err(TransferError::PublicationUnknown {
                destination,
                detail,
            }) => {
                return FileOpState::PublicationUnknown {
                    destination,
                    detail,
                };
            }
            Err(TransferError::Failed(error)) => self.move_cleanup_failures.push(error),
            Err(TransferError::Cancelled) => self.cancelled.store(true, Ordering::SeqCst),
            Ok(()) => {}
        }
        if self.cancelled.load(Ordering::SeqCst) && self.move_cleanup_failures.is_empty() {
            return if files_done == 0 {
                FileOpState::Cancelled
            } else {
                FileOpState::CancelledWithPublishedItems {
                    retained_sources: self.skipped_move_sources,
                }
            };
        }
        if !self.move_cleanup_failures.is_empty() {
            if !self.skipped_move_sources.is_empty() {
                let paths = self.skipped_move_sources.iter()
                    .map(|path| format!("'{}'", path.display()))
                    .collect::<Vec<_>>().join(", ");
                self.move_cleanup_failures.push(format!("Skipped move sources retained: {paths}"));
            }
            return FileOpState::Failed(self.move_cleanup_failures.join("\n"));
        }
        if self.skipped_move_sources.is_empty() {
            FileOpState::Completed
        } else {
            FileOpState::CompletedWithRetainedSources(self.skipped_move_sources)
        }
    }

    fn resolve_conflict(
        &mut self,
        src_fs: &dyn FileSystem,
        dst_fs: &dyn FileSystem,
        src: &Path,
        dest: &Path,
    ) -> Result<ConflictResolution, TransferError> {
        if !self.interactive {
            return Err(format!("Destination already exists: '{}'", dest.display()).into());
        }

        if let Some(policy) = self.policy {
            return Ok(policy);
        }

        let Some(src_entry) = run_authorized(self, src_fs, Endpoint::Source, src, |provider| provider.stat_entry(src))? else {
            return Ok(ConflictResolution::Skip);
        };
        let Some(dst_entry) = run_authorized(self, dst_fs, Endpoint::Destination, dest, |provider| provider.stat_entry(dest))? else {
            return Ok(ConflictResolution::Skip);
        };
        let src_modified = src_entry.modified;
        let dst_modified = dst_entry.modified;
        let conflict = FileConflict {
            kind: self.kind,
            src: src_entry,
            dst: dst_entry,
        };

        let (lock, cvar) = &**self.conflict_sync;
        let mut slot = lock.lock().unwrap();
        slot.resolution = None;
        {
            let mut guard = self.progress.lock().unwrap();
            guard.conflict = Some(conflict);
        }

        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                let mut guard = self.progress.lock().unwrap();
                guard.conflict = None;
                return Ok(ConflictResolution::Cancel);
            }
            if let Some(res) = slot.resolution.take() {
                return Ok(match res {
                    ConflictResolution::OverwriteOlder => match (src_modified, dst_modified) {
                        (Some(src_time), Some(dst_time)) if dst_time < src_time => {
                            ConflictResolution::Overwrite
                        }
                        _ => ConflictResolution::Skip,
                    },
                    ConflictResolution::OverwriteAll => {
                        self.policy = Some(ConflictResolution::Overwrite);
                        ConflictResolution::Overwrite
                    }
                    ConflictResolution::SkipAll => {
                        self.policy = Some(ConflictResolution::Skip);
                        ConflictResolution::Skip
                    }
                    other => other,
                });
            }
            slot = cvar.wait(slot).unwrap();
        }
    }
}

enum TransferError {
    Cancelled,
    Failed(String),
    PublicationUnknown {
        destination: PathBuf,
        detail: String,
    },
}

impl From<String> for TransferError {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

impl From<FsError> for TransferError {
    fn from(error: FsError) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(Clone, Copy)]
enum Endpoint { Source = 0, Destination = 1, Rename = 2 }

fn run_authorized<T>(
    ctx: &mut OpContext<'_>,
    base: &dyn FileSystem,
    side: Endpoint,
    path: &Path,
    mut action: impl FnMut(&dyn FileSystem) -> Result<T, FsError>,
) -> Result<Option<T>, TransferError> {
    if ctx.cancelled.load(Ordering::SeqCst) {
        return Err(TransferError::Cancelled);
    }
    let error = match action(base) {
        Ok(value) => return Ok(Some(value)),
        Err(error) => error,
    };
    if ctx.cancelled.load(Ordering::SeqCst) {
        return Err(TransferError::Cancelled);
    }
    // Only an actual local node may cross the privileged operation boundary.
    // These callbacks use the original path, so aliased local paths are ineligible.
    if !error.is_permission_denied() || base.local_path(path).as_deref() != Some(path) {
        return Err(error.into());
    }
    if let Some(approved) = ctx.elevation[side as usize].as_ref() {
        return action(approved.as_ref()).map(Some).map_err(Into::into);
    }
    match ctx.resolve_permission_error(error)? {
        PermissionResolution::ElevateSingle(approved) => {
            action(approved.as_ref()).map(Some).map_err(Into::into)
        }
        PermissionResolution::ElevateAllForOp(approved) => {
            ctx.elevation[side as usize] = Some(approved.clone());
            action(approved.as_ref()).map(Some).map_err(Into::into)
        }
        PermissionResolution::Skip => Ok(None),
        PermissionResolution::Cancel => Err(TransferError::Cancelled),
    }
}

fn run_delete_operation(
    fs: Arc<dyn FileSystem>,
    targets: Vec<PathBuf>,
    ctx: &mut OpContext<'_>,
) -> Result<(), TransferError> {
    for target in targets {
        if ctx.cancelled.load(Ordering::SeqCst) {
            break;
        }
        ctx.progress.lock().unwrap().current_item = target.display().to_string();
        let done = run_authorized(ctx, fs.as_ref(), Endpoint::Source, &target, |provider| {
            let entry = provider.stat_entry(&target)?;
            if entry.kind == crate::EntryKind::Dir {
                provider.remove_dir_all(&target)
            } else {
                provider.remove_file(&target)
            }
        })?;
        if done.is_some() {
            ctx.progress.lock().unwrap().files_done += 1;
        }
    }
    Ok(())
}

enum PlannedTarget {
    File(ExpectedDestination),
    CreateDirectory,
    MergeDirectory,
}

fn new_target(is_directory: bool) -> PlannedTarget {
    if is_directory {
        PlannedTarget::CreateDirectory
    } else {
        PlannedTarget::File(ExpectedDestination::Absent)
    }
}

fn inspect_target(
    fs: &dyn FileSystem,
    path: &Path,
    ctx: &mut OpContext<'_>,
) -> Result<Option<WriteDestination>, TransferError> {
    let request = ctx.request.clone();
    run_authorized(ctx, fs, Endpoint::Destination, path, |provider| {
        provider.inspect_write_destination(path, &request)
            .map_err(|error| FsError::from_lookup(FsAction::Stat, path, error))
    })
}

fn plan_target(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    dest: PathBuf,
    src_is_directory: bool,
    destination: WriteDestination,
    ctx: &mut OpContext<'_>,
) -> Result<Option<(PathBuf, PlannedTarget)>, TransferError> {
    let target = match destination {
        WriteDestination::Absent => new_target(src_is_directory),
        WriteDestination::Directory if ctx.interactive && src_is_directory => {
            PlannedTarget::MergeDirectory
        }
        destination => match ctx.resolve_conflict(src_fs, dst_fs, src, &dest)? {
            ConflictResolution::Cancel
            | ConflictResolution::Skip
            | ConflictResolution::SkipAll
            | ConflictResolution::OverwriteOlder => return Ok(None),
            ConflictResolution::AutoRename => {
                for candidate in auto_rename_candidates(&dest, src_is_directory) {
                    match inspect_target(dst_fs, &candidate, ctx)? {
                        Some(WriteDestination::Absent) => return Ok(Some((candidate, new_target(src_is_directory)))),
                        Some(_) => continue,
                        None => return Ok(None),
                    }
                }
                unreachable!("auto-rename candidate iterator is unbounded");
            }
            ConflictResolution::Overwrite | ConflictResolution::OverwriteAll => match destination {
                WriteDestination::File(Some(revision)) if !src_is_directory => {
                    PlannedTarget::File(ExpectedDestination::Replace(revision))
                }
                WriteDestination::File(None) if !src_is_directory => {
                    return Err(format!(
                        "Cannot verify the destination before replacing '{}'",
                        dest.display()
                    ).into());
                }
                _ => {
                    return Err(format!(
                        "Cannot safely overwrite '{}' with a different entry type",
                        dest.display()
                    ).into());
                }
            },
        },
    };
    Ok(Some((dest, target)))
}

fn run_operation(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    target: OpTarget,
    ctx: &mut OpContext<'_>,
) -> Result<(), TransferError> {
    let target_parent = match &target {
        OpTarget::IntoDir(dest_dir) => Some(dest_dir.as_path()),
        OpTarget::ExactPath(dest_path) => dest_path.parent().filter(|p| !p.as_os_str().is_empty()),
    };
    if let Some(parent) = target_parent {
        let Some(entry) = run_authorized(ctx, dst_fs.as_ref(), Endpoint::Destination, parent,
            |provider| provider.stat_entry(parent))? else { return Ok(()) };
        if !entry.kind.is_dir_like() {
            return Err(format!("Destination is not a directory: '{}'", parent.display()).into());
        }
    }

    let kind = ctx.kind;
    let intra_fs = ctx.intra_fs;
    let mut streaming_sources = Vec::new();

    for src in sources {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        let name = src
            .file_name()
            .ok_or_else(|| format!("Invalid source path: '{}'", src.display()))?;
        let dest = match &target {
            OpTarget::IntoDir(dest_dir) => dest_dir.join(name),
            OpTarget::ExactPath(dest_path) => dest_path.clone(),
        };
        let Some(source) = run_authorized(ctx, src_fs.as_ref(), Endpoint::Source, &src,
            |provider| provider.stat_entry(&src))? else {
                if kind == FileOpKind::Move { ctx.skipped_move_sources.push(src); }
                continue;
            };
        let src_is_dir = source.kind.is_dir_like();
        let source_is_link = kind == FileOpKind::Move && is_symlink(source.kind);

        let descendant_check_target = match &target {
            OpTarget::IntoDir(dest_dir) => dest_dir.as_path(),
            OpTarget::ExactPath(dest_path) => dest_path.as_path(),
        };
        if intra_fs
            && src_is_dir
            && is_same_or_descendant(src_fs.as_ref(), &src, descendant_check_target)
        {
            return Err(format!(
                "Cannot {} folder '{}' into itself or a subfolder",
                match kind {
                    FileOpKind::Copy => "copy",
                    FileOpKind::Move => "move",
                    FileOpKind::Delete => unreachable!("delete does not transfer"),
                },
                src.display()
            )
            .into());
        }

        let Some(destination) = inspect_target(dst_fs.as_ref(), &dest, ctx)? else {
            if kind == FileOpKind::Move {
                ctx.skipped_move_sources.push(src);
            }
            continue;
        };
        let planned = if destination != WriteDestination::Absent
            && kind == FileOpKind::Copy
            && ctx.auto_rename_same_dir
            && intra_fs
            && let OpTarget::IntoDir(dest_dir) = &target
            && is_same_parent(src_fs.as_ref(), &src, dest_dir)
        {
            Some((
                auto_rename_path(dst_fs.as_ref(), &dest, src_is_dir),
                new_target(src_is_dir),
            ))
        } else {
            plan_target(
                src_fs.as_ref(),
                dst_fs.as_ref(),
                &src,
                dest,
                src_is_dir,
                destination,
                ctx,
            )?
        };
        let Some((dest, planned)) = planned else {
            if kind == FileOpKind::Move && !ctx.cancelled.load(Ordering::SeqCst) {
                ctx.skipped_move_sources.push(src);
            }
            continue;
        };

        if intra_fs && same_path(src_fs.as_ref(), &src, &dest) {
            return Err(format!("Source and destination are the same: '{}'", src.display()).into());
        }
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if kind == FileOpKind::Move
            && intra_fs
            && matches!(
                planned,
                PlannedTarget::CreateDirectory | PlannedTarget::File(ExpectedDestination::Absent)
            )
        {
            ctx.progress.lock().unwrap().current_item = name.to_string_lossy().into_owned();
            let rename = if dst_fs.local_path(&dest).as_deref() == Some(dest.as_path()) {
                run_authorized(ctx, src_fs.as_ref(), Endpoint::Rename, &src, |provider| {
                    let result = provider.try_rename_noreplace(&src, &dest);
                    if let Err(error) = &result && error.kind == LookupErrorKind::PermissionDenied {
                        return Err(FsError::permission_denied(FsAction::Rename, &src, Some(dest.clone()), &error.detail, "Permission denied"));
                    }
                    Ok(result)
                })?
            } else {
                Some(src_fs.try_rename_noreplace(&src, &dest))
            };
            let Some(rename) = rename else {
                ctx.skipped_move_sources.push(src);
                continue;
            };
            match rename {
                Ok(true) => {
                    ctx.progress.lock().unwrap().files_done += 1;
                    continue;
                }
                Ok(false) => {}
                Err(error) if error.kind == LookupErrorKind::Offline => {
                    return Err(TransferError::PublicationUnknown {
                        destination: dest,
                        detail: error.to_string(),
                    });
                }
                Err(error) => {
                    return Err(format!("Cannot move to '{}': {error}", dest.display()).into());
                }
            }
        }

        if source_is_link {
            ctx.skipped_move_sources.push(src);
        } else {
            streaming_sources.push((src, dest, planned));
        }
    }

    if streaming_sources.is_empty() {
        return Ok(());
    }

    // Pre-scan streaming items to compute total files and bytes.
    let mut files_total = ctx.progress.lock().unwrap().files_done;
    let mut bytes_total = 0u64;
    let cancelled = || ctx.cancelled.load(Ordering::SeqCst);
    for (src, _, _) in &streaming_sources {
        match src_fs.scan_totals_cancellable(src, &cancelled) {
            Ok(Some((files, bytes))) => {
                files_total += files;
                bytes_total += bytes;
            }
            Ok(None) => return Ok(()),
            Err(_) => files_total += 1,
        }
    }
    if cancelled() {
        return Ok(());
    }

    {
        let mut guard = ctx.progress.lock().unwrap();
        guard.files_total = files_total;
        guard.bytes_total = bytes_total;
    }

    for (src, dest, planned) in streaming_sources {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        let mut cleanup = MoveCleanup::default();
        let moving = kind == FileOpKind::Move;
        let mut skipped = false;
        let files_done_before = ctx.progress.lock().unwrap().files_done;
        let transfer = match planned {
            PlannedTarget::File(expected) => {
                if moving {
                    cleanup.observe(src_fs.as_ref(), &src)?;
                }
                copy_single_file(
                    src_fs.as_ref(),
                    dst_fs.as_ref(),
                    &src,
                    &dest,
                    &expected,
                    ctx,
                ).map(|copied| { skipped = !copied; })
            }
            directory => copy_dir_recursive(
                src_fs.as_ref(),
                dst_fs.as_ref(),
                &src,
                (&dest, directory),
                ctx,
                &mut skipped,
                moving.then_some(&mut cleanup),
            ),
        };
        let cancelled = matches!(transfer, Err(TransferError::Cancelled))
            || ctx.cancelled.load(Ordering::SeqCst);
        if cancelled && moving && ctx.progress.lock().unwrap().files_done > files_done_before {
            ctx.skipped_move_sources.push(src.clone());
        }
        transfer?;
        if cancelled {
            return Ok(());
        }
        if moving {
            if skipped {
                ctx.skipped_move_sources.push(src);
            } else {
                match cleanup.remove(src_fs.as_ref(), ctx.cancelled) {
                    Ok(true) => {}
                    Ok(false) => ctx.skipped_move_sources.push(src),
                    Err(error) => ctx.move_cleanup_failures.push(format!(
                        "Copied with source entries retained in '{}': {error}",
                        src.display()
                    )),
                }
            }
        }
    }

    Ok(())
}

fn same_path(fs: &dyn FileSystem, a: &Path, b: &Path) -> bool {
    let a_canon = fs.canonicalize(a).unwrap_or_else(|| a.to_path_buf());
    let b_canon = fs.canonicalize(b).unwrap_or_else(|| b.to_path_buf());
    a_canon == b_canon
}

fn is_same_parent(fs: &dyn FileSystem, src: &Path, dest_dir: &Path) -> bool {
    let src_canon = fs.canonicalize(src).unwrap_or_else(|| src.to_path_buf());
    let Some(parent) = src_canon.parent() else {
        return false;
    };
    let dest_canon = fs
        .canonicalize(dest_dir)
        .unwrap_or_else(|| dest_dir.to_path_buf());
    parent == dest_canon
}

fn is_same_or_descendant(fs: &dyn FileSystem, dir: &Path, candidate: &Path) -> bool {
    let dir_canon = fs.canonicalize(dir).unwrap_or_else(|| dir.to_path_buf());
    let cand_canon = fs
        .canonicalize(candidate)
        .unwrap_or_else(|| candidate.to_path_buf());
    cand_canon == dir_canon || cand_canon.starts_with(&dir_canon)
}

/// The transfer records source stamps before copying and defers cleanup until the whole
/// selected tree has been read successfully. Files and directories are removed in postorder.
#[derive(Default)]
struct MoveCleanup {
    entries: Vec<(PathBuf, Option<crate::MoveSourceStamp>)>,
}

impl MoveCleanup {
    fn observe(&mut self, fs: &dyn FileSystem, path: &Path) -> Result<(), String> {
        self.entries.push((path.to_path_buf(), fs.move_source_stamp(path)?));
        Ok(())
    }

    fn remove(self, fs: &dyn FileSystem, cancelled: &AtomicBool) -> Result<bool, String> {
        for (path, expected) in &self.entries {
            if cancelled.load(Ordering::SeqCst) {
                return Ok(false);
            }
            if expected.is_none() || fs.move_source_stamp(path)? != *expected {
                return Err(format!("Source changed or could not be verified: '{}'", path.display()));
            }
        }
        // Observations are recorded before descending, so reverse order is bottom-up.
        for (path, expected) in self.entries.into_iter().rev() {
            if cancelled.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let expected = expected.expect("source stamp verified before cleanup");
            fs.remove_copied_source(&path, &expected)?;
        }
        Ok(true)
    }
}

fn is_symlink(kind: crate::EntryKind) -> bool {
    matches!(kind, crate::EntryKind::SymlinkDir | crate::EntryKind::SymlinkFile)
}

fn copy_dir_recursive(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    target: (&Path, PlannedTarget),
    ctx: &mut OpContext<'_>,
    skipped_any: &mut bool,
    mut cleanup: Option<&mut MoveCleanup>,
) -> Result<(), TransferError> {
    let (dest, planned) = target;
    if let Some(plan) = cleanup.as_deref_mut() {
        plan.observe(src_fs, src)?;
    }
    match planned {
        PlannedTarget::CreateDirectory => {
            if run_authorized(ctx, dst_fs, Endpoint::Destination, dest, |provider| provider.create_dir(dest))?.is_none() {
                *skipped_any = true;
                return Ok(());
            }
        }
        PlannedTarget::MergeDirectory => {
            match inspect_target(dst_fs, dest, ctx)? {
                Some(WriteDestination::Directory) => {}
                None => {
                    *skipped_any = true;
                    return Ok(());
                }
                Some(_) => return Err(format!("Destination changed: '{}'", dest.display()).into()),
            }
        }
        PlannedTarget::File(_) => unreachable!("directory operation requires a directory plan"),
    }

    let Some(entries) = run_authorized(ctx, src_fs, Endpoint::Source, src, |provider| {
        if cleanup.is_some() {
            provider.list_move_source(src)
        } else {
            provider.read_directory_unsorted(src)
        }
    }).map_err(|error| match error {
        TransferError::Failed(detail) if cleanup.is_some() => {
            format!("Cannot fully enumerate '{}'. Source retained: {detail}", src.display()).into()
        }
        other => other,
    })? else {
        *skipped_any = true;
        return Ok(());
    };
    for entry in entries {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if entry.kind == EntryKind::Parent {
            continue;
        }
        if cleanup.is_some() && is_symlink(entry.kind) {
            *skipped_any = true;
            continue;
        }
        let child_dest = dest.join(entry.display_file_name());
        let Some(destination) = inspect_target(dst_fs, &child_dest, ctx)? else {
            *skipped_any = true;
            continue;
        };
        let Some((child_dest, plan)) = plan_target(
            src_fs,
            dst_fs,
            &entry.path,
            child_dest,
            entry.kind.is_dir_like(),
            destination,
            ctx,
        )?
        else {
            *skipped_any = true;
            continue;
        };
        match plan {
            PlannedTarget::File(expected) => {
                if let Some(plan) = cleanup.as_deref_mut() {
                    plan.observe(src_fs, &entry.path)?;
                }
                if !copy_single_file(src_fs, dst_fs, &entry.path, &child_dest, &expected, ctx)? {
                    *skipped_any = true;
                }
            }
            directory => copy_dir_recursive(
                src_fs,
                dst_fs,
                &entry.path,
                (&child_dest, directory),
                ctx,
                skipped_any,
                cleanup.as_deref_mut(),
            )?,
        }
    }

    Ok(())
}

fn copy_single_file(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    target: &Path,
    expected: &ExpectedDestination,
    ctx: &mut OpContext<'_>,
) -> Result<bool, TransferError> {
    if ctx.cancelled.load(Ordering::SeqCst) {
        return Ok(false);
    }
    ctx.progress.lock().unwrap().current_item = src
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let Some((mut reader, mode, ordinary_source)) = run_authorized(
        ctx, src_fs, Endpoint::Source, src, |provider| {
            let ordinary = std::ptr::eq(provider, src_fs);
            provider.open_read(src).map(|reader| (reader, provider.get_mode(src), ordinary))
        }
    )? else { return Ok(false); };
    if ctx.cancelled.load(Ordering::SeqCst) {
        return Ok(false);
    }
    let request = ctx.request.clone();
    let mut ordinary_destination = false;
    let Some(mut writer) = run_authorized(
        ctx, dst_fs, Endpoint::Destination, target,
        |provider| provider.begin_staged_write(target, &request)
            .inspect(|_| ordinary_destination = std::ptr::eq(provider, dst_fs))
            .map_err(|error| {
                let action = if matches!(expected, ExpectedDestination::Absent) {
                    FsAction::CreateWrite
                } else {
                    FsAction::Overwrite
                };
                FsError::from_lookup(action, target, error)
            }),
    )? else { return Ok(false); };
    let mut staged_bytes = 0;
    let staged = (|| -> Result<(), String> {
        let mut record = |count| {
            staged_bytes += count;
            ctx.bytes_done.fetch_add(count, Ordering::Relaxed);
        };
        let native_copy = if ctx.intra_fs && ordinary_source && ordinary_destination
            && !ctx.cancelled.load(Ordering::SeqCst)
            && src_fs.file_size(src).is_ok_and(|size| size <= FAST_COPY_MAX_BYTES)
        {
            writer.try_copy_from(src).map_err(|error| format!("Copy to stage for '{}' failed: {error}", target.display()))?
        } else {
            None
        };
        if let Some(count) = native_copy {
            record(count);
        } else {
            let mut buf = vec![0u8; CHUNK_SIZE];
            while !ctx.cancelled.load(Ordering::SeqCst) {
                let read = match reader.read(&mut buf) {
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    result => result,
                };
                let n =
                    read.map_err(|error| format!("Read failed for '{}': {error}", src.display()))?;
                if n == 0 {
                    break;
                }
                writer
                    .write_all(&buf[..n])
                    .map_err(|error| format!("Write failed for '{}': {error}", target.display()))?;
                record(n as u64);
            }
        }
        if !ctx.cancelled.load(Ordering::SeqCst) {
            if let Some(mode) = mode {
                writer.set_unix_mode(mode).map_err(|error| {
                    format!(
                        "Setting staged permissions for '{}' failed: {error}",
                        target.display()
                    )
                })?;
            }
            writer
                .flush()
                .map_err(|error| format!("Flush failed for '{}': {error}", target.display()))?;
        }
        Ok(())
    })();
    if staged.is_err() || ctx.cancelled.load(Ordering::SeqCst) {
        ctx.bytes_done.fetch_sub(staged_bytes, Ordering::Relaxed);
        let cleanup = writer
            .abort()
            .map_err(|error| format!("Staging cleanup failed for '{}': {error}", target.display()));
        return match (staged, cleanup) {
            (Err(error), Err(cleanup)) => Err(format!("{error}\n{cleanup}").into()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error.into()),
            (Ok(()), Ok(())) => Ok(false),
        };
    }

    let failure = match writer.commit(expected, &ctx.request) {
        CommitOutcome::Committed { .. } => {
            ctx.progress.lock().unwrap().files_done += 1;
            return Ok(true);
        }
        CommitOutcome::Aborted => TransferError::Cancelled,
        CommitOutcome::Conflict => format!("Destination changed: '{}'", target.display()).into(),
        CommitOutcome::Failed(error) => {
            format!("Could not publish '{}': {error}", target.display()).into()
        }
        CommitOutcome::Unknown(error) => TransferError::PublicationUnknown {
            destination: target.to_path_buf(),
            detail: error.to_string(),
        },
    };
    ctx.bytes_done.fetch_sub(staged_bytes, Ordering::Relaxed);
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MockFs;
    use crate::LocalFs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn rejected_or_incomplete_writes_preserve_the_old_destination() {
        use crate::{LookupError, MockWriteFault, MockWritePhase};

        for (phase, fault, message) in [
            (
                MockWritePhase::Begin,
                MockWriteFault::Fail(LookupError::new(
                    LookupErrorKind::PermissionDenied,
                    "scope expired",
                )),
                "scope expired",
            ),
            (
                MockWritePhase::Write,
                MockWriteFault::ShortWrite(0),
                "Write failed",
            ),
            (
                MockWritePhase::Commit,
                MockWriteFault::Fail(LookupError::new(LookupErrorKind::Other, "finish failed")),
                "finish failed",
            ),
        ] {
            let fs = Arc::new(MockFs::new(true).with_staged_write_hook(move |_, current| {
                (current == phase).then(|| fault.clone())
            }));
            fs.add_file("/src/file", b"incoming");
            fs.add_file("/dst/file", b"old");
            let op = start_move_interactive(
                fs.clone(),
                fs.clone(),
                vec!["/src/file".into()],
                "/dst".into(),
            );
            wait_for_conflict(&op);
            op.resolve_conflict(ConflictResolution::Overwrite);
            let progress = op.wait();
            assert!(
                matches!(progress.state, FileOpState::Failed(error) if error.contains(message))
            );
            assert_eq!(progress.files_done, 0);
            assert_eq!(progress.bytes_done, 0);
            assert_eq!(
                fs.read_file_bytes(Path::new("/src/file")).unwrap(),
                b"incoming"
            );
            assert_eq!(fs.read_file_bytes(Path::new("/dst/file")).unwrap(), b"old");
            assert_eq!(
                fs.rename_calls(),
                0,
                "overwrite must bypass ordinary rename"
            );
        }
    }

    #[test]
    fn partial_writes_finish_before_a_move_removes_its_source() {
        use crate::{MockWriteFault, MockWritePhase};

        let fs = Arc::new(MockFs::new(false).with_staged_write_hook(|_, phase| {
            (phase == MockWritePhase::Write).then_some(MockWriteFault::ShortWrite(2))
        }));
        fs.add_file("/src/file", b"incoming");
        fs.add_file("/dst/file", b"old");
        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        op.resolve_conflict(ConflictResolution::Overwrite);
        assert_eq!(op.wait().state, FileOpState::Completed);
        assert!(!fs.exists(Path::new("/src/file")));
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/file")).unwrap(),
            b"incoming"
        );
    }

    #[test]
    fn overwriting_the_displayed_revision_cannot_clobber_a_changed_destination() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/file", b"incoming");
        fs.add_file("/dst/file", b"old");
        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        fs.add_file("/dst/file", b"changed while the dialog was open");
        op.resolve_conflict(ConflictResolution::Overwrite);
        assert!(
            matches!(op.wait().state, FileOpState::Failed(error) if error.contains("Destination changed"))
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/file")).unwrap(),
            b"changed while the dialog was open"
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/src/file")).unwrap(),
            b"incoming"
        );
    }

    #[test]
    fn competing_create_wins_over_staged_publication() {
        use crate::MockWritePhase;

        let destination = MockFs::new(false);
        destination.add_dir("/dst");
        let fs = Arc::new(
            destination
                .clone()
                .with_staged_write_hook(move |path, phase| {
                    if phase == MockWritePhase::Commit {
                        destination.add_file(path, b"competing create");
                    }
                    None
                }),
        );
        fs.add_file("/src/file", b"incoming");
        let result = start_move(
            fs.clone(),
            fs.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        )
        .wait();
        assert!(
            matches!(result.state, FileOpState::Failed(error) if error.contains("Destination changed"))
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/file")).unwrap(),
            b"competing create"
        );
        assert!(fs.exists(Path::new("/src/file")));
    }

    #[test]
    fn cancellation_during_transfer_discards_the_stage() {
        use crate::MockWritePhase;
        use std::sync::mpsc::sync_channel;

        let (writing, started) = sync_channel(0);
        let (resume, paused) = sync_channel(0);
        let paused = Mutex::new(paused);
        let fs = Arc::new(MockFs::new(false).with_staged_write_hook(move |_, phase| {
            if phase == MockWritePhase::Write {
                writing.send(()).unwrap();
                paused.lock().unwrap().recv().unwrap();
            }
            None
        }));
        fs.add_file("/src/file", b"incoming");
        fs.add_file("/dst/file", b"old");
        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        op.resolve_conflict(ConflictResolution::Overwrite);
        started
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        op.cancel();
        resume.send(()).unwrap();
        let progress = op.wait();
        assert_eq!(progress.state, FileOpState::Cancelled);
        assert_eq!(progress.files_done, 0);
        assert_eq!(progress.bytes_done, 0);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/file")).unwrap(), b"old");
        assert!(fs.exists(Path::new("/src/file")));
    }

    #[test]
    fn cancellation_after_publication_reports_the_committed_item_and_retains_move_source() {
        use std::sync::mpsc::sync_channel;

        let fs = Arc::new(MockFs::new(false));
        fs.add_file("/src/file", b"incoming");
        fs.add_file("/dst/file", b"old");
        let (published, observed) = sync_channel(0);
        let (resume, paused) = sync_channel(0);
        let paused = Mutex::new(paused);
        let _watch = fs
            .watch_directory(
                Path::new("/dst"),
                Box::new(move |_| {
                    published.send(()).unwrap();
                    paused.lock().unwrap().recv().unwrap();
                }),
            )
            .unwrap();
        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        op.resolve_conflict(ConflictResolution::Overwrite);
        observed
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        op.cancel();
        resume.send(()).unwrap();
        let progress = op.wait();
        assert_eq!(
            progress.state,
            FileOpState::CancelledWithPublishedItems {
                retained_sources: vec!["/src/file".into()],
            }
        );
        assert_eq!(progress.files_done, 1);
        assert_eq!(progress.bytes_done, 8);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/file")).unwrap(),
            b"incoming"
        );
        assert!(fs.exists(Path::new("/src/file")));
    }

    #[test]
    fn read_failure_after_partial_data_keeps_an_existing_destination() {
        struct BrokenRead(bool);

        impl Read for BrokenRead {
            fn read(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(std::io::Error::other("source interrupted"));
                }
                data[0] = 42;
                Ok(1)
            }
        }

        struct BrokenSource(MockFs);

        impl FileSystem for BrokenSource {
            fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, crate::FsError> {
                self.0.read_directory(path)
            }
            fn exists(&self, path: &Path) -> bool {
                self.0.exists(path)
            }
            fn is_dir(&self, path: &Path) -> bool {
                self.0.is_dir(path)
            }
            fn file_size(&self, path: &Path) -> Result<u64, crate::FsError> {
                self.0.file_size(path)
            }
            fn open_read(&self, _path: &Path) -> Result<Box<dyn Read + Send>, crate::FsError> {
                Ok(Box::new(BrokenRead(false)))
            }
            fn stat_entry(&self, path: &Path) -> Result<FileEntry, crate::FsError> {
                self.0.stat_entry(path)
            }
        }

        let source = MockFs::new(false);
        source.add_file("/src/file", b"incoming");
        let destination = Arc::new(MockFs::new(false));
        destination.add_file("/dst/file", b"old");
        let op = start_copy_interactive(
            Arc::new(BrokenSource(source)),
            destination.clone(),
            vec!["/src/file".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        op.resolve_conflict(ConflictResolution::Overwrite);
        let progress = op.wait();
        assert!(
            matches!(progress.state, FileOpState::Failed(error) if error.contains("source interrupted"))
        );
        assert_eq!(progress.bytes_done, 0);
        assert_eq!(
            destination.read_file_bytes(Path::new("/dst/file")).unwrap(),
            b"old"
        );
    }

    #[test]
    fn directory_overwrite_requires_a_safe_type_match() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/item", b"incoming");
        fs.add_file("/dst/item/keep", b"keep");
        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec!["/src/item".into()],
            "/dst".into(),
        );
        wait_for_conflict(&op);
        op.resolve_conflict(ConflictResolution::Overwrite);
        assert!(
            matches!(op.wait().state, FileOpState::Failed(error) if error.contains("different entry type"))
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/item/keep")).unwrap(),
            b"keep"
        );
        assert!(fs.exists(Path::new("/src/item")));
    }

    #[test]
    fn incomplete_move_listing_keeps_the_entire_source_tree() {
        let src = Arc::new(MockFs::new(false));
        let dst = Arc::new(MockFs::new(false));
        src.add_file("/source/a", b"shown".to_vec());
        src.add_file("/source/sub/b", b"unlisted".to_vec());
        src.fail_move_listing("/source/sub");
        let state = start_move(src.clone(), dst, vec!["/source".into()], "/".into()).wait().state;

        assert!(matches!(state, FileOpState::Failed(message) if message.contains("Source retained")));
        assert!(src.exists(Path::new("/source/a")));
        assert!(src.exists(Path::new("/source/sub/b")));
    }

    fn mutate_source_during_move(
        mutate: impl Fn(&MockFs, &str) + Send + Sync + 'static,
        sources: &[&str],
    ) -> (Arc<MockFs>, Arc<MockFs>, FileOpState) {
        let src = Arc::new(MockFs::new(false));
        let dst = Arc::new(MockFs::new(false));
        let mutate = Arc::new(mutate);
        let mut watchers = Vec::new();
        for &source in sources {
            let name = source.to_owned();
            src.add_file(format!("/{source}/original"), b"old".to_vec());
            let target = format!("/target/{source}");
            dst.add_dir(&target);
            let hook_source = Arc::clone(&src);
            let mutate = Arc::clone(&mutate);
            let once = AtomicBool::new(false);
            watchers.push(dst.watch_directory(Path::new(&target), Box::new(move |_| {
                if !once.swap(true, Ordering::SeqCst) {
                    mutate(&hook_source, &name);
                }
            })).unwrap());
        }
        let paths = sources.iter().map(|name| PathBuf::from(format!("/{name}"))).collect();
        let state = start_move_interactive(src.clone(), dst.clone(), paths, "/target".into()).wait().state;
        (src, dst, state)
    }

    #[test]
    fn separate_source_replacements_report_both_cleanup_failures() {
        let (src, dst, state) = mutate_source_during_move(
            |fs, name| fs.add_file(format!("/{name}/original"), b"new".to_vec()),
            &["source-a", "source-b"],
        );

        assert!(matches!(state, FileOpState::Failed(message)
            if message.contains("'/source-a'") && message.contains("'/source-b'")));
        for source in ["source-a", "source-b"] {
            assert_eq!(dst.read_file_bytes(Path::new(&format!("/target/{source}/original"))).unwrap(), b"old");
            assert_eq!(src.read_file_bytes(Path::new(&format!("/{source}/original"))).unwrap(), b"new");
        }
    }

    #[test]
    fn a_new_child_alone_survives_directory_move_cleanup() {
        let (src, dst, state) = mutate_source_during_move(
            |fs, name| fs.add_file(format!("/{name}/late"), b"new".to_vec()),
            &["source"],
        );

        assert!(matches!(state, FileOpState::Failed(message) if message.contains("no longer empty")));
        assert_eq!(dst.read_file_bytes(Path::new("/target/source/original")).unwrap(), b"old");
        assert!(!src.exists(Path::new("/source/original")));
        assert!(src.exists(Path::new("/source/late")));
    }

    #[test]
    fn streaming_directory_move_skips_symlink_targets() {
        let (src, dst) = (Arc::new(MockFs::new(false)), Arc::new(MockFs::new(false)));
        src.add_dir_with_meta("/source/link", crate::MockMeta {
            is_symlink: true,
            ..Default::default()
        });
        src.add_file("/source/link/data", b"target".to_vec());
        src.add_file("/source/ordinary", b"file".to_vec());
        dst.add_dir("/target");
        let state = start_move(src.clone(), dst.clone(), vec!["/source".into()], "/target".into()).wait().state;

        assert_eq!(state, FileOpState::CompletedWithRetainedSources(vec!["/source".into()]));
        assert!(src.exists(Path::new("/source/link/data")));
        assert!(!dst.exists(Path::new("/target/source/link")));
        assert!(dst.exists(Path::new("/target/source/ordinary")));
    }

    #[test]
    fn empty_only_cleanup_protects_a_child_created_after_revalidation() {
        let src = MockFs::new(false);
        let directory = Path::new("/source");
        src.add_dir(directory);
        let stamp = src.move_source_stamp(directory).unwrap().unwrap();
        src.add_file("/source/new", b"new".to_vec());
        assert!(src.remove_copied_source(directory, &stamp).is_err());
        assert!(src.exists(Path::new("/source/new")));
    }

    #[test]
    fn intra_fs_move_uses_fast_rename() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/hello.txt", b"hello".as_slice());
        fs.add_dir("/dst");

        let op = start_move(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/hello.txt")],
            PathBuf::from("/dst"),
        );
        let prog = op.wait();
        assert_eq!(prog.state, FileOpState::Completed);
        assert_eq!(fs.rename_calls(), 1);
        assert!(!fs.exists(Path::new("/src/hello.txt")));
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/hello.txt")).as_deref(),
            Some(b"hello".as_slice())
        );
    }

    #[test]
    fn intra_fs_copy_recursive_and_collision_guard() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/sub/a.txt", b"alpha".as_slice());
        fs.add_dir("/dst");

        let op = start_copy(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src")],
            PathBuf::from("/dst"),
        );
        let prog = op.wait();
        assert_eq!(prog.state, FileOpState::Completed);
        assert_eq!(prog.files_done, 1);
        assert_eq!(prog.bytes_done, 5);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/src/sub/a.txt")).as_deref(),
            Some(b"alpha".as_slice())
        );

        // Collision fails cleanly without overwriting.
        let op2 = start_copy(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src")],
            PathBuf::from("/dst"),
        );
        assert!(matches!(op2.wait().state, FileOpState::Failed(_)));
    }

    #[test]
    fn intra_fs_blocks_copy_into_self_descendant() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_dir("/a/b");

        let op = start_copy(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/a")],
            PathBuf::from("/a/b"),
        );
        assert!(matches!(op.wait().state, FileOpState::Failed(_)));
    }

    #[test]
    fn inter_fs_move_streams_and_removes_source() {
        let fs_a = Arc::new(MockFs::new(true));
        let fs_b = Arc::new(MockFs::new(true));
        fs_a.add_file("/doc.bin", vec![42u8; 1024]);
        fs_b.add_dir("/target");

        let op = start_move(
            fs_a.clone(),
            fs_b.clone(),
            vec![PathBuf::from("/doc.bin")],
            PathBuf::from("/target"),
        );
        let prog = op.wait();
        assert_eq!(prog.state, FileOpState::Completed);
        assert_eq!(fs_a.rename_calls(), 0);
        assert_eq!(prog.bytes_done, 1024);
        assert_eq!(prog.bytes_total, 1024);
        assert!(!fs_a.exists(Path::new("/doc.bin")));
        assert_eq!(
            fs_b.read_file_bytes(Path::new("/target/doc.bin")).map(|v| v.len()),
            Some(1024)
        );
    }

    #[test]
    fn local_fs_create_copy_move_and_collision() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("sought-ops-test-{nonce}"));
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let fs = Arc::new(LocalFs);

        fs.create_dir(&base).unwrap();
        fs.create_dir(&src_dir).unwrap();
        fs.create_dir(&dst_dir).unwrap();

        let file = src_dir.join("note.txt");
        fs.create_file(&file).unwrap();
        assert!(fs.create_file(&file).is_err());

        let copied = start_copy(
            fs.clone(),
            fs.clone(),
            vec![file.clone()],
            dst_dir.clone(),
        )
        .wait();
        assert_eq!(copied.state, FileOpState::Completed);
        assert!(dst_dir.join("note.txt").exists());

        let collision = start_move(
            fs.clone(),
            fs.clone(),
            vec![file.clone()],
            dst_dir.clone(),
        )
        .wait();
        assert!(matches!(collision.state, FileOpState::Failed(_)));

        let _ = fs.remove_dir_all(&base);
    }

    #[test]
    fn local_fs_try_copy_file_and_progress_bytes() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("sought-fast-copy-test-{nonce}"));
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let fs = Arc::new(LocalFs);

        fs.create_dir(&base).unwrap();
        fs.create_dir(&src_dir).unwrap();
        fs.create_dir(&dst_dir).unwrap();

        let src_file = src_dir.join("data.bin");
        let payload = vec![0xABu8; 4096];
        std::fs::write(&src_file, &payload).unwrap();

        let direct_dest = dst_dir.join("direct.bin");
        assert_eq!(fs.try_copy_file(&src_file, &direct_dest).unwrap(), Some(4096));
        assert_eq!(std::fs::read(&direct_dest).unwrap(), payload);

        let prog = start_copy(
            fs.clone(),
            fs.clone(),
            vec![src_file],
            dst_dir.clone(),
        )
        .wait();
        assert_eq!(prog.state, FileOpState::Completed);
        assert_eq!(prog.files_done, 1);
        assert_eq!(prog.bytes_done, 4096);
        assert_eq!(prog.bytes_total, 4096);
        assert_eq!(std::fs::read(dst_dir.join("data.bin")).unwrap(), payload);

        let _ = fs.remove_dir_all(&base);
    }

    fn wait_for_conflict(op: &FileOperation) -> FileConflict {
        let start = std::time::Instant::now();
        loop {
            let p = op.progress();
            if let Some(c) = p.conflict {
                return c;
            }
            if p.is_finished() {
                panic!("operation finished unexpectedly: {:?}", p.state);
            }
            if start.elapsed() > std::time::Duration::from_secs(2) {
                panic!("timed out waiting for conflict");
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn auto_rename_increments_and_skips_existing() {
        let fs = MockFs::new(true);
        fs.add_file("/dst/report.txt", b"0".as_slice());
        assert_eq!(
            auto_rename_path(&fs, Path::new("/dst/report.txt"), false),
            PathBuf::from("/dst/report (1).txt")
        );

        fs.add_file("/dst/report (1).txt", b"1".as_slice());
        assert_eq!(
            auto_rename_path(&fs, Path::new("/dst/report.txt"), false),
            PathBuf::from("/dst/report (2).txt")
        );
        assert_eq!(
            auto_rename_path(&fs, Path::new("/dst/report (1).txt"), false),
            PathBuf::from("/dst/report (2).txt")
        );

        fs.add_file("/dst/README", b"r".as_slice());
        assert_eq!(
            auto_rename_path(&fs, Path::new("/dst/README"), false),
            PathBuf::from("/dst/README (1)")
        );

        fs.add_dir("/dst/my.folder");
        assert_eq!(
            auto_rename_path(&fs, Path::new("/dst/my.folder"), true),
            PathBuf::from("/dst/my.folder (1)")
        );
    }

    #[test]
    fn interactive_copy_overwrite_skip_autorename_and_cancel() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/a.txt", b"new-a".as_slice());
        fs.add_file("/src/b.txt", b"new-b".as_slice());
        fs.add_file("/src/c.txt", b"new-c".as_slice());
        fs.add_file("/dst/a.txt", b"old-a".as_slice());
        fs.add_file("/dst/b.txt", b"old-b".as_slice());
        fs.add_file("/dst/c.txt", b"old-c".as_slice());

        let op = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![
                PathBuf::from("/src/a.txt"),
                PathBuf::from("/src/b.txt"),
                PathBuf::from("/src/c.txt"),
            ],
            PathBuf::from("/dst"),
        );

        let c1 = wait_for_conflict(&op);
        assert_eq!(c1.src.display_file_name(), "a.txt");
        op.resolve_conflict(ConflictResolution::Overwrite);

        let c2 = wait_for_conflict(&op);
        assert_eq!(c2.src.display_file_name(), "b.txt");
        op.resolve_conflict(ConflictResolution::Skip);

        let c3 = wait_for_conflict(&op);
        assert_eq!(c3.src.display_file_name(), "c.txt");
        op.resolve_conflict(ConflictResolution::AutoRename);

        let final_prog = op.wait();
        assert_eq!(final_prog.state, FileOpState::Completed);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(), Some(b"new-a".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(), Some(b"old-b".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/c.txt")).as_deref(), Some(b"old-c".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/c (1).txt")).as_deref(), Some(b"new-c".as_slice()));

        // OverwriteAll applies to all remaining conflicts without prompting again.
        fs.add_file("/src/d.txt", b"new-d".as_slice());
        fs.add_file("/dst/d.txt", b"old-d".as_slice());
        let op2 = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/b.txt"), PathBuf::from("/src/d.txt")],
            PathBuf::from("/dst"),
        );
        let _ = wait_for_conflict(&op2);
        op2.resolve_conflict(ConflictResolution::OverwriteAll);
        assert_eq!(op2.wait().state, FileOpState::Completed);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(), Some(b"new-b".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/d.txt")).as_deref(), Some(b"new-d".as_slice()));

        // SkipAll leaves everything untouched.
        fs.add_file("/src/e.txt", b"new-e".as_slice());
        fs.add_file("/dst/e.txt", b"old-e".as_slice());
        let op3 = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/c.txt"), PathBuf::from("/src/e.txt")],
            PathBuf::from("/dst"),
        );
        let _ = wait_for_conflict(&op3);
        op3.resolve_conflict(ConflictResolution::SkipAll);
        assert_eq!(op3.wait().state, FileOpState::Completed);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/c.txt")).as_deref(), Some(b"old-c".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/e.txt")).as_deref(), Some(b"old-e".as_slice()));

        // Cancel aborts cleanly.
        let op4 = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/e.txt")],
            PathBuf::from("/dst"),
        );
        let _ = wait_for_conflict(&op4);
        op4.resolve_conflict(ConflictResolution::Cancel);
        assert_eq!(op4.wait().state, FileOpState::Cancelled);
    }

    #[test]
    fn exact_path_copy_and_rename_in_same_folder() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/dir/alpha.txt", b"hello".as_slice());
        fs.add_dir("/dir/sub");
        fs.add_file("/dir/sub/inner.txt", b"nested".as_slice());

        // Copy file to a new name in the same folder.
        let copy_op = start_copy_to(
            fs.clone(),
            fs.clone(),
            PathBuf::from("/dir/alpha.txt"),
            PathBuf::from("/dir/alpha_copy.txt"),
        );
        assert_eq!(copy_op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/alpha.txt")).as_deref(),
            Some(b"hello".as_slice())
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/alpha_copy.txt")).as_deref(),
            Some(b"hello".as_slice())
        );

        // Copy directory to a new name in the same folder.
        let copy_dir_op = start_copy_to(
            fs.clone(),
            fs.clone(),
            PathBuf::from("/dir/sub"),
            PathBuf::from("/dir/sub_copy"),
        );
        assert_eq!(copy_dir_op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/sub_copy/inner.txt")).as_deref(),
            Some(b"nested".as_slice())
        );

        // Rename file in the same folder via try_rename.
        let rename_op = start_move_to(
            fs.clone(),
            fs.clone(),
            PathBuf::from("/dir/alpha_copy.txt"),
            PathBuf::from("/dir/beta.txt"),
        );
        assert_eq!(rename_op.wait().state, FileOpState::Completed);
        assert!(!fs.exists(Path::new("/dir/alpha_copy.txt")));
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/beta.txt")).as_deref(),
            Some(b"hello".as_slice())
        );

        // Interactive copy-to collision supports Overwrite without losing source.
        fs.add_file("/dir/existing.txt", b"old".as_slice());
        let conflict_op = start_copy_to_interactive(
            fs.clone(),
            fs.clone(),
            PathBuf::from("/dir/alpha.txt"),
            PathBuf::from("/dir/existing.txt"),
        );
        let conflict = wait_for_conflict(&conflict_op);
        assert_eq!(conflict.dst.display_file_name(), "existing.txt");
        conflict_op.resolve_conflict(ConflictResolution::Overwrite);
        assert_eq!(conflict_op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/existing.txt")).as_deref(),
            Some(b"hello".as_slice())
        );

        // Copying/moving to the exact same path fails instead of deleting source.
        let same_op = start_copy_to(
            fs.clone(),
            fs.clone(),
            PathBuf::from("/dir/alpha.txt"),
            PathBuf::from("/dir/alpha.txt"),
        );
        assert!(matches!(same_op.wait().state, FileOpState::Failed(_)));
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/alpha.txt")).as_deref(),
            Some(b"hello".as_slice())
        );
    }

    #[test]
    fn paste_copy_auto_renames_same_dir_using_conflict_numbering() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/dir/note.txt", b"hello".as_slice());
        fs.add_dir("/dir/sub");
        fs.add_file("/dir/sub/inner.txt", b"inside".as_slice());

        let op1 = start_paste_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/dir/note.txt")],
            PathBuf::from("/dir"),
        );
        assert_eq!(op1.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/note (1).txt")).as_deref(),
            Some(b"hello".as_slice())
        );

        let op2 = start_paste_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/dir/note.txt")],
            PathBuf::from("/dir"),
        );
        assert_eq!(op2.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/note (2).txt")).as_deref(),
            Some(b"hello".as_slice())
        );

        // Same-dir folder paste creates "sub (1)" instead of merging into itself.
        let op_dir = start_paste_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/dir/sub")],
            PathBuf::from("/dir"),
        );
        assert_eq!(op_dir.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dir/sub (1)/inner.txt"))
                .as_deref(),
            Some(b"inside".as_slice())
        );
    }

    #[test]
    fn paste_copy_prompts_conflict_for_different_dir_and_inter_fs() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/note.txt", b"new".as_slice());
        fs.add_file("/dst/note.txt", b"old".as_slice());

        let op = start_paste_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/note.txt")],
            PathBuf::from("/dst"),
        );
        let conflict = wait_for_conflict(&op);
        assert_eq!(conflict.dst.display_file_name(), "note.txt");
        op.resolve_conflict(ConflictResolution::Overwrite);
        assert_eq!(op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/note.txt")).as_deref(),
            Some(b"new".as_slice())
        );

        // Inter-FS paste never assumes same parent even if path strings match.
        let fs_a = Arc::new(MockFs::new(true));
        let fs_b = Arc::new(MockFs::new(true));
        fs_a.add_file("/dir/doc.txt", b"from-a".as_slice());
        fs_b.add_file("/dir/doc.txt", b"from-b".as_slice());

        let inter_op = start_paste_copy_interactive(
            fs_a.clone(),
            fs_b.clone(),
            vec![PathBuf::from("/dir/doc.txt")],
            PathBuf::from("/dir"),
        );
        let inter_conflict = wait_for_conflict(&inter_op);
        assert_eq!(inter_conflict.dst.display_file_name(), "doc.txt");
        inter_op.resolve_conflict(ConflictResolution::Skip);
        assert_eq!(inter_op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs_b.read_file_bytes(Path::new("/dir/doc.txt")).as_deref(),
            Some(b"from-b".as_slice())
        );
    }

    #[test]
    fn overwrite_older_respects_modification_time() {
        use crate::mock::MockMeta;
        use std::time::{Duration, UNIX_EPOCH};

        let older = UNIX_EPOCH + Duration::from_secs(1_000);
        let newer = UNIX_EPOCH + Duration::from_secs(2_000);

        let fs = Arc::new(MockFs::new(true));
        fs.add_file_with_meta(
            "/src/replace.txt",
            b"new-content".as_slice(),
            MockMeta {
                modified: Some(newer),
                ..Default::default()
            },
        );
        fs.add_file_with_meta(
            "/dst/replace.txt",
            b"old-content".as_slice(),
            MockMeta {
                modified: Some(older),
                ..Default::default()
            },
        );
        fs.add_file_with_meta(
            "/src/keep.txt",
            b"older-src".as_slice(),
            MockMeta {
                modified: Some(older),
                ..Default::default()
            },
        );
        fs.add_file_with_meta(
            "/dst/keep.txt",
            b"newer-dst".as_slice(),
            MockMeta {
                modified: Some(newer),
                ..Default::default()
            },
        );

        let op = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![
                PathBuf::from("/src/replace.txt"),
                PathBuf::from("/src/keep.txt"),
            ],
            PathBuf::from("/dst"),
        );
        let c1 = wait_for_conflict(&op);
        assert_eq!(c1.src.display_file_name(), "replace.txt");
        op.resolve_conflict(ConflictResolution::OverwriteOlder);

        let c2 = wait_for_conflict(&op);
        assert_eq!(c2.src.display_file_name(), "keep.txt");
        op.resolve_conflict(ConflictResolution::OverwriteOlder);

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/replace.txt")).as_deref(),
            Some(b"new-content".as_slice())
        );
        assert_eq!(
            fs.read_file_bytes(Path::new("/dst/keep.txt")).as_deref(),
            Some(b"newer-dst".as_slice())
        );
    }
}
