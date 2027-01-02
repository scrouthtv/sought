use sought_fs::{CommitOutcome, ExpectedDestination, LookupError, LookupErrorKind, MoveSourceStamp, Revision, WriteDestination};
use sought_fs::{EntryFlags, EntryKind, FileEntry, FsAction, FsError, SpecialKind};
use std::io::{self, Read, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Maximum allowed single IPC frame size (16 MiB).
pub const PROTOCOL_VERSION: u8 = 0xA1;
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Strictly allowlisted RPC request sent from un-elevated `sought` to the elevated helper.
///
/// The helper never executes arbitrary shell commands or spawns child processes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    OpenDir { path: PathBuf },
    ReadDirBatch { handle: u64, limit: u32 },
    Stat { path: PathBuf },
    Exists { path: PathBuf },
    IsDir { path: PathBuf },
    FileSize { path: PathBuf },
    GetMode { path: PathBuf },
    StatOwner { path: PathBuf },
    CreateDir { path: PathBuf },
    CreateFile { path: PathBuf },
    RemoveFile { path: PathBuf },
    RemoveDirAll { path: PathBuf },
    TryRename { src: PathBuf, dest: PathBuf },
    RenameNoReplace { src: PathBuf, dest: PathBuf },
    SetPermissions { path: PathBuf, mode: u32 },
    SetReadonly { path: PathBuf, readonly: bool },
    OpenRead { path: PathBuf },
    OpenReadSeek { path: PathBuf },
    ReadChunk { handle: u64, max_bytes: u32 },
    SeekRead { handle: u64, position: SeekFrom },
    CreateWrite { path: PathBuf },
    WriteChunk { handle: u64, data: Vec<u8> },
    FlushHandle { handle: u64 },
    CloseHandle { handle: u64 },
    InspectDestination { path: PathBuf },
    BeginStage { path: PathBuf },
    StageMode { handle: u64, mode: u32 },
    CommitStage { handle: u64, expected: ExpectedDestination },
    AbortStage { handle: u64 },
    MoveStamp { path: PathBuf },
    RemoveCopied { path: PathBuf, expected: MoveSourceStamp },
    Ping,
    Shutdown,
}

/// Response returned from the elevated helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Unit,
    Bool(bool),
    U64(u64),
    OptU32(Option<u32>),
    OptOwner(Option<(String, String)>),
    DirectoryBatch { entries: Vec<FileEntry>, end: Option<Result<(), LookupError>> },
    Entry(FileEntry),
    Handle(u64),
    OptHandle(Option<u64>),
    Bytes(Vec<u8>),
    Pong { idle_remaining_secs: u64 },
    Destination(WriteDestination),
    Commit(CommitOutcome),
    LookupError(LookupError),
    MoveStamp(Option<MoveSourceStamp>),
    Bye,
    Err(FsError),
}

// --- Zero-dependency deterministic binary codec ---

struct Enc {
    buf: Vec<u8>,
}

impl Enc {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(64) }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.buf.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(v) => {
                self.u8(1);
                self.str(v);
            }
            None => self.u8(0),
        }
    }
    fn path(&mut self, p: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            self.bytes(p.as_os_str().as_bytes());
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let bytes: Vec<_> = p.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
            self.bytes(&bytes);
        }
        #[cfg(not(any(unix, windows)))]
        {
            self.str(&p.to_string_lossy());
        }
    }
    fn opt_path(&mut self, p: &Option<PathBuf>) {
        match p {
            Some(v) => {
                self.u8(1);
                self.path(v);
            }
            None => self.u8(0),
        }
    }
    fn opt_u32(&mut self, v: Option<u32>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u32(x);
            }
            None => self.u8(0),
        }
    }
    fn opt_u64(&mut self, v: Option<u64>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u64(x);
            }
            None => self.u8(0),
        }
    }
    fn opt_time(&mut self, t: Option<SystemTime>) {
        let Some(time) = t else {
            self.u8(0);
            return;
        };
        let duration = match time.duration_since(UNIX_EPOCH) {
            Ok(duration) => { self.u8(1); duration }
            Err(error) => { self.u8(2); error.duration() }
        };
        self.u64(duration.as_secs());
        self.u32(duration.subsec_nanos());
    }

    fn entry(&mut self, e: &FileEntry) {
        self.str(&e.name);
        self.str(&e.ext);
        self.path(&e.path);
        let kind = match e.kind {
            EntryKind::Parent => 0,
            EntryKind::Dir => 1,
            EntryKind::File => 2,
            EntryKind::SymlinkDir => 3,
            EntryKind::SymlinkFile => 4,
        };
        self.u8(kind);
        self.opt_u64(e.size_bytes);
        self.str(&e.size_text);
        self.str(&e.date_text);
        self.str(&e.attr_text);
        self.opt_time(e.modified);
        self.opt_str(&e.mime_type);
        self.opt_u32(e.mode);
        self.bool(e.readonly);
        self.bool(e.accessible);
        self.bool(e.flags.executable);
        self.bool(e.flags.hidden);
        self.u8(match e.flags.special {
            None => 0,
            Some(SpecialKind::Fifo) => 1,
            Some(SpecialKind::Socket) => 2,
            Some(SpecialKind::BlockDevice) => 3,
            Some(SpecialKind::CharacterDevice) => 4,
            Some(SpecialKind::Other) => 5,
        });
    }
    fn revision(&mut self, revision: Option<&Revision>) {
        match revision {
            None => self.u8(0),
            Some(Revision::Hint(bytes)) => { self.u8(1); self.bytes(bytes); }
            Some(Revision::Validator(bytes)) => { self.u8(2); self.bytes(bytes); }
        }
    }

    fn lookup_error(&mut self, error: &LookupError) {
        use LookupErrorKind::*;
        self.u8(match error.kind {
            PermissionDenied => 0, Unsupported => 1, ReadOnly => 2, Offline => 3,
            AuthenticationRequired => 4, SourceChanged => 5, Corrupt => 6,
            LimitExceeded => 7, Cancelled => 8, Other => 9,
        });
        self.str(&error.detail);
    }

    fn stamp(&mut self, stamp: &MoveSourceStamp) {
        self.bool(stamp.directory);
        for words in [&stamp.identity, &stamp.revision] {
            self.u32(words.len() as u32);
            for word in words {
                self.u64(*word);
            }
        }
    }

    fn action(&mut self, a: FsAction) {
        let tag = match a {
            FsAction::ReadDir => 0,
            FsAction::Stat => 1,
            FsAction::OpenRead => 2,
            FsAction::CreateDir => 3,
            FsAction::CreateFile => 4,
            FsAction::CreateWrite => 5,
            FsAction::Overwrite => 6,
            FsAction::RemoveFile => 7,
            FsAction::RemoveDir => 8,
            FsAction::Rename => 9,
            FsAction::CopyFile => 10,
            FsAction::SetPermissions => 11,
        };
        self.u8(tag);
    }
    fn fs_error(&mut self, err: &FsError) {
        match err {
            FsError::PermissionDenied {
                path,
                secondary_path,
                action,
                detail,
                os_message,
            } => {
                self.u8(0);
                self.path(path);
                self.opt_path(secondary_path);
                self.action(*action);
                self.str(detail);
                self.str(os_message);
            }
            FsError::NotFound { path, message } => {
                self.u8(1);
                self.path(path);
                self.str(message);
            }
            FsError::AlreadyExists { path, message } => {
                self.u8(2);
                self.path(path);
                self.str(message);
            }
            FsError::Other(msg) => {
                self.u8(3);
                self.str(msg);
            }
        }
    }
}

struct Dec<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Dec<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if n > self.data.len().saturating_sub(self.pos) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated IPC frame"));
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> io::Result<bool> {
        Ok(self.u8()? != 0)
    }
    fn u32(&mut self) -> io::Result<u32> {
        let b: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(u32::from_le_bytes(b))
    }
    fn u64(&mut self) -> io::Result<u64> {
        let b: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(u64::from_le_bytes(b))
    }
    fn bytes(&mut self) -> io::Result<Vec<u8>> {
        let len = self.u32()? as usize;
        if len > MAX_FRAME_LEN {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "IPC field too large"));
        }
        Ok(self.take(len)?.to_vec())
    }
    fn str(&mut self) -> io::Result<String> {
        let b = self.bytes()?;
        String::from_utf8(b)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
    fn opt_str(&mut self) -> io::Result<Option<String>> {
        if self.u8()? == 0 {
            Ok(None)
        } else {
            Ok(Some(self.str()?))
        }
    }
    fn path(&mut self) -> io::Result<PathBuf> {
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt;
            Ok(PathBuf::from(OsString::from_vec(self.bytes()?)))
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let bytes = self.bytes()?;
            let (pairs, remainder) = bytes.as_chunks::<2>();
            if !remainder.is_empty() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "Odd byte count in Windows path"));
            }
            let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            Ok(PathBuf::from(std::ffi::OsString::from_wide(&units)))
        }
        #[cfg(not(any(unix, windows)))]
        {
            Ok(PathBuf::from(self.str()?))
        }
    }
    fn opt_path(&mut self) -> io::Result<Option<PathBuf>> {
        if self.u8()? == 0 {
            Ok(None)
        } else {
            Ok(Some(self.path()?))
        }
    }
    fn opt_u32(&mut self) -> io::Result<Option<u32>> {
        if self.u8()? == 0 {
            Ok(None)
        } else {
            Ok(Some(self.u32()?))
        }
    }
    fn opt_u64(&mut self) -> io::Result<Option<u64>> {
        if self.u8()? == 0 {
            Ok(None)
        } else {
            Ok(Some(self.u64()?))
        }
    }
    fn opt_time(&mut self) -> io::Result<Option<SystemTime>> {
        let marker = self.u8()?;
        if marker == 0 {
            return Ok(None);
        }
        let secs = self.u64()?;
        let nanos = self.u32()?;
        if nanos >= 1_000_000_000 {
            return Err(invalid("Invalid timestamp nanoseconds"));
        }
        let duration = Duration::new(secs, nanos);
        match marker {
            1 => UNIX_EPOCH.checked_add(duration),
            2 => UNIX_EPOCH.checked_sub(duration),
            _ => return Err(invalid("Invalid timestamp tag")),
        }.map(Some).ok_or_else(|| invalid("Timestamp out of range"))
    }
    fn entry(&mut self) -> io::Result<FileEntry> {
        let name = self.str()?;
        let ext = self.str()?;
        let path = self.path()?;
        let kind = match self.u8()? {
            0 => EntryKind::Parent,
            1 => EntryKind::Dir,
            2 => EntryKind::File,
            3 => EntryKind::SymlinkDir,
            4 => EntryKind::SymlinkFile,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid EntryKind tag: {other}"),
                ));
            }
        };
        let mut entry = FileEntry {
            name,
            ext,
            path,
            kind,
            size_bytes: self.opt_u64()?,
            size_text: self.str()?,
            date_text: self.str()?,
            attr_text: self.str()?,
            modified: self.opt_time()?,
            mime_type: self.opt_str()?,
            flags: Default::default(),
            mode: self.opt_u32()?,
            readonly: self.bool()?,
            accessible: self.bool()?,
        };
        entry.flags = EntryFlags {
            executable: self.bool()?,
            hidden: self.bool()?,
            readonly: entry.readonly,
            special: match self.u8()? {
                0 => None,
                1 => Some(SpecialKind::Fifo),
                2 => Some(SpecialKind::Socket),
                3 => Some(SpecialKind::BlockDevice),
                4 => Some(SpecialKind::CharacterDevice),
                5 => Some(SpecialKind::Other),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "Unknown special file kind")),
            },
        };
        Ok(entry)
    }
    fn revision(&mut self) -> io::Result<Option<Revision>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(Revision::Hint(self.bytes()?.into_boxed_slice()))),
            2 => Ok(Some(Revision::Validator(self.bytes()?.into_boxed_slice()))),
            _ => Err(invalid("Invalid revision tag")),
        }
    }

    fn lookup_error(&mut self) -> io::Result<LookupError> {
        use LookupErrorKind::*;
        let kind = match self.u8()? {
            0 => PermissionDenied, 1 => Unsupported, 2 => ReadOnly, 3 => Offline,
            4 => AuthenticationRequired, 5 => SourceChanged, 6 => Corrupt,
            7 => LimitExceeded, 8 => Cancelled, 9 => Other,
            _ => return Err(invalid("Invalid lookup error kind")),
        };
        Ok(LookupError::new(kind, self.str()?))
    }

    fn stamp(&mut self) -> io::Result<MoveSourceStamp> {
        let directory = self.bool()?;
        let mut words = || {
            let count = self.u32()?;
            if count > 32 {
                return Err(invalid("Move stamp exceeds word limit"));
            }
            (0..count).map(|_| self.u64()).collect::<io::Result<Vec<_>>>()
        };
        Ok(MoveSourceStamp { directory, identity: words()?, revision: words()? })
    }

    fn action(&mut self) -> io::Result<FsAction> {
        Ok(match self.u8()? {
            0 => FsAction::ReadDir,
            1 => FsAction::Stat,
            2 => FsAction::OpenRead,
            3 => FsAction::CreateDir,
            4 => FsAction::CreateFile,
            5 => FsAction::CreateWrite,
            6 => FsAction::Overwrite,
            7 => FsAction::RemoveFile,
            8 => FsAction::RemoveDir,
            9 => FsAction::Rename,
            10 => FsAction::CopyFile,
            11 => FsAction::SetPermissions,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid FsAction tag: {other}"),
                ));
            }
        })
    }
    fn fs_error(&mut self) -> io::Result<FsError> {
        Ok(match self.u8()? {
            0 => FsError::PermissionDenied {
                path: self.path()?,
                secondary_path: self.opt_path()?,
                action: self.action()?,
                detail: self.str()?,
                os_message: self.str()?,
            },
            1 => FsError::NotFound {
                path: self.path()?,
                message: self.str()?,
            },
            2 => FsError::AlreadyExists {
                path: self.path()?,
                message: self.str()?,
            },
            3 => FsError::Other(self.str()?),
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid FsError tag: {other}"),
                ));
            }
        })
    }
}

fn invalid(detail: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail)
}

pub fn encode_request(req: &Request) -> Vec<u8> {
    let mut e = Enc::new();
    e.u8(PROTOCOL_VERSION);
    match req {
        Request::OpenDir { path } => { e.u8(1); e.path(path); }
        Request::ReadDirBatch { handle, limit } => { e.u8(34); e.u64(*handle); e.u32(*limit); }
        Request::Stat { path } => { e.u8(2); e.path(path); }
        Request::Exists { path } => { e.u8(3); e.path(path); }
        Request::IsDir { path } => { e.u8(4); e.path(path); }
        Request::FileSize { path } => { e.u8(5); e.path(path); }
        Request::GetMode { path } => { e.u8(6); e.path(path); }
        Request::StatOwner { path } => { e.u8(7); e.path(path); }
        Request::CreateDir { path } => { e.u8(8); e.path(path); }
        Request::CreateFile { path } => { e.u8(9); e.path(path); }
        Request::RemoveFile { path } => { e.u8(10); e.path(path); }
        Request::RemoveDirAll { path } => { e.u8(11); e.path(path); }
        Request::TryRename { src, dest } => { e.u8(12); e.path(src); e.path(dest); }
        Request::RenameNoReplace { src, dest } => { e.u8(26); e.path(src); e.path(dest); }
        Request::SetPermissions { path, mode } => { e.u8(14); e.path(path); e.u32(*mode); }
        Request::SetReadonly { path, readonly } => { e.u8(15); e.path(path); e.bool(*readonly); }
        Request::OpenRead { path } => { e.u8(16); e.path(path); }
        Request::OpenReadSeek { path } => { e.u8(17); e.path(path); }
        Request::ReadChunk { handle, max_bytes } => { e.u8(18); e.u64(*handle); e.u32(*max_bytes); }
        Request::SeekRead { handle, position } => {
            e.u8(19);
            e.u64(*handle);
            let (origin, offset) = match *position {
                SeekFrom::Start(offset) => (0, offset),
                SeekFrom::Current(offset) => (1, offset as u64),
                SeekFrom::End(offset) => (2, offset as u64),
            };
            e.u8(origin);
            e.u64(offset);
        }
        Request::CreateWrite { path } => { e.u8(20); e.path(path); }
        Request::WriteChunk { handle, data } => { e.u8(21); e.u64(*handle); e.bytes(data); }
        Request::FlushHandle { handle } => { e.u8(22); e.u64(*handle); }
        Request::CloseHandle { handle } => { e.u8(23); e.u64(*handle); }
        Request::InspectDestination { path } => { e.u8(27); e.path(path); }
        Request::BeginStage { path } => { e.u8(28); e.path(path); }
        Request::StageMode { handle, mode } => { e.u8(29); e.u64(*handle); e.u32(*mode); }
        Request::CommitStage { handle, expected } => {
            e.u8(30); e.u64(*handle);
            e.revision(match expected {
                ExpectedDestination::Absent => None,
                ExpectedDestination::Replace(revision) => Some(revision),
            });
        }
        Request::AbortStage { handle } => { e.u8(31); e.u64(*handle); }
        Request::MoveStamp { path } => { e.u8(32); e.path(path); }
        Request::RemoveCopied { path, expected } => { e.u8(33); e.path(path); e.stamp(expected); }
        Request::Ping => { e.u8(24); }
        Request::Shutdown => { e.u8(25); }
    }
    e.buf
}

pub fn decode_request(data: &[u8]) -> io::Result<Request> {
    let mut d = Dec::new(data);
    if d.u8()? != PROTOCOL_VERSION {
        return Err(invalid("Incompatible elevation protocol version"));
    }
    let value = match d.u8()? {
        1 => Request::OpenDir { path: d.path()? },
        34 => Request::ReadDirBatch { handle: d.u64()?, limit: d.u32()? },
        2 => Request::Stat { path: d.path()? },
        3 => Request::Exists { path: d.path()? },
        4 => Request::IsDir { path: d.path()? },
        5 => Request::FileSize { path: d.path()? },
        6 => Request::GetMode { path: d.path()? },
        7 => Request::StatOwner { path: d.path()? },
        8 => Request::CreateDir { path: d.path()? },
        9 => Request::CreateFile { path: d.path()? },
        10 => Request::RemoveFile { path: d.path()? },
        11 => Request::RemoveDirAll { path: d.path()? },
        12 => Request::TryRename { src: d.path()?, dest: d.path()? },
        26 => Request::RenameNoReplace { src: d.path()?, dest: d.path()? },
        14 => Request::SetPermissions { path: d.path()?, mode: d.u32()? },
        15 => Request::SetReadonly { path: d.path()?, readonly: d.bool()? },
        16 => Request::OpenRead { path: d.path()? },
        17 => Request::OpenReadSeek { path: d.path()? },
        18 => Request::ReadChunk { handle: d.u64()?, max_bytes: d.u32()? },
        19 => {
            let handle = d.u64()?;
            let origin = d.u8()?;
            let offset = d.u64()?;
            let position = match origin {
                0 => SeekFrom::Start(offset),
                1 => SeekFrom::Current(offset as i64),
                2 => SeekFrom::End(offset as i64),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "Unknown seek origin")),
            };
            Request::SeekRead { handle, position }
        }
        20 => Request::CreateWrite { path: d.path()? },
        21 => Request::WriteChunk { handle: d.u64()?, data: d.bytes()? },
        22 => Request::FlushHandle { handle: d.u64()? },
        23 => Request::CloseHandle { handle: d.u64()? },
        24 => Request::Ping,
        25 => Request::Shutdown,
        27 => Request::InspectDestination { path: d.path()? },
        28 => Request::BeginStage { path: d.path()? },
        29 => Request::StageMode { handle: d.u64()?, mode: d.u32()? },
        30 => Request::CommitStage {
            handle: d.u64()?,
            expected: d.revision()?.map_or(ExpectedDestination::Absent, ExpectedDestination::Replace),
        },
        31 => Request::AbortStage { handle: d.u64()? },
        32 => Request::MoveStamp { path: d.path()? },
        33 => Request::RemoveCopied { path: d.path()?, expected: d.stamp()? },
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown Request tag: {other}"),
            ));
        }
    };
    if d.pos != data.len() {
        return Err(invalid("Trailing data in IPC frame"));
    }
    Ok(value)
}

pub fn encode_response(resp: &Response) -> Vec<u8> {
    let mut e = Enc::new();
    e.u8(PROTOCOL_VERSION);
    match resp {
        Response::Unit => { e.u8(1); }
        Response::Bool(b) => { e.u8(2); e.bool(*b); }
        Response::U64(v) => { e.u8(3); e.u64(*v); }
        Response::OptU32(v) => { e.u8(5); e.opt_u32(*v); }
        Response::OptOwner(o) => {
            e.u8(6);
            match o {
                Some((u, g)) => { e.u8(1); e.str(u); e.str(g); }
                None => e.u8(0),
            }
        }
        Response::DirectoryBatch { entries, end } => {
            e.u8(7);
            e.u32(entries.len() as u32);
            for item in entries {
                e.entry(item);
            }
            match end {
                None => e.u8(0),
                Some(Ok(())) => e.u8(1),
                Some(Err(error)) => { e.u8(2); e.lookup_error(error); }
            }
        }
        Response::Entry(item) => { e.u8(8); e.entry(item); }
        Response::Handle(h) => { e.u8(9); e.u64(*h); }
        Response::OptHandle(h) => { e.u8(10); e.opt_u64(*h); }
        Response::Bytes(b) => { e.u8(11); e.bytes(b); }
        Response::Pong { idle_remaining_secs } => { e.u8(12); e.u64(*idle_remaining_secs); }
        Response::Destination(destination) => {
            e.u8(15);
            match destination {
                WriteDestination::Absent => e.u8(0),
                WriteDestination::Directory => e.u8(1),
                WriteDestination::File(revision) => { e.u8(2); e.revision(revision.as_ref()); }
                WriteDestination::Other => e.u8(3),
            }
        }
        Response::Commit(outcome) => {
            e.u8(16);
            match outcome {
                CommitOutcome::Committed { revision } => { e.u8(0); e.revision(revision.as_ref()); }
                CommitOutcome::Aborted => e.u8(1),
                CommitOutcome::Conflict => e.u8(2),
                CommitOutcome::Failed(error) => { e.u8(3); e.lookup_error(error); }
                CommitOutcome::Unknown(error) => { e.u8(4); e.lookup_error(error); }
            }
        }
        Response::LookupError(error) => { e.u8(17); e.lookup_error(error); }
        Response::MoveStamp(stamp) => {
            e.u8(18);
            e.bool(stamp.is_some());
            if let Some(stamp) = stamp { e.stamp(stamp); }
        }
        Response::Bye => { e.u8(13); }
        Response::Err(err) => { e.u8(14); e.fs_error(err); }
    }
    e.buf
}

pub fn decode_response(data: &[u8]) -> io::Result<Response> {
    let mut d = Dec::new(data);
    if d.u8()? != PROTOCOL_VERSION {
        return Err(invalid("Incompatible elevation protocol version"));
    }
    let value = match d.u8()? {
        1 => Response::Unit,
        2 => Response::Bool(d.bool()?),
        3 => Response::U64(d.u64()?),
        5 => Response::OptU32(d.opt_u32()?),
        6 => {
            if d.u8()? == 0 {
                Response::OptOwner(None)
            } else {
                Response::OptOwner(Some((d.str()?, d.str()?)))
            }
        }
        7 => {
            let count = d.u32()? as usize;
            let mut list = Vec::with_capacity(count.min(1024));
            for _ in 0..count {
                list.push(d.entry()?);
            }
            let end = match d.u8()? {
                0 => None,
                1 => Some(Ok(())),
                2 => Some(Err(d.lookup_error()?)),
                _ => return Err(invalid("Invalid directory completion tag")),
            };
            Response::DirectoryBatch { entries: list, end }
        }
        8 => Response::Entry(d.entry()?),
        9 => Response::Handle(d.u64()?),
        10 => Response::OptHandle(d.opt_u64()?),
        11 => Response::Bytes(d.bytes()?),
        12 => Response::Pong { idle_remaining_secs: d.u64()? },
        13 => Response::Bye,
        14 => Response::Err(d.fs_error()?),
        15 => Response::Destination(match d.u8()? {
            0 => WriteDestination::Absent,
            1 => WriteDestination::Directory,
            2 => WriteDestination::File(d.revision()?),
            3 => WriteDestination::Other,
            _ => return Err(invalid("Invalid destination kind")),
        }),
        16 => Response::Commit(match d.u8()? {
            0 => CommitOutcome::Committed { revision: d.revision()? },
            1 => CommitOutcome::Aborted,
            2 => CommitOutcome::Conflict,
            3 => CommitOutcome::Failed(d.lookup_error()?),
            4 => CommitOutcome::Unknown(d.lookup_error()?),
            _ => return Err(invalid("Invalid commit outcome")),
        }),
        17 => Response::LookupError(d.lookup_error()?),
        18 => Response::MoveStamp(if d.bool()? { Some(d.stamp()?) } else { None }),
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown Response tag: {other}"),
            ));
        }
    };
    if d.pos != data.len() {
        return Err(invalid("Trailing data in IPC frame"));
    }
    Ok(value)
}

pub fn write_frame<W: Write>(w: &mut W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(payload)?;
    w.flush()
}

fn read_frame_payload<R: Read>(r: &mut R, len_buf: [u8; 4]) -> io::Result<Vec<u8>> {
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_FRAME_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("IPC frame exceeds max size ({len} bytes)"),
        ));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf)?;
    read_frame_payload(r, len_buf)
}

/// Read the next length-prefixed frame, returning `Ok(None)` if the read timed out
/// cleanly *before* any byte of the frame arrived (so idle timeouts can be enforced
/// without corrupting frame boundaries).
pub fn read_frame_idle_aware<R: crate::client::ByteStream>(r: &mut R, frame_timeout: Duration) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    loop {
        match r.read(&mut len_buf[..1]) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "IPC peer disconnected")),
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
            Err(err) => return Err(err),
        }
    }

    let deadline = std::time::Instant::now() + frame_timeout.max(Duration::from_millis(1));
    let resume = |buffer: &mut [u8]| loop {
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC frame deadline exceeded"));
        }
        match r.read(buffer) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                if !r.is_peer_alive() {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "IPC peer disconnected"));
                }
                std::thread::sleep(Duration::from_millis(2));
            }

            result => return result,
        }
    };
    let mut reader = ReaderFn(resume);
    reader.read_exact(&mut len_buf[1..])?;
    read_frame_payload(&mut reader, len_buf).map(Some)
}

struct ReaderFn<F>(F);

impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReaderFn<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (self.0)(buf)
    }
}
