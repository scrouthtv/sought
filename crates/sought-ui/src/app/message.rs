use super::dnd::DropZones;
use super::directory::{DirectorySort, DirectoryUpdate};
use super::panel::LoadedDirectory;
use super::panel::QuickFilterMode;
use super::watch::{WatchHandle, WatchKey};
use crate::dnd::{ExternalDragOutcome, ExternalInboundEvent};
use crate::icons::ResolvedIcons;
use crate::ui::options::CategoryId;
use iced::keyboard::key::Physical;
use iced::keyboard::{Key, Location, Modifiers};
use iced::widget::scrollable;
use iced::{window, Point};
use sought_clipboard::ClipboardContent;
use sought_config::{
    BreadcrumbSeparator, CommandExecutionMode, CustomColorSlot, DirectTypingAction,
    DriveClickBehavior, FontArea, QuickFilterCase, QuickFilterShortcut, QuickViewTabBehavior,
    ResizableColumn, RightClickMode, ThemeMode,
};
use sought_console::CommandOutput;
use sought_drives::{DriveId, DriveInfo};
use sought_elevate::ElevationError;
use sought_fs::{ConflictResolution, DirWatchEvent, FsError, SortKey};
use sought_preview::PreviewMessage;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// Cloneable, `Debug`-printable wrapper around an `Arc<dyn FileSystem>` for `Message`.
#[derive(Clone)]
pub struct FsRef(pub Arc<dyn sought_fs::FileSystem>);

impl fmt::Debug for FsRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FsRef(..)")
    }
}

pub const CONSOLE_INPUT_ID: &str = "sought-console-input";
pub const DIALOG_INPUT_ID: &str = "sought-dialog-input";
pub const FILTER_INPUT_ID: &str = "sought-filter-input";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub(super) fn toggle(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopMenu {
    Edit,
    Mark,
    Configuration,
    Help,
}

#[derive(Debug, Clone)]
pub enum LoadMode {
    Navigate,
    GoUp {
        select_name: Option<String>,
    },
    History {
        index: usize,
    },
    Reload {
        select_name: Option<String>,
        scroll_into_view: bool,
        preserve_error: bool,
    },
}

#[derive(Debug, Clone)]
pub enum Message {
    BackgroundTaskFailed(sought_fs::WorkerError),
    RowClicked(Side, usize),
    RowLeftPressed(Side, usize),
    LeftPointerReleased,
    RowMiddleClicked(Side, usize),
    RowRightClicked(Side, usize),
    RowHovered(Side, usize),
    RowHoverLeft(Side, usize),
    PanelBodyHovered(Side),
    PanelBodyHoverLeft(Side),
    TabDragHover(Side, usize),
    TabDragLeave(Side, usize),
    DragTabHoverTick,
    DragCursorLeftWindow,
    DropZonesMeasured(DropZones),
    ExternalDragFinished(ExternalDragOutcome),
    ExternalInbound(ExternalInboundEvent),
    ModifiersChanged(Modifiers),
    RightDragEnded,
    RightHoldTick,
    CursorMoved(Point),
    TouchpadScrolled(window::Id, f32),
    CloseContextMenu,
    ContextToggleNewSubmenu,
    ContextShowNewSubmenu,
    ContextOpenInNewTab,
    ContextOpenWith,
    ContextPreview,
    ContextDelete,
    ContextProperties,
    ContextCopy,
    ContextCut,
    ContextCopyPaths,
    ContextPaste,
    ContextNewFolder,
    ContextNewFile,
    ContextNewFromClipboard,
    CloseProperties,
    PropertiesOwnerReady {
        window: window::Id,
        path: PathBuf,
        owner: Option<(String, String)>,
    },
    PropertiesModeBitToggled(u32),
    PropertiesOctalChanged(String),
    PropertiesReadonlyToggled(bool),
    ApplyPropertiesPermissions,
    ApplyPropertiesPermissionsFinished {
        window: window::Id,
        elevated: bool,
        path: PathBuf,
        mode: Option<u32>,
        readonly: bool,
        attributes: Option<String>,
        error: Option<FsError>,
    },
    ElevationAuthFinished {
        request_id: u64,
        result: Result<FsRef, ElevationError>,
        status: sought_elevate::ElevationStatus,
    },
    ElevationStatusTick,
    ElevationStatusRefreshed(u64, sought_elevate::ElevationStatus),
    DropElevatedPrivileges,
    ResolvePermissionSingle,
    ResolvePermissionAllForOp,
    ResolvePermissionSkip,
    ResolvePermissionCancel,
    SortColumnClicked(Side, SortKey),
    NavigationResolved {
        side: Side,
        tab_id: u64,
        generation: u64,
        mode: LoadMode,
        outcome: super::navigation::NavigationOutcome,
    },
    MountedBreadcrumbClicked(Side, sought_config::SavedLocation),
    OpenAsArchive,
    BreadcrumbClicked(Side, PathBuf),
    ToggleHistoryDropdown(Side),
    CloseHistoryDropdown,
    HistoryEntryClicked(Side, usize),
    TabSelected(Side, usize),
    TabNew(Side),
    TabClose(Side, usize),
    TabRightClicked(Side, usize),
    TabContextClose,
    TabContextToggleLock,
    CloseTabContextMenu,
    DrivesLoaded {
        generation: u64,
        result: Result<Vec<DriveInfo>, String>,
    },
    DriveHotplugChanged,
    DriveClicked(Side, DriveId),
    DriveMiddleClicked(Side, DriveId),
    DriveRightClicked(Side, DriveId),
    DriveMountFinished {
        side: Side,
        id: DriveId,
        open_new_tab: bool,
        result: Result<PathBuf, String>,
    },
    DriveUnmountFinished {
        id: DriveId,
        mount_point: Option<PathBuf>,
        result: Result<(), String>,
    },
    DriveEjectFinished {
        id: DriveId,
        mount_point: Option<PathBuf>,
        result: Result<(), String>,
    },
    DriveContextOpen,
    DriveContextOpenNewTab,
    DriveContextMount,
    DriveContextUnmount,
    DriveContextEject,
    DriveContextRefresh,
    CloseDriveContextMenu,
    SetShowDriveBar(bool),
    SetShowHomeDrive(bool),
    SetShowUnmountedDrives(bool),
    SetShowIgnoredDrives(bool),
    SetDriveClickBehavior(DriveClickBehavior),
    SetHiddenMountsInput(String),
    PanelFocused(Side),
    PanelScrolled(Side, scrollable::Viewport),
    PanelViewportResized {
        side: Side,
        tab_id: u64,
        height: f32,
    },
    WindowResized(window::Id, f32, f32),
    WindowFocused(window::Id),
    WindowUnfocused(window::Id),
    WindowClosed(window::Id),
    ConsoleChanged(String),
    ConsoleFocused,
    ConsoleFocusChecked(bool),
    ConsoleSubmit,
    ConsoleClearOutput,
    ConsoleCommandFinished {
        id: u64,
        command: String,
        result: Result<CommandOutput, String>,
        reload_cwd: PathBuf,
        reload_fs: FsRef,
        in_terminal: bool,
    },
    CloseCommandHelp,
    OpenQuickFilter(QuickFilterMode),
    FilterChanged(String),
    FilterToggleMode,
    FilterToggleRegex,
    FilterCycleCase,
    FilterClose,
    CheckInputFocus(window::Id),
    FilterFocusChecked(bool),
    ToggleMenu(TopMenu),
    HoverMenu(TopMenu),
    CloseMenus,
    SelectAll,
    SelectNone,
    SelectSameExtension,
    ClipboardCopy,
    ClipboardCut,
    ClipboardCopyPaths,
    ClipboardPaste,
    ClipboardNewFromClipboard,
    ClipboardReadFinished {
        side: Side,
        tab_id: u64,
        dest_dir: PathBuf,
        dst_fs: FsRef,
        result: Result<ClipboardContent, String>,
        force_new_file: bool,
    },
    ClipboardFileWritten {
        side: Side,
        tab_id: u64,
        name: String,
        result: Result<(), String>,
    },
    ClipboardWriteFinished {
        error: Option<String>,
    },
    OpenOptions,
    CloseOptions,
    OptionsDropdownOpened,
    OptionsDropdownClosed,
    SelectOptionsCategory(CategoryId),
    SetThemeMode(ThemeMode),
    SetCustomColorInput(CustomColorSlot, String),
    ResetCustomColor(CustomColorSlot),
    ResetAllCustomColors,
    SetFontFamily(FontArea, String),
    SetFontSize(FontArea, u16),
    ResetFont(FontArea),
    BaseIconsReloaded(Box<crate::icons::IconSet>),
    SetOpenFolderOnSingleClick(bool),
    SetAdvanceCursorOnSelect(bool),
    SetAutoRefresh(bool),
    SetQuickFilterHideNonMatching(bool),
    SetQuickFilterCase(QuickFilterCase),
    SetQuickFilterShortcut(QuickFilterShortcut),
    SetSortIgnoreLeadingDot(bool),
    SetPreventLockedTabNavigation(bool),
    SetBreadcrumbSeparator(BreadcrumbSeparator),
    SetRightClickMode(RightClickMode),
    SetRightClickHoldMs(u32),
    SetColumnWidth(ResizableColumn, u32),
    SetCommandExecutionMode(CommandExecutionMode),
    SetDirectTypingAction(DirectTypingAction),
    SetPreviewMaxAutoLoadMb(u32),
    SetPreviewChunkSizeKb(u32),
    SetQuickViewTabBehavior(QuickViewTabBehavior),
    SetQuickViewFollowHover(bool),
    ToggleQuickView,
    QuickViewFocused,
    QuickView(PreviewMessage),
    PreviewWindow(window::Id, PreviewMessage),
    PinchZoom {
        window_id: window::Id,
        factor: f32,
    },
    PersistConfig,
    ColumnResizeStart(ResizableColumn, f32),
    ColumnResizeMove(f32),
    ColumnResizeEnd,
    OpenAbout,
    CloseAbout,
    DialogInputChanged(String),
    DialogConfirm,
    DialogCancel,
    PollActiveOp,
    ResolveConflict(ConflictResolution),
    CancelActiveOp,
    ReloadActive,
    KeyPressed(Key, Physical, Location, Modifiers),
    // Background task completion messages (never block the UI thread).
    DirectoryPage {
        side: Side,
        tab_id: u64,
        generation: u64,
        update: DirectoryUpdate,
    },
    DirectorySorted(DirectorySort, Result<LoadedDirectory, sought_fs::WorkerError>),
    MimeAndIconsReady {
        side: Side,
        tab_id: u64,
        generation: u64,
        mimes: Vec<(PathBuf, String)>,
        sniffed: Vec<PathBuf>,
        icon_size: u16,
        icons: ResolvedIcons,
    },
    ViewportIconsFailed {
        side: Side,
        tab_id: u64,
        generation: u64,
        error: sought_fs::WorkerError,
    },
    ViewportIconsFinished {
        side: Side,
        tab_id: u64,
        generation: u64,
    },
    PropertiesMimeReady {
        path: PathBuf,
        mime: Option<String>,
    },
    ConflictIconsReady {
        src_path: PathBuf,
        src_mime: Option<String>,
        dst_path: PathBuf,
        dst_mime: Option<String>,
        icons: ResolvedIcons,
    },
    CreateDirFinished {
        origin: FsRef,
        elevated: bool,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
        result: Result<(), FsError>,
    },
    CreateFileFinished {
        origin: FsRef,
        elevated: bool,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
        result: Result<(), FsError>,
    },
    ConfigSaved(Result<(), String>),
    ConfigWarningsRefreshed {
        warnings: Vec<String>,
        error: Option<String>,
    },
    SessionSaved(Result<(), String>),
    LaunchFinished(Result<(), String>),
    FsWatchTick,
    FsWatchStarted {
        watch_id: u64,
        key: WatchKey,
        result: Result<Option<WatchHandle>, String>,
    },
    FsWatchEvent {
        watch_id: u64,
        event: DirWatchEvent,
    },
}
