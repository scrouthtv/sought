use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Which entry kinds to request from a [`PathIndexer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexScope {
    Folders,
    Files,
    Both,
}

/// A single path returned by a [`PathIndexer`], classified as a directory or file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPath {
    pub path: PathBuf,
    pub is_dir: bool,
}

/// Cross-platform OS path indexer abstraction injected via `AppDeps` so tests stay hermetic.
pub trait PathIndexer: Send + Sync {
    /// Search the OS index for entries matching `query` and `scope`, returning up to `limit` paths.
    /// Implementations should check `cancel` periodically and abort early when set.
    fn search(
        &self,
        query: &str,
        scope: IndexScope,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Vec<IndexedPath>;

    /// Human-readable backend name for diagnostics/tests.
    fn backend_name(&self) -> &'static str;
}

/// No-op indexer for hermetic tests and headless screenshots.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopPathIndexer;

impl PathIndexer for NoopPathIndexer {
    fn search(
        &self,
        _query: &str,
        _scope: IndexScope,
        _limit: usize,
        _cancel: &AtomicBool,
    ) -> Vec<IndexedPath> {
        Vec::new()
    }

    fn backend_name(&self) -> &'static str {
        "noop"
    }
}

/// In-memory mock indexer for deterministic E2E tests.
#[derive(Debug, Clone, Default)]
pub struct MockPathIndexer {
    entries: Arc<Mutex<Vec<IndexedPath>>>,
    queries: Arc<Mutex<Vec<(String, IndexScope)>>>,
}

impl MockPathIndexer {
    pub fn new(entries: impl IntoIterator<Item = IndexedPath>) -> Self {
        Self {
            entries: Arc::new(Mutex::new(entries.into_iter().collect())),
            queries: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn from_folders(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        Self::new(folders.into_iter().map(|path| IndexedPath { path, is_dir: true }))
    }

    pub fn recorded_queries(&self) -> Vec<(String, IndexScope)> {
        self.queries.lock().unwrap().clone()
    }
}

impl PathIndexer for MockPathIndexer {
    fn search(
        &self,
        query: &str,
        scope: IndexScope,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Vec<IndexedPath> {
        if cancel.load(Ordering::Relaxed) || query.trim().is_empty() || limit == 0 {
            return Vec::new();
        }
        self.queries.lock().unwrap().push((query.to_string(), scope));
        let entries = self.entries.lock().unwrap();
        entries
            .iter()
            .filter(|e| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                let kind_ok = match scope {
                    IndexScope::Folders => e.is_dir,
                    IndexScope::Files => !e.is_dir,
                    IndexScope::Both => true,
                };
                if !kind_ok {
                    return false;
                }
                let s = e.path.to_string_lossy();
                crate::fuzzy::fuzzy_match(query, &s).is_some()
            })
            .take(limit)
            .cloned()
            .collect()
    }

    fn backend_name(&self) -> &'static str {
        "mock"
    }
}

/// Cross-platform OS path indexer:
/// - Linux: `plocate`, falling back to `mlocate` / `locate` (single pass for Both)
/// - macOS: Spotlight `mdfind`
/// - Windows: Everything CLI (`es.exe`) when installed on `PATH`
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemPathIndexer;

impl SystemPathIndexer {
    pub fn new() -> Self {
        Self
    }
}

impl PathIndexer for SystemPathIndexer {
    fn search(
        &self,
        query: &str,
        scope: IndexScope,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Vec<IndexedPath> {
        let trimmed = query.trim();
        if trimmed.len() < 2 || limit == 0 || cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        platform_search(trimmed, scope, limit, cancel)
    }

    fn backend_name(&self) -> &'static str {
        #[cfg(target_os = "linux")]
        {
            "plocate/mlocate"
        }
        #[cfg(target_os = "macos")]
        {
            "mdfind"
        }
        #[cfg(target_os = "windows")]
        {
            "everything-es"
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            "unsupported"
        }
    }
}

fn run_line_command(
    program: &str,
    args: &[String],
    scope: IndexScope,
    limit: usize,
    stat_kind: bool,
    cancel: &AtomicBool,
) -> Option<Vec<IndexedPath>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdout = child.stdout.take()?;
    let reader = BufReader::new(stdout);
    let mut results = Vec::new();

    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) || results.len() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Some(results);
        }
        let Ok(line) = line else {
            break;
        };
        let path_str = line.trim();
        if path_str.is_empty() {
            continue;
        }
        let path = PathBuf::from(path_str);
        let is_dir = if stat_kind {
            Path::is_dir(&path)
        } else {
            matches!(scope, IndexScope::Folders)
        };
        let keep = match scope {
            IndexScope::Folders => is_dir,
            IndexScope::Files => !is_dir,
            IndexScope::Both => true,
        };
        if keep {
            results.push(IndexedPath { path, is_dir });
        }
    }

    let _ = child.wait();
    Some(results)
}

#[cfg(target_os = "linux")]
fn platform_search(
    query: &str,
    scope: IndexScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Vec<IndexedPath> {
    // Ask for extra candidates when filtering down to folders only (locate returns files too).
    let raw_limit = match scope {
        IndexScope::Folders => (limit.saturating_mul(16)).clamp(64, 1000),
        IndexScope::Files | IndexScope::Both => (limit.saturating_mul(4)).clamp(64, 500),
    }
    .to_string();

    let plocate_args = vec![
        "--ignore-case".to_string(),
        "--existing".to_string(),
        "--limit".to_string(),
        raw_limit.clone(),
        "--".to_string(),
        query.to_string(),
    ];
    if let Some(paths) = run_line_command("plocate", &plocate_args, scope, limit, true, cancel) {
        return paths;
    }

    let locate_args = vec![
        "-i".to_string(),
        "-e".to_string(),
        "-l".to_string(),
        raw_limit,
        "--".to_string(),
        query.to_string(),
    ];
    for bin in ["mlocate", "locate"] {
        if let Some(paths) = run_line_command(bin, &locate_args, scope, limit, true, cancel) {
            return paths;
        }
    }

    Vec::new()
}

#[cfg(target_os = "macos")]
fn platform_search(
    query: &str,
    scope: IndexScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Vec<IndexedPath> {
    let escaped = query.replace('\\', "\\\\").replace('"', "\\\"");
    let expr = match scope {
        IndexScope::Folders => format!(
            "kMDItemContentType == \"public.folder\" && kMDItemFSName == \"*{escaped}*\"cd"
        ),
        IndexScope::Files => format!(
            "kMDItemContentType != \"public.folder\" && kMDItemFSName == \"*{escaped}*\"cd"
        ),
        IndexScope::Both => format!("kMDItemFSName == \"*{escaped}*\"cd"),
    };
    let stat_kind = scope == IndexScope::Both;
    run_line_command("mdfind", &[expr], scope, limit, stat_kind, cancel).unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn platform_search(
    query: &str,
    scope: IndexScope,
    limit: usize,
    cancel: &AtomicBool,
) -> Vec<IndexedPath> {
    let mut args = Vec::new();
    match scope {
        IndexScope::Folders => args.push("/ad".to_string()),
        IndexScope::Files => args.push("/a-d".to_string()),
        IndexScope::Both => {}
    }
    args.push("-i".to_string());
    args.push("-n".to_string());
    args.push(limit.to_string());
    args.push(query.to_string());
    let stat_kind = scope == IndexScope::Both;
    run_line_command("es.exe", &args, scope, limit, stat_kind, cancel).unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn platform_search(
    _query: &str,
    _scope: IndexScope,
    _limit: usize,
    _cancel: &AtomicBool,
) -> Vec<IndexedPath> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_indexer_filters_by_scope_and_respects_cancel() {
        let idx = MockPathIndexer::new([
            IndexedPath {
                path: PathBuf::from("/var/log/nginx"),
                is_dir: true,
            },
            IndexedPath {
                path: PathBuf::from("/etc/nginx/nginx.conf"),
                is_dir: false,
            },
            IndexedPath {
                path: PathBuf::from("/home/alex/Music"),
                is_dir: true,
            },
        ]);
        let cancel = AtomicBool::new(false);

        let both = idx.search("nginx", IndexScope::Both, 10, &cancel);
        assert_eq!(both.len(), 2);

        let dirs = idx.search("nginx", IndexScope::Folders, 10, &cancel);
        assert_eq!(dirs.len(), 1);
        assert!(dirs[0].is_dir);

        let files = idx.search("nginx", IndexScope::Files, 10, &cancel);
        assert_eq!(files.len(), 1);
        assert!(!files[0].is_dir);

        cancel.store(true, Ordering::Relaxed);
        assert!(idx.search("nginx", IndexScope::Both, 10, &cancel).is_empty());
    }
}
