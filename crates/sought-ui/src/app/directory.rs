use super::Sought;
use super::message::{LoadMode, Message, Side};
use super::panel::LoadedDirectory;
use super::tasks::worker_task;
use iced::Task;
use sought_fs::{
    DirectoryCursor, FileEntry, FileSystem, ListingFields, LookupError, LookupErrorKind,
    RequestContext, RequestIntent, ResourceLimits, SortSpec, WorkerLane, compare_entries,
};
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PAGE_LIMIT: NonZeroUsize = NonZeroUsize::new(512).unwrap();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingStatus {
    Complete,
    Partial,
    Stale,
    Incomplete,
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct DirectoryUpdate {
    pub sequence: u64,
    pub sort: SortSpec,
    pub listing: Option<LoadedDirectory>,
    pub end: Option<Result<(), LookupError>>,
}

#[derive(Debug, Clone, Copy)]
pub struct DirectorySort {
    side: Side,
    tab_id: u64,
    generation: u64,
    revision: u64,
    sort: SortSpec,
}

pub(super) struct DirectoryLoad {
    input: Arc<DirectoryInput>,
    mode: LoadMode,
    keep_snapshot: bool,
    applied: bool,
    sequence: u64,
    handle: Option<iced::task::Handle>,
}

impl DirectoryLoad {
    pub(super) fn path(&self) -> &std::path::Path {
        &self.input.path
    }

    pub(super) fn fs(&self) -> &Arc<dyn FileSystem> {
        &self.input.fs
    }
}

impl Drop for DirectoryLoad {
    fn drop(&mut self) {
        self.input.context.cancel();
        // The abort-on-drop handle also removes queued work and drops undelivered output.
    }
}

struct DirectoryInput {
    fs: Arc<dyn FileSystem>,
    path: PathBuf,
    context: RequestContext,
    lane: WorkerLane,
    pages: Mutex<DirectoryPages>,
}

#[derive(Default)]
struct DirectoryPages {
    cursor: Option<Box<dyn DirectoryCursor>>,
    rows: Vec<Arc<FileEntry>>,
    paths: HashSet<PathBuf>,
    sort: SortSpec,
    end: Option<Result<(), LookupError>>,
}

impl DirectoryInput {
    fn page(&self, sequence: u64, sort: SortSpec, read: bool) -> DirectoryUpdate {
        if let Err(error) = self.context.check_cancelled() {
            return DirectoryUpdate {
                sequence,
                sort,
                listing: None,
                end: Some(Err(error)),
            };
        }
        let mut pages = self.pages.lock().unwrap();
        let mut new_rows = Vec::new();
        if read && pages.end.is_none() {
            if pages.cursor.is_none() {
                match self
                    .fs
                    .open_directory(&self.path, ListingFields::Panel, &self.context)
                {
                    Ok(cursor) => pages.cursor = Some(cursor),
                    Err(error) => pages.end = Some(Err(error)),
                }
            }
            if let Some(cursor) = &mut pages.cursor {
                let batch = cursor.next_batch(PAGE_LIMIT, &self.context);
                if batch.entries.len() > PAGE_LIMIT.get() {
                    pages.end = Some(Err(LookupError::new(
                        LookupErrorKind::Other,
                        "Filesystem returned an oversized directory batch.",
                    )));
                } else {
                    pages.end = batch.end;
                    new_rows = batch
                        .entries
                        .into_iter()
                        .filter(|entry| pages.paths.insert(entry.path.clone()))
                        .map(Arc::new)
                        .collect();
                }
            }
        }
        if pages.end.is_some() {
            pages.cursor = None;
        }
        let denied = pages.end.as_ref().is_some_and(|end| {
            matches!(
                end,
                Err(error) if matches!(
                    error.kind,
                    LookupErrorKind::PermissionDenied | LookupErrorKind::AuthenticationRequired
                )
            )
        });
        if !denied && let Err(error) = self.context.check_cancelled() {
            return DirectoryUpdate {
                sequence,
                sort,
                listing: None,
                end: Some(Err(error)),
            };
        }

        // Sorting a new page then merging keeps the comparison work linear in
        // the accumulated rows. Metadata is shared, including across snapshots.
        if pages.sort != sort {
            pages.rows.append(&mut new_rows);
            pages.rows.sort_by(|a, b| compare_entries(a, b, sort));
            pages.sort = sort;
        } else if !new_rows.is_empty() {
            new_rows.sort_by(|a, b| compare_entries(a, b, sort));
            let previous = std::mem::take(&mut pages.rows);
            let mut merged = Vec::with_capacity(previous.len() + new_rows.len());
            let mut old = previous.into_iter().peekable();
            for entry in new_rows {
                while old
                    .peek()
                    .is_some_and(|prior| !compare_entries(prior, &entry, sort).is_gt())
                {
                    merged.push(old.next().unwrap());
                }
                merged.push(entry);
            }
            merged.extend(old);
            pages.rows = merged;
        }
        let listing = (!pages.rows.is_empty() || matches!(pages.end, Some(Ok(()))))
            .then(|| LoadedDirectory::new(pages.rows.clone()));
        DirectoryUpdate {
            sequence,
            sort,
            listing,
            end: pages.end.clone(),
        }
    }
}

impl Sought {
    pub(super) fn sort_directory(&mut self, side: Side, key: sought_fs::SortKey) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let tab = self.panel_tabs_mut(side).active_tab_mut();
        tab.change_sort(key);
        let Some(mut rows) = tab.entries_for_sort(PAGE_LIMIT.get()) else {
            tab.resort_entries(case_mode);
            return tab.scroll_cursor_into_view(fallback_h);
        };
        let request = DirectorySort {
            side,
            tab_id: tab.id,
            generation: tab.generation,
            revision: tab.listing_revision,
            sort: tab.sort,
        };
        worker_task(
            WorkerLane::Interactive,
            move || {
                rows.sort_by(|a, b| compare_entries(a, b, request.sort));
                Message::DirectorySorted(request, Ok(LoadedDirectory::new(rows)))
            },
            move |error| Message::DirectorySorted(request, Err(error)),
        )
    }

    pub(super) fn apply_directory_sort(
        &mut self,
        request: DirectorySort,
        result: Result<LoadedDirectory, sought_fs::WorkerError>,
    ) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let active = self.panel_tabs(request.side).active_tab().id == request.tab_id;
        let Some(tab) = self
            .panel_tabs_mut(request.side)
            .find_tab_mut(request.tab_id)
        else {
            return Task::none();
        };
        if tab.generation != request.generation
            || tab.listing_revision != request.revision
            || tab.sort != request.sort
        {
            return Task::none();
        }
        let Ok(listing) = result else {
            tab.error = result.err().map(|error| error.to_string());
            return Task::none();
        };
        let anchor = tab.scroll_anchor();
        let stale = tab.stale;
        let target = tab.cwd.clone();
        tab.apply_loaded(
            target,
            listing,
            LoadMode::Reload {
                select_name: None,
                scroll_into_view: false,
                preserve_error: true,
            },
            case_mode,
            false,
        );
        tab.stale = stale;
        if active {
            tab.restore_scroll_anchor(anchor, fallback_h)
        } else {
            Task::none()
        }
    }

    pub(super) fn start_load_tab(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
    ) -> Task<Message> {
        self.start_load_tab_on(side, tab_id, target, mode, None)
    }

    pub(super) fn start_load_tab_on(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
        provider: Option<Arc<dyn FileSystem>>,
    ) -> Task<Message> {
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        let generation = tab.begin_load();
        let fs = provider.unwrap_or_else(|| Arc::clone(&tab.fs));
        let lane = if fs.local_path(&target).is_some() {
            WorkerLane::Interactive
        } else {
            WorkerLane::SlowIo
        };
        let intent = if matches!(mode, LoadMode::Reload { .. }) {
            RequestIntent::Background
        } else {
            RequestIntent::Interactive
        };
        tab.directory_load = Some(DirectoryLoad {
            keep_snapshot: matches!(mode, LoadMode::Reload { .. }) && tab.has_listed_rows(),
            mode,
            applied: false,
            sequence: 0,
            input: Arc::new(DirectoryInput {
                fs,
                path: target,
                context: RequestContext::new(intent, ResourceLimits::default()),
                lane,
                pages: Mutex::default(),
            }),
            handle: None,
        });
        self.request_directory_page(side, tab_id, generation, true)
    }

    fn request_directory_page(
        &mut self,
        side: Side,
        tab_id: u64,
        generation: u64,
        read: bool,
    ) -> Task<Message> {
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        let sort = tab.sort;
        let load = tab.directory_load.as_mut().unwrap();
        load.sequence = load.sequence.wrapping_add(1);
        let sequence = load.sequence;
        let input = Arc::clone(&load.input);
        let (task, handle) = worker_task(
            input.lane,
            move || Message::DirectoryPage {
                side,
                tab_id,
                generation,
                update: input.page(sequence, sort, read),
            },
            move |error| Message::DirectoryPage {
                side,
                tab_id,
                generation,
                update: DirectoryUpdate {
                    sequence,
                    sort,
                    listing: None,
                    end: Some(Err(LookupError::new(
                        LookupErrorKind::Other,
                        error.to_string(),
                    ))),
                },
            },
        )
        .abortable();
        load.handle = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn cancel_active_directory(&mut self) {
        let tab = self.active_panel_mut();
        tab.cancel_directory_load();
        if tab.listing_status == ListingStatus::Partial {
            tab.listing_status = ListingStatus::Incomplete;
        }
    }

    pub(super) fn handle_directory_page(
        &mut self,
        side: Side,
        tab_id: u64,
        generation: u64,
        update: DirectoryUpdate,
    ) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let active = self.panel_tabs(side).active_tab().id == tab_id;
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        if tab.generation != generation {
            return Task::none();
        }
        let Some(mut load) = tab.directory_load.take() else {
            return Task::none();
        };
        if update.sequence != load.sequence {
            tab.directory_load = Some(load);
            return Task::none();
        }
        let target = load.input.path.clone();
        let authorized_source =
            Arc::ptr_eq(&tab.fs, &load.input.fs) || tab.has_unavailable_location();
        if !authorized_source {
            tab.loading = false;
            return Task::none();
        }
        if update.listing.is_some() && update.sort != tab.sort {
            tab.directory_load = Some(load);
            return self.request_directory_page(side, tab_id, generation, false);
        }

        let finished = update.end.is_some();
        let complete = matches!(update.end, Some(Ok(())));
        let failure = update.end.and_then(Result::err);
        let inaccessible = failure.as_ref().is_some_and(|error| {
            matches!(
                error.kind,
                LookupErrorKind::PermissionDenied | LookupErrorKind::AuthenticationRequired
            )
        });
        let mut tasks = Vec::new();
        let mut session_dirty = false;
        let mut publish = false;
        if inaccessible && target == tab.cwd {
            tab.clear_protected_listing();
            tab.listing_status = ListingStatus::Unavailable;
            publish = true;
        } else if !inaccessible
            && (!load.keep_snapshot || finished)
            && let Some(entries) = update.listing
        {
            let mode = if load.applied {
                LoadMode::Reload {
                    select_name: None,
                    scroll_into_view: false,
                    preserve_error: true,
                }
            } else {
                load.mode.clone()
            };
            let leaving_unavailable = tab.has_unavailable_location();
            session_dirty = !load.applied
                && (leaving_unavailable
                    || match &mode {
                        LoadMode::Navigate | LoadMode::GoUp { .. } => tab.cwd != target,
                        LoadMode::History { index } => {
                            tab.cwd != target || tab.history.index != *index
                        }
                        LoadMode::Reload { .. } => false,
                    });
            if leaving_unavailable {
                tab.fs = Arc::clone(&load.input.fs);
            }
            let anchor = tab.scroll_anchor();
            let scroll_kind = match &mode {
                LoadMode::Navigate | LoadMode::History { .. } => 1,
                LoadMode::GoUp { .. }
                | LoadMode::Reload {
                    scroll_into_view: true,
                    ..
                } => 2,
                LoadMode::Reload { .. } => 0,
            };
            let pending_selection = match &load.mode {
                LoadMode::GoUp { select_name } => select_name.as_ref(),
                _ => None,
            };
            tab.apply_loaded(target.clone(), entries, mode, case_mode, complete);
            let selected = pending_selection.is_some_and(|name| tab.select_by_name(name));
            if selected && let LoadMode::GoUp { select_name } = &mut load.mode {
                *select_name = None;
            }
            tab.listing_status = if complete {
                ListingStatus::Complete
            } else if finished {
                ListingStatus::Incomplete
            } else {
                ListingStatus::Partial
            };
            if active {
                tasks.push(match scroll_kind {
                    1 => tab.scroll_to_top(),
                    2 => tab.scroll_cursor_into_view(fallback_h),
                    _ if selected => tab.scroll_cursor_into_view(fallback_h),
                    _ => tab.restore_scroll_anchor(anchor, fallback_h),
                });
            }
            load.applied = true;
            publish = true;
        }

        tab.loading = !finished;
        if let Some(error) = failure {
            if target == tab.cwd && !inaccessible {
                tab.listing_status = if error.kind == LookupErrorKind::Offline
                    || (!publish && !load.applied && tab.has_listed_rows())
                {
                    ListingStatus::Stale
                } else {
                    ListingStatus::Incomplete
                };
            }
            tab.error = Some(error.to_string());
        }
        if !finished {
            tab.directory_load = Some(load);
            tasks.push(self.request_directory_page(side, tab_id, generation, true));
        }
        if session_dirty {
            tasks.push(self.persist_session());
        }
        if active && publish {
            self.suppress_hover_cursor();
            if session_dirty || finished {
                self.sync_watches();
            }
            if complete
                && self
                    .panel_tabs(side)
                    .active_tab()
                    .fs
                    .local_path(&target)
                    .is_some()
            {
                self.drives.record_visited(side, &target, true);
            }
            if side == self.active && self.preview.is_quick_view_active() {
                tasks.push(self.sync_quick_view());
            }
        }
        Task::batch(tasks)
    }
}
