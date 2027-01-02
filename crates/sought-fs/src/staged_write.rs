use crate::{EntryKind, LookupError, LookupErrorKind, RequestContext, Revision};
use std::io::Write;
use std::path::Path;

/// Destination observed before a transfer or conflict decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteDestination {
    Absent,
    Directory,
    File(Option<Revision>),
    Other,
}

/// The target condition supplied at publication. A validator must be checked atomically
/// by the provider. A hint permits a best-effort recheck immediately before replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedDestination {
    Absent,
    Replace(Revision),
}

impl ExpectedDestination {
    pub(crate) fn matches(&self, destination: &WriteDestination) -> bool {
        match (self, destination) {
            (Self::Absent, WriteDestination::Absent) => true,
            (Self::Replace(expected), WriteDestination::File(Some(actual))) => expected == actual,
            _ => false,
        }
    }
}

impl From<crate::EntryMetadata> for WriteDestination {
    fn from(entry: crate::EntryMetadata) -> Self {
        match entry.kind {
            EntryKind::Dir => Self::Directory,
            EntryKind::File if entry.flags.special.is_none() => Self::File(entry.revision),
            _ => Self::Other,
        }
    }
}

/// Publication is separate from writing, flushing or dropping a staged writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    Committed {
        revision: Option<Revision>,
    },
    Aborted,
    Conflict,
    Failed(LookupError),
    /// A remote acknowledgement was lost or the provider cannot establish which state applied.
    /// The caller must reconcile the destination before retrying or removing a move source.
    Unknown(LookupError),
}

/// An unpublished file held by the destination provider. Dropping the handle must never
/// publish. Explicit abort allows a provider to report staging cleanup failures.
pub trait StagedWrite: Write + Send {
    /// Optional same-provider copy into the private stage, with no change to the live target.
    /// Returning `Ok(None)` leaves the stage available for a streamed copy.
    fn try_copy_from(&mut self, _source: &Path) -> Result<Option<u64>, LookupError> {
        Ok(None)
    }

    /// Apply source Unix permission bits on providers that support them.
    fn set_unix_mode(&mut self, _mode: u32) -> Result<(), LookupError> {
        Ok(())
    }

    /// Finish staging and publish at most once. Errors known to precede publication use
    /// Failed or Conflict. If cancellation is observed before publication this reports Aborted.
    fn commit(
        self: Box<Self>,
        expected: &ExpectedDestination,
        context: &RequestContext,
    ) -> CommitOutcome;

    fn abort(self: Box<Self>) -> Result<(), LookupError>;
}

pub(crate) fn unsupported() -> LookupError {
    LookupError::new(
        LookupErrorKind::Unsupported,
        "Staged file publication unsupported",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileSystem, MockFs};
    use std::io::Write;

    #[test]
    fn only_commit_publishes_and_returns_the_new_revision() {
        let fs = MockFs::new(false);
        let path = Path::new("/file");
        let context = RequestContext::default();
        fs.add_file(path, b"old");
        let WriteDestination::File(Some(previous)) =
            fs.inspect_write_destination(path, &context).unwrap()
        else {
            panic!("expected a file with a revision");
        };

        let mut writer = fs.begin_staged_write(path, &context).unwrap();
        writer.write_all(b"aborted").unwrap();
        writer.abort().unwrap();
        let mut writer = fs.begin_staged_write(path, &context).unwrap();
        writer.write_all(b"dropped").unwrap();
        drop(writer);
        assert_eq!(fs.read_file_bytes(path).unwrap(), b"old");

        let mut writer = fs.begin_staged_write(path, &context).unwrap();
        writer.write_all(b"new").unwrap();
        writer.flush().unwrap();
        assert_eq!(fs.read_file_bytes(path).unwrap(), b"old");
        let CommitOutcome::Committed {
            revision: Some(revision),
        } = writer.commit(&ExpectedDestination::Replace(previous.clone()), &context)
        else {
            panic!("expected confirmed publication");
        };
        assert_ne!(revision, previous);
        assert_eq!(
            fs.inspect_write_destination(path, &context).unwrap(),
            WriteDestination::File(Some(revision))
        );
        assert_eq!(fs.read_file_bytes(path).unwrap(), b"new");
    }
}
