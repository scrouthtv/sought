use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Cross-platform OS folder indexer abstraction injected via `AppDeps` so tests stay hermetic.
pub trait FolderIndexer: Send + Sync {
    /// Search the OS folder index for directories matching `query`, returning up to `limit` paths.
    /// Implementations should check `cancel` periodically and abort early when set.
    fn search_folders(&self, query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf>;

    /// Human-readable backend name for diagnostics/tests.
    fn backend_name(&self) -> &'static str;
}

/// No-op indexer for hermetic tests and headless screenshots.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopFolderIndexer;

impl FolderIndexer for NoopFolderIndexer {
    fn search_folders(&self, _query: &str, _limit: usize, _cancel: &AtomicBool) -> Vec<PathBuf> {
        Vec::new()
    }

    fn backend_name(&self) -> &'static str {
        "noop"
    }
}

/// In-memory mock indexer for deterministic E2E tests.
#[derive(Debug, Clone, Default)]
pub struct MockFolderIndexer {
    folders: Arc<Mutex<Vec<PathBuf>>>,
    queries: Arc<Mutex<Vec<String>>>,
}

impl MockFolderIndexer {
    pub fn new(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            folders: Arc::new(Mutex::new(folders.into_iter().collect())),
            queries: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn recorded_queries(&self) -> Vec<String> {
        self.queries.lock().unwrap().clone()
    }
}

impl FolderIndexer for MockFolderIndexer {
    fn search_folders(&self, query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
        if cancel.load(Ordering::Relaxed) || query.trim().is_empty() || limit == 0 {
            return Vec::new();
        }
        self.queries.lock().unwrap().push(query.to_string());
        let folders = self.folders.lock().unwrap();
        folders
            .iter()
            .filter(|p| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                let s = p.to_string_lossy();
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

/// Cross-platform OS folder indexer:
/// - Linux: `plocate`, falling back to `mlocate` / `locate`
/// - macOS: Spotlight `mdfind`
/// - Windows: Everything CLI (`es.exe`) when installed on `PATH`
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFolderIndexer;

impl SystemFolderIndexer {
    pub fn new() -> Self {
        Self
    }
}

impl FolderIndexer for SystemFolderIndexer {
    fn search_folders(&self, query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
        let trimmed = query.trim();
        if trimmed.len() < 2 || limit == 0 || cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        platform_search(trimmed, limit, cancel)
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
    limit: usize,
    require_is_dir: bool,
    cancel: &AtomicBool,
) -> Option<Vec<PathBuf>> {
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
        if !require_is_dir || Path::is_dir(&path) {
            results.push(path);
        }
    }

    let _ = child.wait();
    Some(results)
}

#[cfg(target_os = "linux")]
fn platform_search(query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    // Ask the locate backend for more candidates than `limit` because locate returns files too.
    let raw_limit = (limit.saturating_mul(16)).clamp(64, 1000).to_string();
    let plocate_args = vec![
        "--ignore-case".to_string(),
        "--existing".to_string(),
        "--limit".to_string(),
        raw_limit.clone(),
        "--".to_string(),
        query.to_string(),
    ];
    if let Some(paths) = run_line_command("plocate", &plocate_args, limit, true, cancel) {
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
        if let Some(paths) = run_line_command(bin, &locate_args, limit, true, cancel) {
            return paths;
        }
    }

    Vec::new()
}

#[cfg(target_os = "macos")]
fn platform_search(query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    let escaped = query.replace('\\', "\\\\").replace('"', "\\\"");
    let expr = format!(
        "kMDItemContentType == \"public.folder\" && kMDItemFSName == \"*{escaped}*\"cd"
    );
    let args = vec![expr];
    run_line_command("mdfind", &args, limit, false, cancel).unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn platform_search(query: &str, limit: usize, cancel: &AtomicBool) -> Vec<PathBuf> {
    let args = vec![
        "/ad".to_string(),
        "-i".to_string(),
        "-n".to_string(),
        limit.to_string(),
        query.to_string(),
    ];
    run_line_command("es.exe", &args, limit, false, cancel).unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn platform_search(_query: &str, _limit: usize, _cancel: &AtomicBool) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_indexer_filters_and_respects_cancel() {
        let idx = MockFolderIndexer::new([
            PathBuf::from("/var/log/nginx"),
            PathBuf::from("/etc/nginx"),
            PathBuf::from("/home/alex/Music"),
        ]);
        let cancel = AtomicBool::new(false);
        let hits = idx.search_folders("nginx", 10, &cancel);
        assert_eq!(hits.len(), 2);
        assert_eq!(idx.recorded_queries(), vec!["nginx"]);

        cancel.store(true, Ordering::Relaxed);
        assert!(idx.search_folders("nginx", 10, &cancel).is_empty());
    }
}
