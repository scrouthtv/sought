use crate::{
    ByteReader, ByteSource, ByteSourceHints, LookupError, LookupErrorKind, Reopenability,
    RequestContext,
};
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type ReadHook = Arc<dyn Fn(&RequestContext) -> Result<(), LookupError> + Send + Sync>;

/// Control and observations for an in-memory non-reopenable file.
#[derive(Clone, Default)]
pub struct MockSequentialFile {
    opens: Arc<AtomicU64>,
    bytes_read: Arc<AtomicU64>,
    revoked: Arc<AtomicBool>,
    max_read: Option<usize>,
    read_hook: Option<ReadHook>,
}

impl MockSequentialFile {
    /// Force short reads to exercise consumers that must assemble full chunks.
    pub fn with_max_read(mut self, bytes: usize) -> Self {
        self.max_read = Some(bytes.max(1));
        self
    }

    pub fn with_read_hook(
        mut self,
        hook: impl Fn(&RequestContext) -> Result<(), LookupError> + Send + Sync + 'static,
    ) -> Self {
        self.read_hook = Some(Arc::new(hook));
        self
    }

    pub fn open_count(&self) -> u64 {
        self.opens.load(Ordering::Acquire)
    }

    pub fn bytes_read(&self) -> u64 {
        self.bytes_read.load(Ordering::Acquire)
    }

    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    fn check_access(&self) -> Result<(), LookupError> {
        if self.revoked.load(Ordering::Acquire) {
            return Err(LookupError::new(
                LookupErrorKind::PermissionDenied,
                "Read access revoked",
            ));
        }
        Ok(())
    }

    pub(crate) fn open(
        &self,
        data: Vec<u8>,
        mut hints: ByteSourceHints,
    ) -> Result<ByteSource, LookupError> {
        self.check_access()?;
        if self.opens.fetch_add(1, Ordering::AcqRel) != 0 {
            return Err(LookupError::new(
                LookupErrorKind::Unsupported,
                "One-shot stream was already opened",
            ));
        }
        hints.reopenability = Reopenability::OneShot;
        let reader = MockSequentialReader {
            data: Cursor::new(data),
            settings: self.clone(),
        };
        let grant = self.clone();
        Ok(
            ByteSource::new(Box::new(reader), hints)
                .with_access_check(move || grant.check_access()),
        )
    }
}

struct MockSequentialReader {
    data: Cursor<Vec<u8>>,
    settings: MockSequentialFile,
}

impl ByteReader for MockSequentialReader {
    fn read(&mut self, buf: &mut [u8], context: &RequestContext) -> Result<usize, LookupError> {
        if let Some(hook) = &self.settings.read_hook {
            hook(context)?;
        }
        context.check_cancelled()?;
        let limit = self.settings.max_read.unwrap_or(buf.len()).min(buf.len());
        let count = self
            .data
            .read(&mut buf[..limit])
            .map_err(LookupError::from_io)?;
        self.settings
            .bytes_read
            .fetch_add(count as u64, Ordering::Release);
        Ok(count)
    }
}
