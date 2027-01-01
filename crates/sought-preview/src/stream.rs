use crate::registry::{PreviewContext, PreviewEvent};
use iced::Task;
use sought_fs::{spawn_worker, FileSystem, WorkerError, WorkerLane};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const DOCUMENT_READ_STEP: usize = 64 * 1024;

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

        let mut bytes = Vec::new();
        let mut chunk = [0u8; DOCUMENT_READ_STEP];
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
            if next_len - last_report >= 256 * 1024 {
                last_report = next_len;
                if block_on(tx.send(PreviewEvent::DocumentProgress {
                    generation,
                    bytes_loaded: next_len,
                    total_size,
                })).is_err()
                {
                    return;
                }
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
    let mut reader = fs.open_read(path).ok()?;
    let mut buf = vec![0u8; sample_len];
    let n = reader.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(buf)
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
}
