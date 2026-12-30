use crate::{split_name_ext, EntryKind, FileEntry, FileSystem, FsAction, FsError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

const CHUNK_SIZE: usize = 1024 * 1024;
const FAST_COPY_MAX_BYTES: u64 = 64 * 1024 * 1024;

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
    progress: Arc<Mutex<FileOpProgress>>,
    bytes_done: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    conflict_sync: Arc<(Mutex<ConflictSlot>, Condvar)>,
    permission_sync: Arc<(Mutex<PermissionSlot>, Condvar)>,
    handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
}

impl FileOperation {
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

fn run_with_perm<T, F>(
    ctx: &mut OpContext<'_>,
    base_fs: &dyn FileSystem,
    mut op: F,
) -> Result<PermOutcome<T>, String>
where
    F: FnMut(&dyn FileSystem) -> Result<T, FsError>,
{
    let active: &dyn FileSystem = ctx.elevated_for_op.as_deref().unwrap_or(base_fs);
    match op(active) {
        Ok(val) => Ok(PermOutcome::Done(val)),
        Err(err) if err.is_permission_denied() && ctx.elevated_for_op.is_none() => {
            match ctx.resolve_permission_error(err)? {
                PermissionResolution::ElevateSingle(elev)
                | PermissionResolution::ElevateAllForOp(elev) => op(elev.as_ref())
                    .map(PermOutcome::Done)
                    .map_err(|e| e.to_string()),
                PermissionResolution::Skip => Ok(PermOutcome::Skipped),
                PermissionResolution::Cancel => Ok(PermOutcome::Cancelled),
            }
        }
        Err(err) => Err(err.to_string()),
    }
}

fn remove_existing_err(dst_fs: &dyn FileSystem, path: &Path, for_overwrite: bool) -> Result<(), FsError> {
    let res = if dst_fs.is_dir(path) {
        dst_fs.remove_dir_all(path)
    } else {
        dst_fs.remove_file(path)
    };
    if for_overwrite
        && let Err(FsError::PermissionDenied {
            path,
            secondary_path,
            os_message,
            ..
        }) = res
    {
        let detail = crate::diagnose_permission_denied(FsAction::Overwrite, &path, secondary_path.as_deref());
        return Err(FsError::permission_denied(
            FsAction::Overwrite,
            path,
            secondary_path,
            detail,
            os_message,
        ));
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

        // Intra-FS fast move via rename.
        if kind == FileOpKind::Move && intra_fs {
            if overwrite_existing && dst_fs.exists(&dest) {
                match run_with_perm(ctx, dst_fs.as_ref(), |f| remove_existing_err(f, &dest, true))? {
                    PermOutcome::Done(()) => {}
                    PermOutcome::Skipped => continue,
                    PermOutcome::Cancelled => return Ok(()),
                }
            }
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
    let mut files_total = ctx.progress.lock().unwrap().files_done;
    let mut bytes_total = 0u64;
    let cancelled = || ctx.cancelled.load(Ordering::SeqCst);
    for (src, _, _) in &streaming_sources {
        let Some((files, bytes)) = src_fs.scan_totals_cancellable(src, &cancelled)? else {
            return Ok(());
        };
        files_total += files;
        bytes_total += bytes;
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
    ctx: &mut OpContext<'_>,
    skipped_any: &mut bool,
) -> Result<(), String> {
    let mut target_dir = dest.to_path_buf();
    if dst_fs.exists(&target_dir) {
        if !dst_fs.is_dir(&target_dir) {
            match ctx.resolve_conflict(src_fs, dst_fs, src, &target_dir)? {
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
                    match run_with_perm(ctx, dst_fs, |f| remove_existing_err(f, &target_dir, true))? {
                        PermOutcome::Done(()) => {}
                        PermOutcome::Skipped => {
                            *skipped_any = true;
                            return Ok(());
                        }
                        PermOutcome::Cancelled => return Ok(()),
                    }
                    match run_with_perm(ctx, dst_fs, |f| f.create_dir(&target_dir))? {
                        PermOutcome::Done(()) => {}
                        PermOutcome::Skipped => {
                            *skipped_any = true;
                            return Ok(());
                        }
                        PermOutcome::Cancelled => return Ok(()),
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
            copy_dir_recursive(src_fs, dst_fs, &entry.path, &child_dest, ctx, skipped_any)?;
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
    if dst_fs.exists(&target) {
        if already_resolved_overwrite {
            match run_with_perm(ctx, dst_fs, |f| remove_existing_err(f, &target, true))? {
                PermOutcome::Done(()) => {}
                PermOutcome::Skipped => {
                    *skipped = true;
                    return Ok(());
                }
                PermOutcome::Cancelled => return Ok(()),
            }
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
                    match run_with_perm(ctx, dst_fs, |f| remove_existing_err(f, &target, true))? {
                        PermOutcome::Done(()) => {}
                        PermOutcome::Skipped => {
                            *skipped = true;
                            return Ok(());
                        }
                        PermOutcome::Cancelled => return Ok(()),
                    }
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
    if ctx.intra_fs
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

    let mut reader = match run_with_perm(ctx, src_fs, |f| f.open_read(src))? {
        PermOutcome::Done(r) => r,
        PermOutcome::Skipped => {
            *skipped = true;
            return Ok(());
        }
        PermOutcome::Cancelled => return Ok(()),
    };
    let mut writer = match run_with_perm(ctx, dst_fs, |f| f.create_write(&target))? {
        PermOutcome::Done(w) => w,
        PermOutcome::Skipped => {
            *skipped = true;
            return Ok(());
        }
        PermOutcome::Cancelled => return Ok(()),
    };
    let mut buf = vec![0u8; CHUNK_SIZE];

    loop {
        if ctx.cancelled.load(Ordering::SeqCst) {
            drop(writer);
            let _ = dst_fs.remove_file(&target);
            return Ok(());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|err| format!("Read failed for '{}': {err}", src.display()))?;
        if n == 0 {
            break;
        }
        writer
            .write_all(&buf[..n])
            .map_err(|err| format!("Write failed for '{}': {err}", target.display()))?;

        ctx.bytes_done.fetch_add(n as u64, Ordering::Relaxed);
    }

    writer
        .flush()
        .map_err(|err| format!("Flush failed for '{}': {err}", target.display()))?;
    drop(writer);

    // Preserve Unix permission bits (including executable bit) on streaming copies.
    if let Some(mode) = src_fs.get_mode(src) {
        let active_dst: &dyn FileSystem = ctx.elevated_for_op.as_deref().unwrap_or(dst_fs);
        let _ = active_dst.set_permissions(&target, mode);
    }

    let mut guard = ctx.progress.lock().unwrap();
    guard.files_done += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MockFs;
    use crate::LocalFs;
    use std::time::{SystemTime, UNIX_EPOCH};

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

    fn wait_for_permission_prompt(op: &FileOperation) -> PermissionPrompt {
        for _ in 0..200 {
            let p = op.progress();
            if let Some(prompt) = p.permission_prompt {
                return prompt;
            }
            assert!(!p.is_finished(), "op finished before permission prompt: {:?}", p.state);
            thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("timed out waiting for permission prompt");
    }

    #[test]
    fn copy_permission_elevate_single_prompts_again_for_next_file() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/a.txt", b"aaa".as_slice());
        fs.add_file("/src/b.txt", b"bbb".as_slice());
        fs.add_dir("/dst");
        fs.deny_write("/dst");
        let elevated = fs.bypass_permissions_clone();

        let op = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/a.txt"), PathBuf::from("/src/b.txt")],
            PathBuf::from("/dst"),
        );

        let p1 = wait_for_permission_prompt(&op);
        assert_eq!(p1.action, FsAction::CreateWrite);
        assert_eq!(p1.path, PathBuf::from("/dst/a.txt"));
        op.resolve_permission(PermissionResolution::ElevateSingle(elevated.clone()));

        let p2 = wait_for_permission_prompt(&op);
        assert_eq!(p2.path, PathBuf::from("/dst/b.txt"));
        op.resolve_permission(PermissionResolution::Skip);

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(), Some(b"aaa".as_slice()));
        assert!(!fs.exists(Path::new("/dst/b.txt")));
    }

    #[test]
    fn copy_permission_elevate_all_for_op_completes_without_reprompt() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/a.txt", b"aaa".as_slice());
        fs.add_file("/src/b.txt", b"bbb".as_slice());
        fs.add_dir("/dst");
        fs.deny_write("/dst");
        let elevated = fs.bypass_permissions_clone();

        let op = start_copy_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/a.txt"), PathBuf::from("/src/b.txt")],
            PathBuf::from("/dst"),
        );

        let _p1 = wait_for_permission_prompt(&op);
        op.resolve_permission(PermissionResolution::ElevateAllForOp(elevated));

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert_eq!(fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(), Some(b"aaa".as_slice()));
        assert_eq!(fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(), Some(b"bbb".as_slice()));
    }

    #[test]
    fn move_permission_skip_preserves_source() {
        let fs = Arc::new(MockFs::new(false));
        fs.add_file("/src/keep.txt", b"keep".as_slice());
        fs.add_dir("/dst");
        fs.deny_write("/dst");

        let op = start_move_interactive(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/keep.txt")],
            PathBuf::from("/dst"),
        );

        let _p = wait_for_permission_prompt(&op);
        op.resolve_permission(PermissionResolution::Skip);

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert!(fs.exists(Path::new("/src/keep.txt")));
        assert!(!fs.exists(Path::new("/dst/keep.txt")));
    }

    #[test]
    fn delete_interactive_pauses_and_elevates() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/protected/a.txt", b"a".as_slice());
        fs.add_file("/protected/b.txt", b"b".as_slice());
        fs.deny_delete("/protected/a.txt");
        let elevated = fs.bypass_permissions_clone();

        let op = start_delete_interactive(
            fs.clone(),
            vec![
                PathBuf::from("/protected/a.txt"),
                PathBuf::from("/protected/b.txt"),
            ],
        );

        let p = wait_for_permission_prompt(&op);
        assert_eq!(p.op_kind, FileOpKind::Delete);
        assert_eq!(p.path, PathBuf::from("/protected/a.txt"));
        op.resolve_permission(PermissionResolution::ElevateSingle(elevated));

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert!(!fs.exists(Path::new("/protected/a.txt")));
        assert!(!fs.exists(Path::new("/protected/b.txt")));
    }

    #[test]
    fn streaming_copy_preserves_unix_mode_bits() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/src/script.sh", b"#!/bin/sh\necho hi\n".as_slice());
        fs.set_mock_mode("/src/script.sh", 0o755);
        fs.add_dir("/dst");

        let op = start_copy(
            fs.clone(),
            fs.clone(),
            vec![PathBuf::from("/src/script.sh")],
            PathBuf::from("/dst"),
        );

        assert_eq!(op.wait().state, FileOpState::Completed);
        assert_eq!(fs.get_mode(Path::new("/dst/script.sh")), Some(0o755));
    }
}
