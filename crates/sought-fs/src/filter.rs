/// Pre-compiled text filter supporting `*` as the only wildcard (no regex).
///
/// Stores the pattern characters (pre-lowercased when case-insensitive) so repeated
/// matching against directory entries avoids per-entry `String` and `Vec<char>` allocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledFilter {
    pattern: Vec<char>,
    has_wildcard: bool,
    case_sensitive: bool,
}

impl CompiledFilter {
    /// Compile `pattern` for repeated matching with configurable case sensitivity.
    pub fn new(pattern: &str, case_sensitive: bool) -> Self {
        let chars: Vec<char> = if case_sensitive {
            pattern.chars().collect()
        } else {
            pattern.chars().flat_map(char::to_lowercase).collect()
        };
        let has_wildcard = chars.contains(&'*');
        Self {
            pattern: chars,
            has_wildcard,
            case_sensitive,
        }
    }

    /// Returns `true` if the pattern is empty (matches everything).
    pub fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }

    /// Returns `true` if `name` matches this filter.
    pub fn matches(&self, name: &str) -> bool {
        self.matches_chars(name.chars())
    }

    /// Returns `true` if the character stream `name` matches this filter without allocating.
    pub fn matches_chars(&self, name: impl Iterator<Item = char> + Clone) -> bool {
        if self.pattern.is_empty() {
            return true;
        }
        if !self.has_wildcard {
            return if self.case_sensitive {
                prefix_match(self.pattern.iter().copied(), name)
            } else {
                prefix_match(
                    self.pattern.iter().copied(),
                    name.flat_map(char::to_lowercase),
                )
            };
        }
        if self.case_sensitive {
            wildcard_match_iter(&self.pattern, name)
        } else {
            wildcard_match_iter(&self.pattern, name.flat_map(char::to_lowercase))
        }
    }
}

/// Case-insensitive text filter supporting `*` as the only wildcard (no regex).
///
/// - If `pattern` is empty, matches everything.
/// - If `pattern` contains no `*`, performs a prefix match.
/// - If `pattern` contains `*`, performs a full-string wildcard match (`*` = 0+ chars).
pub fn matches_filter(pattern: &str, name: &str) -> bool {
    matches_filter_with_case(pattern, name, false)
}

/// Text filter supporting `*` as the only wildcard (no regex), with configurable case sensitivity.
pub fn matches_filter_with_case(pattern: &str, name: &str, case_sensitive: bool) -> bool {
    CompiledFilter::new(pattern, case_sensitive).matches(name)
}

fn prefix_match(mut pat: impl Iterator<Item = char>, mut text: impl Iterator<Item = char>) -> bool {
    for pc in pat.by_ref() {
        match text.next() {
            Some(tc) if tc == pc => {}
            _ => return false,
        }
    }
    true
}

fn wildcard_match_iter(pattern: &[char], text: impl Iterator<Item = char> + Clone) -> bool {
    let mut pi = 0usize;
    let mut star_idx: Option<usize> = None;
    let mut match_iter = text.clone();
    let mut ti = text;

    while let Some(tc) = ti.clone().next() {
        if pi < pattern.len() && pattern[pi] == tc {
            pi += 1;
            ti.next();
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star_idx = Some(pi);
            match_iter = ti.clone();
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_iter.next();
            ti = match_iter.clone();
        } else {
            return false;
        }
    }

    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }

    pi == pattern.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_pattern_matches_everything() {
        assert!(matches_filter("", "Downloads"));
        assert!(matches_filter("", ""));
    }

    #[test]
    fn prefix_match_without_wildcard() {
        assert!(matches_filter("do", "Downloads"));
        assert!(matches_filter("do", "Documents"));
        assert!(matches_filter("dO", "Downloads"));
        assert!(!matches_filter("do", "todo.txt"));
        assert!(!matches_filter("doc", "Downloads"));
    }

    #[test]
    fn wildcard_star_matching() {
        assert!(matches_filter("*", "anything.txt"));
        assert!(matches_filter("***", "anything"));
        assert!(matches_filter("*.rs", "main.rs"));
        assert!(matches_filter("*.RS", "app.rs"));
        assert!(!matches_filter("*.rs", "main.rs.bak"));
        assert!(matches_filter("*doc*", "Documents"));
        assert!(matches_filter("*doc*", "my_doc.txt"));
        assert!(matches_filter("d*s", "Downloads"));
        assert!(matches_filter("d*s", "Documents"));
        assert!(!matches_filter("d*s", "Desktop"));
        assert!(matches_filter("foo*bar*baz", "foobarbaz"));
        assert!(matches_filter("foo*bar*baz", "foo123bar456baz"));
        assert!(!matches_filter("foo*bar*baz", "foo123bar456ba"));
    }

    #[test]
    fn literal_regex_metacharacters_are_not_regex() {
        assert!(matches_filter("a+b", "a+b.txt"));
        assert!(!matches_filter("a+b", "aab.txt"));
        assert!(matches_filter("a?b", "a?b.txt"));
        assert!(!matches_filter("a?b", "axb.txt"));
    }

    #[test]
    fn case_sensitive_matching() {
        assert!(matches_filter_with_case("Do", "Downloads", true));
        assert!(!matches_filter_with_case("do", "Downloads", true));
        assert!(matches_filter_with_case("*.RS", "app.RS", true));
        assert!(!matches_filter_with_case("*.RS", "app.rs", true));
    }

    #[test]
    fn compiled_filter_empty_prefix_wildcard_and_unicode() {
        let empty = CompiledFilter::new("", false);
        assert!(empty.is_empty());
        assert!(empty.matches("anything"));
        assert!(empty.matches(""));

        let prefix_ci = CompiledFilter::new("üB", false);
        assert!(!prefix_ci.is_empty());
        assert!(prefix_ci.matches("Über.txt"));
        assert!(prefix_ci.matches_chars("über".chars().chain(".txt".chars())));
        assert!(!prefix_ci.matches("foo_über.txt"));

        let prefix_cs = CompiledFilter::new("Üb", true);
        assert!(prefix_cs.matches("Über.txt"));
        assert!(!prefix_cs.matches("über.txt"));

        let wild_ci = CompiledFilter::new("*ß*.RS", false);
        assert!(wild_ci.matches("straße_main.rs"));
        assert!(!wild_ci.matches("strasse_main.rs"));

        let wild_cs = CompiledFilter::new("café*.MD", true);
        assert!(wild_cs.matches("café_notes.MD"));
        assert!(!wild_cs.matches("CAFÉ_notes.MD"));
        assert!(!wild_cs.matches("café_notes.md"));

        // Multi-char lowercase expansion (e.g. 'İ' -> 'i' + '\u{307}').
        let expanded = CompiledFilter::new("i\u{307}s", false);
        assert!(expanded.matches("İs"));
    }
}
