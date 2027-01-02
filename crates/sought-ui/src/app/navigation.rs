use super::message::{LoadMode, Message, Side};
use super::tasks::{spawn_blocking, worker_task};
use super::{Dialog, Sought};
use iced::Task;
use sought_config::{NativePath, SavedLayer, SavedLocation, SavedPath, SavedRoot};
use sought_fs::mounts::{
    AccessScope, LayerSpec, Location, MountError, MountErrorKind, ProbeBudget,
};
use sought_fs::{EntryId, FileSystem, RequestContext, RequestIntent, ResourceLimits, WorkerLane};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct TabNavigation {
    pub(crate) current: Option<MountedLocation>,
    pub(super) previous: Option<SavedLocation>,
    pub(super) pending: Option<PendingNavigation>,
}

impl TabNavigation {
    pub(super) fn duplicate(&self) -> Self {
        Self {
            current: self.current.clone(),
            previous: self.previous.clone(),
            pending: None,
        }
    }
}

pub(super) struct PendingNavigation {
    context: RequestContext,
    _task: iced::task::Handle,
    console: Option<String>,
}

impl Drop for PendingNavigation {
    fn drop(&mut self) {
        self.context.cancel();
    }
}

#[derive(Clone)]
pub(crate) struct MountedLocation {
    pub(crate) live: Location,
    pub(super) saved: SavedLocation,
}

impl MountedLocation {
    pub(super) fn is_layer_root(&self) -> bool {
        matches!(&self.saved, SavedLocation::Mounted { layers, path, .. }
            if !layers.is_empty() && path.components.is_empty())
    }

    pub(crate) fn breadcrumbs(&self) -> Vec<(String, SavedLocation)> {
        let SavedLocation::Mounted { root, layers, .. } = &self.saved else {
            return Vec::new();
        };
        let label = match root {
            SavedRoot::Local { path } => path
                .to_path()
                .map_or_else(|| "Local".into(), |path| path.display().to_string()),
            SavedRoot::Remote { connection_id, .. } => connection_id.clone(),
            SavedRoot::Device { device_id, .. } => device_id.clone(),
        };
        let mut crumbs = vec![(
            label,
            SavedLocation::Mounted {
                root: root.clone(),
                layers: Vec::new(),
                path: SavedPath::default(),
            },
        )];
        for (index, layer) in layers.iter().enumerate() {
            let label = layer.source.components.last().map_or_else(
                || layer.provider.clone(),
                |name| String::from_utf8_lossy(name).into_owned(),
            );
            crumbs.push((
                label,
                SavedLocation::Mounted {
                    root: root.clone(),
                    layers: layers[..=index].to_vec(),
                    path: SavedPath::default(),
                },
            ));
        }
        crumbs
    }

    pub(super) fn at(&self, path: &Path) -> Result<Self, MountError> {
        let mut next = self.clone();
        let SavedLocation::Mounted { path: relative, .. } = &mut next.saved else {
            unreachable!("live mounted location requires a mounted locator");
        };
        relative.components = self.live.mount.relative_components(path)?;
        next.live.path = path.to_owned();
        Ok(next)
    }
}

#[derive(Clone)]
pub struct ResolvedNavigation {
    pub(super) fs: Arc<dyn FileSystem>,
    pub(super) path: PathBuf,
    pub(super) mounted: Option<MountedLocation>,
    pub(super) selection: Option<PathBuf>,
}

#[derive(Clone)]
pub enum NavigationOutcome {
    Directory(ResolvedNavigation),
    Launch(PathBuf),
    Failed(String),
}

impl fmt::Debug for NavigationOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Directory(location) => formatter
                .debug_tuple("Directory")
                .field(&location.path)
                .finish(),
            Self::Launch(path) => formatter.debug_tuple("Launch").field(path).finish(),
            Self::Failed(error) => formatter.debug_tuple("Failed").field(error).finish(),
        }
    }
}

pub(super) type ReturnSelection = (Vec<u8>, Option<Vec<u8>>);

pub(super) fn resolve_saved(
    registry: &sought_fs::mounts::MountRegistry,
    saved: SavedLocation,
    local_fs: Arc<dyn FileSystem>,
    selection: Option<ReturnSelection>,
    context: &RequestContext,
) -> Result<ResolvedNavigation, MountError> {
    if let Some(path) = saved.local_path() {
        return Ok(ResolvedNavigation {
            fs: local_fs,
            path,
            mounted: None,
            selection: None,
        });
    }
    let live = saved.resolve_live(registry, "", context)?;
    let selection = selection.and_then(|(name, id)| {
        let path = live.mount.resolve_path(&live.path, &[name]).ok()?;
        if let Some(id) = id {
            let entry = Location {
                mount: live.mount.clone(),
                path: path.clone(),
            }
            .entry_ref(context)
            .ok()?;
            if entry.id() != &EntryId(id.into()) {
                return None;
            }
        }
        Some(path)
    });
    let mounted = match &saved {
        SavedLocation::Mounted {
            root: SavedRoot::Local { .. },
            layers,
            ..
        } if layers.is_empty() => None,
        _ => Some(MountedLocation {
            live: live.clone(),
            saved,
        }),
    };
    Ok(ResolvedNavigation {
        fs: live.mount.filesystem(context)?.clone(),
        path: live.path,
        mounted,
        selection,
    })
}

pub(super) fn pop_saved_layer(saved: &mut SavedLocation) -> Option<ReturnSelection> {
    let SavedLocation::Mounted { layers, path, .. } = saved else {
        return None;
    };
    if !path.components.is_empty() {
        return None;
    }
    let layer = layers.pop()?;
    *path = layer.source;
    Some((path.components.pop()?, layer.entry_id))
}

impl Sought {
    pub(super) fn start_saved_navigation(
        &mut self,
        side: Side,
        saved: SavedLocation,
        mode: LoadMode,
    ) -> Task<Message> {
        self.start_saved_with_selection(side, saved, mode, None)
    }

    fn start_saved_with_selection(
        &mut self,
        side: Side,
        saved: SavedLocation,
        mode: LoadMode,
        selection: Option<ReturnSelection>,
    ) -> Task<Message> {
        let tab = self.panel_tabs(side).active_tab();
        if self.config.file_browsing.prevent_locked_tab_navigation
            && tab.locked
            && tab.saved_location() != saved
        {
            return self.open_dialog(Dialog::LockedTabNotice);
        }
        let registry = self.mounts.clone();
        let local = self.panel_tabs(side).local_fs();
        if let Some(path) = saved.local_path()
            && tab.navigation.current.is_none()
        {
            return self.start_load_local_active(side, path, mode);
        }
        self.resolve_navigation(side, mode, None, move |context| {
            resolve_saved(&registry, saved, local, selection, context)
                .map(NavigationOutcome::Directory)
        })
    }

    pub(super) fn resolve_navigation(
        &mut self,
        side: Side,
        mode: LoadMode,
        console: Option<String>,
        work: impl FnOnce(&RequestContext) -> Result<NavigationOutcome, MountError> + Send + 'static,
    ) -> Task<Message> {
        let tab = self.panel_tabs_mut(side).active_tab_mut();
        let generation = tab.begin_load();
        let tab_id = tab.id;
        let context = RequestContext::new(RequestIntent::Interactive, ResourceLimits::default());
        let background = context.clone();
        let failed_mode = mode.clone();
        let (task, handle) = worker_task(
            WorkerLane::SlowIo,
            move || Message::NavigationResolved {
                side,
                tab_id,
                generation,
                mode,
                outcome: work(&background)
                    .unwrap_or_else(|error| NavigationOutcome::Failed(error.to_string())),
            },
            move |error| Message::NavigationResolved {
                side,
                tab_id,
                generation,
                mode: failed_mode,
                outcome: NavigationOutcome::Failed(error.to_string()),
            },
        )
        .abortable();
        tab.navigation.pending = Some(PendingNavigation {
            context,
            _task: handle.abort_on_drop(),
            console,
        });
        task
    }

    pub(super) fn handle_navigation_resolved(
        &mut self,
        side: Side,
        tab_id: u64,
        generation: u64,
        mode: LoadMode,
        outcome: NavigationOutcome,
    ) -> Task<Message> {
        let active = self.panel_tabs(side).active_tab().id == tab_id;
        let prevent_locked_navigation = self.config.file_browsing.prevent_locked_tab_navigation;
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        if generation != tab.generation {
            return Task::none();
        }
        let Some(mut pending) = tab.navigation.pending.take() else {
            return Task::none();
        };
        let console = pending.console.take();
        tab.loading = false;
        match outcome {
            NavigationOutcome::Directory(target) => {
                let different = target.path != tab.cwd || !Arc::ptr_eq(&target.fs, &tab.fs);
                if prevent_locked_navigation
                    && tab.locked
                    && different
                    && !tab.has_unavailable_location()
                {
                    if active {
                        return self.open_dialog(Dialog::LockedTabNotice);
                    }
                    return Task::none();
                }
                if active && console.is_some() {
                    self.console.clear_output();
                }
                self.start_resolved_directory(side, tab_id, target, mode)
            }
            NavigationOutcome::Launch(path) if active => {
                let launcher = self.launcher.clone();
                spawn_blocking(move || Message::LaunchFinished(launcher.view_file(&path)))
            }
            NavigationOutcome::Launch(_) => Task::none(),
            NavigationOutcome::Failed(error) => {
                if let Some(raw) = console.filter(|_| active) {
                    self.console
                        .set_output(sought_console::ConsoleOutput::err(raw, error));
                } else {
                    tab.error = Some(error);
                }
                Task::none()
            }
        }
    }

    pub(super) fn open_entry_layer(&mut self, path: PathBuf, explicit: bool) -> Task<Message> {
        let side = self.active;
        let tab = self.active_panel();
        if explicit && tab.locked && self.config.file_browsing.prevent_locked_tab_navigation {
            return self.open_dialog(Dialog::LockedTabNotice);
        }

        if !self.mounts.has_providers() {
            if explicit {
                self.active_panel_mut().error = Some("No archive provider is registered".into());
                return Task::none();
            }
            return self.launch_entry_locally(&path);
        }
        let mounted = tab.navigation.current.clone();
        let cwd = tab.cwd.clone();
        let fs = tab.fs.clone();
        let registry = self.mounts.clone();
        self.resolve_navigation(side, LoadMode::Navigate, None, move |context| {
            let (location, root, mut layers, source) = if let Some(mounted) = mounted {
                let SavedLocation::Mounted { root, layers, .. } = mounted.saved else {
                    unreachable!()
                };
                let source = mounted.live.mount.relative_components(&path)?;
                (
                    Location {
                        mount: mounted.live.mount,
                        path: path.clone(),
                    },
                    root,
                    layers,
                    source,
                )
            } else {
                let source = path
                    .file_name()
                    .map(|name| vec![name.as_encoded_bytes().to_vec()])
                    .ok_or_else(|| {
                        MountError::new(MountErrorKind::InvalidPath, "Invalid archive name")
                    })?;
                if fs.local_path(&path).is_none() {
                    return Err(MountError::new(
                        MountErrorKind::InvalidPath,
                        "Archive source has no mounted location",
                    ));
                }
                (
                    registry.local(path.clone()),
                    SavedRoot::Local {
                        path: NativePath::from_path(&cwd),
                    },
                    Vec::new(),
                    source,
                )
            };
            let ordinary_open = || {
                fs.local_path(&path)
                    .map(NavigationOutcome::Launch)
                    .unwrap_or_else(|| {
                        NavigationOutcome::Failed(
                            "Opening files on a non-local filesystem is not supported yet".into(),
                        )
                    })
            };
            let entry = match location.entry_ref(context) {
                Ok(entry) => entry,
                Err(error) if !explicit && error.kind == MountErrorKind::UntrackableSource => {
                    return Ok(ordinary_open());
                }
                Err(error) => return Err(error),
            };
            let access = AccessScope::default();
            let budget = ProbeBudget::default();
            let provider = match registry.identify_layer(&entry, &access, budget, context) {
                Ok(provider) => provider,
                Err(error) if !explicit && error.kind == MountErrorKind::NoMatch => {
                    return Ok(ordinary_open());
                }
                Err(error) => return Err(error),
            };
            if !explicit && !registry.opens_by_default(&provider) {
                return Ok(ordinary_open());
            }
            let mount = registry.open_layer(
                &entry,
                &[LayerSpec {
                    provider: provider.clone(),
                    options: Vec::new(),
                }],
                &access,
                budget,
                context,
            )?;
            layers.push(SavedLayer {
                provider,
                transforms: Vec::new(),
                source: SavedPath { components: source },
                entry_id: Some(entry.id().0.to_vec()),
            });
            let saved = SavedLocation::Mounted {
                root,
                layers,
                path: SavedPath::default(),
            };
            let live = mount.root();
            Ok(NavigationOutcome::Directory(ResolvedNavigation {
                fs: mount.filesystem(context)?.clone(),
                path: live.path.clone(),
                mounted: Some(MountedLocation { live, saved }),
                selection: None,
            }))
        })
    }

    pub(super) fn launch_entry_locally(&mut self, path: &Path) -> Task<Message> {
        if let Some(path) = self.active_panel().fs.local_path(path) {
            let launcher = self.launcher.clone();
            return spawn_blocking(move || Message::LaunchFinished(launcher.view_file(&path)));
        }
        self.active_panel_mut().error =
            Some("Opening files on a non-local filesystem is not supported yet".into());
        Task::none()
    }

    pub(super) fn pop_mount(&mut self, side: Side) -> Option<Task<Message>> {
        let mut saved = self.panel_tabs(side).active_tab().saved_location();
        let selection = pop_saved_layer(&mut saved)?;
        Some(self.start_saved_with_selection(
            side,
            saved,
            LoadMode::GoUp { select_name: None },
            Some(selection),
        ))
    }
}
