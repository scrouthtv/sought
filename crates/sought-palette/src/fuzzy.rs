/// Result of a fuzzy match against a candidate string.
#[derive(Debug, Clone, PartialEq)]
pub struct FuzzyMatch {
    pub score: f64,
    /// Character indices in `candidate` that matched the query (sorted, deduplicated).
    pub indices: Vec<usize>,
}

/// Case-insensitive multi-token + subsequence fuzzy matcher.
///
/// - Empty / whitespace-only query matches everything with score `0.0`.
/// - Multiple whitespace-separated tokens must all match `candidate`.
/// - Rewards exact matches, prefixes, path/word boundaries, consecutive character runs,
///   and basename (final path segment) hits; applies a small length/gap penalty for clean ties.
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.is_empty() {
        return Some(FuzzyMatch {
            score: 0.0,
            indices: Vec::new(),
        });
    }

    let cand_chars: Vec<char> = candidate.chars().collect();
    let cand_lower: Vec<char> = cand_chars
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();

    if cand_chars.is_empty() {
        return None;
    }

    // Start index of the basename (after last '/' or '\\', ignoring trailing separators).
    let trimmed_len = cand_chars
        .iter()
        .rposition(|&c| c != '/' && c != '\\')
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let basename_start = cand_chars[..trimmed_len]
        .iter()
        .rposition(|&c| c == '/' || c == '\\')
        .map(|idx| idx + 1)
        .unwrap_or(0);

    let mut total_score = 0.0;
    let mut all_indices = Vec::new();

    for token in &tokens {
        let token_lower: Vec<char> = token.chars().map(|c| c.to_ascii_lowercase()).collect();
        let (tok_score, tok_indices) =
            match_single_token(&token_lower, &cand_chars, &cand_lower, basename_start)?;
        total_score += tok_score;
        all_indices.extend(tok_indices);
    }

    // Bonus for full query exact or prefix match on the entire candidate or its basename.
    let full_lower: Vec<char> = query.trim().chars().map(|c| c.to_ascii_lowercase()).collect();
    if cand_lower == full_lower {
        total_score += 80.0;
    } else if cand_lower.starts_with(&full_lower) {
        total_score += 40.0;
    } else if basename_start < trimmed_len {
        let base_slice = &cand_lower[basename_start..trimmed_len];
        if base_slice == full_lower.as_slice() {
            total_score += 75.0;
        } else if base_slice.starts_with(&full_lower) {
            total_score += 45.0;
        }
    }

    // Slight preference for shorter / shallower targets on equal match quality.
    total_score -= (cand_chars.len() as f64) * 0.05;

    all_indices.sort_unstable();
    all_indices.dedup();
    Some(FuzzyMatch {
        score: total_score,
        indices: all_indices,
    })
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\' | '_' | '-' | ' ' | '.' | ':')
}

fn is_boundary(cand_chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = cand_chars[idx - 1];
    let cur = cand_chars[idx];
    is_separator(prev) || (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
}

/// Match a single lowercased token against `cand_lower`.
/// Prefers contiguous substring matches (especially in the basename or at word boundaries)
/// over scattered subsequence matches.
fn match_single_token(
    token: &[char],
    cand_chars: &[char],
    cand_lower: &[char],
    basename_start: usize,
) -> Option<(f64, Vec<usize>)> {
    if token.is_empty() {
        return Some((0.0, Vec::new()));
    }

    // Fast path: check for best contiguous substring occurrence first.
    if token.len() <= cand_lower.len() {
        let mut best_sub: Option<(f64, usize)> = None;
        for start in 0..=cand_lower.len() - token.len() {
            if cand_lower[start..start + token.len()] == *token {
                let end = start + token.len();
                let mut score = (token.len() as f64) * 16.0 + 35.0;
                if is_boundary(cand_chars, start) {
                    score += 20.0;
                }
                if end == cand_lower.len() || is_separator(cand_chars[end]) {
                    score += 12.0;
                }
                if start == 0 {
                    score += 12.0;
                }
                if start >= basename_start {
                    score += 26.0;
                    if start == basename_start {
                        score += 18.0;
                    }
                }
                if best_sub.is_none_or(|(best, _)| score > best) {
                    best_sub = Some((score, start));
                }
            }
        }
        if let Some((score, start)) = best_sub {
            return Some((score, (start..start + token.len()).collect()));
        }
    }

    // Subsequence match: try starting from basename first if possible, else full candidate,
    // and pick the higher-scoring alignment.
    let full_align = greedy_subsequence(token, cand_chars, cand_lower, 0, basename_start);
    let base_align = if basename_start > 0 {
        greedy_subsequence(token, cand_chars, cand_lower, basename_start, basename_start)
    } else {
        None
    };

    match (full_align, base_align) {
        (Some(a), Some(b)) => Some(if b.0 >= a.0 { b } else { a }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn greedy_subsequence(
    token: &[char],
    cand_chars: &[char],
    cand_lower: &[char],
    start_from: usize,
    basename_start: usize,
) -> Option<(f64, Vec<usize>)> {
    let mut indices = Vec::with_capacity(token.len());
    let mut pos = start_from;
    let mut score = 0.0;
    let mut consecutive = 0usize;

    for &tc in token {
        // Prefer a boundary match if one exists ahead before falling back to first match.
        let mut found = None;
        let mut i = pos;
        while i < cand_lower.len() {
            if cand_lower[i] == tc {
                if found.is_none() {
                    found = Some(i);
                }
                if is_boundary(cand_chars, i) || (indices.last().is_some_and(|&prev| i == prev + 1))
                {
                    // Only prefer boundary over earlier non-boundary if the rest of the token can still match.
                    if can_match_rest(&token[indices.len() + 1..], &cand_lower[i + 1..]) {
                        found = Some(i);
                        break;
                    }
                }
            }
            i += 1;
        }
        let idx = found?;
        let mut char_score = 4.0;
        if let Some(&prev) = indices.last() {
            if idx == prev + 1 {
                consecutive += 1;
                char_score += 8.0 + (consecutive as f64).min(4.0) * 2.0;
            } else {
                consecutive = 0;
                let gap = (idx - prev - 1) as f64;
                char_score -= gap.min(12.0) * 0.6;
            }
        }
        if is_boundary(cand_chars, idx) {
            char_score += 6.0;
        }
        if idx >= basename_start {
            char_score += 3.0;
        }
        score += char_score;
        indices.push(idx);
        pos = idx + 1;
    }

    Some((score, indices))
}

fn can_match_rest(rest: &[char], haystack: &[char]) -> bool {
    let mut pos = 0;
    for &tc in rest {
        let Some(offset) = haystack[pos..].iter().position(|&c| c == tc) else {
            return false;
        };
        pos += offset + 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_matches_all() {
        let m = fuzzy_match("   ", "/home/alex/projects").unwrap();
        assert_eq!(m.score, 0.0);
        assert!(m.indices.is_empty());
    }

    #[test]
    fn multi_token_matches_across_path_segments() {
        assert!(fuzzy_match("proj sought", "/home/alex/projects/sought").is_some());
        assert!(fuzzy_match("sought proj", "/home/alex/projects/sought").is_some());
        assert!(fuzzy_match("proj missing", "/home/alex/projects/sought").is_none());
    }

    #[test]
    fn basename_and_prefix_outrank_deep_scattered_match() {
        let direct = fuzzy_match("sought", "/home/alex/projects/sought").unwrap();
        let nested = fuzzy_match("sought", "/home/alex/sought/very/deep/nested/folder").unwrap();
        let scattered = fuzzy_match("sought", "/home/alex/some_u_g_h_t_dir").unwrap();
        assert!(direct.score > nested.score);
        assert!(nested.score > scattered.score);
    }

    #[test]
    fn word_boundary_initials_match_actions() {
        let m = fuzzy_match("nt", "New Tab").unwrap();
        assert_eq!(m.indices, vec![0, 4]);
    }
}
