//! Fixed-size 64 KiB LRU block cache for O(1)-RAM sliding-window file viewing.
//!
//! Instead of replacing a monolithic 512 KiB buffer on every scroll boundary crossing,
//! viewers keep up to `MAX_CACHED_BLOCKS` (16 × 64 KiB = 1 MiB) recently visited blocks hot
//! in memory. Crossing a boundary reads only a single 64 KiB block (~0.1 ms on SSD), and
//! scrolling back and forth across boundaries hits RAM in 0 ms with zero disk I/O.

use std::collections::HashMap;

pub(crate) const BLOCK_SIZE: usize = 64 * 1024;
pub(crate) const MAX_CACHED_BLOCKS: usize = 16; // 1 MiB max RAM

struct CacheEntry {
    bytes: Vec<u8>,
    last_used: u64,
}

#[derive(Default)]
pub(crate) struct BlockCache {
    blocks: HashMap<u64, CacheEntry>,
    clock: u64,
}

impl BlockCache {
    pub(crate) fn clear(&mut self) {
        self.blocks.clear();
        self.clock = 0;
    }

    pub(crate) fn block_index(byte_offset: u64) -> u64 {
        byte_offset / BLOCK_SIZE as u64
    }

    pub(crate) fn contains(&self, block_idx: u64) -> bool {
        self.blocks.contains_key(&block_idx)
    }

    pub(crate) fn get(&self, block_idx: u64) -> Option<&[u8]> {
        self.blocks.get(&block_idx).map(|e| e.bytes.as_slice())
    }

    /// Insert a decoded/read 64 KiB block, evicting the least-recently-used block if over cap.
    pub(crate) fn insert(&mut self, block_idx: u64, bytes: Vec<u8>) {
        self.clock = self.clock.wrapping_add(1);
        let tick = self.clock;
        self.blocks.insert(
            block_idx,
            CacheEntry {
                bytes,
                last_used: tick,
            },
        );
        while self.blocks.len() > MAX_CACHED_BLOCKS {
            if let Some((&evict_key, _)) = self.blocks.iter().min_by_key(|(_, e)| e.last_used) {
                self.blocks.remove(&evict_key);
            } else {
                break;
            }
        }
    }

    /// Touch a block to mark it recently used during rendering.
    pub(crate) fn touch(&mut self, block_idx: u64) {
        if let Some(entry) = self.blocks.get_mut(&block_idx) {
            self.clock = self.clock.wrapping_add(1);
            entry.last_used = self.clock;
        }
    }

    /// Copy up to `buf.len()` bytes starting at `byte_offset` across 1 or 2 cached blocks.
    /// Returns the number of contiguous bytes copied (0 if the starting block is not cached).
    pub(crate) fn read_into(&self, byte_offset: u64, buf: &mut [u8]) -> usize {
        let mut written = 0;
        let mut cursor = byte_offset;
        while written < buf.len() {
            let b_idx = Self::block_index(cursor);
            let Some(block) = self.get(b_idx) else {
                break;
            };
            let in_block = (cursor % BLOCK_SIZE as u64) as usize;
            if in_block >= block.len() {
                break;
            }
            let avail = block.len() - in_block;
            let take = avail.min(buf.len() - written);
            buf[written..written + take].copy_from_slice(&block[in_block..in_block + take]);
            written += take;
            cursor += take as u64;
            if take < avail || block.len() < BLOCK_SIZE {
                break;
            }
        }
        written
    }

    /// Return the block indices covering `[start_byte, end_byte)` that are not yet cached.
    pub(crate) fn missing_blocks(&self, start_byte: u64, end_byte: u64, total_size: u64) -> Vec<u64> {
        if total_size == 0 || start_byte >= total_size {
            return Vec::new();
        }
        let clamped_end = end_byte.min(total_size).max(start_byte.saturating_add(1));
        let first_b = Self::block_index(start_byte);
        let last_b = Self::block_index(clamped_end.saturating_sub(1));
        let mut missing = Vec::new();
        for b in first_b..=last_b {
            if !self.contains(b) {
                missing.push(b);
            }
        }
        missing
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.blocks.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_cache_evicts_lru_and_reads_across_block_boundaries() {
        let mut cache = BlockCache::default();
        let mut b0 = vec![0xAA; BLOCK_SIZE];
        b0[BLOCK_SIZE - 2] = 0x11;
        b0[BLOCK_SIZE - 1] = 0x22;
        let mut b1 = vec![0xBB; BLOCK_SIZE];
        b1[0] = 0x33;
        b1[1] = 0x44;
        cache.insert(0, b0);
        cache.insert(1, b1);

        let mut out = [0u8; 4];
        let n = cache.read_into((BLOCK_SIZE - 2) as u64, &mut out);
        assert_eq!(n, 4);
        assert_eq!(out, [0x11, 0x22, 0x33, 0x44]);

        // Touch block 0 so block 1 becomes oldest, then fill beyond MAX_CACHED_BLOCKS.
        cache.touch(0);
        for i in 2..(MAX_CACHED_BLOCKS as u64 + 4) {
            cache.insert(i, vec![i as u8; 16]);
        }
        assert_eq!(cache.len(), MAX_CACHED_BLOCKS);
        assert!(!cache.contains(1), "oldest untouched block should be evicted");
    }
}
