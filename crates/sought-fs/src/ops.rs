use crate::{EntryKind, FileSystem};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const CHUNK_SIZE: usize = 64 * 1024;

/// Whether a background [`FileOperation`] is copying or moving entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOpKind {
    Copy,
    Move,
}

/// Lifecycle state of a background [`FileOperation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOpState {
    Running,
    Completed,
    Cancelled,
    Failed(String),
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
    progress: Arc<Mutex<FileOpProgress>>,
    cancelled: Arc<AtomicBool>,
    handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
}

impl FileOperation {
    /// Return a cloned snapshot of the current progress.
    pub fn progress(&self) -> FileOpProgress {
        self.progress.lock().unwrap().clone()
    }

    /// Request cooperative cancellation; checked between files and on every 64 KiB chunk.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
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
    spawn_op(FileOpKind::Copy, src_fs, dst_fs, sources, dest_dir)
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
    spawn_op(FileOpKind::Move, src_fs, dst_fs, sources, dest_dir)
}

fn spawn_op(
    kind: FileOpKind,
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
) -> FileOperation {
    let progress = Arc::new(Mutex::new(FileOpProgress {
        kind,
        current_item: String::new(),
        files_done: 0,
        files_total: sources.len(),
        bytes_done: 0,
        bytes_total: 0,
        state: FileOpState::Running,
    }));
    let cancelled = Arc::new(AtomicBool::new(false));

    let p = Arc::clone(&progress);
    let c = Arc::clone(&cancelled);
    let handle = thread::spawn(move || {
        let result = run_operation(kind, src_fs, dst_fs, sources, dest_dir, &p, &c);
        let mut guard = p.lock().unwrap();
        guard.state = match result {
            Ok(()) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Ok(()) => FileOpState::Completed,
            Err(_) if c.load(Ordering::SeqCst) => FileOpState::Cancelled,
            Err(err) => FileOpState::Failed(err),
        };
    });

    FileOperation {
        progress,
        cancelled,
        handle: Arc::new(Mutex::new(Some(handle))),
    }
}

fn run_operation(
    kind: FileOpKind,
    src_fs: Arc<dyn FileSystem>,
    dst_fs: Arc<dyn FileSystem>,
    sources: Vec<PathBuf>,
    dest_dir: PathBuf,
    progress: &Arc<Mutex<FileOpProgress>>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if !dst_fs.is_dir(&dest_dir) {
        return Err(format!(
            "Destination is not a directory: '{}'",
            dest_dir.display()
        ));
    }

    let intra_fs = Arc::ptr_eq(&src_fs, &dst_fs);
    let mut streaming_sources = Vec::new();

    for src in sources {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        let name = src
            .file_name()
            .ok_or_else(|| format!("Invalid source path: '{}'", src.display()))?;
        let dest = dest_dir.join(name);

        if dst_fs.exists(&dest) {
            return Err(format!("Destination already exists: '{}'", dest.display()));
        }

        if intra_fs && src_fs.is_dir(&src) && is_same_or_descendant(src_fs.as_ref(), &src, &dest_dir) {
            return Err(format!(
                "Cannot {} folder '{}' into itself or a subfolder",
                match kind {
                    FileOpKind::Copy => "copy",
                    FileOpKind::Move => "move",
                },
                src.display()
            ));
        }

        // Intra-FS fast move via rename.
        if kind == FileOpKind::Move && intra_fs {
            {
                let mut guard = progress.lock().unwrap();
                guard.current_item = name.to_string_lossy().into_owned();
            }
            if src_fs.try_rename(&src, &dest)? {
                let mut guard = progress.lock().unwrap();
                guard.files_done += 1;
                continue;
            }
        }

        streaming_sources.push((src, dest));
    }

    if streaming_sources.is_empty() {
        return Ok(());
    }

    // Pre-scan streaming items to compute total files and bytes.
    let mut files_total = progress.lock().unwrap().files_done;
    let mut bytes_total = 0u64;
    for (src, _) in &streaming_sources {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        scan_totals(src_fs.as_ref(), src, &mut files_total, &mut bytes_total)?;
    }

    {
        let mut guard = progress.lock().unwrap();
        guard.files_total = files_total;
        guard.bytes_total = bytes_total;
    }

    for (src, dest) in streaming_sources {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if src_fs.is_dir(&src) {
            copy_dir_recursive(src_fs.as_ref(), dst_fs.as_ref(), &src, &dest, progress, cancelled)?;
            if kind == FileOpKind::Move && !cancelled.load(Ordering::SeqCst) {
                src_fs.remove_dir_all(&src)?;
            }
        } else {
            copy_single_file(src_fs.as_ref(), dst_fs.as_ref(), &src, &dest, progress, cancelled)?;
            if kind == FileOpKind::Move && !cancelled.load(Ordering::SeqCst) {
                src_fs.remove_file(&src)?;
            }
        }
    }

    Ok(())
}

fn is_same_or_descendant(fs: &dyn FileSystem, dir: &Path, candidate: &Path) -> bool {
    let dir_canon = fs.canonicalize(dir).unwrap_or_else(|| dir.to_path_buf());
    let cand_canon = fs
        .canonicalize(candidate)
        .unwrap_or_else(|| candidate.to_path_buf());
    cand_canon == dir_canon || cand_canon.starts_with(&dir_canon)
}

fn scan_totals(
    fs: &dyn FileSystem,
    path: &Path,
    files_total: &mut usize,
    bytes_total: &mut u64,
) -> Result<(), String> {
    if fs.is_dir(path) {
        let entries = fs.read_directory(path)?;
        for entry in entries {
            if entry.kind == EntryKind::Parent {
                continue;
            }
            scan_totals(fs, &entry.path, files_total, bytes_total)?;
        }
    } else {
        *files_total += 1;
        *bytes_total += fs.file_size(path).unwrap_or(0);
    }
    Ok(())
}

fn copy_dir_recursive(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    dest: &Path,
    progress: &Arc<Mutex<FileOpProgress>>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if dst_fs.exists(dest) {
        return Err(format!("Destination already exists: '{}'", dest.display()));
    }
    dst_fs.create_dir(dest)?;

    let entries = src_fs.read_directory(src)?;
    for entry in entries {
        if cancelled.load(Ordering::SeqCst) {
            return Ok(());
        }
        if entry.kind == EntryKind::Parent {
            continue;
        }
        let child_dest = dest.join(entry.display_file_name());
        if entry.kind.is_dir_like() {
            copy_dir_recursive(src_fs, dst_fs, &entry.path, &child_dest, progress, cancelled)?;
        } else {
            copy_single_file(src_fs, dst_fs, &entry.path, &child_dest, progress, cancelled)?;
        }
    }

    Ok(())
}

fn copy_single_file(
    src_fs: &dyn FileSystem,
    dst_fs: &dyn FileSystem,
    src: &Path,
    dest: &Path,
    progress: &Arc<Mutex<FileOpProgress>>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if dst_fs.exists(dest) {
        return Err(format!("Destination already exists: '{}'", dest.display()));
    }

    {
        let mut guard = progress.lock().unwrap();
        guard.current_item = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }

    let mut reader = src_fs.open_read(src)?;
    let mut writer = dst_fs.create_write(dest)?;
    let mut buf = vec![0u8; CHUNK_SIZE];

    loop {
        if cancelled.load(Ordering::SeqCst) {
            drop(writer);
            let _ = dst_fs.remove_file(dest);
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
            .map_err(|err| format!("Write failed for '{}': {err}", dest.display()))?;

        let mut guard = progress.lock().unwrap();
        guard.bytes_done += n as u64;
    }

    writer
        .flush()
        .map_err(|err| format!("Flush failed for '{}': {err}", dest.display()))?;

    let mut guard = progress.lock().unwrap();
    guard.files_done += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::MockFs;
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
}
