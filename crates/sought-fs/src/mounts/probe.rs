use super::{
    AccessScope, EntryRef, MountError, MountErrorKind, MountResult, VfsProvider, check_entry,
    read_error, unsupported,
};
use crate::{LookupError, RequestContext};
use std::ffi::OsStr;
use std::io::{self, Read, SeekFrom};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeRead {
    pub offset: u64,
    pub len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeResult {
    NoMatch,
    Need(ProbeRead),
    Match,
    Locked,
    Corrupt,
    MissingVolume,
    UnsupportedMethod,
}

pub struct ProbeData<'a> {
    pub name: &'a OsStr,
    samples: &'a [(ProbeRead, Vec<u8>)],
}

impl ProbeData<'_> {
    /// A short sample is an observed EOF. None means this range has yet to be fetched.
    pub fn sampled(&self, request: ProbeRead) -> Option<&[u8]> {
        self.samples.iter().find_map(|(range, bytes)| {
            let start = usize::try_from(request.offset.checked_sub(range.offset)?).ok()?;
            let end = start.checked_add(request.len)?;
            if end > range.len {
                return None;
            }
            Some(&bytes[start.min(bytes.len())..end.min(bytes.len())])
        })
    }
}

/// A source that can be streamed or optionally sampled at a nonzero offset.
/// Implementations must not emulate a range with an unbounded sequential discard.
pub trait LayerBytes: Send + Sync {
    fn open(&self, context: &RequestContext) -> MountResult<Box<dyn Read + Send>>;

    fn open_range(
        &self,
        _offset: u64,
        _context: &RequestContext,
    ) -> MountResult<Option<Box<dyn Read + Send>>> {
        Ok(None)
    }
}

pub(super) struct EntryBytes(pub(super) EntryRef);

impl LayerBytes for EntryBytes {
    fn open(&self, context: &RequestContext) -> MountResult<Box<dyn Read + Send>> {
        let entry = &self.0.location;
        check_entry(&self.0, context)?;
        let stream = entry
            .mount
            .namespace
            .fs
            .open_read(&entry.path)
            .map_err(read_error)?;
        check_entry(&self.0, context)?;
        Ok(self.guard(stream, context))
    }

    fn open_range(
        &self,
        offset: u64,
        context: &RequestContext,
    ) -> MountResult<Option<Box<dyn Read + Send>>> {
        let entry = &self.0.location;
        check_entry(&self.0, context)?;
        let Some(mut stream) = entry
            .mount
            .namespace
            .fs
            .open_read_seek(&entry.path)
            .map_err(read_error)?
        else {
            return Ok(None);
        };
        stream
            .seek(SeekFrom::Start(offset))
            .map_err(LookupError::from_io)?;
        check_entry(&self.0, context)?;
        Ok(Some(self.guard(stream, context)))
    }
}

impl EntryBytes {
    fn guard(
        &self,
        stream: Box<dyn Read + Send>,
        context: &RequestContext,
    ) -> Box<dyn Read + Send> {
        Box::new(ScopedRead {
            stream,
            access: self.0.location.mount.access.clone(),
            context: context.clone(),
        })
    }
}

struct ScopedRead {
    stream: Box<dyn Read + Send>,
    access: AccessScope,
    context: RequestContext,
}

impl Read for ScopedRead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        let n = self.stream.read(buf)?;
        if let Err(error) = self.check() {
            buf[..n].fill(0);
            return Err(error);
        }
        Ok(n)
    }
}

impl ScopedRead {
    fn check(&self) -> io::Result<()> {
        self.access
            .check()
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))?;
        self.context.check_cancelled().map_err(io::Error::other)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProbeBudget {
    pub bytes: usize,
    pub reads: usize,
}

impl Default for ProbeBudget {
    fn default() -> Self {
        Self {
            bytes: 64 * 1024,
            reads: 8,
        }
    }
}

pub(super) struct ProbeSession {
    pub(super) budget: ProbeBudget,
    pub(super) samples: Vec<(ProbeRead, Vec<u8>)>,
}

impl ProbeSession {
    pub(super) fn probe(
        &mut self,
        provider: &dyn VfsProvider,
        name: &OsStr,
        source: &dyn LayerBytes,
        context: &RequestContext,
    ) -> MountResult<ProbeResult> {
        loop {
            context.check_cancelled()?;
            let data = ProbeData {
                name,
                samples: &self.samples,
            };
            let request = match provider.probe(&data) {
                ProbeResult::Need(request) => request,
                result => return Ok(result),
            };
            if request.len == 0 || data.sampled(request).is_some() {
                return Ok(ProbeResult::Need(request));
            }
            if request.len > self.budget.bytes
                || self.budget.reads == 0
                || request.offset.checked_add(request.len as u64).is_none()
            {
                return Err(MountError::new(
                    MountErrorKind::ProbeBudget,
                    "Mount probe budget exceeded",
                ));
            }
            self.budget.reads -= 1;
            let mut reader = if request.offset == 0 {
                source.open(context)?
            } else if let Some(reader) = source.open_range(request.offset, context)? {
                reader
            } else {
                return Ok(ProbeResult::Need(request));
            };
            self.budget.bytes -= request.len;
            context.charge(request.len as u64, 0)?;
            let mut bytes = Vec::new();
            let mut buffer = [0; 4096];
            while bytes.len() < request.len {
                context.check_cancelled()?;
                let size = (request.len - bytes.len()).min(buffer.len());
                let read = reader
                    .read(&mut buffer[..size])
                    .map_err(LookupError::from_io)?;
                if read == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..read]);
            }
            self.samples.push((request, bytes));
        }
    }
}

pub(super) fn probe_match(result: ProbeResult) -> MountResult<()> {
    let (kind, message) = match result {
        ProbeResult::Match => return Ok(()),
        ProbeResult::NoMatch => (
            MountErrorKind::NoMatch,
            "Provider did not recognize the source",
        ),
        ProbeResult::Need(range) => {
            return Err(MountError::new(
                MountErrorKind::MoreData,
                format!("Probe needs {} bytes at offset {}", range.len, range.offset),
            ));
        }
        ProbeResult::Locked => (MountErrorKind::Locked, "Mount source is locked"),
        ProbeResult::Corrupt => (MountErrorKind::Corrupt, "Mount source is corrupt"),
        ProbeResult::MissingVolume => (
            MountErrorKind::MissingVolume,
            "Mount source has a missing volume",
        ),
        ProbeResult::UnsupportedMethod => return Err(unsupported()),
    };
    Err(MountError::new(kind, message))
}
