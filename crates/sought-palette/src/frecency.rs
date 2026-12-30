use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Default maximum number of folder entries retained after pruning.
pub const DEFAULT_MAX_FOLDERS: usize = 500;
/// Default maximum number of file entries retained after pruning.
pub const DEFAULT_MAX_FILES: usize = 500;
/// Default maximum number of action entries retained after pruning.
pub const DEFAULT_MAX_ACTIONS: usize = 128;
/// Default total rank threshold before fasd-style aging (`* 0.9`) triggers.
pub const DEFAULT_MAX_TOTAL_RANK: f64 = 9000.0;

/// Single frecency entry tracking accumulated rank and last access timestamp (Unix epoch seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrecencyEntry {
    pub rank: f64,
    pub last_accessed: u64,
}

impl FrecencyEntry {
    /// Compute fasd-inspired frecency score at `now` (Unix epoch seconds):
    /// - `< 1 hour`: `rank * 4.0`
    /// - `< 1 day`: `rank * 2.0`
    /// - `< 1 week`: `rank * 0.5`
    /// - older: `rank * 0.25`
    pub fn score(self, now: u64) -> f64 {
        let age = now.saturating_sub(self.last_accessed);
        let weight = if age < 3_600 {
            4.0
        } else if age < 86_400 {
            2.0
        } else if age < 604_800 {
            0.5
        } else {
            0.25
        };
        self.rank * weight
    }
}

/// Returns current Unix epoch time in seconds (0 if system clock predates epoch).
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// In-memory fasd-style frecency table with automatic aging and pruning.
#[derive(Debug, Clone)]
pub struct FrecencyTable {
    entries: HashMap<String, FrecencyEntry>,
    max_entries: usize,
    max_total_rank: f64,
}

impl FrecencyTable {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            max_total_rank: DEFAULT_MAX_TOTAL_RANK,
        }
    }

    pub fn with_limits(max_entries: usize, max_total_rank: f64) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(1),
            max_total_rank: max_total_rank.max(10.0),
        }
    }

    pub fn from_entries(
        max_entries: usize,
        items: impl IntoIterator<Item = (String, FrecencyEntry)>,
    ) -> Self {
        let mut table = Self::new(max_entries);
        for (key, entry) in items {
            if !key.is_empty() && entry.rank.is_finite() && entry.rank > 0.0 {
                table.entries.insert(key, entry);
            }
        }
        table
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get(&self, key: &str) -> Option<FrecencyEntry> {
        self.entries.get(key).copied()
    }

    pub fn score(&self, key: &str, now: u64) -> f64 {
        self.entries
            .get(key)
            .map(|e| e.score(now))
            .unwrap_or(0.0)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, FrecencyEntry)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// Record an access for `key` at `now`, incrementing rank by `1.0`, then applying
    /// fasd-style aging and entry-count pruning if limits are exceeded.
    pub fn record(&mut self, key: impl Into<String>, now: u64) {
        let key = key.into();
        if key.is_empty() {
            return;
        }
        let entry = self.entries.entry(key).or_insert(FrecencyEntry {
            rank: 0.0,
            last_accessed: now,
        });
        entry.rank += 1.0;
        entry.last_accessed = entry.last_accessed.max(now);

        self.age_and_prune(now);
    }

    /// Export entries sorted deterministically by rank descending, then key ascending.
    pub fn to_sorted_vec(&self) -> Vec<(String, FrecencyEntry)> {
        let mut out: Vec<(String, FrecencyEntry)> = self
            .entries
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        out.sort_by(|a, b| {
            b.1.rank
                .total_cmp(&a.1.rank)
                .then_with(|| b.1.last_accessed.cmp(&a.1.last_accessed))
                .then_with(|| a.0.cmp(&b.0))
        });
        out
    }

    fn age_and_prune(&mut self, now: u64) {
        let total_rank: f64 = self.entries.values().map(|e| e.rank).sum();
        if total_rank > self.max_total_rank {
            self.entries.retain(|_, entry| {
                entry.rank *= 0.9;
                entry.rank >= 1.0
            });
        }

        if self.entries.len() > self.max_entries {
            let mut scored: Vec<(String, f64)> = self
                .entries
                .iter()
                .map(|(k, e)| (k.clone(), e.score(now)))
                .collect();
            scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (drop_key, _) in scored.into_iter().skip(self.max_entries) {
                self.entries.remove(&drop_key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fasd_decay_buckets() {
        let now = 10_000_000;
        let base = 5.0;

        let recent = FrecencyEntry {
            rank: base,
            last_accessed: now - 100,
        };
        assert_eq!(recent.score(now), base * 4.0);

        let today = FrecencyEntry {
            rank: base,
            last_accessed: now - 7_200,
        };
        assert_eq!(today.score(now), base * 2.0);

        let week = FrecencyEntry {
            rank: base,
            last_accessed: now - 200_000,
        };
        assert_eq!(week.score(now), base * 0.5);

        let old = FrecencyEntry {
            rank: base,
            last_accessed: now - 2_000_000,
        };
        assert_eq!(old.score(now), base * 0.25);
    }

    #[test]
    fn record_increments_rank_and_ages_when_over_threshold() {
        let mut table = FrecencyTable::with_limits(50, 10.0);
        for i in 0..10 {
            table.record(format!("/dir/{i}"), 1_000 + i);
        }
        assert_eq!(table.len(), 10);
        // Trigger aging: total rank becomes 11.0 > 10.0; entries with rank 1.0 become 0.9 and drop,
        // while the repeated entry with rank 2.0 becomes 1.8 and survives.
        table.record("/dir/0", 2_000);
        assert_eq!(table.len(), 1);
        let survived = table.get("/dir/0").unwrap();
        assert!((survived.rank - 1.8).abs() < 1e-6);
    }

    #[test]
    fn prunes_lowest_frecency_entries_when_exceeding_max_entries() {
        let mut table = FrecencyTable::with_limits(3, 10_000.0);
        table.record("/old", 1_000);
        table.record("/mid", 100_000);
        table.record("/mid", 100_001);
        table.record("/fresh", 200_000);
        table.record("/newest", 200_010);

        assert_eq!(table.len(), 3);
        assert!(!table.contains("/old"));
        assert!(table.contains("/mid"));
        assert!(table.contains("/fresh"));
        assert!(table.contains("/newest"));
    }
}
