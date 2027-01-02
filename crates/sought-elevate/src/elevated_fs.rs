use sought_fs::{CommitOutcome, ExpectedDestination, LookupError, LookupErrorKind, MoveSourceStamp, RequestContext, StagedWrite, WriteDestination};
use crate::client::IpcClient;
use crate::protocol::{Request, Response};
use sought_fs::{FileEntry, FileSystem, FsError, ReadSeek};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_READ_CHUNK: usize = 512 * 1024;
const MAX_WRITE_CHUNK: usize = 512 * 1024;

/// `FileSystem` implementation that forwards allowlisted operations to the elevated helper
/// over an authenticated IPC channel.
#[derive(Clone)]
pub struct ElevatedFs {
    client: Arc<IpcClient>,
}

impl ElevatedFs {
    pub fn new(client: Arc<IpcClient>) -> Self {
        Self { client }
    }

    fn unexpected(resp: Response) -> FsError {
        match resp {
            Response::Err(err) => err,
            Response::LookupError(err) => FsError::Other(err.detail),
            other => FsError::Other(format!("Unexpected elevated IPC response: {other:?}")),
        }
    }
}

struct RemoteReader {
    client: Arc<IpcClient>,
    handle: u64,
}

impl Read for RemoteReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let max_bytes = buf.len().min(MAX_READ_CHUNK) as u32;
        if max_bytes == 0 {
            return Ok(0);
        }
        match self.client.call(&Request::ReadChunk {
            handle: self.handle,
            max_bytes,
        }) {
            Ok(Response::Bytes(data)) if data.len() <= buf.len() => {
                let n = data.len();
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            Ok(Response::Bytes(data)) => Err(io::Error::other(format!(
                "Elevated read returned {} bytes for a {}-byte buffer",
                data.len(),
                buf.len()
            ))),
            Ok(Response::Err(err)) => Err(io::Error::other(err.to_string())),
            Ok(other) => Err(io::Error::other(format!("Unexpected read response: {other:?}"))),
            Err(err) => Err(io::Error::other(err.to_string())),
        }
    }
}

impl Seek for RemoteReader {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        match self.client.call(&Request::SeekRead {
            handle: self.handle,
            position: style,
        }) {
            Ok(Response::U64(new_pos)) => Ok(new_pos),
            Ok(Response::Err(err)) => Err(io::Error::other(err.to_string())),
            Ok(other) => Err(io::Error::other(format!("Unexpected seek response: {other:?}"))),
            Err(err) => Err(io::Error::other(err.to_string())),
        }
    }
}

impl Drop for RemoteReader {
    fn drop(&mut self) {
        self.client.close_handle(self.handle);
    }
}

struct RemoteWriter {
    client: Arc<IpcClient>,
    handle: u64,
    finished: bool,
}

impl Write for RemoteWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let chunk = &buf[..buf.len().min(MAX_WRITE_CHUNK)];
        if chunk.is_empty() {
            return Ok(0);
        }
        match self.client.call(&Request::WriteChunk {
            handle: self.handle,
            data: chunk.to_vec(),
        }) {
            Ok(Response::U64(n)) if n <= chunk.len() as u64 => Ok(n as usize),
            Ok(Response::Err(err)) => Err(io::Error::other(err.to_string())),
            Ok(other) => Err(io::Error::other(format!("Unexpected write response: {other:?}"))),
            Err(err) => Err(io::Error::other(err.to_string())),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.client.call(&Request::FlushHandle { handle: self.handle }) {
            Ok(Response::Unit) => Ok(()),
            Ok(Response::Err(err)) => Err(io::Error::other(err.to_string())),
            Ok(other) => Err(io::Error::other(format!("Unexpected flush response: {other:?}"))),
            Err(err) => Err(io::Error::other(err.to_string())),
        }
    }
}

impl Drop for RemoteWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.client.call(&Request::CloseHandle { handle: self.handle });
        }
    }
}

fn lookup_response(response: Response) -> LookupError {
    match response {
        Response::LookupError(error) => error,
        other => ElevatedFs::unexpected(other).into(),
    }
}

impl StagedWrite for RemoteWriter {
    fn set_unix_mode(&mut self, mode: u32) -> Result<(), LookupError> {
        match self.client.call(&Request::StageMode { handle: self.handle, mode })? {
            Response::Unit => Ok(()),
            other => Err(lookup_response(other)),
        }
    }

    fn commit(mut self: Box<Self>, expected: &ExpectedDestination, context: &RequestContext) -> CommitOutcome {
        if context.check_cancelled().is_err() {
            return match self.abort() {
                Ok(()) => CommitOutcome::Aborted,
                Err(error) => CommitOutcome::Failed(error),
            };
        }
        let result = self.client.call(&Request::CommitStage { handle: self.handle, expected: expected.clone() });
        self.finished = true;
        match result {
            Ok(Response::Commit(outcome)) => outcome,
            Ok(other) => CommitOutcome::Unknown(lookup_response(other)),
            Err(error) => CommitOutcome::Unknown(LookupError::new(LookupErrorKind::Offline, error.to_string())),
        }
    }

    fn abort(mut self: Box<Self>) -> Result<(), LookupError> {
        let response = self.client.call(&Request::AbortStage { handle: self.handle });
        self.finished = true;
        match response? {
            Response::Unit => Ok(()),
            other => Err(lookup_response(other)),
        }
    }
}

struct RemoteDirectory {
    client: Arc<IpcClient>,
    handle: Option<u64>,
}

impl sought_fs::DirectoryCursor for RemoteDirectory {
    fn next_batch(&mut self, limit: std::num::NonZeroUsize, context: &RequestContext) -> sought_fs::DirectoryBatch {
        use sought_fs::DirectoryBatch;
        if let Err(error) = context.check_cancelled() {
            return DirectoryBatch { entries: Vec::new(), end: Some(Err(error)) };
        }
        let Some(handle) = self.handle else {
            return DirectoryBatch { entries: Vec::new(), end: Some(Ok(())) };
        };
        match self.client.call(&Request::ReadDirBatch { handle, limit: limit.get().min(128) as u32 }) {
            Ok(Response::DirectoryBatch { entries, end }) => {
                if end.is_some() {
                    self.handle = None;
                }
                if let Err(error) = context.charge(0, entries.len() as u64) {
                    return DirectoryBatch { entries: Vec::new(), end: Some(Err(error)) };
                }
                DirectoryBatch { entries, end }
            }
            Ok(response) => DirectoryBatch { entries: Vec::new(), end: Some(Err(lookup_response(response))) },
            Err(error) => DirectoryBatch { entries: Vec::new(), end: Some(Err(error.into())) },
        }
    }
}

impl Drop for RemoteDirectory {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.close_handle(handle);
        }
    }
}

impl FileSystem for ElevatedFs {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let mut entries = self.read_directory_unsorted(path)?;
        sought_fs::sort_entries(&mut entries);
        Ok(entries)
    }

    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let context = RequestContext::default();
        let mut cursor = self.open_directory(path, sought_fs::ListingFields::Panel, &context)
            .map_err(|error| FsError::from_lookup(sought_fs::FsAction::ReadDir, path, error))?;
        let mut entries = Vec::new();
        loop {
            let batch = cursor.next_batch(std::num::NonZeroUsize::new(128).unwrap(), &context);
            entries.extend(batch.entries);
            if let Some(end) = batch.end {
                return end.map(|()| entries).map_err(|error| FsError::from_lookup(sought_fs::FsAction::ReadDir, path, error));
            }
        }
    }

    fn open_directory(
        &self, path: &Path, _fields: sought_fs::ListingFields, context: &RequestContext,
    ) -> Result<Box<dyn sought_fs::DirectoryCursor>, LookupError> {
        context.check_cancelled()?;
        match self.client.call(&Request::OpenDir { path: path.to_path_buf() })? {
            Response::Handle(handle) => Ok(Box::new(RemoteDirectory { client: Arc::clone(&self.client), handle: Some(handle) })),
            other => Err(lookup_response(other)),
        }
    }

    fn exists(&self, path: &Path) -> bool {
        matches!(
            self.client.call(&Request::Exists { path: path.to_path_buf() }),
            Ok(Response::Bool(true))
        )
    }

    fn is_dir(&self, path: &Path) -> bool {
        matches!(
            self.client.call(&Request::IsDir { path: path.to_path_buf() }),
            Ok(Response::Bool(true))
        )
    }

    fn lookup_metadata(
        &self,
        path: &Path,
        context: &sought_fs::RequestContext,
    ) -> Result<Option<sought_fs::EntryMetadata>, sought_fs::LookupError> {
        context.check_cancelled()?;
        let entry = match self.stat_entry(path) {
            Ok(entry) => entry,
            Err(FsError::NotFound { .. }) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        context.check_cancelled()?;
        let mut metadata = sought_fs::EntryMetadata::new(entry.kind);
        metadata.flags = entry.flags;
        metadata.flags.readonly = entry.readonly;
        metadata.modified = entry.modified;
        metadata.size = match entry.size_bytes {
            Some(0) => sought_fs::SizeHint::Estimated(0),
            Some(bytes) => sought_fs::SizeHint::Exact(bytes),
            None => sought_fs::SizeHint::Unknown,
        };
        Ok(Some(metadata))
    }

    fn file_size(&self, path: &Path) -> Result<u64, FsError> {
        match self.client.call(&Request::FileSize { path: path.to_path_buf() })? {
            Response::U64(n) => Ok(n),
            other => Err(Self::unexpected(other)),
        }
    }

    fn create_dir(&self, path: &Path) -> Result<(), FsError> {
        match self.client.call(&Request::CreateDir { path: path.to_path_buf() })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn create_file(&self, path: &Path) -> Result<(), FsError> {
        match self.client.call(&Request::CreateFile { path: path.to_path_buf() })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
        match self.client.call(&Request::OpenRead { path: path.to_path_buf() })? {
            Response::Handle(handle) => Ok(Box::new(RemoteReader {
                client: Arc::clone(&self.client),
                handle,
            })),
            other => Err(Self::unexpected(other)),
        }
    }

    fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
        match self.client.call(&Request::OpenReadSeek { path: path.to_path_buf() })? {
            Response::OptHandle(Some(handle)) => Ok(Some(Box::new(RemoteReader {
                client: Arc::clone(&self.client),
                handle,
            }))),
            Response::OptHandle(None) => Ok(None),
            other => Err(Self::unexpected(other)),
        }
    }

    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        match self.client.call(&Request::CreateWrite { path: path.to_path_buf() })? {
            Response::Handle(handle) => Ok(Box::new(RemoteWriter {
                client: Arc::clone(&self.client),
                handle,
                finished: false,
            })),
            other => Err(Self::unexpected(other)),
        }
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        match self.client.call(&Request::RemoveFile { path: path.to_path_buf() })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
        match self.client.call(&Request::RemoveDirAll { path: path.to_path_buf() })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn inspect_write_destination(&self, path: &Path, context: &RequestContext) -> Result<WriteDestination, LookupError> {
        context.check_cancelled()?;
        match self.client.call(&Request::InspectDestination { path: path.to_path_buf() })? {
            Response::Destination(value) => Ok(value),
            other => Err(lookup_response(other)),
        }
    }

    fn begin_staged_write(&self, path: &Path, context: &RequestContext) -> Result<Box<dyn StagedWrite>, LookupError> {
        context.check_cancelled()?;
        match self.client.call(&Request::BeginStage { path: path.to_path_buf() })? {
            Response::Handle(handle) => Ok(Box::new(RemoteWriter {
                client: Arc::clone(&self.client), handle, finished: false,
            })),
            other => Err(lookup_response(other)),
        }
    }

    fn move_source_stamp(&self, path: &Path) -> Result<Option<MoveSourceStamp>, FsError> {
        match self.client.call(&Request::MoveStamp { path: path.to_path_buf() })? {
            Response::MoveStamp(stamp) => Ok(stamp),
            other => Err(Self::unexpected(other)),
        }
    }

    fn remove_copied_source(&self, path: &Path, expected: &MoveSourceStamp) -> Result<(), FsError> {
        match self.client.call(&Request::RemoveCopied { path: path.to_path_buf(), expected: expected.clone() })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn try_rename_noreplace(&self, src: &Path, dest: &Path) -> Result<bool, sought_fs::LookupError> {
        let response = self.client.call(&Request::RenameNoReplace {
            src: src.to_path_buf(),
            dest: dest.to_path_buf(),
        }).map_err(|error| sought_fs::LookupError::new(sought_fs::LookupErrorKind::Offline, error.to_string()))?;
        match response {
            Response::Bool(value) => Ok(value),
            other => Err(lookup_response(other)),
        }
    }

    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
        match self.client.call(&Request::TryRename {
            src: src.to_path_buf(),
            dest: dest.to_path_buf(),
        })? {
            Response::Bool(ok) => Ok(ok),
            other => Err(Self::unexpected(other)),
        }
    }

    fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
        match self.client.call(&Request::SetPermissions {
            path: path.to_path_buf(),
            mode,
        })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
        match self.client.call(&Request::SetReadonly {
            path: path.to_path_buf(),
            readonly,
        })? {
            Response::Unit => Ok(()),
            other => Err(Self::unexpected(other)),
        }
    }

    fn get_mode(&self, path: &Path) -> Option<u32> {
        match self.client.call(&Request::GetMode { path: path.to_path_buf() }) {
            Ok(Response::OptU32(m)) => m,
            _ => None,
        }
    }

    fn stat_owner(&self, path: &Path) -> Option<(String, String)> {
        match self.client.call(&Request::StatOwner { path: path.to_path_buf() }) {
            Ok(Response::OptOwner(o)) => o,
            _ => None,
        }
    }

    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        match self.client.call(&Request::Stat { path: path.to_path_buf() })? {
            Response::Entry(e) => Ok(e),
            other => Err(Self::unexpected(other)),
        }
    }

    fn local_path(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
}
