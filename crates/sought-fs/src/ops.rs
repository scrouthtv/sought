use crate::{split_name_ext, EntryKind, FileEntry, FileSystem, FsAction, FsError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

const CHUNK_SIZE: usize = 1024 * 1024;
const FAST_COPY_MAX_BYTES: u64 = 64 * 1024 * 1024;

static NEXT_OP_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_PROMPT_ID: AtomicU64 = AtomicU64::new(1);

/// Whether a background [`FileOperation`] is copying, moving, or deleting entries.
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
    Cancelled,
    Failed(String),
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
    let parent = dest.parent().unwrap_or_else(|| Path::new(""));
    let raw_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mut stem, ext) = split_name_ext(&raw_name, is_dir);

    loop {
        stem = increment_name_stem(&stem);
        let new_name = if ext.is_empty() {
            stem.clone()
        } else {
            format!("{stem}.{ext}")
        };
        let candidate = parent.join(new_name);
        if !dst_fs.exists(&candidate) {
            return candidate;
        }
    }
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

/// Handle to an asynchronous background file operation (copy, move, or delete).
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
    /// Return the unique identifier for this operation instance.
    pub fn id(&self) -> u64 {
        self.id
    }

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

    /// Resolve a pending permission failure reported in [`FileOpProgress::permission_prompt`].
    pub fn resolve_permission(&self, resolution: PermissionResolution) {
        if matches!(resolution, PermissionResolution::Cancel) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
        let (lock, cvar) = &*self.permission_sync;
        let mut slot = lock.lock().unwrap();
        slot.resolution = Some(resolution);
        {
            let mut guard = self.progress.lock().unwrap();
            guard.permission_prompt = None;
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

    /// Request cooperative cancellation during the source scan, between files, and on every
    /// 1 MiB chunk. Also wakes any paused conflict or permission prompt.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let (_, cvar) = &*self.conflict_sync;
        cvar.notify_all();
        let (_, pcvar) = &*self.permission_sync;
        pcvar.notify_all();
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
/// Uses [`FileSystem::try_rename`] when `Arc::ptr_eq(&src_fs, &dst_fs)`, falling back to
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
    let progress = Arc::new(Mutex::new(FileOpProgress {
        kind: FileOpKind::Delete,
        current_item: String::new(),
        files_done: 0,
        files_total: targets.len(),
        bytes_done: 0,
        bytes_total: 0,
        state: FileOpState::Running,
        conflict: None,
        permission_prompt: None,
    }));
    let bytes_done = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let conflict_sync = Arc::new((Mutex::new(ConflictSlot::default()), Condvar::new()));
    let permission_sync = Arc::new((Mutex::new(PermissionSlot::default()), Condvar::new()));

    let p = Arc::clone(&progress);
    let bd = Arc::clone(&bytes_done);
    let c = Arc::clone(&cancelled);
    let cs = Arc::clone(&conflict_sync);
    let ps = Arc::clone(&permission_sync);
    let handle = thread::spawn(move || {
        let mut ctx = OpContext {
            kind: FileOpKind::Delete,
            interactive: true,
            auto_rename_same_dir: false,
            intra_fs: true,
            policy: None,
            elevated_for_op: None,
            progress: &p,
            bytes_done: &bd,
            cancelled: &c,
            conflict_sync: &cs,
            permission_sync: &ps,
        };
        let result = run_delete_operation(fs, targets, &mut ctx);
        let mut guard = p.lock().unwrap();
        guard.bytes_done = bd.load(Ordering::Relaxed);
        guard.conflict = None;
        guard.permission_prompt = None;
        guard.state = match result {
            Ok(()) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Ok(()) => FileOpState::Completed,
            Err(_) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Err(err) => FileOpState::Failed(err),
        };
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
    let progress = Arc::new(Mutex::new(FileOpProgress {
        kind,
        current_item: String::new(),
        files_done: 0,
        files_total: sources.len(),
        bytes_done: 0,
        bytes_total: 0,
        state: FileOpState::Running,
        conflict: None,
        permission_prompt: None,
    }));
    let bytes_done = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let conflict_sync = Arc::new((Mutex::new(ConflictSlot::default()), Condvar::new()));
    let permission_sync = Arc::new((Mutex::new(PermissionSlot::default()), Condvar::new()));

    let p = Arc::clone(&progress);
    let bd = Arc::clone(&bytes_done);
    let c = Arc::clone(&cancelled);
    let cs = Arc::clone(&conflict_sync);
    let ps = Arc::clone(&permission_sync);
    let intra_fs = Arc::ptr_eq(&src_fs, &dst_fs);
    let handle = thread::spawn(move || {
        let mut ctx = OpContext {
            kind,
            interactive,
            auto_rename_same_dir,
            intra_fs,
            policy: None,
            elevated_for_op: None,
            progress: &p,
            bytes_done: &bd,
            cancelled: &c,
            conflict_sync: &cs,
            permission_sync: &ps,
        };
        let result = run_operation(src_fs, dst_fs, sources, target, &mut ctx);
        let mut guard = p.lock().unwrap();
        guard.bytes_done = bd.load(Ordering::Relaxed);
        guard.conflict = None;
        guard.permission_prompt = None;
        guard.state = match result {
            Ok(()) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Ok(()) => FileOpState::Completed,
            Err(_) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Err(err) => FileOpState::Failed(err),
        };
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
    policy: Option<ConflictResolution>,
    elevated_for_op: Option<Arc<dyn FileSystem>>,
    progress: &'a Arc<Mutex<FileOpProgress>>,
    bytes_done: &'a AtomicU64,
    cancelled: &'a AtomicBool,
    conflict_sync: &'a Arc<(Mutex<ConflictSlot>, Condvar)>,
    permission_sync: &'a Arc<(Mutex<PermissionSlot>, Condvar)>,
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

        if let Some(elev) = &self.elevated_for_op {
            return Ok(PermissionResolution::ElevateSingle(Arc::clone(elev)));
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
                if let PermissionResolution::ElevateAllForOp(ref elev) = res {
                    self.elevated_for_op = Some(Arc::clone(elev));
                }
                return Ok(res);
            }
            slot = cvar.wait(slot).unwrap();
        }
    }

    fn resolve_conflict(
        &mut self,
        src_fs: &dyn FileSystem,
        dst_fs: &dyn FileSystem,
        src: &Path,
        dest: &Path,
    ) -> Result<ConflictResolution, String> {
        if !self.interactive {
            return Err(format!("Destination already exists: '{}'", dest.display()));
        }

        if let Some(policy) = self.policy {
            return Ok(policy);
        }

        let src_entry = src_fs.stat_entry(src)?;
        let dst_entry = dst_fs.stat_entry(dest)?;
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

enum PermOutcome<T> {
    Done(T),
    Skipped,
    Cancelled,
}

type PermWithFs<T> = (T, Option<Arc<dyn FileSystem>>);

fn run_with_perm_fs<T, F>(
    ctx: &mut OpContext<'_>,
    base_fs: &dyn FileSystem,
    mut op: F,
) -> Result<PermOutcome<PermWithFs<T>>, String>
where
    F: FnMut(&dyn FileSystem) -> Result<T, FsError>,
{
    if let Some(elev) = ctx.elevated_for_op.as_ref().cloned() {
        return op(elev.as_ref())
            .map(|val| PermOutcome::Done((val, Some(elev))))
            .map_err(|e| e.to_string());
    }
    match op(base_fs) {
        Ok(val) => Ok(PermOutcome::Done((val, None))),
        Err(err) if err.is_permission_denied() => match ctx.resolve_permission_error(err)? {
            PermissionResolution::ElevateSingle(elev)
            | PermissionResolution::ElevateAllForOp(elev) => op(elev.as_ref())
                .map(|val| PermOutcome::Done((val, Some(elev))))
                .map_err(|e| e.to_string()),
            PermissionResolution::Skip => Ok(PermOutcome::Skipped),
            PermissionResolution::Cancel => Ok(PermOutcome::Cancelled),
        },
        Err(err) => Err(err.to_string()),
    }
}

fn run_with_perm<T, F>(
    ctx: &mut OpContext<'_>,
    base_fs: &dyn FileSystem,
    op: F,
) -> Result<PermOutcome<T>, String>
where
    F: FnMut(&dyn FileSystem) -> Result<T, FsError>,
{
    match run_with_perm_fs(ctx, base_fs, op)? {
        PermOutcome::Done((val, _)) => Ok(PermOutcome::Done(val)),
        PermOutcome::Skipped => Ok(PermOutcome::Skipped),
        PermOutcome::Cancelled => Ok(PermOutcome::Cancelled),
    }
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_staging_path(dst_fs: &dyn FileSystem, target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let pid = std::process::id();
    loop {
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{name}.sought-tmp-{pid}-{seq}"));
        if !dst_fs.exists(&candidate) {
            return candidate;
        }
    }
}

fn map_overwrite_perm_err(err: FsError, target: &Path) -> FsError {
    if let FsError::PermissionDenied {
        secondary_path,
        os_message,
        ..
    } = err
    {
        let detail = crate::diagnose_permission_denied(
            FsAction::Overwrite,
            target,
            secondary_path.as_deref(),
        );
        return FsError::permission_denied(
            FsAction::Overwrite,
            target.to_path_buf(),
            secondary_path,
            detail,
            os_message,
        );
    }
    err
}

fn copy_staged_to_target(
    fs: &dyn FileSystem,
    staged: &Path,
    target: &Path,
) -> Result<(), String> {
    let mut reader = fs.open_read(staged).map_err(|e| e.to_string())?;
    let mut writer = fs.create_write(target).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; CHUNK_SIZE];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|err| format!("Read failed for '{}': {err}", staged.display()))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|err| format!("Write failed for '{}': {err}", target.display()))?;
    }
    writer
        .flush()
        .map_err(|err| format!("Flush failed for '{}': {err}", target.display()))?;
    Ok(())
}

fn remove_existing_err(dst_fs: &dyn FileSystem, path: &Path, for_overwrite: bool) -> Result<(), FsError> {
    let res = if dst_fs.is_dir(path) {
        dst_fs.remove_dir_all(path)
    } else {
        dst_fs.remove_file(path)
    };
    if for_overwrite {
        return res.map_err(|err| map_overwrite_perm_err(err, path));
    }
    res
}

fn run_delete_operation(
    fs: Arc<dyn FileSystem>,
    targets: Vec<PathBuf>,
    ctx: &mut OpContext<'_>,
) -> Result<(), String> {
    for target in targets {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| target.to_string_lossy().into_owned());
        {
            let mut guard = ctx.progress.lock().unwrap();
            guard.current_item = name;
        }
        match run_with_perm(ctx, fs.as_ref(), |f| remove_existing_err(f, &target, false))? {
            PermOutcome::Done(()) => {
                let mut guard = ctx.progress.lock().unwrap();
                guard.files_done += 1;
            }
            PermOutcome::Skipped => {}
            PermOutcome::Cancelled => return Ok(()),
        }
    }
    Ok(())
}

fn run_operation(
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    target: OpTarget,
    ctx: &mut OpContext<'_>,
) -> Result<(), String> {
    match &target {
        OpTarget::IntoDir(dest_dir) => {
            if !dst_fs.is_dir(dest_dir) {
                return Err(format!(
                    "Destination is not a directory: '{}'",
                    dest_dir.display()
                ));
            }
        }
        OpTarget::ExactPath(dest_path) => {
            if let Some(parent) = dest_path.parent()
                && !parent.as_os_str().is_empty()
                && !dst_fs.is_dir(parent)
            {
                return Err(format!(
                    "Destination directory does not exist: '{}'",
                    parent.display()
                ));
            }
        }
    }

    let kind = ctx.kind;
    let intra_fs = Arc::ptr_eq(&src_fs, &dst_fs);
    let mut streaming_sources: Vec<(PathBuf, PathBuf, bool)> = Vec::new();

    for src in sources {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        let name = src
            .file_name()
            .ok_or_else(|| format!("Invalid source path: '{}'", src.display()))?;
        let mut dest = match &target {
            OpTarget::IntoDir(dest_dir) => dest_dir.join(name),
            OpTarget::ExactPath(dest_path) => dest_path.clone(),
        };
        let src_is_dir = src_fs.is_dir(&src);
        let mut overwrite_existing = false;

        let descendant_check_target = match &target {
            OpTarget::IntoDir(dest_dir) => dest_dir.as_path(),
            OpTarget::ExactPath(_) => dest.as_path(),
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
                    FileOpKind::Delete => "delete",
                },
                src.display()
            ));
        }

        if dst_fs.exists(&dest) {
            // Same-directory clipboard copy auto-renames (including folders) instead of
            // prompting or merging into itself.
            if kind == FileOpKind::Copy
                && ctx.auto_rename_same_dir
                && intra_fs
                && let OpTarget::IntoDir(dest_dir) = &target
                && is_same_parent(src_fs.as_ref(), &src, dest_dir)
            {
                dest = auto_rename_path(dst_fs.as_ref(), &dest, src_is_dir);
            } else {
                let dst_is_dir = dst_fs.is_dir(&dest);
                // If both are directories in interactive mode, merge recursively so each file conflict is handled.
                if ctx.interactive && src_is_dir && dst_is_dir {
                    streaming_sources.push((src, dest, true));
                    continue;
                }
                match ctx.resolve_conflict(src_fs.as_ref(), dst_fs.as_ref(), &src, &dest)? {
                    ConflictResolution::Cancel => return Ok(()),
                    ConflictResolution::Skip
                    | ConflictResolution::SkipAll
                    | ConflictResolution::OverwriteOlder => continue,
                    ConflictResolution::AutoRename => {
                        dest = auto_rename_path(dst_fs.as_ref(), &dest, src_is_dir);
                    }
                    ConflictResolution::Overwrite | ConflictResolution::OverwriteAll => {
                        overwrite_existing = true;
                    }
                }
            }
        }

        if intra_fs && same_path(src_fs.as_ref(), &src, &dest) {
            return Err(format!(
                "Source and destination are the same: '{}'",
                src.display()
            ));
        }

        // Intra-FS fast move via rename. Skip direct rename when overwriting across
        // mismatched types (file <-> dir) so the existing destination is never deleted
        // before the replacement is staged/created.
        let type_mismatch_overwrite =
            overwrite_existing && dst_fs.exists(&dest) && src_is_dir != dst_fs.is_dir(&dest);
        if kind == FileOpKind::Move && intra_fs && !type_mismatch_overwrite {
            {
                let mut guard = ctx.progress.lock().unwrap();
                guard.current_item = name.to_string_lossy().into_owned();
            }
            match run_with_perm(ctx, src_fs.as_ref(), |f| f.try_rename(&src, &dest))? {
                PermOutcome::Done(true) => {
                    let mut guard = ctx.progress.lock().unwrap();
                    guard.files_done += 1;
                    continue;
                }
                PermOutcome::Done(false) => {}
                PermOutcome::Skipped => continue,
                PermOutcome::Cancelled => return Ok(()),
            }
        }

        streaming_sources.push((src, dest, overwrite_existing));
    }

    if streaming_sources.is_empty() {
        return Ok(());
    }

    // Pre-scan streaming items to compute total files and bytes.
    // Permission denials during enumeration are deferred to the permission-aware
    // transfer phase so partial (or zero/unknown) totals never abort the operation.
    let mut files_total = ctx.progress.lock().unwrap().files_done;
    let mut bytes_total = 0u64;
    let cancelled = || ctx.cancelled.load(Ordering::SeqCst);
    for (src, _, _) in &streaming_sources {
        let mut scan_totals = (0usize, 0u64);
        if !scan_totals_best_effort(src_fs.as_ref(), src, &cancelled, &mut scan_totals)? {
            return Ok(());
        }
        files_total += scan_totals.0;
        bytes_total += scan_totals.1;
    }
    if cancelled() {
        return Ok(());
    }

    {
        let mut guard = ctx.progress.lock().unwrap();
        guard.files_total = files_total;
        guard.bytes_total = bytes_total;
    }

    for (src, dest, already_resolved_overwrite) in streaming_sources {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if src_fs.is_dir(&src) {
            let mut skipped_any = false;
            copy_dir_recursive(
                src_fs.as_ref(),
                dst_fs.as_ref(),
                &src,
                &dest,
                already_resolved_overwrite,
                ctx,
                &mut skipped_any,
            )?;
            if kind == FileOpKind::Move && !skipped_any && !ctx.cancelled.load(Ordering::SeqCst) {
                match run_with_perm(ctx, src_fs.as_ref(), |f| f.remove_dir_all(&src))? {
                    PermOutcome::Done(()) | PermOutcome::Skipped => {}
                    PermOutcome::Cancelled => return Ok(()),
                }
            }
        } else {
            let mut skipped = false;
            copy_single_file(
                src_fs.as_ref(),
                dst_fs.as_ref(),
                &src,
                &dest,
                already_resolved_overwrite,
                ctx,
                &mut skipped,
            )?;
            if kind == FileOpKind::Move && !skipped && !ctx.cancelled.load(Ordering::SeqCst) {
                match run_with_perm(ctx, src_fs.as_ref(), |f| f.remove_file(&src))? {
                    PermOutcome::Done(()) | PermOutcome::Skipped => {}
                    PermOutcome::Cancelled => return Ok(()),
                }
            }
        }
    }

    Ok(())
}

fn scan_totals_best_effort(
    fs: &dyn FileSystem,
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    totals: &mut (usize, u64),
) -> Result<bool, FsError> {
    if cancelled() {
        return Ok(false);
    }
    if fs.is_dir(path) {
        let entries = match fs.read_directory_unsorted(path) {
            Ok(entries) => entries,
            Err(err) if err.is_permission_denied() => return Ok(true),
            Err(err) => return Err(err),
        };
        for entry in entries {
            if entry.kind != EntryKind::Parent
                && !scan_totals_best_effort(fs, &entry.path, cancelled, totals)?
            {
                return Ok(false);
            }
        }
    } else {
        totals.0 += 1;
        totals.1 += fs.file_size(path).unwrap_or(0);
    }
    Ok(true)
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

fn copy_dir_recursive(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    dest: &Path,
    already_resolved_overwrite: bool,
    ctx: &mut OpContext<'_>,
    skipped_any: &mut bool,
) -> Result<(), String> {
    let mut target_dir = dest.to_path_buf();
    if dst_fs.exists(&target_dir) {
        if !dst_fs.is_dir(&target_dir) {
            let resolution = if already_resolved_overwrite {
                ConflictResolution::Overwrite
            } else {
                ctx.resolve_conflict(src_fs, dst_fs, src, &target_dir)?
            };
            match resolution {
                ConflictResolution::Cancel => return Ok(()),
                ConflictResolution::Skip
                | ConflictResolution::SkipAll
                | ConflictResolution::OverwriteOlder => {
                    *skipped_any = true;
                    return Ok(());
                }
                ConflictResolution::AutoRename => {
                    target_dir = auto_rename_path(dst_fs, &target_dir, true);
                    match run_with_perm(ctx, dst_fs, |f| f.create_dir(&target_dir))? {
                        PermOutcome::Done(()) => {}
                        PermOutcome::Skipped => {
                            *skipped_any = true;
                            return Ok(());
                        }
                        PermOutcome::Cancelled => return Ok(()),
                    }
                }
                ConflictResolution::Overwrite | ConflictResolution::OverwriteAll => {
                    // Park the existing file at a sibling backup path first so it can be
                    // restored if creating the replacement directory fails, is skipped, or
                    // is cancelled.
                    let backup_path = next_staging_path(dst_fs, &target_dir);
                    let (backed_up, backup_elev) = match run_with_perm_fs(ctx, dst_fs, |f| {
                        f.try_rename(&target_dir, &backup_path)
                            .map_err(|e| map_overwrite_perm_err(e, &target_dir))
                    })? {
                        PermOutcome::Done((ok, elev)) => (ok, elev),
                        PermOutcome::Skipped => {
                            *skipped_any = true;
                            return Ok(());
                        }
                        PermOutcome::Cancelled => return Ok(()),
                    };
                    let active_dst_elev = ctx.elevated_for_op.clone().or(backup_elev);
                    let active_dst: &dyn FileSystem = active_dst_elev.as_deref().unwrap_or(dst_fs);

                    if !backed_up {
                        // Backend does not support rename: fall back to remove then create.
                        match run_with_perm(ctx, active_dst, |f| {
                            remove_existing_err(f, &target_dir, true)
                        })? {
                            PermOutcome::Done(()) => {}
                            PermOutcome::Skipped => {
                                *skipped_any = true;
                                return Ok(());
                            }
                            PermOutcome::Cancelled => return Ok(()),
                        }
                        match run_with_perm(ctx, active_dst, |f| f.create_dir(&target_dir))? {
                            PermOutcome::Done(()) => {}
                            PermOutcome::Skipped => {
                                *skipped_any = true;
                                return Ok(());
                            }
                            PermOutcome::Cancelled => return Ok(()),
                        }
                    } else {
                        match run_with_perm(ctx, active_dst, |f| f.create_dir(&target_dir)) {
                            Ok(PermOutcome::Done(())) => {
                                let _ = active_dst.remove_file(&backup_path);
                            }
                            Ok(PermOutcome::Skipped) => {
                                let _ = active_dst.try_rename(&backup_path, &target_dir);
                                *skipped_any = true;
                                return Ok(());
                            }
                            Ok(PermOutcome::Cancelled) => {
                                let _ = active_dst.try_rename(&backup_path, &target_dir);
                                return Ok(());
                            }
                            Err(err) => {
                                let _ = active_dst.try_rename(&backup_path, &target_dir);
                                return Err(err);
                            }
                        }
                    }
                }
            }
        }
    } else {
        match run_with_perm(ctx, dst_fs, |f| f.create_dir(&target_dir))? {
            PermOutcome::Done(()) => {}
            PermOutcome::Skipped => {
                *skipped_any = true;
                return Ok(());
            }
            PermOutcome::Cancelled => return Ok(()),
        }
    }

    let entries = match run_with_perm(ctx, src_fs, |f| f.read_directory_unsorted(src))? {
        PermOutcome::Done(e) => e,
        PermOutcome::Skipped => {
            *skipped_any = true;
            return Ok(());
        }
        PermOutcome::Cancelled => return Ok(()),
    };
    for entry in entries {
        if ctx.cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if entry.kind == EntryKind::Parent {
            continue;
        }
        let child_dest = target_dir.join(entry.display_file_name());
        if entry.kind.is_dir_like() {
            copy_dir_recursive(src_fs, dst_fs, &entry.path, &child_dest, false, ctx, skipped_any)?;
        } else {
            copy_single_file(
                src_fs,
                dst_fs,
                &entry.path,
                &child_dest,
                false,
                ctx,
                skipped_any,
            )?;
        }
    }

    Ok(())
}

fn copy_single_file(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    dest: &Path,
    already_resolved_overwrite: bool,
    ctx: &mut OpContext<'_>,
    skipped: &mut bool,
) -> Result<(), String> {
    let mut target = dest.to_path_buf();
    let mut replacing_existing = false;
    let mut existing_is_dir = false;
    if dst_fs.exists(&target) {
        existing_is_dir = dst_fs.is_dir(&target);
        if already_resolved_overwrite {
            replacing_existing = true;
        } else {
            match ctx.resolve_conflict(src_fs, dst_fs, src, &target)? {
                ConflictResolution::Cancel => return Ok(()),
                ConflictResolution::Skip
                | ConflictResolution::SkipAll
                | ConflictResolution::OverwriteOlder => {
                    *skipped = true;
                    return Ok(());
                }
                ConflictResolution::AutoRename => {
                    target = auto_rename_path(dst_fs, &target, false);
                }
                ConflictResolution::Overwrite | ConflictResolution::OverwriteAll => {
                    replacing_existing = true;
                }
            }
        }
    }

    {
        let mut guard = ctx.progress.lock().unwrap();
        guard.current_item = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }

    // Intra-FS fast copy (e.g. copy_file_range / reflink) for files small enough
    // that skipping mid-file cancellation checkpoints is acceptable.
    // Overwrites skip the fast path so the replacement is staged before replacing `target`.
    if !replacing_existing
        && ctx.intra_fs
        && !ctx.cancelled.load(Ordering::SeqCst)
        && src_fs
            .file_size(src)
            .is_ok_and(|size| size <= FAST_COPY_MAX_BYTES)
    {
        match run_with_perm(ctx, src_fs, |f| f.try_copy_file(src, &target))? {
            PermOutcome::Done(Some(bytes_copied)) => {
                ctx.bytes_done.fetch_add(bytes_copied, Ordering::Relaxed);
                let mut guard = ctx.progress.lock().unwrap();
                guard.files_done += 1;
                return Ok(());
            }
            PermOutcome::Done(None) => {}
            PermOutcome::Skipped => {
                *skipped = true;
                return Ok(());
            }
            PermOutcome::Cancelled => return Ok(()),
        }
    }

    // Open the source before creating or touching the destination (or its staging file).
    let mut reader = match run_with_perm(ctx, src_fs, |f| f.open_read(src))? {
        PermOutcome::Done(r) => r,
        PermOutcome::Skipped => {
            *skipped = true;
            return Ok(());
        }
        PermOutcome::Cancelled => return Ok(()),
    };

    let write_path = if replacing_existing {
        next_staging_path(dst_fs, &target)
    } else {
        target.clone()
    };

    let (mut writer, writer_elev) = match run_with_perm_fs(ctx, dst_fs, |f| {
        f.create_write(&write_path)
            .map_err(|e| {
                if replacing_existing {
                    map_overwrite_perm_err(e, &target)
                } else {
                    e
                }
            })
    })? {
        PermOutcome::Done((w, elev)) => (w, elev),
        PermOutcome::Skipped => {
            *skipped = true;
            return Ok(());
        }
        PermOutcome::Cancelled => return Ok(()),
    };
    let active_dst_elev: Option<Arc<dyn FileSystem>> =
        ctx.elevated_for_op.clone().or(writer_elev);
    let active_dst: &dyn FileSystem = active_dst_elev.as_deref().unwrap_or(dst_fs);
    let mut buf = vec![0u8; CHUNK_SIZE];

    loop {
        if ctx.cancelled.load(Ordering::SeqCst) {
            drop(writer);
            let _ = active_dst.remove_file(&write_path);
            return Ok(());
        }
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            Err(err) => {
                drop(writer);
                let _ = active_dst.remove_file(&write_path);
                return Err(format!("Read failed for '{}': {err}", src.display()));
            }
        };
        if n == 0 {
            break;
        }
        if let Err(err) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = active_dst.remove_file(&write_path);
            return Err(format!("Write failed for '{}': {err}", target.display()));
        }

        ctx.bytes_done.fetch_add(n as u64, Ordering::Relaxed);
    }

    if let Err(err) = writer.flush() {
        drop(writer);
        let _ = active_dst.remove_file(&write_path);
        return Err(format!("Flush failed for '{}': {err}", target.display()));
    }
    drop(writer);

    // Preserve Unix permission bits (including executable bit) on the staged/destination file
    // before committing an overwrite so the target never appears with wrong permissions.
    if let Some(mode) = src_fs.get_mode(src) {
        let _ = active_dst.set_permissions(&write_path, mode);
    }

    if replacing_existing {
        let mut dir_backup_path: Option<PathBuf> = None;
        if existing_is_dir {
            // Park the existing directory at a sibling backup path first so it can be
            // restored if committing the staged replacement file fails, is skipped, or
            // is cancelled.
            let backup_path = next_staging_path(active_dst, &target);
            match run_with_perm(ctx, active_dst, |f| {
                f.try_rename(&target, &backup_path)
                    .map_err(|e| map_overwrite_perm_err(e, &target))
            }) {
                Ok(PermOutcome::Done(true)) => {
                    dir_backup_path = Some(backup_path);
                }
                Ok(PermOutcome::Done(false)) => {
                    // Backend does not support rename: fall back to verifying staged read
                    // and removing the directory before copy_staged_to_target below.
                    if let Err(err) = active_dst.open_read(&write_path) {
                        let _ = active_dst.remove_file(&write_path);
                        return Err(err.to_string());
                    }
                    match run_with_perm(ctx, active_dst, |f| remove_existing_err(f, &target, true)) {
                        Ok(PermOutcome::Done(())) => {}
                        Ok(PermOutcome::Skipped) => {
                            let _ = active_dst.remove_file(&write_path);
                            *skipped = true;
                            return Ok(());
                        }
                        Ok(PermOutcome::Cancelled) => {
                            let _ = active_dst.remove_file(&write_path);
                            return Ok(());
                        }
                        Err(err) => {
                            let _ = active_dst.remove_file(&write_path);
                            return Err(err);
                        }
                    }
                }
                Ok(PermOutcome::Skipped) => {
                    let _ = active_dst.remove_file(&write_path);
                    *skipped = true;
                    return Ok(());
                }
                Ok(PermOutcome::Cancelled) => {
                    let _ = active_dst.remove_file(&write_path);
                    return Ok(());
                }
                Err(err) => {
                    let _ = active_dst.remove_file(&write_path);
                    return Err(err);
                }
            }
        }

        let commit_res = run_with_perm(ctx, active_dst, |f| {
            f.try_rename(&write_path, &target)
                .map_err(|e| map_overwrite_perm_err(e, &target))
        });
        match commit_res {
            Ok(PermOutcome::Done(true)) => {
                if let Some(backup_path) = dir_backup_path {
                    let _ = active_dst.remove_dir_all(&backup_path);
                }
            }
            Ok(PermOutcome::Done(false)) => {
                // Backend does not support atomic rename: verify the staged file is readable
                // before removing the existing destination, then copy staged -> target and clean up.
                if let Err(err) = active_dst.open_read(&write_path) {
                    if let Some(backup_path) = dir_backup_path {
                        let _ = active_dst.try_rename(&backup_path, &target);
                    }
                    let _ = active_dst.remove_file(&write_path);
                    return Err(err.to_string());
                }
                if !existing_is_dir {
                    match run_with_perm(ctx, active_dst, |f| remove_existing_err(f, &target, true)) {
                        Ok(PermOutcome::Done(())) => {}
                        Ok(PermOutcome::Skipped) => {
                            let _ = active_dst.remove_file(&write_path);
                            *skipped = true;
                            return Ok(());
                        }
                        Ok(PermOutcome::Cancelled) => {
                            let _ = active_dst.remove_file(&write_path);
                            return Ok(());
                        }
                        Err(err) => {
                            let _ = active_dst.remove_file(&write_path);
                            return Err(err);
                        }
                    }
                }
                if let Err(err) = copy_staged_to_target(active_dst, &write_path, &target) {
                    if let Some(backup_path) = dir_backup_path {
                        let _ = active_dst.try_rename(&backup_path, &target);
                    }
                    let _ = active_dst.remove_file(&write_path);
                    return Err(err);
                }
                if let Some(mode) = src_fs.get_mode(src) {
                    let _ = active_dst.set_permissions(&target, mode);
                }
                let _ = active_dst.remove_file(&write_path);
                if let Some(backup_path) = dir_backup_path {
                    let _ = active_dst.remove_dir_all(&backup_path);
                }
            }
            Ok(PermOutcome::Skipped) => {
                if let Some(backup_path) = dir_backup_path {
                    let _ = active_dst.try_rename(&backup_path, &target);
                }
                let _ = active_dst.remove_file(&write_path);
                *skipped = true;
                return Ok(());
            }
            Ok(PermOutcome::Cancelled) => {
                if let Some(backup_path) = dir_backup_path {
                    let _ = active_dst.try_rename(&backup_path, &target);
                }
                let _ = active_dst.remove_file(&write_path);
                return Ok(());
            }
            Err(err) => {
                if let Some(backup_path) = dir_backup_path {
                    let _ = active_dst.try_rename(&backup_path, &target);
                }
                let _ = active_dst.remove_file(&write_path);
                return Err(err);
            }
        }
    }

    let mut guard = ctx.progress.lock().unwrap();
    guard.files_done += 1;
    Ok(())
}

