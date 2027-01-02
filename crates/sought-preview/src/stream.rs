use crate::registry::{PreviewContext, PreviewEvent, SearchMatch, SearchOutcome, SearchQuery};
use iced::Task;
use sought_fs::{spawn_worker, FileSystem, WorkerError, WorkerLane};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const DOCUMENT_READ_STEP: usize = 512 * 1024;
const DOCUMENT_PROGRESS_STEP: u64 = 1024 * 1024;

/// Run a one-shot preview job on the bounded slow I/O lane.
pub(crate) fn run_on_worker<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
    fallback: impl FnOnce(WorkerError) -> T + Send + 'static,
) -> Task<T> {
    Task::future(async move {
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        let result = match spawn_worker(WorkerLane::SlowIo, move || {
            let _ = tx.send(sought_fs::run_worker_job(f));
        }) {
            Ok(_job) => rx.await.unwrap_or(Err(WorkerError::NoResponse)),
            Err(error) => Err(error),
        };
        result.unwrap_or_else(fallback)
    })
}

pub(crate) fn run_preview_worker(
    generation: u64,
    work: impl FnOnce() -> PreviewEvent + Send + 'static,
) -> Task<PreviewEvent> {
    run_on_worker(work, move |error| PreviewEvent::LoadError {
        generation,
        message: error.to_string(),
    })
}

/// Scroll a viewer's `scrollable` both immediately and once more after the next layout pass
/// (~30 ms on a worker thread) so restored scroll offsets survive `Loading → Ready` transitions
/// and newly opened `F3` windows where Iced has not yet mounted the `scrollable` widget.
pub(crate) fn deferred_scroll_to(
    scroll_id: &str,
    generation: u64,
    x: f32,
    y: f32,
) -> Task<PreviewEvent> {
    let immediate = iced::widget::operation::scroll_to(
        iced::widget::Id::from(scroll_id.to_string()),
        iced::widget::operation::AbsoluteOffset { x, y },
    );
    let delayed = run_on_worker(
        move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            PreviewEvent::ApplyScroll { generation, x, y }
        },
        move |_| PreviewEvent::ApplyScroll { generation, x, y },
    );
    Task::batch([immediate, delayed])
}

/// Read an initial chunk for Text or Hex viewers on the shared worker pool.
pub fn read_chunk_task(
    ctx: &PreviewContext,
    offset: u64,
    chunk_bytes: usize,
) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path = ctx.path.clone();
    let cancel = Arc::clone(&ctx.cancel);
    let generation = ctx.generation;
    run_preview_worker(generation, move || {
        if cancel.load(Ordering::Acquire) {
            return PreviewEvent::LoadError {
                generation,
                message: "Cancelled".to_string(),
            };
        }
        match read_chunk_sync(fs.as_ref(), &path, offset, chunk_bytes, &cancel) {
            Ok((bytes, total_size, eof, seekable)) => PreviewEvent::ChunkLoaded {
                generation,
                offset,
                bytes,
                total_size,
                eof,
                seekable,
            },
            Err(message) => PreviewEvent::LoadError { generation, message },
        }
    })
}

pub(crate) fn read_chunk_sync(
    fs: &dyn FileSystem,
    path: &std::path::Path,
    offset: u64,
    chunk_bytes: usize,
    cancel: &Arc<AtomicBool>,
) -> Result<(Vec<u8>, Option<u64>, bool, bool), String> {
    let context = sought_fs::RequestContext::default().with_cancellation(Arc::clone(cancel));
    context.check_cancelled().map_err(|_| "Cancelled".to_string())?;
    let total_size = match fs.lookup_metadata(path, &context) {
        Ok(Some(metadata)) => metadata.size.exact(),
        Ok(None) => None,
        Err(error) if error.kind == sought_fs::LookupErrorKind::Unsupported => {
            fs.file_size(path).ok().filter(|size| *size > 0)
        }
        // Opening the reader provides the actionable error for this read.
        Err(_) => None,
    };
    context.check_cancelled().map_err(|_| "Cancelled".to_string())?;
    let seek_handle = fs.open_read_seek(path)?;
    let seekable = seek_handle.is_some();

    let mut reader: Box<dyn Read + Send> = if let Some(mut seeker) = seek_handle {
        if offset > 0 {
            seeker
                .seek(SeekFrom::Start(offset))
                .map_err(|err| format!("Cannot seek to offset {offset}: {err}"))?;
        }
        seeker
    } else {
        let mut sequential = fs.open_read(path)?;
        if offset > 0 {
            let mut remaining = offset;
            let mut discard = [0u8; 32 * 1024];
            while remaining > 0 {
                if cancel.load(Ordering::Acquire) {
                    return Err("Cancelled".to_string());
                }
                let want = (remaining as usize).min(discard.len());
                let n = sequential
                    .read(&mut discard[..want])
                    .map_err(|err| format!("Read error while skipping: {err}"))?;
                if n == 0 {
                    return Ok((Vec::new(), total_size, true, false));
                }
                remaining -= n as u64;
            }
        }
        sequential
    };

    let mut buf = Vec::with_capacity(chunk_bytes.min(512 * 1024));
    let mut temp = [0u8; 32 * 1024];
    let mut remaining = chunk_bytes;
    let mut eof = false;

    while remaining > 0 {
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }
        let want = remaining.min(temp.len());
        let n = reader
            .read(&mut temp[..want])
            .map_err(|err| format!("Read error: {err}"))?;
        if n == 0 {
            eof = true;
            break;
        }
        buf.extend_from_slice(&temp[..n]);
        remaining -= n;
    }

    if !eof
        && let Some(total) = total_size
        && offset.saturating_add(buf.len() as u64) >= total
    {
        eof = true;
    }

    Ok((buf, total_size, eof, seekable))
}

/// Stream a full document (Image, Markdown, PDF) off the UI thread in 64 KiB chunks with
/// cancellation and a configurable `max_bytes` safety cap.
pub fn load_document_task(ctx: &PreviewContext, force_override: bool) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path: PathBuf = ctx.path.clone();
    let cancel = Arc::clone(&ctx.cancel);
    let generation = ctx.generation;
    let max_bytes = (ctx.config.clamped_max_auto_load_mb() as u64) * 1024 * 1024;

    use iced::futures::{SinkExt, StreamExt, executor::block_on, stream};

    let produce = move |mut tx: iced::futures::channel::mpsc::Sender<PreviewEvent>| {
        if cancel.load(Ordering::Acquire) || tx.is_closed() {
            return;
        }
        let total_size = fs.file_size(&path).ok();
        if !force_override
            && let Some(size) = total_size
            && size > max_bytes
        {
            let _ = block_on(tx.send(PreviewEvent::DocumentTooLarge {
                generation,
                file_size: size,
                limit_bytes: max_bytes,
            }));
            return;
        }

        let mut reader = match fs.open_read(&path) {
            Ok(r) => r,
            Err(message) => {
                let _ = block_on(tx.send(PreviewEvent::LoadError { generation, message }));
                return;
            }
        };

        let initial_cap = total_size
            .map(|s| (s.min(max_bytes) as usize).min(64 * 1024 * 1024))
            .unwrap_or(0);
        let mut bytes = Vec::with_capacity(initial_cap);
        let mut chunk = vec![0u8; DOCUMENT_READ_STEP];
        let mut last_report = 0u64;

        loop {
            if cancel.load(Ordering::Acquire) || tx.is_closed() {
                return;
            }
            let n = match reader.read(&mut chunk) {
                Ok(n) => n,
                Err(err) => {
                    let _ = block_on(tx.send(PreviewEvent::LoadError {
                        generation,
                        message: format!("Read error: {err}"),
                    }));
                    return;
                }
            };
            if n == 0 {
                break;
            }
            let next_len = bytes.len() as u64 + n as u64;
            if !force_override && next_len > max_bytes {
                let _ = block_on(tx.send(PreviewEvent::DocumentTooLarge {
                    generation,
                    file_size: total_size.unwrap_or(next_len),
                    limit_bytes: max_bytes,
                }));
                return;
            }
            bytes.extend_from_slice(&chunk[..n]);
            if next_len - last_report >= DOCUMENT_PROGRESS_STEP {
                last_report = next_len;
                let _ = tx.try_send(PreviewEvent::DocumentProgress {
                    generation,
                    bytes_loaded: next_len,
                    total_size,
                });
            }
        }

        if !cancel.load(Ordering::Acquire) {
            let _ = block_on(tx.send(PreviewEvent::DocumentLoaded { generation, bytes }));
        }
    };
    let failed = move |error: WorkerError| PreviewEvent::LoadError {
        generation,
        message: error.to_string(),
    };
    Task::stream(stream::once(async move {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        match spawn_worker(WorkerLane::Stream, move || {
            let sender = tx.clone();
            if let Err(error) = sought_fs::run_worker_job(|| produce(sender)) {
                let _ = block_on(tx.send(failed(error)));
            }
        }) {
            Ok(job) => rx.map(move |event| {
                let _keep_alive = &job;
                event
            }).left_stream(),
            Err(error) => stream::iter([failed(error)]).right_stream(),
        }
    }).flatten())

}

/// Read up to `sample_len` bytes from the start of a file to sniff binary vs text content.
pub fn sniff_binary_sample(
    fs: &Arc<dyn FileSystem>,
    path: &std::path::Path,
    sample_len: usize,
) -> Option<Vec<u8>> {
    sniff_binary_sample_ref(fs.as_ref(), path, sample_len)
}

pub(crate) fn sniff_binary_sample_ref(
    fs: &dyn FileSystem,
    path: &std::path::Path,
    sample_len: usize,
) -> Option<Vec<u8>> {
    let mut reader = fs.open_read(path).ok()?;
    let mut buf = vec![0u8; sample_len];
    let n = reader.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(buf)
}

const SEARCH_SNIPPET_MAX_CHARS: usize = 160;
const SEARCH_SNIPPET_CONTEXT_CHARS: usize = 40;

fn sanitize_snippet(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(SEARCH_SNIPPET_MAX_CHARS));
    for ch in raw.chars().take(SEARCH_SNIPPET_MAX_CHARS) {
        match ch {
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

#[cfg(any(feature = "pdf", feature = "html", test))]
fn excerpt_around(haystack: &str, match_start: usize, match_len: usize) -> String {
    let before = &haystack[..match_start];
    let start = before
        .char_indices()
        .rev()
        .nth(SEARCH_SNIPPET_CONTEXT_CHARS)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let after_start = (match_start + match_len).min(haystack.len());
    let after = &haystack[after_start..];
    let end_rel = after
        .char_indices()
        .nth(SEARCH_SNIPPET_CONTEXT_CHARS + 20)
        .map(|(i, _)| i)
        .unwrap_or(after.len());
    let end = after_start + end_rel;
    // Clamp excerpt to the enclosing line if newlines are nearby.
    let line_start = haystack[start..match_start]
        .rfind('\n')
        .map(|i| start + i + 1)
        .unwrap_or(start);
    let line_end = haystack[after_start..end]
        .find('\n')
        .map(|i| after_start + i)
        .unwrap_or(end);
    sanitize_snippet(&haystack[line_start..line_end])
}

/// Find occurrences of `query` inside an in-memory UTF-8 string (used by PDF/HTML search).
#[cfg(any(feature = "pdf", feature = "html", test))]
pub(crate) fn search_in_str(
    text: &str,
    query: &SearchQuery,
    location: Option<usize>,
    matches: &mut Vec<SearchMatch>,
) -> bool {
    if query.text.is_empty() || query.max_matches == 0 || matches.len() >= query.max_matches {
        return matches.len() >= query.max_matches && query.max_matches > 0;
    }

    if query.case_sensitive {
        let needle = query.text.as_str();
        let mut start = 0usize;
        while let Some(rel) = text[start..].find(needle) {
            let pos = start + rel;
            matches.push(SearchMatch {
                byte_offset: None,
                location,
                snippet: excerpt_around(text, pos, needle.len()),
            });
            if matches.len() >= query.max_matches {
                return true;
            }
            start = pos + needle.len().max(1);
        }
    } else {
        let needle_lower = query.text.to_ascii_lowercase();
        let text_lower = text.to_ascii_lowercase();
        let mut start = 0usize;
        while let Some(rel) = text_lower[start..].find(&needle_lower) {
            let pos = start + rel;
            matches.push(SearchMatch {
                byte_offset: None,
                location,
                snippet: excerpt_around(text, pos, needle_lower.len().min(text.len() - pos)),
            });
            if matches.len() >= query.max_matches {
                return true;
            }
            start = pos + needle_lower.len().max(1);
        }
    }
    false
}

/// Stream-search a UTF-8 file in chunks through `fs`, handling matches that span chunk boundaries.
pub fn search_utf8_stream(
    fs: &dyn FileSystem,
    path: &std::path::Path,
    query: &SearchQuery,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    if query.text.is_empty() || query.max_matches == 0 {
        return Ok(SearchOutcome::Matches {
            matches: Vec::new(),
            truncated: false,
        });
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Cancelled".to_string());
    }

    let mut reader = fs.open_read(path)?;
    let needle = if query.case_sensitive {
        query.text.as_bytes().to_vec()
    } else {
        query.text.to_ascii_lowercase().into_bytes()
    };
    let overlap = needle.len().saturating_sub(1);

    let mut matches = Vec::new();
    let mut truncated = false;
    let mut chunk = vec![0u8; DOCUMENT_READ_STEP];
    let mut window = Vec::with_capacity(DOCUMENT_READ_STEP + overlap);
    let mut total_read: u64 = 0;
    let mut line_at_window_start: usize = 1;
    let mut window_file_offset: u64 = 0;
    let mut last_match_end_global: u64 = 0;

    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }
        let max_to_read = match query.max_bytes {
            Some(cap) => {
                if total_read >= cap {
                    // Only mark truncated if unread bytes remain past `cap`.
                    let mut probe = [0u8; 1];
                    match reader.read(&mut probe) {
                        Ok(0) => {}
                        Ok(_) => truncated = true,
                        Err(err) => return Err(format!("Read error: {err}")),
                    }
                    break;
                }
                (cap - total_read).min(chunk.len() as u64) as usize
            }
            None => chunk.len(),
        };
        let n = reader
            .read(&mut chunk[..max_to_read])
            .map_err(|err| format!("Read error: {err}"))?;
        if n == 0 {
            break;
        }
        total_read += n as u64;
        window.extend_from_slice(&chunk[..n]);

        let search_buf: std::borrow::Cow<'_, [u8]> = if query.case_sensitive {
            std::borrow::Cow::Borrowed(&window)
        } else {
            std::borrow::Cow::Owned(window.iter().map(|b| b.to_ascii_lowercase()).collect())
        };

        let mut pos = 0usize;
        let mut nl_scanned_to = 0usize;
        let mut nl_count_in_window = 0usize;
        while pos + needle.len() <= search_buf.len() {
            if let Some(rel) = find_bytes(&search_buf[pos..], &needle) {
                let idx = pos + rel;
                let global_offset = window_file_offset + idx as u64;
                if global_offset >= last_match_end_global {
                    nl_count_in_window += window[nl_scanned_to..idx]
                        .iter()
                        .filter(|&&b| b == b'\n')
                        .count();
                    nl_scanned_to = idx;
                    let line_num = line_at_window_start + nl_count_in_window;
                    let snippet = snippet_from_bytes(&window, idx, needle.len());
                    matches.push(SearchMatch {
                        byte_offset: Some(global_offset),
                        location: Some(line_num),
                        snippet,
                    });
                    last_match_end_global = global_offset + needle.len() as u64;
                    if matches.len() >= query.max_matches {
                        truncated = true;
                        break;
                    }
                }
                pos = idx + needle.len().max(1);
            } else {
                break;
            }
        }

        if truncated {
            break;
        }

        if window.len() > overlap {
            let keep_from = window.len() - overlap;
            let dropped = &window[..keep_from];
            line_at_window_start += dropped.iter().filter(|&&b| b == b'\n').count();
            window_file_offset += keep_from as u64;
            window.drain(..keep_from);
        }
    }

    Ok(SearchOutcome::Matches { matches, truncated })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn snippet_from_bytes(buf: &[u8], match_idx: usize, match_len: usize) -> String {
    let start = match_idx.saturating_sub(SEARCH_SNIPPET_CONTEXT_CHARS);
    let end = (match_idx + match_len + SEARCH_SNIPPET_CONTEXT_CHARS).min(buf.len());
    let line_start = buf[start..match_idx]
        .iter()
        .rposition(|&b| b == b'\n')
        .map(|i| start + i + 1)
        .unwrap_or(start);
    let line_end = buf[match_idx + match_len..end]
        .iter()
        .position(|&b| b == b'\n')
        .map(|i| match_idx + match_len + i)
        .unwrap_or(end);
    let raw = String::from_utf8_lossy(&buf[line_start..line_end]);
    sanitize_snippet(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::MockFs;

    #[test]
    fn read_chunk_seek_and_eof() {
        let fs = MockFs::new(true);
        let data: Vec<u8> = (0u8..=255).cycle().take(1024).collect();
        fs.add_file("/data.bin", data.clone());
        let cancel = Arc::new(AtomicBool::new(false));

        let (chunk, total, eof, seekable) =
            read_chunk_sync(&fs, std::path::Path::new("/data.bin"), 0, 256, &cancel).unwrap();
        assert_eq!(chunk, &data[..256]);
        assert_eq!(total, Some(1024));
        assert!(!eof);
        assert!(seekable);

        let (jumped, _, eof2, _) =
            read_chunk_sync(&fs, std::path::Path::new("/data.bin"), 900, 256, &cancel).unwrap();
        assert_eq!(jumped, &data[900..1024]);
        assert!(eof2);
    }

    #[test]
    fn unknown_or_estimated_length_does_not_end_preview_early() {
        let fs = MockFs::new(true);
        let path = std::path::Path::new("/generated");
        fs.add_file(path, b"still producing bytes".to_vec());
        let cancel = Arc::new(AtomicBool::new(false));

        for hint in [sought_fs::SizeHint::Unknown, sought_fs::SizeHint::Estimated(0)] {
            fs.set_metadata_size_hint(path, hint);
            let (bytes, total, eof, _) = read_chunk_sync(&fs, path, 0, 5, &cancel).unwrap();
            assert_eq!(bytes, b"still");
            assert_eq!(total, None);
            assert!(!eof);
        }
    }

    #[test]
    fn read_chunk_respects_cancellation() {
        let fs = MockFs::new(true);
        fs.add_file("/file.txt", vec![b'a'; 1024]);
        let cancel = Arc::new(AtomicBool::new(true));
        let res = read_chunk_sync(&fs, std::path::Path::new("/file.txt"), 0, 512, &cancel);
        assert_eq!(res.unwrap_err(), "Cancelled");
        assert_eq!(fs.metadata_lookup_count(), 0);
    }

    #[test]
    fn search_utf8_stream_handles_case_chunk_boundaries_and_limits() {
        let fs = MockFs::new(true);
        let mut content = vec![b'a'; DOCUMENT_READ_STEP - 3];
        content.extend_from_slice(b"needle\nSecond line Needle here\n");
        fs.add_file("/big.txt", content);
        let cancel = AtomicBool::new(false);

        // Case-insensitive search catches both chunk-spanning match and second line.
        let q = SearchQuery::new("NEEDLE");
        let outcome = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q, &cancel).unwrap();
        match outcome {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(!truncated);
                assert_eq!(matches.len(), 2);
                assert_eq!(matches[0].location, Some(1));
                assert_eq!(matches[1].location, Some(2));
                assert!(matches[1].snippet.contains("Needle"));
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        // Case-sensitive search finds only exact match.
        let mut q_cs = SearchQuery::new("Needle");
        q_cs.case_sensitive = true;
        let outcome = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q_cs, &cancel).unwrap();
        match outcome {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(!truncated);
                assert_eq!(matches.len(), 1);
                assert_eq!(matches[0].location, Some(2));
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        // max_matches truncation.
        let mut q_lim = SearchQuery::new("needle");
        q_lim.max_matches = 1;
        let outcome = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q_lim, &cancel).unwrap();
        match outcome {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(truncated);
                assert_eq!(matches.len(), 1);
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        // max_bytes truncation.
        let mut q_bytes = SearchQuery::new("needle");
        q_bytes.max_bytes = Some(1024);
        let outcome = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q_bytes, &cancel).unwrap();
        match outcome {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(truncated);
                assert!(matches.is_empty());
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        // max_bytes equal to exact file length must NOT report truncated.
        let mut q_exact = SearchQuery::new("needle");
        q_exact.max_bytes = Some((DOCUMENT_READ_STEP - 3 + b"needle\nSecond line Needle here\n".len()) as u64);
        let outcome = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q_exact, &cancel).unwrap();
        match outcome {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(!truncated);
                assert_eq!(matches.len(), 2);
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        // Cancellation.
        let cancelled = AtomicBool::new(true);
        let err = search_utf8_stream(&fs, std::path::Path::new("/big.txt"), &q, &cancelled).unwrap_err();
        assert_eq!(err, "Cancelled");
    }
}
