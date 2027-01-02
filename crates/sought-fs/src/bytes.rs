use crate::{
    EntryId, EntryMetadata, LookupError, LookupErrorKind, ReadSeek, RequestContext, Revision,
    SizeHint,
};
use std::io::{self, Read, SeekFrom};
use std::sync::Arc;

/// Whether opening the same revision again is supported. This is separate from seek support.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reopenability {
    #[default]
    Unknown,
    Reopenable,
    OneShot,
}

/// Metadata observed when choosing or opening a source. Exact length is optional.
#[derive(Debug, Clone, Default)]
pub struct ByteSourceHints {
    pub length: SizeHint,
    pub id: Option<EntryId>,
    pub revision: Option<Revision>,
    pub reopenability: Reopenability,
}

impl From<&EntryMetadata> for ByteSourceHints {
    fn from(entry: &EntryMetadata) -> Self {
        Self {
            length: entry.size,
            id: entry.id.clone(),
            revision: entry.revision.clone(),
            ..Self::default()
        }
    }
}

/// A forward-only, stateful cursor. Providers that can interrupt active I/O should observe the
/// context while waiting. Legacy blocking readers observe cancellation between system calls.
/// Dropping a cursor must be nonblocking because its owner can be dropped on the UI thread.
pub trait ByteReader: Send {
    fn read(&mut self, buf: &mut [u8], context: &RequestContext) -> Result<usize, LookupError>;
}

/// Optional positional access independent of the forward cursor. Short reads are valid.
pub trait ReadAt: Send + Sync {
    fn read_at(
        &self,
        offset: u64,
        buf: &mut [u8],
        context: &RequestContext,
    ) -> Result<usize, LookupError>;
}

enum Reader {
    Forward(Box<dyn ByteReader>),
    Legacy(Box<dyn Read + Send>),
    LegacySeekable(Box<dyn ReadSeek>),
}

type AccessCheck = Arc<dyn Fn() -> Result<(), LookupError> + Send + Sync>;

/// An opened byte source. The forward cursor is exclusive. Native positional reads leave
/// that cursor untouched. Legacy seek handles can also reposition the exclusive cursor.
pub struct ByteSource {
    reader: Reader,
    hints: ByteSourceHints,
    positional: Option<Arc<dyn ReadAt>>,
    access: Option<AccessCheck>,
    efficient_seek: bool,
}

impl ByteSource {
    pub fn new(reader: Box<dyn ByteReader>, hints: ByteSourceHints) -> Self {
        Self::from_reader(Reader::Forward(reader), hints)
    }

    pub(crate) fn legacy(reader: Box<dyn Read + Send>, hints: ByteSourceHints) -> Self {
        Self::from_reader(Reader::Legacy(reader), hints)
    }

    pub(crate) fn legacy_seekable(reader: Box<dyn ReadSeek>, hints: ByteSourceHints) -> Self {
        Self::from_reader(Reader::LegacySeekable(reader), hints)
    }

    fn from_reader(reader: Reader, hints: ByteSourceHints) -> Self {
        Self {
            reader,
            hints,
            positional: None,
            access: None,
            efficient_seek: false,
        }
    }

    pub fn with_read_at(mut self, reader: Arc<dyn ReadAt>) -> Self {
        self.positional = Some(reader);
        self
    }

    /// Check a provider-supplied grant or lease before and after reads, including replay
    /// of retained bytes by the consumer. The callback must never prompt for credentials.
    pub fn with_access_check(
        mut self,
        check: impl Fn() -> Result<(), LookupError> + Send + Sync + 'static,
    ) -> Self {
        let previous = self.access.take();
        self.access = Some(Arc::new(move || {
            if let Some(previous) = &previous {
                previous()?;
            }
            check()
        }));
        self
    }

    pub fn hints(&self) -> &ByteSourceHints {
        &self.hints
    }

    pub fn check_access(&self, context: &RequestContext) -> Result<(), LookupError> {
        context.check_cancelled()?;
        if let Some(check) = &self.access {
            check()?;
        }
        Ok(())
    }

    pub(crate) fn access_check(&self) -> impl Fn(&RequestContext) -> Result<(), LookupError> + Send + Sync + use<> {
        let access = self.access.clone();
        move |context| {
            context.check_cancelled()?;
            if let Some(access) = &access {
                access()?;
            }
            Ok(())
        }
    }

    /// A cloneable, independent handle if the provider implements native positional reads.
    /// The handle enforces the same access check as the source.
    pub fn read_at(&self) -> Option<impl ReadAt + use<>> {
        Some(CheckedReadAt {
            reader: Arc::clone(self.positional.as_ref()?),
            access: self.access.clone(),
        })
    }

    pub(crate) fn with_efficient_seek(mut self) -> Self {
        self.efficient_seek = true;
        self
    }

    pub(crate) fn efficient_seek(&self) -> bool {
        self.efficient_seek
    }

    pub fn can_seek(&self) -> bool {
        matches!(&self.reader, Reader::LegacySeekable(_))
    }

    pub fn seek_to(&mut self, offset: u64, context: &RequestContext) -> Result<(), LookupError> {
        self.check_access(context)?;
        let Reader::LegacySeekable(reader) = &mut self.reader else {
            return Err(LookupError::new(
                LookupErrorKind::Unsupported,
                "Source does not support seeking",
            ));
        };
        reader
            .seek(SeekFrom::Start(offset))
            .map_err(LookupError::from_io)?;
        self.check_access(context)
    }

    pub fn read(&mut self, buf: &mut [u8], context: &RequestContext) -> Result<usize, LookupError> {
        self.check_access(context)?;
        let count = loop {
            let result = match &mut self.reader {
                Reader::Forward(reader) => break reader.read(buf, context)?,
                Reader::Legacy(reader) => reader.read(buf),
                Reader::LegacySeekable(reader) => reader.read(buf),
            };
            match result {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    self.check_access(context)?
                }
                result => break result.map_err(LookupError::from_io)?,
            }
        };
        self.check_access(context)?;
        Ok(count)
    }
}

struct CheckedReadAt {
    reader: Arc<dyn ReadAt>,
    access: Option<AccessCheck>,
}

impl ReadAt for CheckedReadAt {
    fn read_at(
        &self,
        offset: u64,
        buf: &mut [u8],
        context: &RequestContext,
    ) -> Result<usize, LookupError> {
        context.check_cancelled()?;
        if let Some(check) = &self.access {
            check()?;
        }
        let count = self.reader.read_at(offset, buf, context)?;
        context.check_cancelled()?;
        if let Some(check) = &self.access {
            check()?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct PositionReader(&'static [u8]);

    impl ReadAt for PositionReader {
        fn read_at(
            &self,
            offset: u64,
            buf: &mut [u8],
            context: &RequestContext,
        ) -> Result<usize, LookupError> {
            context.check_cancelled()?;
            self.0
                .get(offset as usize..)
                .unwrap_or_default()
                .read(buf)
                .map_err(LookupError::from_io)
        }
    }

    #[test]
    fn positional_handle_is_independent_and_keeps_the_access_check() {
        let data = b"abcdefghij";
        let revoked = Arc::new(AtomicBool::new(false));
        let grant = Arc::clone(&revoked);
        let mut source =
            ByteSource::legacy(Box::new(Cursor::new(data)), ByteSourceHints::default())
                .with_read_at(Arc::new(PositionReader(data)))
                .with_access_check(move || {
                    if grant.load(Ordering::Acquire) {
                        return Err(LookupError::new(
                            LookupErrorKind::PermissionDenied,
                            "Read access revoked",
                        ));
                    }
                    Ok(())
                });
        let random = source.read_at().unwrap();
        let request = RequestContext::default();
        let mut buf = [0; 2];
        assert_eq!(source.read(&mut buf, &request).unwrap(), 2);
        assert_eq!(&buf, b"ab");
        assert_eq!(random.read_at(8, &mut buf, &request).unwrap(), 2);
        assert_eq!(&buf, b"ij");
        assert_eq!(source.read(&mut buf, &request).unwrap(), 2);
        assert_eq!(&buf, b"cd");
        revoked.store(true, Ordering::Release);
        assert_eq!(
            random.read_at(0, &mut buf, &request).unwrap_err().kind,
            LookupErrorKind::PermissionDenied
        );
    }
}
