use super::message::{Message, Side, DIALOG_INPUT_ID};
use super::tasks::spawn_blocking;
use super::Sought;
use crate::app_icon;
use iced::widget::{operation, Id};
use iced::{window, Size, Task};
use sought_clipboard::ClipboardData;
use sought_fs::{
    split_name_ext, start_copy_interactive, start_copy_to_interactive, start_delete_interactive,
    start_move_interactive, start_move_to_interactive, ConflictResolution, FileEntry, FileOpKind,
    FileOpProgress, FileOpState, FileOperation, FileSystem, PermissionResolution,
};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub const CONFLICT_OPTIONS: [ConflictResolution; 7] = [
    ConflictResolution::Overwrite,
    ConflictResolution::OverwriteOlder,
    ConflictResolution::OverwriteAll,
    ConflictResolution::AutoRename,
    ConflictResolution::Skip,
    ConflictResolution::SkipAll,
    ConflictResolution::Cancel,
];

pub struct ActiveOp {
    pub(super) window_id: window::Id,
    pub(super) op: FileOperation,
    pub(super) progress: FileOpProgress,
    pub(super) src_fs: Arc<dyn FileSystem>,
    pub(super) dst_fs: Arc<dyn FileSystem>,
    pub(super) select_on_complete: Option<(Side, String)>,
    pub(super) clear_cut_on_complete: bool,
    pub(super) conflict_selected: usize,
    pub(super) preserve_auth_error: bool,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    CreateDir { input: String },
    CreateFile { input: String },
    Copy { sources: Vec<PathBuf>, dest: String },
    Move { sources: Vec<PathBuf>, dest: String },
    Rename { source: PathBuf, input: String },
    CopyToName { source: PathBuf, input: String },
    CreateFromClipboard { filename: String, data: ClipboardData },
    OpenWith { path: PathBuf, app: String },
    Delete { targets: Vec<PathBuf> },
    LockedTabNotice,
    ElevationConfirm {
        title: String,
        summary: String,
        detail: String,
        os_message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogSelection {
    None,
    All,
    Range(usize, usize),
}

fn stem_selection(input: &str, is_dir: bool) -> DialogSelection {
    let (stem, ext) = split_name_ext(input, is_dir);
    if ext.is_empty() {
        DialogSelection::All
    } else {
        DialogSelection::Range(0, stem.chars().count())
    }
}

fn is_single_name(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

pub(super) fn base_window_settings() -> window::Settings {
    #[allow(unused_mut)]
    let mut settings = window::Settings {
        icon: app_icon::window_icon(),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    {
        settings.platform_specific.application_id = app_icon::APP_ID.to_string();
    }
    settings
}

impl Sought {
    pub(super) fn handle_window_closed(&mut self, id: window::Id) -> Task<Message> {
        super::remove_cursor_pos(id);
        if self.windows.focused == Some(id) && id != self.windows.main {
            self.windows.focused = Some(self.windows.main);
        }
        if Some(id) == self.windows.about {
            self.windows.about = None;
            Task::none()
        } else if Some(id) == self.windows.command_help {
            self.windows.command_help = None;
            Task::none()
        } else if self.windows.properties.as_ref().map(|(w, _)| *w) == Some(id) {
            self.windows.properties = None;
            self.elevation.properties_fs = None;
            Task::none()
        } else if Some(id) == self.windows.options.window {
            self.windows.options.window = None;
            self.windows.options.open_dropdown_count = 0;
            Task::none()
        } else if let Some(previewer) = self.preview.windows.remove(&id) {
            self.preview.elevation_candidates.remove(&id);
            self.preview.elevated_windows.remove(&id);
            previewer.cancel();
            self.preview.gestures.detach_window(id);
            Task::none()
        } else if self.dialog.as_ref().map(|(w, _)| *w) == Some(id) {
            if let Some((_, dialog)) = self.dialog.take()
                && matches!(dialog, Dialog::ElevationConfirm { .. })
            {
                self.elevation.pending = None;
            }
            Task::none()
        } else if self.active_op.as_ref().map(|a| a.window_id) == Some(id) {
            self.cancel_active_op()
        } else if id == self.windows.main {
            iced::exit()
        } else {
            Task::none()
        }
    }

    pub(super) fn open_dialog(&mut self, dialog: Dialog) -> Task<Message> {
        self.menus.open = None;
        if !matches!(dialog, Dialog::ElevationConfirm { .. }) {
            self.elevation.pending = None;
        }
        let selection = match &dialog {
            Dialog::Delete { .. } | Dialog::LockedTabNotice | Dialog::ElevationConfirm { .. } => {
                DialogSelection::None
            }
            Dialog::CreateFromClipboard { filename, .. } => stem_selection(filename, false),
            Dialog::Rename { source, input } | Dialog::CopyToName { source, input } => {
                let is_dir = self
                    .active_panel()
                    .visible_entries()
                    .find(|e| e.path == *source)
                    .is_some_and(|e| e.kind.is_dir_like());
                stem_selection(input, is_dir)
            }
            _ => DialogSelection::All,
        };
        let height = match &dialog {
            Dialog::CreateFromClipboard { .. } => 175.0,
            Dialog::ElevationConfirm { .. } => 230.0,
            _ => 150.0,
        };
        let width = if matches!(dialog, Dialog::ElevationConfirm { .. }) {
            540.0
        } else {
            460.0
        };
        let old_id = self.dialog.take().map(|(id, _)| id);

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(width, height),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        self.dialog = Some((id, dialog));
        self.windows.focused = Some(id);

        let focus_task = open_task.then(move |opened_id| match selection {
            DialogSelection::None => window::gain_focus(opened_id),
            DialogSelection::All => Task::batch([
                window::gain_focus(opened_id),
                operation::focus(Id::new(DIALOG_INPUT_ID)),
                operation::select_all(Id::new(DIALOG_INPUT_ID)),
            ]),
            DialogSelection::Range(start, end) => Task::batch([
                window::gain_focus(opened_id),
                operation::focus(Id::new(DIALOG_INPUT_ID)),
                operation::select_range(Id::new(DIALOG_INPUT_ID), start, end),
            ]),
        });

        if let Some(old_id) = old_id {
            Task::batch([window::close(old_id), focus_task])
        } else {
            focus_task
        }
    }

    pub(super) fn close_dialog(&mut self) -> Task<Message> {
        if let Some((id, dialog)) = self.dialog.take() {
            if matches!(dialog, Dialog::ElevationConfirm { .. }) {
                self.elevation.pending = None;
            }
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            window::close(id)
        } else {
            Task::none()
        }
    }

    pub(super) fn handle_dialog_input_changed(&mut self, value: String) -> Task<Message> {
        if let Some((_, dialog)) = &mut self.dialog {
            match dialog {
                Dialog::CreateDir { input }
                | Dialog::CreateFile { input }
                | Dialog::Rename { input, .. }
                | Dialog::CopyToName { input, .. }
                | Dialog::CreateFromClipboard {
                    filename: input, ..
                } => {
                    *input = value;
                }
                Dialog::Copy { dest, .. } | Dialog::Move { dest, .. } => {
                    *dest = value;
                }
                Dialog::OpenWith { app, .. } => {
                    *app = value;
                }
                Dialog::Delete { .. }
                | Dialog::LockedTabNotice
                | Dialog::ElevationConfirm { .. } => {}
            }
        }
        Task::none()
    }

    pub(super) fn confirm_dialog(&mut self) -> Task<Message> {
        let Some((win_id, dialog)) = self.dialog.take() else {
            return Task::none();
        };
        let close_task = window::close(win_id);

        match dialog {
            Dialog::CreateDir { input } => {
                let name = input.trim().to_string();
                if !name.is_empty() {
                    let side = self.active;
                    let tab_id = self.active_panel().id;
                    let fs = Arc::clone(&self.active_panel().fs);
                    let target = self.active_panel().cwd.join(&name);
                    let create_task = spawn_blocking(move || Message::CreateDirFinished {
                        origin: super::message::FsRef(Arc::clone(&fs)),
                        elevated: false,
                        side,
                        tab_id,
                        name,
                        result: fs.create_dir(&target),
                        target,
                    });
                    return Task::batch([close_task, create_task]);
                }
                close_task
            }
            Dialog::CreateFile { input } => {
                let name = input.trim().to_string();
                if !name.is_empty() {
                    let side = self.active;
                    let tab_id = self.active_panel().id;
                    let fs = Arc::clone(&self.active_panel().fs);
                    let target = self.active_panel().cwd.join(&name);
                    let create_task = spawn_blocking(move || {
                        let result = fs.create_file(&target);
                        Message::CreateFileFinished {
                            origin: super::message::FsRef(fs),
                            elevated: false,
                            side,
                            tab_id,
                            target,
                            name,
                            result,
                        }
                    });
                    return Task::batch([close_task, create_task]);
                }
                close_task
            }
            Dialog::Copy { sources, dest } => {
                let dest_dir = PathBuf::from(dest.trim());
                let op_task = self.start_file_op(FileOpKind::Copy, sources, dest_dir);
                Task::batch([close_task, op_task])
            }
            Dialog::Move { sources, dest } => {
                let dest_dir = PathBuf::from(dest.trim());
                let op_task = self.start_file_op(FileOpKind::Move, sources, dest_dir);
                Task::batch([close_task, op_task])
            }
            Dialog::Rename { source, input } => {
                let new_name = input.trim().to_string();
                if new_name.is_empty() {
                    return close_task;
                }
                if !is_single_name(&new_name) {
                    self.active_panel_mut().error =
                        Some("New name must be a single file or folder name".into());
                    return close_task;
                }
                let dest_path = self.active_panel().cwd.join(&new_name);
                if dest_path == source {
                    return close_task;
                }
                let side = self.active;
                let fs = Arc::clone(&self.active_panel().fs);
                let op_task = self.start_file_op_to(
                    fs,
                    FileOpKind::Move,
                    source,
                    dest_path,
                    Some((side, new_name)),
                );
                Task::batch([close_task, op_task])
            }
            Dialog::CopyToName { source, input } => {
                let new_name = input.trim().to_string();
                if new_name.is_empty() {
                    return close_task;
                }
                if !is_single_name(&new_name) {
                    self.active_panel_mut().error =
                        Some("New name must be a single file or folder name".into());
                    return close_task;
                }
                let dest_path = self.active_panel().cwd.join(&new_name);
                if dest_path == source {
                    self.active_panel_mut().error =
                        Some("Destination name must be different from the source name".into());
                    return close_task;
                }
                let side = self.active;
                let fs = Arc::clone(&self.active_panel().fs);
                let op_task = self.start_file_op_to(
                    fs,
                    FileOpKind::Copy,
                    source,
                    dest_path,
                    Some((side, new_name)),
                );
                Task::batch([close_task, op_task])
            }
            Dialog::CreateFromClipboard { filename, data } => {
                let write_task = self.confirm_create_from_clipboard(filename, data);
                Task::batch([close_task, write_task])
            }
            Dialog::OpenWith { path, app } => {
                let cmd = app.trim().to_string();
                if !cmd.is_empty() {
                    if let Some(local_path) = self.active_panel().fs.local_path(&path) {
                        let launcher = Arc::clone(&self.launcher);
                        let launch_task = spawn_blocking(move || {
                            Message::LaunchFinished(launcher.open_with(&cmd, &local_path))
                        });
                        return Task::batch([close_task, launch_task]);
                    }
                    self.active_panel_mut().error =
                        Some("Opening files on a non-local filesystem is not supported yet".into());
                }
                close_task
            }
            Dialog::Delete { targets } => {
                if targets.is_empty() || self.active_op.is_some() {
                    return close_task;
                }
                let fs = Arc::clone(&self.active_panel().fs);
                let op = start_delete_interactive(Arc::clone(&fs), targets);
                let op_task = self.open_active_op_window(op, Arc::clone(&fs), fs, None, false);
                Task::batch([close_task, op_task])
            }
            Dialog::LockedTabNotice => {
                if self.windows.focused == Some(win_id) {
                    self.windows.focused = Some(self.windows.main);
                }
                close_task
            }
            Dialog::ElevationConfirm { .. } => {
                if self.windows.focused == Some(win_id) {
                    self.windows.focused = Some(self.windows.main);
                }
                let auth_task = if let Some(pending) = self.elevation.pending.take() {
                    self.start_elevation_auth(pending)
                } else {
                    Task::none()
                };
                Task::batch([close_task, auth_task])
            }
        }
    }

    pub(super) fn open_options(&mut self) -> Task<Message> {
        self.menus.open = None;
        self.windows.options.sync_color_inputs(&self.config.color);
        let refresh = self.refresh_config_warnings();
        if let Some(id) = self.windows.options.window {
            self.windows.focused = Some(id);
            Task::batch([window::gain_focus(id), refresh])
        } else {
            let (id, task) = window::open(window::Settings {
                size: crate::ui::options::OPTIONS_WINDOW_SIZE,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.windows.options.window = Some(id);
            self.windows.options.open_dropdown_count = 0;
            self.windows.focused = Some(id);
            Task::batch([task.then(window::gain_focus), refresh])
        }
    }

    pub(super) fn close_options(&mut self) -> Task<Message> {
        self.windows.options.open_dropdown_count = 0;
        if let Some(id) = self.windows.options.window.take() {
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            window::close(id)
        } else {
            Task::none()
        }
    }

    pub(super) fn open_about(&mut self) -> Task<Message> {
        self.menus.open = None;
        if let Some(id) = self.windows.about {
            self.windows.focused = Some(id);
            window::gain_focus(id)
        } else {
            let (id, task) = window::open(window::Settings {
                size: Size::new(400.0, 190.0),
                resizable: false,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.windows.about = Some(id);
            self.windows.focused = Some(id);
            task.then(window::gain_focus)
        }
    }

    pub(super) fn close_about(&mut self) -> Task<Message> {
        if let Some(id) = self.windows.about.take() {
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            window::close(id)
        } else {
            Task::none()
        }
    }

    pub(super) fn open_properties(&mut self, side: Side, entry: FileEntry) -> Task<Message> {
        self.elevation.properties_meta = super::elevation::PropertiesMetaState::from_entry(&entry);
        let tab = self.panel_tabs(side).active_tab();
        let base_fs = Arc::clone(&tab.fs);
        let owner_fs = if tab.has_elevated_read_for(&entry.path)
            && base_fs.local_path(&entry.path).as_deref() == Some(entry.path.as_path())
        {
            self.elevation.manager.active_elevated_fs().unwrap_or_else(|| Arc::clone(&base_fs))
        } else {
            Arc::clone(&base_fs)
        };
        self.elevation.properties_fs = Some(base_fs);
        let owner_path = entry.path.clone();
        let owner_task = spawn_blocking(move || {
            let owner = owner_fs.stat_owner(&owner_path);
            Message::PropertiesOwnerReady {
                path: owner_path,
                owner,
            }
        });
        let sniff_task = if !entry.kind.is_dir_like() && entry.mime_type.is_none() {
            let fs = Arc::clone(&self.panel_tabs(side).active_tab().fs);
            let path = entry.path.clone();
            let raw_name = entry.display_file_name();
            let is_exec = entry.flags.executable;
            spawn_blocking(move || {
                let mime = fs.detect_mime(&path, &raw_name, false, is_exec);
                Message::PropertiesMimeReady { path, mime }
            })
        } else {
            Task::none()
        };

        if let Some((old_id, _)) = self.windows.properties.take() {
            let (id, open_task) = window::open(window::Settings {
                size: Size::new(480.0, 390.0),
                resizable: false,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.windows.properties = Some((id, entry));
            self.windows.focused = Some(id);
            return Task::batch([
                window::close(old_id),
                open_task.then(window::gain_focus),
                sniff_task,
                owner_task,
            ]);
        }
        let (id, open_task) = window::open(window::Settings {
            size: Size::new(480.0, 390.0),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        self.windows.properties = Some((id, entry));
        self.windows.focused = Some(id);
        Task::batch([open_task.then(window::gain_focus), sniff_task, owner_task])
    }

    pub(super) fn close_properties(&mut self) -> Task<Message> {
        if let Some((id, _)) = self.windows.properties.take() {
            self.elevation.properties_fs = None;
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn start_file_op(
        &mut self,
        kind: FileOpKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    ) -> Task<Message> {
        let src_fs = Arc::clone(&self.active_panel().fs);
        let dst_fs = Arc::clone(&self.inactive_panel().fs);
        self.start_file_op_between(src_fs, dst_fs, kind, sources, dest_dir)
    }

    pub(super) fn start_file_op_between(
        &mut self,
        src_fs: Arc<dyn FileSystem>,
        dst_fs: Arc<dyn FileSystem>,
        kind: FileOpKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    ) -> Task<Message> {
        if sources.is_empty() || self.active_op.is_some() {
            return Task::none();
        }

        let op = match kind {
            FileOpKind::Copy => start_copy_interactive(
                Arc::clone(&src_fs),
                Arc::clone(&dst_fs),
                sources,
                dest_dir,
            ),
            FileOpKind::Move => start_move_interactive(
                Arc::clone(&src_fs),
                Arc::clone(&dst_fs),
                sources,
                dest_dir,
            ),
            FileOpKind::Delete => start_delete_interactive(dst_fs.clone(), sources),
        };
        self.open_active_op_window(op, src_fs, dst_fs, None, false)
    }

    fn start_file_op_to(
        &mut self,
        fs: Arc<dyn FileSystem>,
        kind: FileOpKind,
        source: PathBuf,
        dest_path: PathBuf,
        select_on_complete: Option<(Side, String)>,
    ) -> Task<Message> {
        if self.active_op.is_some() {
            return Task::none();
        }

        let op = match kind {
            FileOpKind::Copy => {
                start_copy_to_interactive(Arc::clone(&fs), Arc::clone(&fs), source, dest_path)
            }
            FileOpKind::Move => {
                start_move_to_interactive(Arc::clone(&fs), Arc::clone(&fs), source, dest_path)
            }
            FileOpKind::Delete => start_delete_interactive(Arc::clone(&fs), vec![source]),
        };
        self.open_active_op_window(op, Arc::clone(&fs), fs, select_on_complete, false)
    }

    pub(super) fn open_active_op_window(
        &mut self,
        op: FileOperation,
        src_fs: Arc<dyn FileSystem>,
        dst_fs: Arc<dyn FileSystem>,
        select_on_complete: Option<(Side, String)>,
        clear_cut_on_complete: bool,
    ) -> Task<Message> {
        self.console.clear_output();
        let initial_progress = op.progress();

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(440.0, 160.0),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        self.active_op = Some(ActiveOp {
            window_id: id,
            op,
            progress: initial_progress,
            src_fs,
            dst_fs,
            select_on_complete,
            clear_cut_on_complete,
            conflict_selected: 0,
            preserve_auth_error: false,
        });
        open_task.then(window::gain_focus)
    }

    pub(super) fn handle_poll_active_op(&mut self) -> Task<Message> {
        let Some(active) = self.active_op.as_ref() else {
            return Task::none();
        };
        let old_id = active.window_id;
        let op_clone = active.op.clone();
        let src_fs = Arc::clone(&active.src_fs);
        let dst_fs = Arc::clone(&active.dst_fs);
        let select_on_complete = active.select_on_complete.clone();
        let clear_cut_on_complete = active.clear_cut_on_complete;
        let had_conflict = active.progress.conflict.is_some();
        let had_perm_prompt = active.progress.permission_prompt.is_some();
        let preserve_auth_error = active.preserve_auth_error;
        let prog = active.op.progress();
        if prog.is_finished() {
            self.elevation.invalidate_op(op_clone.id());
            self.active_op = None;
            let preserve_notice = preserve_auth_error || matches!(
                prog.state,
                FileOpState::Failed(_)
                    | FileOpState::CompletedWithRetainedSources(_)
                    | FileOpState::PublicationUnknown { .. }
                    | FileOpState::CancelledWithPublishedItems { .. }
            );
            let mut clear_task = Task::none();
            let select_after = match prog.state {
                FileOpState::Completed => {
                    self.active_panel_mut().select_none();
                    if clear_cut_on_complete {
                        self.clipboard.clear_cut();
                        self.clipboard.internal = None;
                        let platform = Arc::clone(&self.clipboard.platform);
                        clear_task = spawn_blocking(move || Message::ClipboardWriteFinished {
                            error: platform.clear().err(),
                        });
                    }
                    select_on_complete
                }
                FileOpState::CompletedWithRetainedSources(sources) => {
                    let paths = sources.iter()
                        .map(|source| format!("'{}'", source.display()))
                        .collect::<Vec<_>>().join(", ");
                    self.active_panel_mut().error = Some(format!(
                        "Move finished with skipped items. Sources retained: {paths}"
                    ));
                    None
                }
                FileOpState::PublicationUnknown {
                    destination,
                    detail,
                } => {
                    self.active_panel_mut().error = Some(format!(
                        "Could not confirm publication of '{}'. Check the destination before retrying. {detail}",
                        destination.display()
                    ));
                    None
                }
                FileOpState::Failed(err) => {
                    self.active_panel_mut().error = Some(err);
                    None
                }
                FileOpState::CancelledWithPublishedItems { retained_sources } => {
                    let mut notice =
                        format!("Cancelled after publishing {} item(s).", prog.files_done);
                    if !retained_sources.is_empty() {
                        let paths = retained_sources
                            .iter()
                            .map(|source| format!("'{}'", source.display()))
                            .collect::<Vec<_>>()
                            .join(", ");
                        notice.push_str(&format!(" Move sources retained in {paths}."));
                    }
                    self.active_panel_mut().error = Some(notice);
                    None
                }
                FileOpState::Cancelled | FileOpState::Running => None,
            };
            let reload_task = self.reload_all_tabs(preserve_notice, select_after);
            return Task::batch([window::close(old_id), reload_task, clear_task]);
        }

        let mut tasks = Vec::new();
        if prog.conflict.is_some() && !had_conflict {
            if let Some(conflict) = prog.conflict.clone() {
                let mut resolver = self.appearance.icons.resolver();
                let icon_src_fs = Arc::clone(&src_fs);
                let icon_dst_fs = Arc::clone(&dst_fs);
                let icon_task = spawn_blocking(move || {
                    let resolve_entry = |entry: &FileEntry, fs: &dyn FileSystem| {
                        if entry.kind.is_dir_like() {
                            return None;
                        }
                        if entry.mime_type.is_some() {
                            return entry.mime_type.clone();
                        }
                        let raw_name = entry.display_file_name();
                        let is_exec = entry.flags.executable;
                        fs.detect_mime(&entry.path, &raw_name, false, is_exec)
                    };
                    let src_mime = resolve_entry(&conflict.src, icon_src_fs.as_ref());
                    let dst_mime = resolve_entry(&conflict.dst, icon_dst_fs.as_ref());

                    let mut icons = resolver.resolve_platform_entries(
                        std::slice::from_ref(&conflict.src),
                        icon_src_fs.as_ref(),
                    );
                    let dst_icons = resolver.resolve_platform_entries(
                        std::slice::from_ref(&conflict.dst),
                        icon_dst_fs.as_ref(),
                    );
                    icons.mime_icons.extend(dst_icons.mime_icons);
                    icons.path_icons.extend(dst_icons.path_icons);
                    icons.icon_names.extend(dst_icons.icon_names);

                    let mimes: Vec<String> = src_mime
                        .iter()
                        .chain(dst_mime.iter())
                        .cloned()
                        .collect();
                    let mime_icons = resolver.resolve_mimes(&mimes);
                    icons.mime_icons.extend(mime_icons.mime_icons);
                    icons.path_icons.extend(mime_icons.path_icons);
                    icons.icon_names.extend(mime_icons.icon_names);

                    Message::ConflictIconsReady {
                        src_path: conflict.src.path,
                        src_mime,
                        dst_path: conflict.dst.path,
                        dst_mime,
                        icons,
                    }
                });
                tasks.push(icon_task);
            }
            let (new_id, open_task) = window::open(window::Settings {
                size: Size::new(620.0, 290.0),
                resizable: false,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.active_op = Some(ActiveOp {
                window_id: new_id,
                op: op_clone,
                progress: prog,
                src_fs,
                dst_fs,
                select_on_complete,
                clear_cut_on_complete,
                conflict_selected: 0,
                preserve_auth_error,
            });
            tasks.push(window::close(old_id));
            tasks.push(open_task.then(window::gain_focus));
        } else if prog.permission_prompt.is_some() && !had_perm_prompt {
            let (new_id, open_task) = window::open(window::Settings {
                size: Size::new(620.0, 260.0),
                resizable: false,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.active_op = Some(ActiveOp {
                window_id: new_id,
                op: op_clone,
                progress: prog,
                src_fs,
                dst_fs,
                select_on_complete,
                clear_cut_on_complete,
                conflict_selected: 0,
                preserve_auth_error,
            });
            tasks.push(window::close(old_id));
            tasks.push(open_task.then(window::gain_focus));
        } else if (prog.permission_prompt.is_none() && had_perm_prompt)
            || (prog.conflict.is_none() && had_conflict)
        {
            let (new_id, open_task) = window::open(window::Settings {
                size: Size::new(440.0, 160.0),
                resizable: false,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.active_op = Some(ActiveOp {
                window_id: new_id,
                op: op_clone,
                progress: prog,
                src_fs,
                dst_fs,
                select_on_complete,
                clear_cut_on_complete,
                conflict_selected: 0,
                preserve_auth_error,
            });
            tasks.push(window::close(old_id));
            tasks.push(open_task.then(window::gain_focus));
        } else if let Some(active) = &mut self.active_op {
            active.progress = prog;
        }
        Task::batch(tasks)
    }

    pub(super) fn handle_resolve_conflict(
        &mut self,
        resolution: ConflictResolution,
    ) -> Task<Message> {
        let Some(mut active) = self.active_op.take() else {
            return Task::none();
        };
        let old_id = active.window_id;
        active.op.resolve_conflict(resolution);
        active.progress.conflict = None;
        let (new_id, open_task) = window::open(window::Settings {
            size: Size::new(440.0, 160.0),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        active.window_id = new_id;
        active.conflict_selected = 0;
        self.active_op = Some(active);
        Task::batch([window::close(old_id), open_task.then(window::gain_focus)])
    }

    pub(super) fn cycle_conflict_selection(&mut self, forward: bool) {
        if let Some(active) = &mut self.active_op
            && active.progress.conflict.is_some()
        {
            let len = CONFLICT_OPTIONS.len();
            active.conflict_selected = if forward {
                (active.conflict_selected + 1) % len
            } else {
                (active.conflict_selected + len - 1) % len
            };
        }
    }

    pub(super) fn move_conflict_selection_vertical(&mut self, down: bool) {
        if let Some(active) = &mut self.active_op
            && active.progress.conflict.is_some()
        {
            active.conflict_selected = if down {
                match active.conflict_selected {
                    0 => 4,
                    1 => 5,
                    2 | 3 => 6,
                    4 => 0,
                    5 => 1,
                    _ => 3,
                }
            } else {
                match active.conflict_selected {
                    4 => 0,
                    5 => 1,
                    6 => 3,
                    0 => 4,
                    1 => 5,
                    _ => 6,
                }
            };
        }
    }

    pub fn selected_conflict_resolution(&self) -> Option<ConflictResolution> {
        self.active_op
            .as_ref()
            .filter(|a| a.progress.conflict.is_some())
            .map(|a| CONFLICT_OPTIONS[a.conflict_selected])
    }

    pub(super) fn reopen_progress_window_after_prompt(&mut self) -> Task<Message> {
        let Some(mut active) = self.active_op.take() else {
            return Task::none();
        };
        let old_id = active.window_id;
        let (new_id, open_task) = window::open(window::Settings {
            size: Size::new(440.0, 160.0),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        active.window_id = new_id;
        self.active_op = Some(active);
        Task::batch([window::close(old_id), open_task.then(window::gain_focus)])
    }

    pub(super) fn handle_resolve_permission_skip(&mut self) -> Task<Message> {
        if let Some(active) = &mut self.active_op {
            let op_id = active.op.id();
            if let Some(prompt) = active.progress.permission_prompt.take() {
                self.elevation.invalidate_prompt(op_id, prompt.id);
                active
                    .op
                    .resolve_permission_for(prompt.id, PermissionResolution::Skip);
            }
        }
        self.reopen_progress_window_after_prompt()
    }

    pub(super) fn handle_resolve_permission_cancel(&mut self) -> Task<Message> {
        if let Some(active) = &mut self.active_op {
            let op_id = active.op.id();
            self.elevation.invalidate_op(op_id);
            if let Some(prompt) = active.progress.permission_prompt.take() {
                active
                    .op
                    .resolve_permission_for(prompt.id, PermissionResolution::Cancel);
            } else {
                active.op.cancel();
            }
        }
        self.reopen_progress_window_after_prompt()
    }

    pub(super) fn cancel_active_op(&mut self) -> Task<Message> {
        if let Some(active) = &mut self.active_op {
            self.elevation.invalidate_op(active.op.id());
            active.progress.conflict = None;
            active.progress.permission_prompt = None;
            active.op.cancel();
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_selection_excludes_extension_only_for_files_with_ext() {
        assert_eq!(stem_selection("notes.txt", false), DialogSelection::Range(0, 5));
        assert_eq!(
            stem_selection("archive.tar.gz", false),
            DialogSelection::Range(0, 11)
        );
        assert_eq!(stem_selection("README", false), DialogSelection::All);
        assert_eq!(stem_selection(".bashrc", false), DialogSelection::All);
        assert_eq!(stem_selection("my.folder", true), DialogSelection::All);
        assert_eq!(stem_selection("café.txt", false), DialogSelection::Range(0, 4));
    }
}
