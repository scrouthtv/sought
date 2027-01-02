# Async Operations & UI Threading

`sought` keeps the `iced` UI thread strictly non-blocking so navigation, scrolling, filtering, and window interactions stay responsive even on large directories, slow mounts, or heavy file operations.

See also:
- [Architecture & Developer Guide](architecture.md) — workspace layout, `FileSystem` trait, and `sought-fs::ops`
- [OS Icon Retrieval](icons.md) — `IconResolver`, `ResolvedIcons`, and platform icon caching
- [Tabs & Session Persistence](tabs.md) — per-tab `id`/`generation`, lazy `stale` reloads, and `session.toml`
- [Testing & Screenshots](testing-and-screenshots.md) — deterministic `Task<Message>` draining in `TestHarness`

---

## 1. Core Rule

> [!IMPORTANT]
> **Never perform blocking I/O or OS calls on the UI thread** (`Sought::update`, `Sought::handle_key`, or `Sought::view`).
>
> All directory reads, MIME detection, OS icon lookups, file mutations (`create`, `delete`, `rename`, `copy`, `move`), config/session persistence, and external app/terminal launches must run off the UI thread.

---

## 2. Two Background Execution Models

`sought` uses two complementary patterns depending on whether the operation needs interactive progress/conflict UI:

### A. `iced::Task` Helpers (`crates/sought-ui/src/app/tasks.rs`)

Short-to-medium background work uses two helpers in `crates/sought-ui/src/app/tasks.rs` built on `iced::futures::channel`:

- **`spawn_blocking(f) -> Task<Message>`** submits interactive work and delivers a completion or typed failure through a oneshot. Directory loads and persistence select their lane explicitly.
- **`spawn_blocking_stream(f) -> Task<Message>`** uses the bounded stream lane and a bounded message channel for multi-phase MIME and icon delivery.

Traits injected via `AppDeps` (`FileSystem`, `ConfigStore`, `SessionStore`, `Launcher`, `DndPlatform`, `GesturePlatform`, `Clipboard`, `DriveManager`, `ElevationManager`) are all `Send + Sync` and wrapped in `Arc` so they can be cloned cheaply into background closures.

### B. Long-Running `FileOperation` Handles (`crates/sought-fs/src/ops.rs`)

Recursive copies, moves, and deletes (`start_copy_interactive`, `start_move_interactive`, `start_delete_interactive`) run on a dedicated background thread and return a cloneable `FileOperation` handle. The source pre-scan checks cancellation between entries and defers permission denials so unreadable subtrees are deferred to the transfer phase for interactive elevation or skip. A cancelled walk exits before publishing totals or streaming files. `Sought::subscription()` polls `Message::PollActiveOp` every `50 ms` **only** while `active_op` is running and **not** paused on a conflict or permission prompt (`conflict.is_none() && permission_prompt.is_none()`), keeping prompt dialogs idle-free. Cancelling a conflict or permission prompt via `Escape` or `Cancel` clears the prompt so polling resumes immediately to close the window.

---

### Worker admission and task failure

The shared worker service has separate bounded FIFO queues for interactive work, provider I/O, persistence, and stream producers. Admission returns a busy error when a queue is full. A dropped task removes its queued job. Once a provider call is running, cancellation relies on the provider or on checks between calls. Directory loads abort superseded tasks and check the tab generation and page sequence on delivery.

Stream messages use bounded channels. Producers can apply backpressure without taking a worker from the interactive queue. Producer I/O must make progress without waiting for work queued on its own lane. Failure or panic becomes a typed task error. Directory loads clear the loading state and document preview reports a load error instead of retrying automatically.

Config and session writers each keep a single pending snapshot. While a save is running, newer snapshots replace the pending one. A detached drain job publishes the latest pending snapshot even if the request's UI receiver goes away. If admission fails, the writer keeps that snapshot in memory and reports the failure.

## 3. Inventory of Async Operations

| Operation | Trigger | Helper / Mechanism | Completion `Message` | Guard / Ordering |
| --- | --- | --- | --- | --- |
| Directory load & reload | Startup, `Enter`, `Backspace`, breadcrumbs, `Ctrl+R`, new tab, post-op reload | `start_load_tab` (interactive or slow I/O lane) | `DirectoryPage` | Tab, provider, generation, page sequence, and sort guard deliveries; `LoadMode::Reload { preserve_error }` keeps op errors visible |
| Two-phase MIME & OS icons | Directory load, tab activation, viewport or filter changes | `update_viewport_icons` (`spawn_blocking_stream` + `IconResolver`) | `MimeAndIconsReady`, `ViewportIconsFinished` | At most one viewport job per tab generation. Visible rows take priority over overscan. |
| Properties MIME sniff | Context menu → `Properties` on unsniffed file | `spawn_blocking` calling `fs.detect_mime` | `PropertiesMimeReady` | Path check against currently open `properties_window` |
| Properties owner lookup | Context menu → `Properties` | `spawn_blocking` calling `fs.stat_owner` | `PropertiesOwnerReady` | Path check against currently open `properties_window` |
| Properties permissions apply | Properties → `Apply` | `spawn_blocking` calling `fs.set_permissions` / `fs.set_readonly` | `ApplyPropertiesPermissionsFinished` | Prompts for elevation on `PermissionDenied`; reloads tabs on success |
| `F3` preview byte source | `F3` on a file | Preview worker opens the byte source | `PreviewMessage::SniffReady` | Prompts on an actual local permission denial when the originating tab still matches |
| Elevation authorization | Confirming `Dialog::ElevationConfirm` or mid-op Elevate button | `WorkerLane::SlowIo` calling `ElevationManager::ensure_elevated_fs` | `ElevationAuthFinished` | Bound by `(request_id, op_id, prompt_id, item_path)`; stale completions discarded |
| Elevation status refresh / drop | 1 s timer while elevated, or toolbar **Drop** button | `spawn_blocking` calling `refresh_status` / `drop_privileges` | `ElevationStatusRefreshed` | Coalesced by `status_refresh_in_flight`; revokes tab read roots on deactivation |
| Conflict dialog icons | File conflict prompt in `app/dialogs.rs` | `spawn_blocking` + `IconResolver` | `ConflictIconsReady` | Merged into `IconSet` via `apply_resolved` |
| Create folder / file | `F7`, `Shift+F4`, context menu → `New` | `spawn_blocking` calling `fs.create_dir` / `fs.create_file` | `CreateDirFinished` / `CreateFileFinished` | Reloads target tab and selects created entry; prompts for elevation on `PermissionDenied` |
| Rename | `Shift+F6` / `Dialog::Rename` | `spawn_blocking` calling `fs.try_rename` | `RenameFinished` | Reloads panel and selects renamed entry |
| Copy / Move | `F5`, `F6`, `Shift+F5`, drag-and-drop | `sought-fs::ops` background thread + `PollActiveOp` | `PollActiveOp` | `Arc<AtomicBool>` cancel + interactive conflict channel |
| Config persistence | Options changes, column resize end | `persist_config` (`CoalescedWriter` on the persistence lane) | `ConfigSaved` | One pending configuration snapshot |
| Session persistence | Navigation, tab open/close/switch | `persist_session` (`CoalescedWriter` on the persistence lane) | `SessionSaved` | One pending session snapshot |
| External launcher | `Enter` (file), `F4`, `F9`, `Open with...` | `spawn_blocking` calling `Launcher::*` | `LaunchFinished` | Guarded by `fs.local_path(&path)` |

---

## 4. Staleness, Cancellation & Ordering Guarantees

### Directory Pages and Refresh

Each tab stores the active request's provider, target, request context, and abort handle. The UI requests one page at a time, up to 512 rows. The worker opens a cursor on the interactive or slow I/O lane and reads the next page. A vector-only provider gets the same bounded delivery through an adapter after its initial read returns. Navigating away, closing the tab, or pressing Escape when the panel has focus cancels the shared context and drops queued work. Providers should cooperate within blocking operations where their transport allows it.

Requests identify the tab, generation, and page sequence. The worker deduplicates entries by provider path and sorts rows when building a snapshot. Progressive loads publish their first usable page, intermediate snapshots as the row count doubles, and the terminal result. Snapshots share row metadata. Refreshes with a previous snapshot build its replacement only after successful completion. After a sort change, the worker can reorder the already-read rows and publish them under the current sort without fetching the page again. Large manual reorders also run on the worker. The panel updates its visible order, keeps marks by path, restores the cursor and top visible row when present, and reapplies the current filter or search. MIME and native icon work remain viewport-driven. The UI consumes the metadata supplied by the listing in place of separate per-entry lookups.

An unversioned watch notification invalidates a matching in-flight generation immediately. Changed, gap and failure notifications then share the debounced refresh path. The debounced restart retains the interrupted target, navigation mode, and any pending selection after a create or rename. A watch for the old directory leaves navigation to another directory alone. An existing view is explicitly stale while waiting for that refresh. After mutations, hidden tabs remain lazily refreshed on activation.

A successful terminal page establishes completion. A failed page during navigation keeps observed rows with an incomplete status. A failed refresh keeps the previous snapshot and marks it stale. Both display the provider error. Permission-denied and authentication-required outcomes discard protected rows and the tab's read-derived state. Reload requests use a background request context and invoke only provider listing. A provider with temporary access grants can cancel that same context and report denial through the typed outcome. Transfer enumeration, conflict checks, and checked source cleanup have their own provider calls and never infer absence from a panel snapshot.

### Event-Based Filesystem Watching (`crates/sought-ui/src/app/watch.rs`)
- When `file_browsing.auto_refresh` is enabled, `WatchState` watches only the **active** tab of each panel (at most 2 unique `(Arc::ptr_eq, cwd)` pairs — left and right panels showing the same directory share one watch).
- **Listener-creation debounce (`1 s`)**: navigating away drops the previous watch handle immediately (freeing OS handles/Windows locks), while new watches are only created after remaining in a directory for `WATCH_CREATE_DEBOUNCE` (`1 s`) via `spawn_blocking`. Rapid browsing creates zero OS watches.
- **Event coalescing (`150 ms` quiet window / `500 ms` max-wait)**: raw events arriving over `Subscription::run_with` mark the watched directory dirty and trigger a single `LoadMode::Reload` preserving cursor, selection, filter, and unchanged MIME/icon caches. If a listing for that directory is already in flight, it is cancelled when the event is observed.
- **Idle-free timers**: the debounce timer (`50 ms` for pending events, `250 ms` for pending listener creations) runs **only** while work is queued; otherwise `Sought::subscription()` parks on the async watch channel with zero polling.
- Inactive tabs matching a changed watched directory are marked `tab.stale = true` and reload lazily when activated.
- Refreshes continue while the window is unfocused. `Access` events are filtered out in `sought-fs::watch` so MIME content sniffing and preview reads never trigger reload loops.

### Two-Phase MIME Detection & Icon Resolution
`LocalFs::read_directory` leaves MIME detection to the icon worker. The UI schedules the visible rows and a small overscan margin for each active tab. Scrolling, filtering, and sorting expose new rows to that scheduler. Hidden rows acquire MIME and native icons when they enter the viewport or overscan.

1. **Phase 1** resolves filename and executable MIME icons, then extracts missing native icons in small chunks. Windows and macOS use native extraction only for local entries with cache misses.
2. **Phase 2** calls `FileSystem::detect_mime` for extensionless files that need content detection. `LocalFs` checks that the target is a regular file before reading up to 512 bytes. The worker sends results after up to 64 inspected files or approximately 50 ms.

A tab runs one viewport job per directory generation. A jump past its queued rows requests cancellation and checks the newest viewport as soon as the worker finishes. Navigation and tab closure also cancel pending work. The UI ignores results for stale generations and applies icon handles only for the current icon size. Paths already sniffed stay cached through reloads while their size and modification time match.

A layout sensor measures the list when its tab becomes visible or its bounds change. It reports the new height even when the list fits and the scrollable stops sending viewport updates. Rendering and icon scheduling both use the measured height, and the panel clamps its scroll offset if the content is shorter than the new viewport.

Small scrolls reuse the previous icon job while its coverage still extends eight rows beyond the viewport, or to the end of the listing. The next job restores the full 16-row overscan. The native path cache refreshes the recency of visible and prefetched icons in both panels before merging a batch. When the cache reaches its 2,048-entry limit, it evicts only enough older entries to fit the new icons.

### Serialized & Coalesced Persistence
Each writer serializes its own writes on the persistence lane. New requests update the pending snapshot before submission, so rapid changes reuse a single queued or running job. The drain takes snapshots out of the mutex before calling the store. A request that arrives during a write is collected on the next pass.

### Virtualized Rendering & Index-Based `PanelState`
`PanelState` shares `FileEntry` records with listing snapshots through `all_entries: Vec<Arc<FileEntry>>` and maintains `visible_indices: Vec<usize>` for the active quick filter. Filtering, clearing filters and reloading avoid deep-cloning entry strings and paths. `view_panel` (`crates/sought-ui/src/ui/panel.rs`) uses the fixed `ROW_HEIGHT` together with `panel.scroll_y` and `panel.viewport_height` to build only the visible slice of rows plus a 12-row overscan buffer, padded by top and bottom `Space` widgets. Frame build time stays proportional to viewport height even in directories with thousands of entries. The load worker builds a path-to-entry index alongside the sorted entries. Each MIME batch uses that index to update just its own paths, even if the user sorted or filtered while the worker was running. Reloads capture the cursor path before installing a new listing and reuse the index to restore the cursor and surviving marks.

---

## 5. Testing Async Code

In hermetic E2E tests (`crates/sought-ui/tests/common/mod.rs`), `TestHarness::run_task` converts each returned `Task<Message>` into a stream via `iced_runtime::task::into_stream`, drains every `iced_runtime::Action::Output(msg)` synchronously on `iced::futures::executor::block_on`, and feeds resulting messages back into `Sought::update`. This exercises the real async message paths deterministically without sleeps or flaky timing assumptions.

The directory E2E fixture holds a second page at a barrier after the first page appears, then injects a watch gap and checks provider cancellation and stale delivery. Additional fixtures cover failed pages, permission expiry, sort changes and a 10,000-entry listing without per-row lookups.

The viewport tests hold messages from one job while changing the filter to check that the latest viewport gets serviced after completion. For transfer cancellation, the mock filesystem pauses a directory listing during the pre-scan so the test can cancel before allowing the worker to proceed. The test verifies that the worker never reads the nested directory or creates the destination.

### Measuring Transfer Startup and Throughput

- Measure startup from `start_copy` to the first nonzero `bytes_done` snapshot. This interval includes the source pre-scan, destination preparation, and the first progress update.
- Measure throughput from that first snapshot to completion using the bytes copied during that interval. Record the source shape, file sizes, filesystem, and polling interval so measurements can be compared across changes.

---

## 6. Model–Update–View (MVU) Guidelines & Common Pitfalls

Follow these rules whenever adding features, widgets, subscriptions, or dialogs in `crates/sought-ui`:

### A. Keep the MVU Loop Strict and Pure
- **Model (`Sought`)**: Single source of truth for UI state. Avoid duplicating mutable state in module-level `static` variables.
- **Update (`Sought::update`)**: All state transitions happen here synchronously and in memory. Any I/O, OS call, or external process launch must be returned as a `Task<Message>` (never executed inline).
- **View (`Sought::view` & `ui/*.rs`)**: Pure projection of `&Sought` into `Element<'_, Message>`. No disk access, icon lookups, mutation, or spawning.
- **Transient UI resets**: Call `self.dismiss_transient_ui()` when switching focus, activating a panel, opening a tab, sorting, navigating via breadcrumbs, or starting pointer interactions — do not duplicate manual clears of `console_focused`, `filter_focused`, `open_menu`, and `context_menu` across handlers.

### B. Do Not Write to Disk on Continuous Input Events
- Continuous widget events (`slider` drags, `ColumnResizeMove`, window resize ticks) fire many times per second.
- Update only the **in-memory** state on each tick (`Message::SetColumnWidth`, `Message::ColumnResizeMove`).
- Persist once when the gesture ends (`slider(...).on_release(Message::PersistConfig)`, `Message::ColumnResizeEnd`). Never call `persist_config()` or `persist_session()` on every drag tick.

### C. Key Any `subscription()` Side State by `window::Id`
- `iced::event::listen_with` requires a non-capturing `fn` pointer. Never store cursor position or other listener state in a single process-global `static` — mouse movement in secondary windows (Options, About, Dialogs) will overwrite the main window's coordinates, and parallel E2E tests will race on it.
- Key any listener cache by `window::Id` (see `cursor_positions()` in `app/mod.rs`), read only `self.main_window` in `sync_cursor_pos()`, and remove entries in `handle_window_closed(id)`.
- Return `None` from passive listeners (such as cursor tracking) so ordinary mouse movement does not trigger `update()` + `view()` on every pixel.

### D. Keep `Sought::subscription()` Idle-Free and Prompt-Aware
- Only subscribe timers (`time::every(...)`) and drag/resize listeners while the corresponding state is actually active.
- For `active_op`, poll `Message::PollActiveOp` every `50 ms` **only** while `conflict.is_none() && permission_prompt.is_none()`. When a file conflict or permission prompt pauses the worker thread on a `Condvar`, the timer must stop so idle CPU usage stays at zero.
- `Message::ElevationStatusTick` (`1 s`) is subscribed **only** while `self.elevation.is_active()`, and its background `refresh_status()` call is coalesced by `status_refresh_in_flight`.
- Any action that cancels a paused conflict or permission prompt (`Escape` or clicking `Cancel`) must clear `active.progress.conflict = None` and `active.progress.permission_prompt = None` alongside calling `active.op.cancel()` so the poll timer immediately resumes and closes the window.

### E. Watch Out for `Task::stream` Deadlocks in `TestHarness`
- `TestHarness::run_task` drains every `Task<Message>` returned from `update()` synchronously to completion before the test can send another message.
- **Never** return a `Task::stream` from `update()` that waits for future user input (such as resolving a file-copy conflict). Use a `Subscription` for ongoing interactive operations like `FileOperation`, or ensure every `Task::stream` finishes on its own (or via cooperative cancellation).

### F. Worker Pools and Dedicated Threads

Use the task helpers for bounded one-shot and streaming work. Dedicated threads can still own long-lived operation lifecycles and platform event loops, such as transfer conflict resolution and native DnD.

### G. Common UI-Threading & Multi-Window Pitfalls
- **Focus after `window::open`**: Always chain `window::gain_focus` and `operation::focus` / `select_all` / `select_range` inside `open_task.then(...)`, never in parallel inside `Task::batch`. See [Windows & Dialogs](windows-and-dialogs.md).
- **Exact modifier matching**: Always match the full `Modifiers` value in `Sought::handle_key` (never only `modifiers.control()`).
- **No `std::fs` outside `LocalFs`**: Route all filesystem access, MIME sniffing, separators, and breadcrumbs through `FileSystem` so UI code stays non-blocking on future remote backends and E2E tests stay hermetic.
- **No `window::resize` on fixed-size windows**: On Wayland/KWin, open a new window at the target size, store the new `window::Id` first, then close the old window.

### Seekable backing for stream consumers

A parser can request an independent `Read + Seek` cursor or a checked nested slice from `SeekableBacking`. A known end is a logical offset. For an unknown end, an end-relative seek reads forward to EOF under the shared work and retention limits. Slices enforce their declared bounds even when the parent length is unknown.

Positional sources share aligned 64 KiB cache blocks per opened source. Regular local files also use their existing efficient seek handle, with each cache fill owning the seek and read together. Legacy seek handles without an efficiency guarantee use the sequential adapter. Nearby probes share a block and simultaneous requests for the same block wait for one fetch. An uncached jump fetches only the addressed block. Forward reads can grow the fetch to four nearby blocks, subject to the resident cache and request quotas. Cache eviction uses recent access and leaves the provider free to fetch a different extent while another is pending. A mount-backed session validates backing revisions around fetches and checks access before returning cached bytes. Callers supplying their own positional adapters must bind them to a revision or install a source access check.

Sequential sources advance one reader and retain a high-water prefix. Retention is selected before reading. The retained prefix spills from RAM to an injected private scratch object when necessary, and is never evicted during forward progress. Small prefix and rolling tail windows stay in RAM after spill. Local scratch is anonymous where supported and is deleted when its handle closes. Exhaustion produces a typed limit error. The parser can choose forward mode before requesting seekable backing if retention will be insufficient.

The backing context owns shared cancellation and charged work. It reserves a block's requested bytes before fetching and charges one work unit per underlying read. Each cursor carries independent cancellation. A failed revision check, access loss, or backing invalidation releases retained data and prevents old cursors from returning it. Known-length streams finish at their declared length. At the retention or byte limit, an unknown-length stream can make a single EOF probe, charged as an operation. Scratch reads and writes serialize with prefix updates. No scratch pathname is exposed to parsers or cached in the session.

| Backing event | What a parser observes |
| --- | --- |
| The source declares an exact length equal to the byte quota | Reads can reach the declared end. Seeking from the end needs no extra byte or fetch. |
| An unknown-length stream reaches its byte or retention quota | One EOF probe determines whether the stream fits. If that probe finds more data, the backing fails with `LimitExceeded`. |
| A range read-ahead request exceeds the byte quota | The backing releases the speculative reservations and retries the requested block. Previously cached ranges remain usable. |
| A short range fetch reaches EOF | The cache retains the bytes actually fetched, including a partial final block. Later speculative blocks take no cache slots. |
| The source fails its revision check | The backing clears retained data. All shared cursors fail, including cursors that would otherwise read a cached range. |
| One parser cancels its cursor | That cursor stops reading or waiting. Other cursors can continue using the shared backing. |

The backing context tracks the byte budget across callers. A range fill reserves its requested span before I/O, and each underlying read counts as one operation. Handle lifetime is separate from the budget. A mount-backed parser can share its backing between cursors for the same opened revision, and the final close releases any scratch object. A new mount revision or access scope requires a new backing.
