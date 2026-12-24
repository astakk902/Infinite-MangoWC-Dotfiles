use crate::apps::AppEntry;

/// Match `query` against an entry and return a score (higher is better),
/// or `None` when the entry does not match.
pub fn score(query: &str, entry: &AppEntry) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }

    let name = entry.name.to_lowercase();
    if name.starts_with(&q) {
        return Some(1000 - name.len() as i32);
    }
    if let Some(pos) = name.find(&q) {
        let word_start = pos == 0
            || name[..pos]
                .chars()
                .last()
                .is_some_and(|c| !c.is_alphanumeric());
        return Some(if word_start { 800 } else { 600 } - pos as i32);
    }
    if let Some(gaps) = subsequence_gaps(&name, &q) {
        return Some(400 - gaps);
    }
    for field in [&entry.keywords, &entry.generic] {
        let field = field.to_lowercase();
        if !field.is_empty() && field.contains(&q) {
            return Some(300);
        }
    }
    None
}

/// Subsequence match with a penalty for skipped characters.
fn subsequence_gaps(haystack: &str, needle: &str) -> Option<i32> {
    let hay: Vec<char> = haystack.chars().collect();
    let mut idx = 0;
    let mut gaps = 0i32;
    for n in needle.chars() {
        let found = hay[idx..].iter().position(|&h| h == n)?;
        gaps += found as i32;
        idx += found + 1;
    }
    Some(gaps)
}

pub fn filter<'a>(query: &str, entries: &'a [AppEntry]) -> Vec<usize> {
    let mut scored: Vec<(i32, &str, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(query, e).map(|s| (s, e.name.as_str(), i)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    scored.into_iter().map(|(_, _, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, keywords: &str) -> AppEntry {
        AppEntry {
            name: name.into(),
            generic: String::new(),
            keywords: keywords.into(),
            exec: String::new(),
            terminal: false,
        }
    }

    #[test]
    fn prefix_beats_substring() {
        let ff = entry("Firefox", "browser");
        let other = entry("Bonfire", "");
        assert!(score("fire", &ff).unwrap() > score("fire", &other).unwrap());
    }

    #[test]
    fn keyword_matches() {
        let ff = entry("Firefox", "browser;web");
        assert!(score("browser", &ff).is_some());
    }

    #[test]
    fn no_match() {
        let ff = entry("Firefox", "");
        assert!(score("terminal", &ff).is_none());
    }
}
