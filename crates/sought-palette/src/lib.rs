pub mod frecency;
pub mod fuzzy;
pub mod indexer;

pub use frecency::{
    now_epoch_secs, FrecencyEntry, FrecencyTable, DEFAULT_MAX_ACTIONS, DEFAULT_MAX_FILES,
    DEFAULT_MAX_FOLDERS, DEFAULT_MAX_TOTAL_RANK,
};
pub use fuzzy::{fuzzy_match, FuzzyMatch};
pub use indexer::{
    IndexScope, IndexedPath, MockPathIndexer, NoopPathIndexer, PathIndexer, SystemPathIndexer,
};

/// Command Palette filter categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaletteCategory {
    All,
    Folders,
    Files,
    Actions,
}

impl PaletteCategory {
    pub const ALL: [Self; 4] = [Self::All, Self::Folders, Self::Files, Self::Actions];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Folders => "Folders",
            Self::Files => "Files",
            Self::Actions => "Actions",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Folders,
            Self::Folders => Self::Files,
            Self::Files => Self::Actions,
            Self::Actions => Self::All,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::All => Self::Actions,
            Self::Folders => Self::All,
            Self::Files => Self::Folders,
            Self::Actions => Self::Files,
        }
    }
}

/// Origin tier of a folder candidate in the Command Palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FolderSource {
    /// Discovered asynchronously via OS path indexer (`plocate`, `mdfind`, `es.exe`).
    Indexer = 0,
    /// Seeded from open tabs, tab history, mounted drives, or OS user dirs.
    Seeded = 1,
    /// Previously visited by the user and tracked in the frecency database.
    Visited = 2,
}

/// Origin tier of a file candidate in the Command Palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileSource {
    /// Discovered asynchronously via OS path indexer (`plocate`, `mdfind`, `es.exe`).
    Indexer = 0,
    /// Seen in memory during the current session (open tabs or browsed directories).
    Seen = 1,
    /// Previously opened/previewed/edited by the user and tracked in the frecency database.
    Opened = 2,
}

/// Combine fuzzy match quality with fasd-style frecency score.
///
/// - When `query_empty` is true, ranking is driven purely by frecency.
/// - Otherwise, fuzzy score dominates relevance while `ln(1 + frecency)` provides a smooth
///   frecency boost so frequently/recently used items rise naturally without burying exact hits.
pub fn combined_score(fuzzy_score: f64, frecency: f64, query_empty: bool) -> f64 {
    if query_empty {
        frecency
    } else {
        fuzzy_score + (frecency.max(0.0)).ln_1p() * 14.0
    }
}

/// Compute a folder's ranking key so `Visited` folders always outrank `Indexer` hits.
pub fn folder_rank_key(
    source: FolderSource,
    fuzzy_score: f64,
    frecency: f64,
    query_empty: bool,
) -> (u8, f64) {
    let tier = match source {
        FolderSource::Visited => 2,
        FolderSource::Seeded => 1,
        FolderSource::Indexer => 0,
    };
    (tier, combined_score(fuzzy_score, frecency, query_empty))
}

/// Compute a file's ranking key so `Opened` files always outrank `Seen` and `Indexer` hits.
pub fn file_rank_key(
    source: FileSource,
    fuzzy_score: f64,
    frecency: f64,
    query_empty: bool,
) -> (u8, f64) {
    let tier = match source {
        FileSource::Opened => 2,
        FileSource::Seen => 1,
        FileSource::Indexer => 0,
    };
    (tier, combined_score(fuzzy_score, frecency, query_empty))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_cycle_wraps() {
        assert_eq!(PaletteCategory::All.next(), PaletteCategory::Folders);
        assert_eq!(PaletteCategory::Folders.next(), PaletteCategory::Files);
        assert_eq!(PaletteCategory::Files.next(), PaletteCategory::Actions);
        assert_eq!(PaletteCategory::Actions.next(), PaletteCategory::All);
        assert_eq!(PaletteCategory::All.prev(), PaletteCategory::Actions);
        assert_eq!(PaletteCategory::Actions.prev(), PaletteCategory::Files);
        assert_eq!(PaletteCategory::Files.prev(), PaletteCategory::Folders);
        assert_eq!(PaletteCategory::Folders.prev(), PaletteCategory::All);
    }

    #[test]
    fn visited_folder_always_outranks_indexer_hit() {
        let visited = folder_rank_key(FolderSource::Visited, 10.0, 2.0, false);
        let indexed = folder_rank_key(FolderSource::Indexer, 500.0, 0.0, false);
        assert!(visited.0 > indexed.0);
    }

    #[test]
    fn opened_file_outranks_seen_and_indexer() {
        let opened = file_rank_key(FileSource::Opened, 10.0, 2.0, false);
        let seen = file_rank_key(FileSource::Seen, 200.0, 0.0, false);
        let indexed = file_rank_key(FileSource::Indexer, 500.0, 0.0, false);
        assert!(opened.0 > seen.0);
        assert!(seen.0 > indexed.0);
    }

    #[test]
    fn frecency_breaks_equal_fuzzy_ties() {
        let hot = combined_score(50.0, 20.0, false);
        let cold = combined_score(50.0, 0.5, false);
        assert!(hot > cold);
    }
}
