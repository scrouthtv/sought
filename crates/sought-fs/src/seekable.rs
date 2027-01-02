use crate::{ByteSource, LookupError, LookupErrorKind, ReadAt, RequestContext};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const BLOCK: usize = 64 * 1024;
const WAIT_INTERVAL: Duration = Duration::from_millis(25);

/// A private, temporary object. Its owner is responsible for closing it on drop.
pub trait ScratchFile: Read + Write + Seek + Send {}
impl<T: Read + Write + Seek + Send> ScratchFile for T {}

pub trait ScratchStore: Send + Sync {
    fn open(&self) -> Result<Box<dyn ScratchFile>, LookupError>;
}

/// In-memory scratch for tests. The backing's scratch quota still applies.
pub struct MemoryScratch;

impl ScratchStore for MemoryScratch {
    fn open(&self) -> Result<Box<dyn ScratchFile>, LookupError> {
        Ok(Box::new(io::Cursor::new(Vec::new())))
    }
}

/// Limits for one backing. Scratch storage replaces, rather than adds to, the retained
/// in-memory prefix. A range fetch may hold up to four blocks of working storage.
#[derive(Clone, Copy, Debug)]
pub struct SeekPolicy {
    pub ram_bytes: usize,
    pub scratch_bytes: u64,
    pub depth: u16,
    pub max_depth: u16,
}

impl Default for SeekPolicy {
    fn default() -> Self {
        Self {
            ram_bytes: 2 * 1024 * 1024,
            scratch_bytes: 256 * 1024 * 1024,
            depth: 0,
            max_depth: 8,
        }
    }
}

/// One opened representation shared by independent parser cursors. The caller must
/// supply an opened revision-bound source, or attach a source check that rejects
/// changes. Handles are scoped to this source instance and are never globally cached.
#[derive(Clone)]
pub struct SeekableBacking(Arc<Backing>);

type AccessCheck = Arc<dyn Fn(&RequestContext) -> Result<(), LookupError> + Send + Sync>;

struct Backing {
    mode: Mode,
    access: AccessCheck,
    work: RequestContext,
    exact_length: Option<u64>,
    revision_check: Option<AccessCheck>,
}

enum Mode {
    Range(RangeBacking),
    Sequential(SequentialBacking),
}

struct PositionedSeek(Mutex<ByteSource>);

impl ReadAt for PositionedSeek {
    fn read_at(
        &self,
        offset: u64,
        buf: &mut [u8],
        context: &RequestContext,
    ) -> Result<usize, LookupError> {
        let mut source = self.0.lock().unwrap();
        source.seek_to(offset, context)?;
        source.read(buf, context)
    }
}

struct RangeBacking {
    source: Box<dyn ReadAt>,
    state: Mutex<RangeState>,
    ready: Condvar,
    capacity: usize,
}

#[derive(Default)]
struct RangeState {
    pages: BTreeMap<u64, (u64, Arc<[u8]>)>,
    pending: BTreeSet<u64>,
    clock: u64,
    failure: Option<LookupError>,
}

struct SequentialBacking {
    state: Mutex<SequentialState>,
    ready: Condvar,
    policy: SeekPolicy,
    scratch: Option<Arc<dyn ScratchStore>>,
}

struct SequentialState {
    producer: Option<ByteSource>,
    retained: Retained,
    length: u64,
    eof: bool,
    failure: Option<LookupError>,
}

enum Retained {
    Memory(Vec<u8>),
    Scratch {
        file: Box<dyn ScratchFile>,
        prefix: Vec<u8>,
        tail: Vec<u8>,
    },
}

fn limit(message: &str) -> LookupError {
    LookupError::new(LookupErrorKind::LimitExceeded, message)
}

impl SeekableBacking {
    /// Choose retention before any read. The backing-wide context governs shared
    /// producer work. Each cursor carries independent cancellation for its waits.
    pub fn new(
        source: ByteSource,
        policy: SeekPolicy,
        scratch: Option<Arc<dyn ScratchStore>>,
        work: RequestContext,
    ) -> Result<Self, LookupError> {
        Self::new_checked(source, policy, scratch, work, None)
    }

    pub(crate) fn new_checked(
        source: ByteSource,
        policy: SeekPolicy,
        scratch: Option<Arc<dyn ScratchStore>>,
        work: RequestContext,
        revision_check: Option<AccessCheck>,
    ) -> Result<Self, LookupError> {
        if policy.depth > policy.max_depth {
            return Err(limit("Seekable backing nesting limit exceeded"));
        }
        let exact_length = source.hints().length.exact();
        let access = Arc::new(source.access_check());
        let mode = if let Some(positioned) = source.read_at() {
            Mode::Range(RangeBacking::new(Box::new(positioned), policy.ram_bytes)?)
        } else if source.efficient_seek() {
            Mode::Range(RangeBacking::new(
                Box::new(PositionedSeek(Mutex::new(source))),
                policy.ram_bytes,
            )?)
        } else {
            let usable = if scratch.is_some() {
                policy.scratch_bytes.max(policy.ram_bytes as u64)
            } else {
                policy.ram_bytes as u64
            };
            if usable == 0 || exact_length.is_some_and(|length| length > usable) {
                return Err(limit(
                    "Seekable retention is too small; use a forward reader",
                ));
            }
            Mode::Sequential(SequentialBacking {
                state: Mutex::new(SequentialState {
                    producer: Some(source),
                    retained: Retained::Memory(Vec::new()),
                    length: 0,
                    eof: false,
                    failure: None,
                }),
                ready: Condvar::new(),
                policy,
                scratch,
            })
        };
        Ok(Self(Arc::new(Backing {
            mode,
            access,
            work,
            exact_length,
            revision_check,
        })))
    }

    pub fn cursor(&self, context: RequestContext) -> BackingCursor {
        BackingCursor {
            backing: self.clone(),
            context,
            position: 0,
            start: 0,
            length: self.0.exact_length,
            readahead: 1,
        }
    }

    pub fn slice(
        &self,
        start: u64,
        length: u64,
        context: RequestContext,
    ) -> io::Result<BackingCursor> {
        self.cursor(context).into_slice(start, length)
    }

    /// Cancel shared work and release cached or scratch data. Existing cursors
    /// fail on their next operation. Scoped consumers should call this on revocation.
    pub fn invalidate(&self) {
        self.0.work.cancel();
        self.0.discard(LookupError::new(
            LookupErrorKind::Cancelled,
            "Backing invalidated",
        ));
    }
}

impl Backing {
    fn check(&self, cursor: &RequestContext) -> Result<(), LookupError> {
        cursor.check_cancelled()?;
        let result = (self.access)(&self.work);
        if let Err(error) = &result {
            self.discard(error.clone());
        }
        result
    }

    fn discard(&self, error: LookupError) {
        match &self.mode {
            Mode::Range(range) => {
                let mut state = range.state.lock().unwrap();
                state.pages.clear();
                state.failure = Some(error);
                range.ready.notify_all();
            }
            Mode::Sequential(sequence) => {
                let mut state = sequence.state.lock().unwrap();
                state.failure = Some(error);
                state.retained = Retained::Memory(Vec::new());
                state.producer = None;
                sequence.ready.notify_all();
            }
        }
    }

    fn check_revision(&self) -> Result<(), LookupError> {
        if let Some(check) = &self.revision_check
            && let Err(error) = check(&self.work)
        {
            self.discard(error.clone());
            return Err(error);
        }
        Ok(())
    }

    fn read_at(
        &self,
        position: u64,
        buf: &mut [u8],
        cursor: &RequestContext,
        readahead: usize,
    ) -> Result<usize, LookupError> {
        self.check(cursor)?;
        let limit = self.exact_length.map_or(buf.len(), |length| {
            buf.len()
                .min(usize::try_from(length.saturating_sub(position)).unwrap_or(usize::MAX))
        });
        if limit == 0 {
            return Ok(0);
        }
        let n = match &self.mode {
            Mode::Range(range) => {
                let block_start = position / BLOCK as u64 * BLOCK as u64;
                let data = range.block(self, block_start, cursor, readahead)?;
                let start = (position - block_start) as usize;
                let n = limit.min(data.len().saturating_sub(start));
                if n != 0 {
                    buf[..n].copy_from_slice(&data[start..start + n]);
                }
                n
            }
            Mode::Sequential(sequence) => {
                sequence.read_at(self, position, &mut buf[..limit], cursor)?
            }
        };
        // This is also checked after copying cached bytes, including data loaded from scratch.
        if let Err(error) = self.check(cursor) {
            buf[..n].fill(0);
            return Err(error);
        }
        Ok(n)
    }

    fn length(&self, cursor: &RequestContext) -> Result<u64, LookupError> {
        self.check(cursor)?;
        if let Some(length) = self.exact_length {
            return Ok(length);
        }
        if let Mode::Sequential(sequence) = &self.mode {
            return sequence.advance(self, None, cursor);
        }
        let Mode::Range(range) = &self.mode else {
            unreachable!()
        };
        let mut start = 0u64;
        loop {
            let block = range.block(self, start, cursor, 1)?;
            let end = start
                .checked_add(block.len() as u64)
                .ok_or_else(|| limit("Length overflow"))?;
            if block.len() < BLOCK {
                return Ok(end);
            }
            start = end;
        }
    }
}

impl RangeBacking {
    fn new(source: Box<dyn ReadAt>, ram_bytes: usize) -> Result<Self, LookupError> {
        if ram_bytes < BLOCK {
            return Err(limit("Range backing needs at least one cache block"));
        }
        Ok(Self {
            source,
            state: Mutex::default(),
            ready: Condvar::new(),
            capacity: ram_bytes / BLOCK,
        })
    }

    fn block(
        &self,
        backing: &Backing,
        start: u64,
        cursor: &RequestContext,
        readahead: usize,
    ) -> Result<Arc<[u8]>, LookupError> {
        let mut offsets = loop {
            backing.check(cursor)?;
            let mut state = self.state.lock().unwrap();
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            state.clock = state.clock.wrapping_add(1);
            let clock = state.clock;
            if let Some((used, data)) = state.pages.get_mut(&start) {
                *used = clock;
                return Ok(data.clone());
            }
            if state.pending.len() < self.capacity && !state.pending.contains(&start) {
                let available = (self.capacity - state.pending.len()).min(readahead);
                let mut offsets = vec![start];
                for block in 1..available {
                    let Some(offset) = start.checked_add(block as u64 * BLOCK as u64) else {
                        break;
                    };
                    if state.pending.contains(&offset)
                        || state.pages.contains_key(&offset)
                        || backing.exact_length.is_some_and(|len| offset >= len)
                    {
                        break;
                    }
                    offsets.push(offset);
                }
                state.pending.extend(&offsets);
                break offsets;
            }
            drop(self.ready.wait_timeout(state, WAIT_INTERVAL).unwrap());
        };

        let result = (|| {
            let fit = |count: usize| {
                let available = backing
                    .exact_length
                    .unwrap_or(u64::MAX)
                    .saturating_sub(start);
                available.min((count * BLOCK) as u64) as usize
            };
            backing.check_revision()?;
            let mut block_limit = fit(offsets.len());
            if let Err(error) = backing.work.charge(block_limit as u64, 0) {
                if offsets.len() == 1 || error.kind != LookupErrorKind::LimitExceeded {
                    return Err(error);
                }
                let mut state = self.state.lock().unwrap();
                for offset in offsets.drain(1..) {
                    state.pending.remove(&offset);
                }
                self.ready.notify_all();
                drop(state);
                block_limit = fit(1);
                backing.work.charge(block_limit as u64, 0)?;
            }
            let mut buf = vec![0u8; block_limit];
            let mut filled = 0;
            while filled < block_limit {
                (backing.access)(&backing.work)?;
                let size = block_limit - filled;
                backing.work.charge(0, 1)?;
                let n = self.source.read_at(
                    start + filled as u64,
                    &mut buf[filled..],
                    &backing.work,
                )?;
                if n == 0 {
                    break;
                }
                if n > size {
                    return Err(LookupError::new(
                        LookupErrorKind::Other,
                        "Invalid positional read count",
                    ));
                }
                filled += n;
            }
            (backing.access)(&backing.work)?;
            backing.check_revision()?;
            buf.truncate(filled);
            Ok::<_, LookupError>(buf)
        })();

        let mut state = self.state.lock().unwrap();
        for offset in &offsets {
            state.pending.remove(offset);
        }
        let cached = match result {
            Ok(data) if state.failure.is_none() => {
                let clock = state.clock;
                let mut first = Arc::<[u8]>::from([]);
                for (i, offset) in offsets.into_iter().enumerate() {
                    let start = i * BLOCK;
                    if start >= data.len() {
                        break;
                    }
                    if state.pages.len() == self.capacity
                        && let Some((&oldest, _)) =
                            state.pages.iter().min_by_key(|(_, (used, _))| *used)
                    {
                        state.pages.remove(&oldest);
                    }
                    let end = (start + BLOCK).min(data.len());
                    let page = Arc::<[u8]>::from(&data[start..end]);
                    if i == 0 {
                        first = page.clone();
                    }
                    state.pages.insert(offset, (clock, page));
                }
                Ok(first)
            }
            Ok(_) => Err(state.failure.clone().unwrap()),
            Err(error) => {
                if matches!(
                    error.kind,
                    LookupErrorKind::SourceChanged
                        | LookupErrorKind::PermissionDenied
                        | LookupErrorKind::AuthenticationRequired
                ) {
                    state.pages.clear();
                    state.failure = Some(error.clone());
                }
                Err(error)
            }
        };
        self.ready.notify_all();
        cached
    }
}

impl SequentialBacking {
    fn advance(
        &self,
        backing: &Backing,
        target: Option<u64>,
        cursor: &RequestContext,
    ) -> Result<u64, LookupError> {
        loop {
            backing.check(cursor)?;
            let mut state = self.state.lock().unwrap();
            if let Some(error) = &state.failure {
                return Err(error.clone());
            }
            if state.eof
                || backing.exact_length == Some(state.length)
                || target.is_some_and(|target| state.length >= target)
            {
                return Ok(state.length);
            }
            let Some(mut producer) = state.producer.take() else {
                drop(self.ready.wait_timeout(state, WAIT_INTERVAL).unwrap());
                continue;
            };
            let length = state.length;
            drop(state);

            let maximum = if self.scratch.is_some() {
                self.policy.scratch_bytes.max(self.policy.ram_bytes as u64)
            } else {
                self.policy.ram_bytes as u64
            };
            let remaining = backing
                .exact_length
                .unwrap_or(u64::MAX)
                .min(maximum)
                .saturating_sub(length)
                .min(backing.work.remaining_bytes());
            let want = remaining.min(BLOCK as u64) as usize;
            let mut buffer = vec![0; want];
            let result = (|| {
                backing.check_revision()?;
                if want == 0 {
                    if backing.exact_length.is_some() {
                        return Err(limit("Seekable backing byte or retention limit exceeded"));
                    }
                    // An unknown-length stream may end exactly at the budget. The
                    // EOF probe costs one operation and charges no decoded bytes
                    // unless it finds data. A nonempty probe fails the backing.
                    backing.work.charge(0, 1)?;
                    if producer.read(&mut [0], &backing.work)? != 0 {
                        return Err(limit("Seekable backing byte or retention limit exceeded"));
                    }
                    backing.check_revision()?;
                    return Ok((0, length, true));
                }
                backing.work.charge(want as u64, 0)?;
                let mut filled = 0;
                let mut eof = false;
                while filled < want {
                    backing.work.charge(0, 1)?;
                    let n = producer.read(&mut buffer[filled..], &backing.work)?;
                    if n > want - filled {
                        return Err(LookupError::new(
                            LookupErrorKind::Other,
                            "Invalid sequential read count",
                        ));
                    }
                    if n == 0 {
                        eof = true;
                        break;
                    }
                    filled += n;
                }
                backing.check_revision()?;
                let end = length
                    .checked_add(filled as u64)
                    .filter(|end| *end <= maximum)
                    .ok_or_else(|| limit("Seekable retention quota exhausted"))?;
                if eof && backing.exact_length.is_some_and(|length| length != end) {
                    return Err(LookupError::new(
                        LookupErrorKind::SourceChanged,
                        "Source ended before its declared length",
                    ));
                }
                Ok((filled, end, eof))
            })();

            let mut state = self.state.lock().unwrap();
            let result = match (state.failure.clone(), result) {
                (Some(error), _) => Err(error),
                (None, Ok((n, end, eof))) => {
                    state.eof = eof;
                    self.append(&mut state, &buffer[..n], end)
                }
                (None, Err(error)) => Err(error),
            };
            match result {
                Ok(()) if !state.eof => state.producer = Some(producer),
                Ok(()) => (),
                Err(error) => {
                    state.retained = Retained::Memory(Vec::new());
                    state.failure = Some(error);
                }
            }
            self.ready.notify_all();
        }
    }

    fn append(
        &self,
        state: &mut SequentialState,
        bytes: &[u8],
        end: u64,
    ) -> Result<(), LookupError> {
        let window = (self.policy.ram_bytes / 2).min(BLOCK);
        if end > self.policy.ram_bytes as u64
            && let Retained::Memory(past) = &mut state.retained
        {
            let mut scratch = self
                .scratch
                .as_ref()
                .ok_or_else(|| limit("Scratch unavailable"))?
                .open()?;
            scratch.write_all(past).map_err(scratch_error)?;
            let mut prefix = past[..window.min(past.len())].to_vec();
            prefix.extend_from_slice(&bytes[..bytes.len().min(window - prefix.len())]);
            let tail = past[past.len().saturating_sub(window)..].to_vec();
            state.retained = Retained::Scratch {
                file: scratch,
                prefix,
                tail,
            };
        }
        match &mut state.retained {
            Retained::Memory(past) => {
                past.reserve_exact(bytes.len());
                past.extend_from_slice(bytes);
            }
            Retained::Scratch { file, tail, .. } => {
                file.seek(SeekFrom::Start(state.length))
                    .map_err(scratch_error)?;
                file.write_all(bytes).map_err(scratch_error)?;
                let incoming = &bytes[bytes.len().saturating_sub(window)..];
                let surplus = (tail.len() + incoming.len()).saturating_sub(window);
                tail.drain(..surplus);
                tail.extend_from_slice(incoming);
            }
        }
        state.length = end;
        Ok(())
    }

    fn read_at(
        &self,
        backing: &Backing,
        pos: u64,
        buf: &mut [u8],
        cursor: &RequestContext,
    ) -> Result<usize, LookupError> {
        let target = pos
            .checked_add(1)
            .ok_or_else(|| limit("Read offset overflow"))?;
        self.advance(backing, Some(target), cursor)?;
        let mut state = self.state.lock().unwrap();
        if let Some(error) = &state.failure {
            return Err(error.clone());
        }
        let n = state.length.saturating_sub(pos).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        let length = state.length;
        match &mut state.retained {
            Retained::Memory(bytes) => {
                buf[..n].copy_from_slice(&bytes[pos as usize..pos as usize + n])
            }
            Retained::Scratch { file, prefix, tail } => {
                let tail_start = length - tail.len() as u64;
                if pos + n as u64 <= prefix.len() as u64 {
                    buf[..n].copy_from_slice(&prefix[pos as usize..pos as usize + n]);
                } else if pos >= tail_start {
                    let offset = (pos - tail_start) as usize;
                    buf[..n].copy_from_slice(&tail[offset..offset + n]);
                } else {
                    file.seek(SeekFrom::Start(pos)).map_err(scratch_error)?;
                    file.read_exact(&mut buf[..n]).map_err(scratch_error)?;
                }
            }
        }
        Ok(n)
    }
}

fn scratch_error(error: io::Error) -> LookupError {
    LookupError::new(
        LookupError::from_io(error).kind,
        "Private scratch I/O failed",
    )
}

fn io_error(error: LookupError) -> io::Error {
    // Interrupted would make read_exact blindly retry an already cancelled cursor.
    io::Error::other(error)
}

pub struct BackingCursor {
    backing: SeekableBacking,
    context: RequestContext,
    position: u64,
    start: u64,
    length: Option<u64>,
    readahead: usize,
}

impl BackingCursor {
    /// Slice offsets are relative to the beginning of this view, independent of its cursor.
    pub fn into_slice(mut self, offset: u64, length: u64) -> io::Result<Self> {
        let end = offset
            .checked_add(length)
            .filter(|end| self.length.is_none_or(|length| *end <= length));
        if end.and_then(|end| self.start.checked_add(end)).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Slice exceeds backing bounds",
            ));
        }
        self.start += offset;
        self.length = Some(length);
        self.position = 0;
        self.readahead = 1;
        Ok(self)
    }
}

impl Read for BackingCursor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.length.map_or(buf.len(), |len| {
            buf.len()
                .min(usize::try_from(len.saturating_sub(self.position)).unwrap_or(usize::MAX))
        });
        if n == 0 {
            return Ok(0);
        }
        let offset = self
            .start
            .checked_add(self.position)
            .ok_or_else(|| io_error(limit("Read offset overflow")))?;
        let read = self
            .backing
            .0
            .read_at(offset, &mut buf[..n], &self.context, self.readahead)
            .map_err(io_error)?;
        self.position = self
            .position
            .checked_add(read as u64)
            .ok_or_else(|| io_error(limit("Read offset overflow")))?;
        if offset / BLOCK as u64 != offset.saturating_add(read as u64) / BLOCK as u64 {
            self.readahead = (self.readahead * 2).min(4);
        }

        Ok(read)
    }
}

impl Seek for BackingCursor {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.backing.0.check(&self.context).map_err(io_error)?;
        let next = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => {
                let length = match self.length {
                    Some(length) => length,
                    None => self.backing.0.length(&self.context).map_err(io_error)?,
                };
                length.checked_add_signed(delta)
            }
        };
        let next =
            next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid seek offset"))?;
        if next != self.position {
            self.readahead = 1;
        }
        self.position = next;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ByteReader, ByteSourceHints, FileSystem, MockFs, MockSequentialFile, SizeHint};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    struct NoForward;

    impl ByteReader for NoForward {
        fn read(&mut self, _: &mut [u8], _: &RequestContext) -> Result<usize, LookupError> {
            panic!("range sources must not use the advancing cursor");
        }
    }

    struct Ranges {
        reads: AtomicUsize,
        signal: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl ReadAt for Ranges {
        fn read_at(
            &self,
            offset: u64,
            buf: &mut [u8],
            _: &RequestContext,
        ) -> Result<usize, LookupError> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if offset == BLOCK as u64 {
                self.signal.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }
            buf.fill((offset / BLOCK as u64) as u8);
            Ok(buf.len())
        }
    }

    #[test]
    fn concurrent_tail_probes_share_one_fetch_and_keep_the_prefix_readable() {
        let (signal, entered) = mpsc::channel();
        let (unblock, release) = mpsc::channel();
        let ranges = Arc::new(Ranges {
            reads: AtomicUsize::new(0),
            signal,
            release: Mutex::new(release),
        });
        let source = ByteSource::new(
            Box::new(NoForward),
            ByteSourceHints {
                length: SizeHint::Exact(2 * BLOCK as u64),
                ..Default::default()
            },
        )
        .with_read_at(ranges.clone());
        let source =
            SeekableBacking::new(source, SeekPolicy::default(), None, Default::default()).unwrap();
        let mut prefix = source.cursor(RequestContext::default());
        let mut byte = [0];
        prefix.read_exact(&mut byte).unwrap();
        let mut tail = source.cursor(RequestContext::default());
        tail.seek(SeekFrom::End(-2)).unwrap();
        assert_eq!(ranges.reads.load(Ordering::Relaxed), 1);

        std::thread::scope(|scope| {
            let first = scope.spawn(move || tail.read_exact(&mut [0]).unwrap());
            entered.recv_timeout(Duration::from_secs(5)).unwrap();
            let cancel = RequestContext::default();
            let mut other = source.cursor(cancel.clone());
            other.seek(SeekFrom::End(-50)).unwrap();
            let second = scope.spawn(move || other.read_exact(&mut [0]).unwrap_err());
            prefix.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [0]);
            cancel.cancel();
            assert_eq!(
                second
                    .join()
                    .unwrap()
                    .get_ref()
                    .unwrap()
                    .downcast_ref::<LookupError>()
                    .unwrap()
                    .kind,
                LookupErrorKind::Cancelled
            );
            unblock.send(()).unwrap();
            first.join().unwrap();
        });
        let mut another = source.cursor(Default::default());
        another.seek(SeekFrom::End(-500)).unwrap();
        another.read_exact(&mut byte).unwrap();
        assert_eq!(byte, [1]);
        assert_eq!(ranges.reads.load(Ordering::Relaxed), 2);
    }

    fn forward_source(len: usize) -> (ByteSource, MockSequentialFile) {
        let fs = MockFs::new(false);
        let fixture = MockSequentialFile::default().with_max_read(127);
        fs.add_sequential_file(
            "/data",
            (0..len).map(|n| (n % 251) as u8).collect(),
            fixture.clone(),
        );
        let request = RequestContext::default();
        let source = fs
            .open_byte_source(Path::new("/data"), None, &request)
            .unwrap();
        (source, fixture)
    }

    #[test]
    fn short_reads_spill_once_and_share_backward_seeks() {
        let (source, fixture) = forward_source(BLOCK * 2 + 17);
        let backing = SeekableBacking::new(
            source,
            SeekPolicy {
                ram_bytes: 512,
                ..Default::default()
            },
            Some(Arc::new(MemoryScratch)),
            Default::default(),
        )
        .unwrap();
        let mut probe = backing.cursor(Default::default());
        let end = probe.seek(SeekFrom::End(0)).unwrap();
        assert_eq!(end, (BLOCK * 2 + 17) as u64);
        for n in 1..100 {
            let offset = probe.seek(SeekFrom::End(-n)).unwrap();
            let mut bytes = [0];
            probe.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, [(offset % 251) as u8]);
        }
        let mut slice = backing
            .slice(10, 20, Default::default())
            .unwrap()
            .into_slice(5, 2)
            .unwrap();
        let mut result = Vec::new();
        slice.read_to_end(&mut result).unwrap();
        assert_eq!(result, [15, 16]);
        assert!(backing.slice(u64::MAX, 2, Default::default()).is_err());
        assert_eq!(fixture.open_count(), 1);
        assert_eq!(fixture.bytes_read(), end);
        let Mode::Sequential(sequence) = &backing.0.mode else {
            panic!("expected sequential backing")
        };
        assert!(matches!(&sequence.state.lock().unwrap().retained,
            Retained::Scratch { prefix, .. } if prefix.len() == 256 && prefix[0] == 0 && prefix[1] == 1));

        fixture.revoke();
        assert!(probe.seek(SeekFrom::Start(0)).is_err());
        let Mode::Sequential(sequence) = &backing.0.mode else {
            panic!("expected sequential backing")
        };
        assert!(
            matches!(&sequence.state.lock().unwrap().retained, Retained::Memory(bytes) if bytes.is_empty())
        );
    }

    #[test]
    fn explicitly_efficient_legacy_seek_needs_no_spool() {
        let source = ByteSource::legacy_seekable(
            Box::new(io::Cursor::new(vec![42; 4 * BLOCK])),
            ByteSourceHints {
                length: SizeHint::Exact(4 * BLOCK as u64),
                ..Default::default()
            },
        )
        .with_efficient_seek();
        let backing = SeekableBacking::new(
            source,
            SeekPolicy {
                ram_bytes: BLOCK,
                scratch_bytes: 0,
                ..Default::default()
            },
            None,
            Default::default(),
        )
        .unwrap();
        let mut cursor = backing.cursor(Default::default());
        cursor.seek(SeekFrom::End(-2)).unwrap();
        let mut buf = [0; 2];
        cursor.read_exact(&mut buf).unwrap();
        assert_eq!(buf, [42; 2]);
    }

    #[test]
    fn read_ahead_does_not_evict_for_unfunded_or_unfilled_blocks() {
        use crate::{RequestIntent, ResourceLimits};

        let work = RequestContext::new(
            RequestIntent::Interactive,
            ResourceLimits {
                bytes: Some(3 * BLOCK as u64),
                entries: None,
            },
        );
        let source = ByteSource::new(Box::new(NoForward), ByteSourceHints::default())
            .with_read_at(Arc::new(Zeros));
        let policy = SeekPolicy {
            ram_bytes: 4 * BLOCK,
            ..Default::default()
        };
        let backing = SeekableBacking::new(source, policy, None, work).unwrap();
        let Mode::Range(range) = &backing.0.mode else {
            panic!("expected range backing")
        };
        let cursor = RequestContext::default();
        for start in [0, BLOCK as u64] {
            range.block(&backing.0, start, &cursor, 1).unwrap();
        }
        range
            .block(&backing.0, 2 * BLOCK as u64, &cursor, 4)
            .unwrap();
        assert_eq!(range.state.lock().unwrap().pages.len(), 3);
        assert!(range.state.lock().unwrap().pending.is_empty());
        range.block(&backing.0, 0, &cursor, 1).unwrap();

        struct ShortRange;
        impl ReadAt for ShortRange {
            fn read_at(
                &self,
                offset: u64,
                buf: &mut [u8],
                _: &RequestContext,
            ) -> Result<usize, LookupError> {
                let n = buf
                    .len()
                    .min((BLOCK as u64 + 9).saturating_sub(offset) as usize);
                buf[..n].fill(42);
                Ok(n)
            }
        }
        let source = ByteSource::new(Box::new(NoForward), ByteSourceHints::default())
            .with_read_at(Arc::new(ShortRange));
        let backing = SeekableBacking::new(source, policy, None, Default::default()).unwrap();
        let Mode::Range(range) = &backing.0.mode else {
            panic!("expected range backing")
        };
        range.block(&backing.0, 0, &cursor, 4).unwrap();
        let state = range.state.lock().unwrap();
        assert_eq!(
            state.pages.keys().copied().collect::<Vec<_>>(),
            [0, BLOCK as u64]
        );
        assert_eq!(state.pages[&(BLOCK as u64)].1.len(), 9);
    }

    #[test]
    fn readahead_grows_on_forward_reads_and_resets_after_a_jump() {
        struct Log(Mutex<Vec<(u64, usize)>>);
        impl ReadAt for Log {
            fn read_at(
                &self,
                offset: u64,
                buf: &mut [u8],
                _: &RequestContext,
            ) -> Result<usize, LookupError> {
                self.0.lock().unwrap().push((offset, buf.len()));
                buf.fill(0);
                Ok(buf.len())
            }
        }
        let log = Arc::new(Log(Mutex::new(Vec::new())));
        let source = ByteSource::new(Box::new(NoForward), ByteSourceHints::default())
            .with_read_at(log.clone());
        let backing =
            SeekableBacking::new(source, SeekPolicy::default(), None, Default::default()).unwrap();
        let mut reader = backing.cursor(Default::default());
        let mut block = vec![0; BLOCK];
        for _ in 0..3 {
            reader.read_exact(&mut block).unwrap();
        }
        reader.seek(SeekFrom::Start(10 * BLOCK as u64)).unwrap();
        reader.read_exact(&mut block).unwrap();
        assert_eq!(
            *log.0.lock().unwrap(),
            [
                (0, BLOCK),
                (BLOCK as u64, BLOCK * 2),
                (10 * BLOCK as u64, BLOCK)
            ]
        );
    }

    struct TrackingScratch(Arc<AtomicUsize>);
    struct TrackedFile(io::Cursor<Vec<u8>>, Arc<AtomicUsize>);

    impl ScratchStore for TrackingScratch {
        fn open(&self) -> Result<Box<dyn ScratchFile>, LookupError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(TrackedFile(
                io::Cursor::new(Vec::new()),
                self.0.clone(),
            )))
        }
    }

    impl Drop for TrackedFile {
        fn drop(&mut self) {
            self.1.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl Read for TrackedFile {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for TrackedFile {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    impl Seek for TrackedFile {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.0.seek(position)
        }
    }

    #[test]
    fn invalidation_releases_scratch_with_live_cursors() {
        let (source, _) = forward_source(BLOCK * 2);
        let live = Arc::new(AtomicUsize::new(0));
        let backing = SeekableBacking::new(
            source,
            SeekPolicy {
                ram_bytes: 512,
                ..Default::default()
            },
            Some(Arc::new(TrackingScratch(live.clone()))),
            Default::default(),
        )
        .unwrap();
        let mut cursor = backing.cursor(Default::default());
        cursor.seek(SeekFrom::End(0)).unwrap();
        assert_eq!(live.load(Ordering::Relaxed), 1);
        backing.invalidate();
        assert_eq!(live.load(Ordering::Relaxed), 0);
        assert!(cursor.read_exact(&mut [0]).is_err());
    }

    #[test]
    fn exact_and_unknown_streams_can_end_at_the_byte_budget() {
        use crate::{RequestIntent, ResourceLimits};
        for size in [SizeHint::Exact(100), SizeHint::Unknown] {
            let fs = MockFs::new(false);
            let fixture = MockSequentialFile::default().with_max_read(17);
            fs.add_sequential_file("/data", vec![7; 100], fixture.clone());
            fs.set_metadata_size_hint(Path::new("/data"), size);
            let context = RequestContext::new(
                RequestIntent::Interactive,
                ResourceLimits {
                    bytes: Some(100),
                    entries: None,
                },
            );
            let metadata = fs.lookup_metadata(Path::new("/data"), &context).unwrap();
            let source = fs
                .open_byte_source(Path::new("/data"), metadata.as_ref(), &context)
                .unwrap();
            let backing = SeekableBacking::new(
                source,
                SeekPolicy {
                    ram_bytes: 100,
                    ..Default::default()
                },
                None,
                context,
            )
            .unwrap();
            let mut reader = backing.cursor(Default::default());
            assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), 100);
            reader.seek(SeekFrom::Start(0)).unwrap();
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, vec![7; 100]);
            assert_eq!(fixture.bytes_read(), 100);
        }
    }

    #[test]
    fn revision_lookup_failure_invalidates_other_cached_reads() {
        let log = Arc::new(AtomicBool::new(false));
        let check = log.clone();
        let source = ByteSource::new(Box::new(NoForward), ByteSourceHints::default())
            .with_read_at(Arc::new(Zeros));
        let backing = SeekableBacking::new_checked(
            source,
            SeekPolicy::default(),
            None,
            Default::default(),
            Some(Arc::new(move |_| {
                if check.load(Ordering::Relaxed) {
                    Err(LookupError::new(
                        LookupErrorKind::Other,
                        "legacy provider lost the backing entry",
                    ))
                } else {
                    Ok(())
                }
            })),
        )
        .unwrap();
        let mut first = backing.cursor(Default::default());
        first.read_exact(&mut [0]).unwrap();
        log.store(true, Ordering::Relaxed);
        let mut second = backing.cursor(Default::default());
        second.seek(SeekFrom::Start(BLOCK as u64)).unwrap();
        assert!(second.read_exact(&mut [0]).is_err());
        assert!(first.read_exact(&mut [0]).is_err());
    }

    struct Zeros;
    impl ReadAt for Zeros {
        fn read_at(
            &self,
            _: u64,
            buf: &mut [u8],
            _: &RequestContext,
        ) -> Result<usize, LookupError> {
            buf.fill(0);
            Ok(buf.len())
        }
    }

    #[test]
    fn exhausted_retention_cannot_return_a_truncated_file_as_eof() {
        let (source, fixture) = forward_source(100);
        let backing = SeekableBacking::new(
            source,
            SeekPolicy {
                ram_bytes: 32,
                ..Default::default()
            },
            None,
            Default::default(),
        )
        .unwrap();
        let error = backing
            .cursor(Default::default())
            .seek(SeekFrom::End(0))
            .unwrap_err();
        assert_eq!(
            error
                .get_ref()
                .unwrap()
                .downcast_ref::<LookupError>()
                .unwrap()
                .kind,
            LookupErrorKind::LimitExceeded
        );
        assert_eq!(fixture.bytes_read(), 33);
    }

    #[test]
    fn a_revision_change_discards_the_previously_cached_pages() {
        let (signal, _) = mpsc::channel();
        let (_, release) = mpsc::channel();
        let ranges = Arc::new(Ranges {
            reads: AtomicUsize::new(0),
            signal,
            release: Mutex::new(release),
        });
        let source =
            ByteSource::new(Box::new(NoForward), ByteSourceHints::default()).with_read_at(ranges);
        let changed = Arc::new(AtomicBool::new(false));
        let check = changed.clone();
        let backing = SeekableBacking::new_checked(
            source,
            SeekPolicy::default(),
            None,
            Default::default(),
            Some(Arc::new(move |_| {
                if check.load(Ordering::Relaxed) {
                    Err(LookupError::new(LookupErrorKind::SourceChanged, "changed"))
                } else {
                    Ok(())
                }
            })),
        )
        .unwrap();
        let mut first = backing.cursor(Default::default());
        first.read_exact(&mut [0]).unwrap();
        changed.store(true, Ordering::Relaxed);
        let mut second = backing.cursor(Default::default());
        second.seek(SeekFrom::Start(BLOCK as u64)).unwrap();
        assert!(second.read_exact(&mut [0]).is_err());
        assert!(first.read_exact(&mut [0]).is_err());
    }
}
