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
    if pattern.is_empty() {
        return true;
    }

    let (pat, target) = if case_sensitive {
        (pattern.to_string(), name.to_string())
    } else {
        (pattern.to_lowercase(), name.to_lowercase())
    };

    if !pat.contains('*') {
        return target.starts_with(&pat);
    }

    wildcard_match(&pat, &target)
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();

    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx: usize = 0;

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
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
}
