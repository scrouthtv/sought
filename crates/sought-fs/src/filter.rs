use regex::{Regex, RegexBuilder};

/// Pre-compiled text filter supporting wildcards (`*`, `?`) or regular expressions.
///
/// For wildcard patterns, stores the pattern characters (pre-lowercased when
/// case-insensitive) so repeated matching against directory entries avoids
/// per-entry `String` and `Vec<char>` allocations.
#[derive(Debug, Clone)]
pub struct CompiledFilter {
    kind: CompiledMatcher,
}

#[derive(Debug, Clone)]
enum CompiledMatcher {
    Empty,
    Prefix {
        pattern: Vec<char>,
        case_sensitive: bool,
    },
    Wildcard {
        pattern: Vec<char>,
        case_sensitive: bool,
    },
    Regex(Regex),
}

impl CompiledFilter {
    /// Compile a wildcard/prefix `pattern` for repeated matching with configurable case sensitivity.
    ///
    /// Every wildcard pattern has an implicit trailing `*` (Total Commander style):
    /// - If `pattern` is empty, matches everything.
    /// - `*` matches 0+ characters and `?` matches any single character.
    /// - E.g. `do` matches `Downloads`, `a?c` matches `abcd.txt`, and `*test` matches `a_test_b`.
    pub fn new(pattern: &str, case_sensitive: bool) -> Self {
        let chars: Vec<char> = if case_sensitive {
            pattern.chars().collect()
        } else {
            pattern.chars().flat_map(char::to_lowercase).collect()
        };
        if chars.is_empty() {
            return Self {
                kind: CompiledMatcher::Empty,
            };
        }
        let kind = if chars.contains(&'*') {
            CompiledMatcher::Wildcard {
                pattern: chars,
                case_sensitive,
            }
        } else {
            CompiledMatcher::Prefix {
                pattern: chars,
                case_sensitive,
            }
        };
        Self { kind }
    }

    /// Compile a regular-expression `pattern` for unanchored substring matching.
    ///
    /// - If `pattern` is empty, matches everything.
    /// - Returns `Err(message)` if `pattern` is not a valid regular expression.
    pub fn new_regex(pattern: &str, case_sensitive: bool) -> Result<Self, String> {
        if pattern.is_empty() {
            return Ok(Self {
                kind: CompiledMatcher::Empty,
            });
        }
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(!case_sensitive)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            kind: CompiledMatcher::Regex(regex),
        })
    }

    /// Returns `true` if the pattern is empty (matches everything).
    pub fn is_empty(&self) -> bool {
        matches!(self.kind, CompiledMatcher::Empty)
    }

    /// Returns `true` if `name` matches this filter.
    pub fn matches(&self, name: &str) -> bool {
        match &self.kind {
            CompiledMatcher::Empty => true,
            CompiledMatcher::Regex(re) => re.is_match(name),
            _ => self.matches_chars(name.chars()),
        }
    }

    /// Returns `true` if the character stream `name` matches this filter without allocating
    /// (for non-regex patterns).
    pub fn matches_chars(&self, name: impl Iterator<Item = char> + Clone) -> bool {
        match &self.kind {
            CompiledMatcher::Empty => true,
            CompiledMatcher::Prefix {
                pattern,
                case_sensitive,
            } => {
                if *case_sensitive {
                    prefix_match(pattern.iter().copied(), name)
                } else {
                    prefix_match(pattern.iter().copied(), name.flat_map(char::to_lowercase))
                }
            }
            CompiledMatcher::Wildcard {
                pattern,
                case_sensitive,
            } => {
                if *case_sensitive {
                    wildcard_match_iter(pattern, name)
                } else {
                    wildcard_match_iter(pattern, name.flat_map(char::to_lowercase))
                }
            }
            CompiledMatcher::Regex(re) => {
                let s: String = name.collect();
                re.is_match(&s)
            }
        }
    }
}

/// Case-insensitive text filter supporting `*` (0+ chars) and `?` (any 1 char) wildcards (no regex).
///
/// Every non-empty pattern has an implicit trailing `*`:
/// - `do` matches `Downloads` (prefix)
/// - `a?c` matches `abcd.txt` (prefix with single-char wildcard)
/// - `*test` matches `a_test_b` (contains `test`)
pub fn matches_filter(pattern: &str, name: &str) -> bool {
    matches_filter_with_case(pattern, name, false)
}

/// Text filter supporting `*` and `?` wildcards (no regex), with configurable case sensitivity.
pub fn matches_filter_with_case(pattern: &str, name: &str, case_sensitive: bool) -> bool {
    CompiledFilter::new(pattern, case_sensitive).matches(name)
}

fn prefix_match(mut pat: impl Iterator<Item = char>, mut text: impl Iterator<Item = char>) -> bool {
    for pc in pat.by_ref() {
        match text.next() {
            Some(tc) if pc == '?' || tc == pc => {}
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
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == tc) {
            pi += 1;
            ti.next();
            if pi == pattern.len() {
                return true;
            }
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star_idx = Some(pi);
            match_iter = ti.clone();
            pi += 1;
            if pi == pattern.len() {
                return true;
            }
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
        // Implicit trailing `*`: `*test` matches anywhere (`a_test_b`), `*.rs` matches `main.rs.bak`.
        assert!(matches_filter("*test", "a_test_b"));
        assert!(matches_filter("*test", "test.txt"));
        assert!(!matches_filter("*test", "a_tes_b"));
        assert!(matches_filter("*.rs", "main.rs.bak"));
        assert!(matches_filter("*doc*", "Documents"));
        assert!(matches_filter("*doc*", "my_doc.txt"));
        assert!(matches_filter("d*s", "Downloads"));
        assert!(matches_filter("d*s", "Documents"));
        assert!(matches_filter("d*s", "Desktop"));
        assert!(!matches_filter("d*z", "Desktop"));
        assert!(matches_filter("foo*bar*baz", "foobarbaz"));
        assert!(matches_filter("foo*bar*baz", "foo123bar456baz"));
        assert!(matches_filter("foo*bar*baz", "foo123bar456baz_extra"));
        assert!(!matches_filter("foo*bar*baz", "foo123bar456ba"));
    }

    #[test]
    fn wildcard_question_mark_matching() {
        // Without `*`, `?` remains prefix-anchored (implicit trailing `*`).
        assert!(matches_filter("a?c", "abc"));
        assert!(matches_filter("a?c", "abcd.txt"));
        assert!(matches_filter("a?c", "A1C_extra"));
        assert!(!matches_filter("a?c", "ac"));
        assert!(!matches_filter("a?c", "xabc"));
        assert!(matches_filter("???", "abc"));
        assert!(matches_filter("???", "abcd"));
        assert!(!matches_filter("???", "ab"));
        assert!(matches_filter("ü?er", "über.txt"));

        // Combined with `*`, still has implicit trailing `*`.
        assert!(matches_filter("*.?s", "main.rs"));
        assert!(matches_filter("*.?s", "app.ts"));
        assert!(matches_filter("*.?s", "app.tsx"));
        assert!(!matches_filter("*.?s", "app.s"));
        assert!(matches_filter("f?o*bar", "f1o999bar"));
        assert!(matches_filter("f?o*bar", "f1o999bar_baz"));
        assert!(!matches_filter("f?o*bar", "fo999bar"));
        assert!(matches_filter_with_case("A?c*", "Abc.txt", true));
        assert!(!matches_filter_with_case("A?c*", "abc.txt", true));
    }

    #[test]
    fn literal_regex_metacharacters_are_not_regex() {
        assert!(matches_filter("a+b", "a+b.txt"));
        assert!(!matches_filter("a+b", "aab.txt"));
        assert!(matches_filter("a[0]", "a[0].txt"));
        assert!(!matches_filter("a[0]", "a0.txt"));
        assert!(matches_filter("foo.rs", "foo.rs"));
        assert!(!matches_filter("foo.rs", "fooxrs"));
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

    #[test]
    fn regex_matching_and_error_handling() {
        let empty = CompiledFilter::new_regex("", false).unwrap();
        assert!(empty.is_empty());
        assert!(empty.matches("anything"));

        // Unanchored substring match by default.
        let ci = CompiledFilter::new_regex(r"doc\d+\.txt$", false).unwrap();
        assert!(!ci.is_empty());
        assert!(ci.matches("my_DOC42.TXT"));
        assert!(ci.matches_chars("my_doc1".chars().chain(".txt".chars())));
        assert!(!ci.matches("my_doc42.txt.bak"));

        // Case-sensitive regex.
        let cs = CompiledFilter::new_regex(r"^README", true).unwrap();
        assert!(cs.matches("README.md"));
        assert!(!cs.matches("readme.md"));
        assert!(!cs.matches("my_README.md"));

        // Invalid regex returns an error instead of panicking.
        let err = CompiledFilter::new_regex("[unclosed", false).unwrap_err();
        assert!(!err.is_empty());
    }
}
