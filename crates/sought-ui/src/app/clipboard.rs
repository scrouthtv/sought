use super::dialogs::Dialog;
use super::message::{FsRef, LoadMode, Message, Side};
use super::tasks::spawn_blocking;
use super::Sought;
use iced::Task;
use sought_clipboard::{
    Clipboard, ClipboardContent, ClipboardData, ClipboardDataKind, FileTransferKind,
};
use sought_fs::{
    start_move_interactive, start_paste_copy_interactive, FileSystem, LocalFs,
};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// In-app clipboard record preserving the exact `Arc<dyn FileSystem>` of copied/cut items.
///
/// This enables:
/// - `Arc::ptr_eq(&src_fs, &dst_fs)` fast moves, `canonicalize`, and same-dir copy auto-rename.
/// - Copying/cutting/pasting files on non-local `FileSystem` backends without leaking virtual
///   paths to the host OS clipboard.
#[derive(Clone)]
pub struct InternalClipboard {
    pub fs: Arc<dyn FileSystem>,
    pub paths: Vec<PathBuf>,
    pub kind: FileTransferKind,
}

/// Grouped clipboard subsystem state stored on [`Sought`].
pub struct ClipboardState {
    pub platform: Arc<dyn Clipboard>,
    pub internal: Option<InternalClipboard>,
    pub cut_state: Option<(Arc<dyn FileSystem>, HashSet<PathBuf>)>,
}

impl ClipboardState {
    pub fn new(platform: Arc<dyn Clipboard>) -> Self {
        Self {
            platform,
            internal: None,
            cut_state: None,
        }
    }

    pub fn clear_cut(&mut self) {
        self.cut_state = None;
    }

    pub fn cut_paths_for(&self, fs: &Arc<dyn FileSystem>) -> Option<&HashSet<PathBuf>> {
        let (cut_fs, paths) = self.cut_state.as_ref()?;
        if Arc::ptr_eq(cut_fs, fs) && !paths.is_empty() {
            Some(paths)
        } else {
            None
        }
    }
}

/// Generate a timestamped default filename for clipboard data (UTC `YYYY-MM-DD_HH-MM-SS`).
pub fn default_clipboard_filename(kind: ClipboardDataKind) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, month, day, hour, min, sec) = civil_from_unix(secs);
    format!(
        "clipboard-{year:04}-{month:02}-{day:02}_{hour:02}-{min:02}-{sec:02}.{}",
        kind.extension()
    )
}

/// Howard Hinnant's civil-from-days algorithm (zero-dependency, UTC).
fn civil_from_unix(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let sec = (secs % 60) as u32;
    let total_min = secs / 60;
    let min = (total_min % 60) as u32;
    let total_hours = total_min / 60;
    let hour = (total_hours % 24) as u32;
    let z = (total_hours / 24) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day, hour, min, sec)
}

fn is_valid_single_filename(name: &str, sep: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if name.contains('/') || name.contains('\\') {
        return false;
    }
    if !sep.is_empty() && name.contains(sep) {
        return false;
    }
    true
}

impl Sought {
    pub(super) fn handle_clipboard_copy(&mut self) -> Task<Message> {
        self.set_clipboard_files(FileTransferKind::Copy)
    }

    pub(super) fn handle_clipboard_cut(&mut self) -> Task<Message> {
        self.set_clipboard_files(FileTransferKind::Cut)
    }

    fn set_clipboard_files(&mut self, kind: FileTransferKind) -> Task<Message> {
        let (fs, sources) = {
            let panel = self.active_panel();
            (Arc::clone(&panel.fs), panel.operation_targets())
        };
        if sources.is_empty() {
            return Task::none();
        }

        // Update in-app clipboard state immediately so UI feedback (cut dimming) is instant.
        self.clipboard.internal = Some(InternalClipboard {
            fs: Arc::clone(&fs),
            paths: sources.clone(),
            kind,
        });
        if kind == FileTransferKind::Cut {
            self.clipboard.cut_state = Some((
                Arc::clone(&fs),
                sources.iter().cloned().collect::<HashSet<_>>(),
            ));
        } else {
            self.clipboard.clear_cut();
        }

        // Only pass host-OS paths to the system clipboard when every source is local.
        let local_paths: Option<Vec<PathBuf>> =
            sources.iter().map(|p| fs.local_path(p)).collect();
        let platform = Arc::clone(&self.clipboard.platform);

        spawn_blocking(move || {
            let res = match local_paths {
                Some(paths) => platform.set_files(&paths, kind),
                // Non-local source: clear OS clipboard so stale OS data never masks in-app paste.
                None => platform.clear(),
            };
            Message::ClipboardWriteFinished { error: res.err() }
        })
    }

    pub(super) fn handle_clipboard_copy_paths(&mut self) -> Task<Message> {
        let sources = self.active_panel().operation_targets();
        if sources.is_empty() {
            return Task::none();
        }
        let text = sources
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        self.clipboard.internal = None;
        self.clipboard.clear_cut();

        let platform = Arc::clone(&self.clipboard.platform);
        spawn_blocking(move || Message::ClipboardWriteFinished {
            error: platform.set_text(&text).err(),
        })
    }

    pub(super) fn handle_clipboard_paste(&mut self, force_new_file: bool) -> Task<Message> {
        if self.active_op.is_some() {
            return Task::none();
        }
        let side = self.active;
        let (tab_id, dest_dir, dst_fs) = {
            let panel = self.active_panel();
            (panel.id, panel.cwd.clone(), Arc::clone(&panel.fs))
        };
        let platform = Arc::clone(&self.clipboard.platform);
        spawn_blocking(move || Message::ClipboardReadFinished {
            side,
            tab_id,
            dest_dir,
            dst_fs: FsRef(dst_fs),
            result: platform.read(),
            force_new_file,
        })
    }

    pub(super) fn handle_clipboard_read_finished(
        &mut self,
        side: Side,
        tab_id: u64,
        dest_dir: PathBuf,
        dst_fs: Arc<dyn FileSystem>,
        result: Result<ClipboardContent, String>,
        force_new_file: bool,
    ) -> Task<Message> {
        let content = match result {
            Ok(c) => c,
            Err(err) => {
                self.active_panel_mut().error = Some(err);
                return Task::none();
            }
        };

        if force_new_file {
            return match content {
                ClipboardContent::Data(data) => {
                    let filename = default_clipboard_filename(data.kind);
                    self.open_dialog(Dialog::CreateFromClipboard { filename, data })
                }
                ClipboardContent::Files(_) => {
                    self.active_panel_mut().error =
                        Some("Clipboard contains files, not image/text data.".to_string());
                    Task::none()
                }
                ClipboardContent::Empty => {
                    self.active_panel_mut().error = Some("Clipboard is empty.".to_string());
                    Task::none()
                }
            };
        }

        match content {
            ClipboardContent::Files(os_files) => {
                let (src_fs, sources, kind, matched_internal) =
                    if let Some(internal) = &self.clipboard.internal {
                        let internal_local: Option<Vec<PathBuf>> = internal
                            .paths
                            .iter()
                            .map(|p| internal.fs.local_path(p))
                            .collect();
                        if internal.kind == os_files.kind
                            && internal_local.as_ref() == Some(&os_files.paths)
                        {
                            (
                                Arc::clone(&internal.fs),
                                internal.paths.clone(),
                                internal.kind,
                                true,
                            )
                        } else {
                            (
                                Arc::new(LocalFs) as Arc<dyn FileSystem>,
                                os_files.paths,
                                os_files.kind,
                                false,
                            )
                        }
                    } else {
                        (
                            Arc::new(LocalFs) as Arc<dyn FileSystem>,
                            os_files.paths,
                            os_files.kind,
                            false,
                        )
                    };
                self.start_clipboard_file_op(src_fs, dst_fs, sources, dest_dir, kind, matched_internal)
            }
            ClipboardContent::Empty => {
                // If the OS clipboard is empty (e.g. non-local copy/cut inside sought), fall back
                // to the in-app clipboard slot.
                if let Some(internal) = self.clipboard.internal.clone() {
                    return self.start_clipboard_file_op(
                        internal.fs,
                        dst_fs,
                        internal.paths,
                        dest_dir,
                        internal.kind,
                        true,
                    );
                }
                Task::none()
            }
            ClipboardContent::Data(data) => {
                // Ensure the target tab is active when opening the save dialog.
                let _ = (side, tab_id);
                let filename = default_clipboard_filename(data.kind);
                self.open_dialog(Dialog::CreateFromClipboard { filename, data })
            }
        }
    }

    fn start_clipboard_file_op(
        &mut self,
        src_fs: Arc<dyn FileSystem>,
        dst_fs: Arc<dyn FileSystem>,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        kind: FileTransferKind,
        clear_cut_on_complete: bool,
    ) -> Task<Message> {
        if sources.is_empty() || self.active_op.is_some() {
            return Task::none();
        }
        let is_cut = kind == FileTransferKind::Cut;
        let op = match kind {
            FileTransferKind::Copy => start_paste_copy_interactive(
                Arc::clone(&src_fs),
                Arc::clone(&dst_fs),
                sources,
                dest_dir,
            ),
            FileTransferKind::Cut => start_move_interactive(
                Arc::clone(&src_fs),
                Arc::clone(&dst_fs),
                sources,
                dest_dir,
            ),
        };
        self.open_active_op_window(op, src_fs, dst_fs, None, is_cut && clear_cut_on_complete)
    }

    pub(super) fn confirm_create_from_clipboard(
        &mut self,
        raw_name: String,
        data: ClipboardData,
    ) -> Task<Message> {
        let name = raw_name.trim().to_string();
        let side = self.active;
        let (tab_id, fs, cwd) = {
            let panel = self.active_panel();
            (panel.id, Arc::clone(&panel.fs), panel.cwd.clone())
        };
        if !is_valid_single_filename(&name, fs.path_separator()) {
            self.active_panel_mut().error = Some(format!("Invalid file name: '{name}'"));
            return Task::none();
        }
        let target = cwd.join(&name);
        spawn_blocking(move || {
            let res = (|| -> Result<(), String> {
                if fs.exists(&target) {
                    return Err(format!("Destination already exists: '{}'", target.display()));
                }
                let mut writer = fs.create_write(&target)?;
                writer
                    .write_all(&data.bytes)
                    .map_err(|err| format!("Failed to write '{}': {err}", target.display()))?;
                writer
                    .flush()
                    .map_err(|err| format!("Failed to flush '{}': {err}", target.display()))?;
                Ok(())
            })();
            Message::ClipboardFileWritten {
                side,
                tab_id,
                name,
                result: res,
            }
        })
    }

    pub(super) fn handle_clipboard_file_written(
        &mut self,
        side: Side,
        tab_id: u64,
        name: String,
        result: Result<(), String>,
    ) -> Task<Message> {
        match result {
            Ok(()) => {
                let target = self
                    .panel_tabs(side)
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .map(|t| t.cwd.clone())
                    .unwrap_or_else(|| self.active_panel().cwd.clone());
                self.start_load_tab(
                    side,
                    tab_id,
                    target,
                    LoadMode::Reload {
                        select_name: Some(name),
                        scroll_into_view: true,
                        preserve_error: false,
                    },
                )
            }
            Err(err) => {
                self.active_panel_mut().error = Some(err);
                Task::none()
            }
        }
    }
}
