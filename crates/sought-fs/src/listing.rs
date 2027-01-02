use crate::{FileEntry, LookupError, RequestContext};
use std::num::NonZeroUsize;

/// The inexpensive fields requested alongside each name and kind. Providers may
/// reuse extra fields already supplied in the listing response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingFields {
    Names,
    /// Available size, date and attributes. Leave unavailable fields unknown;
    /// do not perform separate remote lookups or read file contents.
    Panel,
}

/// A page can deliver rows and a terminal outcome together. Failed or cancelled
/// listings may already have delivered rows. Only successful exhaustion is complete.
pub struct DirectoryBatch {
    pub entries: Vec<FileEntry>,
    pub end: Option<Result<(), LookupError>>,
}

/// An open directory enumeration. A nonterminal page may be empty (for example
/// after provider-side filtering). The caller must stop after a terminal page.
/// Native implementations should check the request context during blocking work
/// and account for emitted rows using `RequestContext::charge`.
pub trait DirectoryCursor: Send {
    /// Return at most `limit` rows, using the request context from opening the cursor.
    fn next_batch(&mut self, limit: NonZeroUsize, context: &RequestContext) -> DirectoryBatch;
}

pub(crate) fn vector_cursor(
    read: impl FnOnce() -> Result<Vec<FileEntry>, String>,
    context: &RequestContext,
) -> Result<Box<dyn DirectoryCursor>, LookupError> {
    context.check_cancelled()?;
    let entries =
        read().map_err(|detail| LookupError::new(crate::LookupErrorKind::Other, detail))?;
    context.check_cancelled()?;
    Ok(Box::new(VectorCursor(entries.into_iter())))
}

struct VectorCursor(pub std::vec::IntoIter<FileEntry>);

impl DirectoryCursor for VectorCursor {
    fn next_batch(&mut self, limit: NonZeroUsize, context: &RequestContext) -> DirectoryBatch {
        let count = self.0.len().min(limit.get());
        if let Err(error) = context.charge(0, count as u64) {
            return DirectoryBatch {
                entries: Vec::new(),
                end: Some(Err(error)),
            };
        }
        let entries = self.0.by_ref().take(count).collect();
        DirectoryBatch {
            entries,
            end: (self.0.len() == 0).then_some(Ok(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileSystem, LookupErrorKind, MockFs};
    use std::path::Path;

    #[test]
    fn vector_adapter_delivers_bounded_pages_and_observes_cancellation() {
        let fs = MockFs::new(false);
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs.add_file(format!("/dir/{name}"), b"content");
        }
        let path = Path::new("/dir");
        let context = RequestContext::default();
        let limit = NonZeroUsize::new(2).unwrap();
        let mut cursor = fs
            .open_directory(path, ListingFields::Panel, &context)
            .unwrap();
        let first = cursor.next_batch(limit, &context);
        assert_eq!(first.entries.len(), 2);
        assert!(first.end.is_none());
        let last = cursor.next_batch(limit, &context);
        assert_eq!(last.entries.len(), 2);
        assert_eq!(last.end, Some(Ok(())));

        let mut cursor = fs
            .open_directory(path, ListingFields::Panel, &context)
            .unwrap();
        assert_eq!(cursor.next_batch(limit, &context).entries.len(), 2);
        context.cancel();
        let cancelled = cursor.next_batch(limit, &context);
        assert!(cancelled.entries.is_empty());
        assert_eq!(
            cancelled.end.unwrap().unwrap_err().kind,
            LookupErrorKind::Cancelled
        );
    }
}
