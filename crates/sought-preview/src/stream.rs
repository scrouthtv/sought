use crate::registry::{PreviewContext, PreviewEvent};
use iced::Task;
use sought_fs::{
    ByteSource, EntryMetadata, LookupError, LookupErrorKind, ReadAt, RequestContext, RequestIntent,
    WorkerError, WorkerLane, spawn_worker,
};
use std::sync::Mutex;
use std::sync::atomic::Ordering;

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

const PREFIX_BYTES: usize = 4096;

#[derive(Default)]
pub(crate) struct ReadSession {
    source: Option<ByteSource>,
    metadata: Option<Option<EntryMetadata>>,
    /// A document with unknown length reached the configured cap. Resume at the same
    /// cursor only if the user confirms the larger load.
    document_prefix: Vec<u8>,
    /// Bytes read to select Text or Hex. Keep only the prefix for replay.
    prefix: Vec<u8>,
    /// Unknown after a failed read that may have consumed part of the underlying stream.
    position: Option<u64>,
    eof: bool,
}

impl ReadSession {
    fn metadata(
        &mut self,
        ctx: &PreviewContext,
        request: &RequestContext,
    ) -> Result<Option<&EntryMetadata>, LookupError> {
        request.check_cancelled()?;
        if self.metadata.is_some() {
            return Ok(self.metadata.as_ref().and_then(Option::as_ref));
        }
        let metadata = match ctx.fs.lookup_metadata(&ctx.path, request) {
            Ok(metadata) => metadata,
            Err(error) if error.kind == LookupErrorKind::Unsupported => None,
            // An explicit open checks actual access. Automatic work does not retry a denial.
            Err(error)
                if ctx.intent != RequestIntent::Hover
                    && error.kind != LookupErrorKind::Cancelled =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        if let Some(entry) = &metadata
            && !entry.allows_preview_content(ctx.intent)
        {
            let message = if entry.flags.special.is_some() {
                "Preview unavailable for this special file"
            } else {
                "Automatic preview unavailable. Press F3 to open the file explicitly."
            };
            return Err(LookupError::new(LookupErrorKind::Unsupported, message));
        }
        self.metadata = Some(metadata);
        Ok(self.metadata.as_ref().and_then(Option::as_ref))
    }

    fn open(&mut self, ctx: &PreviewContext, request: &RequestContext) -> Result<(), LookupError> {
        request.check_cancelled()?;
        if self.source.is_some() {
            return Ok(());
        }
        let metadata = self.metadata(ctx, request)?;
        self.source = Some(ctx.fs.open_byte_source(&ctx.path, metadata, request)?);
        self.position = Some(0);
        Ok(())
    }

    fn forward(&mut self, buf: &mut [u8], request: &RequestContext) -> Result<usize, LookupError> {
        let position = self.position.ok_or_else(restart_unavailable)?;
        let source = self
            .source
            .as_mut()
            .expect("session must be opened before reading");
        source.check_access(request)?;
        self.position = None;
        let count = source.read(buf, request)?;
        self.position = Some(position + count as u64);
        self.eof = count == 0;
        Ok(count)
    }

    fn sniff(
        &mut self,
        ctx: &PreviewContext,
        request: &RequestContext,
    ) -> Result<bool, LookupError> {
        self.open(ctx, request)?;
        self.source
            .as_ref()
            .expect("session must be opened before reading")
            .check_access(request)?;
        if self.position != Some(self.prefix.len() as u64) {
            return Ok(crate::registry::is_likely_binary(&self.prefix));
        }
        let mut sample = [0; PREFIX_BYTES];
        while self.prefix.len() < sample.len() && !self.eof {
            let want = sample.len() - self.prefix.len();
            let count = self.forward(&mut sample[..want], request)?;
            self.prefix.extend_from_slice(&sample[..count]);
        }
        Ok(crate::registry::is_likely_binary(&self.prefix))
    }

    fn read_chunk(
        &mut self,
        ctx: &PreviewContext,
        request: &RequestContext,
        offset: u64,
        chunk_bytes: usize,
    ) -> Result<Chunk, LookupError> {
        self.open(ctx, request)?;
        let source = self
            .source
            .as_ref()
            .expect("session must be opened before reading");
        source.check_access(request)?;
        let total_size = source.hints().length.exact();
        let positional = source.read_at();
        let seekable = source.can_seek() || positional.is_some();

        let mut bytes = Vec::with_capacity(chunk_bytes.min(512 * 1024));
        let replay = if self.document_prefix.is_empty() {
            &self.prefix
        } else {
            &self.document_prefix
        };
        if offset < replay.len() as u64 {
            let start = offset as usize;
            let end = start.saturating_add(chunk_bytes).min(replay.len());
            bytes.extend_from_slice(&replay[start..end]);
        }

        let mut position = offset.saturating_add(bytes.len() as u64);
        let mut eof = self.eof && self.position == Some(position);
        let mut temp = [0u8; 32 * 1024];
        while bytes.len() < chunk_bytes && !eof && !total_size.is_some_and(|size| position >= size)
        {
            let want = (chunk_bytes - bytes.len()).min(temp.len());
            let buf = &mut temp[..want];
            let count = if self.position == Some(position) {
                self.forward(buf, request)?
            } else if let Some(reader) = &positional {
                reader.read_at(position, buf, request)?
            } else {
                let source = self
                    .source
                    .as_mut()
                    .expect("session must be opened before reading");
                if !source.can_seek() {
                    return Err(restart_unavailable());
                }
                self.position = None;
                source.seek_to(position, request)?;
                self.position = Some(position);
                self.forward(buf, request)?
            };
            eof = count == 0;
            position = position.saturating_add(count as u64);
            bytes.extend_from_slice(&temp[..count]);
        }
        self.source
            .as_ref()
            .expect("session must be opened before reading")
            .check_access(request)?;
        Ok(Chunk {
            bytes,
            total_size,
            eof: eof || total_size.is_some_and(|size| position >= size),
            seekable,
        })
    }

    fn total_size(
        &mut self,
        ctx: &PreviewContext,
        request: &RequestContext,
    ) -> Result<Option<u64>, LookupError> {
        if let Some(source) = &self.source {
            source.check_access(request)?;
            return Ok(source.hints().length.exact());
        }
        if let Some(size) = self
            .metadata(ctx, request)?
            .and_then(|entry| entry.size.exact())
        {
            return Ok(Some(size));
        }
        self.open(ctx, request)?;
        Ok(self
            .source
            .as_ref()
            .and_then(|source| source.hints().length.exact()))
    }
}

fn restart_unavailable() -> LookupError {
    LookupError::new(
        LookupErrorKind::Unsupported,
        "This stream cannot go back to those bytes. The preview mode is unavailable.",
    )
}

fn request(ctx: &PreviewContext) -> RequestContext {
    RequestContext::new(ctx.intent, Default::default()).with_cancellation(ctx.cancel.clone())
}

fn with_session<T>(
    ctx: &PreviewContext,
    work: impl FnOnce(&mut ReadSession, &RequestContext) -> Result<T, LookupError>,
) -> Result<T, LookupError> {
    let request = request(ctx);
    request.check_cancelled()?;
    let mut session = ctx
        .session
        .lock()
        .map_err(|_| LookupError::new(LookupErrorKind::Other, "Preview reader failed"))?;
    request.check_cancelled()?;
    work(&mut session, &request)
}

pub(crate) fn new_session() -> std::sync::Arc<Mutex<ReadSession>> {
    Default::default()
}

pub(crate) fn sniff_binary_sample(ctx: &PreviewContext) -> Result<bool, LookupError> {
    with_session(ctx, |session, request| session.sniff(ctx, request))
}

pub(crate) struct Chunk {
    pub bytes: Vec<u8>,
    pub total_size: Option<u64>,
    pub eof: bool,
    pub seekable: bool,
}

/// Read a chunk for Text or Hex viewers on the shared worker pool.
pub fn read_chunk_task(
    ctx: &PreviewContext,
    offset: u64,
    chunk_bytes: usize,
) -> Task<PreviewEvent> {
    let ctx = ctx.clone();
    let generation = ctx.generation;
    run_preview_worker(generation, move || {
        match read_chunk_sync(&ctx, offset, chunk_bytes) {
            Ok(chunk) => PreviewEvent::ChunkLoaded {
                generation,
                offset,
                bytes: chunk.bytes,
                total_size: chunk.total_size,
                eof: chunk.eof,
                seekable: chunk.seekable,
            },
            Err(error) => PreviewEvent::SourceError { generation, error },
        }
    })
}

pub(crate) fn read_chunk_sync(
    ctx: &PreviewContext,
    offset: u64,
    chunk_bytes: usize,
) -> Result<Chunk, LookupError> {
    with_session(ctx, |session, request| {
        session.read_chunk(ctx, request, offset, chunk_bytes)
    })
}

/// Stream a full document (Image, Markdown, PDF) off the UI thread in 64 KiB chunks with
/// cancellation and a configurable `max_bytes` safety cap.
pub fn load_document_task(ctx: &PreviewContext, force_override: bool) -> Task<PreviewEvent> {
    let ctx = ctx.clone();
    let generation = ctx.generation;
    let max_bytes = (ctx.config.clamped_max_auto_load_mb() as u64) * 1024 * 1024;

    use iced::futures::{SinkExt, StreamExt, executor::block_on, stream};

    let produce = move |mut tx: iced::futures::channel::mpsc::Sender<PreviewEvent>| {
        let emit_error = |tx: &mut iced::futures::channel::mpsc::Sender<PreviewEvent>,
                          error: LookupError| {
            let _ = block_on(tx.send(PreviewEvent::SourceError { generation, error }));
        };
        if ctx.cancel.load(Ordering::Acquire) || tx.is_closed() {
            return;
        }
        let mut total_size =
            match with_session(&ctx, |session, request| session.total_size(&ctx, request)) {
                Ok(size) => size,
                Err(error) => {
                    emit_error(&mut tx, error);
                    return;
                }
            };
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

        let mut bytes = if force_override {
            match with_session(&ctx, |session, request| {
                if let Some(source) = &session.source {
                    source.check_access(request)?;
                }
                Ok(std::mem::take(&mut session.document_prefix))
            }) {
                Ok(bytes) => bytes,
                Err(error) => {
                    emit_error(&mut tx, error);
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let mut last_report = bytes.len() as u64;
        loop {
            if ctx.cancel.load(Ordering::Acquire) || tx.is_closed() {
                return;
            }
            let offset = bytes.len() as u64;
            let want = if force_override {
                DOCUMENT_READ_STEP
            } else {
                (max_bytes - offset + 1).min(DOCUMENT_READ_STEP as u64) as usize
            };
            let chunk = match read_chunk_sync(&ctx, offset, want) {
                Ok(chunk) => chunk,
                Err(error) => {
                    emit_error(&mut tx, error);
                    return;
                }
            };
            total_size = chunk.total_size.or(total_size);
            let next_len = offset + chunk.bytes.len() as u64;
            bytes.extend_from_slice(&chunk.bytes);
            if !force_override && next_len > max_bytes {
                if with_session(&ctx, |session, _| {
                    session.document_prefix = bytes;
                    Ok(())
                })
                .is_err()
                {
                    return;
                }
                let _ = block_on(tx.send(PreviewEvent::DocumentTooLarge {
                    generation,
                    file_size: total_size.unwrap_or(next_len),
                    limit_bytes: max_bytes,
                }));
                return;
            }
            if chunk.eof {
                break;
            }
            if next_len - last_report >= 256 * 1024 {
                last_report = next_len;
                if block_on(tx.send(PreviewEvent::DocumentProgress {
                    generation,
                    bytes_loaded: next_len,
                    total_size,
                }))
                .is_err()
                {
                    return;
                }
            }
        }
        if !ctx.cancel.load(Ordering::Acquire) {
            let _ = block_on(tx.send(PreviewEvent::DocumentLoaded { generation, bytes }));
        }
    };
    let failed = move |error: WorkerError| PreviewEvent::LoadError {
        generation,
        message: error.to_string(),
    };
    Task::stream(
        stream::once(async move {
            let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
            match spawn_worker(WorkerLane::Stream, move || {
                let sender = tx.clone();
                if let Err(error) = sought_fs::run_worker_job(|| produce(sender)) {
                    let _ = block_on(tx.send(failed(error)));
                }
            }) {
                Ok(job) => rx
                    .map(move |event| {
                        let _keep_alive = &job;
                        event
                    })
                    .left_stream(),
                Err(error) => stream::iter([failed(error)]).right_stream(),
            }
        })
        .flatten(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_config::PreviewConfig;
    use sought_fs::{FileSystem, MockFs, MockSequentialFile, SizeHint};
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn context(fs: &MockFs, path: &str) -> PreviewContext {
        PreviewContext {
            fs: Arc::new(fs.clone()),
            path: path.into(),
            mime: None,
            size_bytes: None,
            config: PreviewConfig::default(),
            generation: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            scroll_id: "test".into(),
            intent: RequestIntent::Interactive,
            session: new_session(),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn background_mime_sniffs_only_cheap_regular_entries() {
        use sought_fs::{AccessCost, Residency, SpecialKind};

        let fs = MockFs::new(true);
        let request = RequestContext::new(RequestIntent::Background, Default::default());
        let path = "/unnamed-sample";
        fs.add_file(path, b"#!/bin/sh\necho sample\n");
        assert!(
            fs.detect_mime_background(Path::new(path), "unnamed-sample", false, &request)
                .is_some()
        );
        for (cost, residency, special) in [
            (AccessCost::Expensive, Residency::Resident, None),
            (AccessCost::Cheap, Residency::Partial, None),
            (
                AccessCost::Cheap,
                Residency::Resident,
                Some(SpecialKind::Fifo),
            ),
        ] {
            fs.set_preview_access(path, cost, residency, special);
            assert_eq!(
                fs.detect_mime_background(Path::new(path), "unnamed-sample", false, &request),
                None
            );
        }
    }

    #[test]
    fn read_chunk_seek_and_eof() {
        let fs = MockFs::new(true);
        let data: Vec<u8> = (0u8..=255).cycle().take(1024).collect();
        fs.add_file("/data.bin", data.clone());
        let ctx = context(&fs, "/data.bin");

        let chunk = read_chunk_sync(&ctx, 0, 256).unwrap();
        assert_eq!(chunk.bytes, &data[..256]);
        assert_eq!(chunk.total_size, Some(1024));
        assert!(!chunk.eof);
        assert!(chunk.seekable);

        let jumped = read_chunk_sync(&ctx, 900, 256).unwrap();
        assert_eq!(jumped.bytes, &data[900..1024]);
        assert!(jumped.eof);

        let backwards = read_chunk_sync(&ctx, 10, 5).unwrap();
        assert_eq!(backwards.bytes, &data[10..15]);
    }

    #[test]
    fn unknown_or_estimated_length_does_not_end_preview_early() {
        let fs = MockFs::new(true);
        let path = "/generated";
        fs.add_file(path, b"still producing bytes".to_vec());

        for hint in [SizeHint::Unknown, SizeHint::Estimated(0)] {
            fs.set_metadata_size_hint(Path::new(path), hint);
            let ctx = context(&fs, path);
            let chunk = read_chunk_sync(&ctx, 0, 5).unwrap();
            assert_eq!(chunk.bytes, b"still");
            assert_eq!(chunk.total_size, None);
            assert!(!chunk.eof);
        }
    }

    #[test]
    fn sniff_and_one_hundred_chunks_share_one_short_read_cursor() {
        let fs = MockFs::new(true);
        let path = "/one_shot";
        let stream = MockSequentialFile::default().with_max_read(179);
        let data: Vec<_> = (0u8..=250).cycle().take(100 * 1024).collect();
        fs.add_sequential_file(path, data.clone(), stream.clone());
        fs.set_metadata_size_hint(Path::new(path), SizeHint::Unknown);
        let ctx = context(&fs, path);
        assert!(sniff_binary_sample(&ctx).unwrap());

        let replay = read_chunk_sync(&ctx, 0, 1024).unwrap();
        assert_eq!(replay.bytes, data[..1024]);
        assert_eq!(stream.bytes_read(), PREFIX_BYTES as u64);

        for offset in (0..data.len()).step_by(1024) {
            let chunk = read_chunk_sync(&ctx, offset as u64, 1024).unwrap();
            assert_eq!(chunk.bytes, data[offset..offset + 1024]);
            assert!(!chunk.seekable);
        }

        assert!(read_chunk_sync(&ctx, data.len() as u64, 1024).unwrap().eof);
        assert_eq!(stream.bytes_read(), data.len() as u64);
        assert_eq!(stream.open_count(), 1);
        assert_eq!(fs.metadata_lookup_count(), 1);
        let error = read_chunk_sync(&ctx, 0, PREFIX_BYTES + 1).err().unwrap();
        assert_eq!(error.kind, LookupErrorKind::Unsupported);
    }

    #[test]
    fn sniff_fills_prefix_after_short_reads_and_observes_eof() {
        let fs = MockFs::new(true);
        let path = "/short";
        let stream = MockSequentialFile::default().with_max_read(3);
        fs.add_sequential_file(
            path,
            b"first text then \0 a sentinel".to_vec(),
            stream.clone(),
        );
        fs.set_metadata_size_hint(Path::new(path), SizeHint::Unknown);
        let ctx = context(&fs, path);
        assert!(sniff_binary_sample(&ctx).unwrap());
        let chunk = read_chunk_sync(&ctx, 0, 1024).unwrap();
        assert_eq!(chunk.bytes, b"first text then \0 a sentinel");
        assert!(chunk.eof);
        assert_eq!(stream.open_count(), 1);
    }

    #[test]
    fn read_chunk_respects_cancellation_before_lookup_and_inside_active_read() {
        let fs = MockFs::new(true);
        let path = "/file.txt";
        let stream = MockSequentialFile::default().with_read_hook(|active_request| {
            active_request.cancel();
            active_request.check_cancelled()
        });
        fs.add_sequential_file(path, vec![b'a'; 1024], stream.clone());
        let ctx = context(&fs, path);
        ctx.cancel.store(true, Ordering::Release);
        let error = read_chunk_sync(&ctx, 0, 512).err().unwrap();
        assert_eq!(error.kind, LookupErrorKind::Cancelled);
        assert_eq!(fs.metadata_lookup_count(), 0);

        let ctx = context(&fs, path);
        let error = read_chunk_sync(&ctx, 0, 512).err().unwrap();
        assert_eq!(error.kind, LookupErrorKind::Cancelled);
        assert!(ctx.cancel.load(Ordering::Acquire));
        assert_eq!(stream.open_count(), 1);
        assert_eq!(stream.bytes_read(), 0);
    }

    #[test]
    fn revoked_grant_denies_prefix_replay_and_subsequent_io() {
        let fs = MockFs::new(true);
        let path = "/file.txt";
        let stream = MockSequentialFile::default();
        fs.add_sequential_file(path, vec![b'a'; 8192], stream.clone());
        let ctx = context(&fs, path);
        assert!(!sniff_binary_sample(&ctx).unwrap());
        stream.revoke();
        for offset in [0, PREFIX_BYTES as u64] {
            let error = read_chunk_sync(&ctx, offset, 512).err().unwrap();
            assert_eq!(error.kind, LookupErrorKind::PermissionDenied);
        }
        assert_eq!(stream.bytes_read(), PREFIX_BYTES as u64);
        assert_eq!(stream.open_count(), 1);
        assert!(fs.stat_entry(Path::new(path)).is_ok());
    }
}
