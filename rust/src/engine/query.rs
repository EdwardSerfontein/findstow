//! What was typed in the search box: words and "quoted phrases", and the ways of matching
//! them (SQLite full-text queries, plain text, marking matches in a snippet).

/// Starts a matched part of a snippet.
pub const MARK_START: char = '\u{E000}';
/// Ends a matched part of a snippet.
pub const MARK_END: char = '\u{E001}';

#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    /// Lower case; for a phrase its words joined by single spaces.
    pub text: String,
    pub phrase: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub terms: Vec<Term>,
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

impl Query {
    pub fn parse(input: &str) -> Query {
        let mut terms = Vec::new();
        let mut rest = input;
        while let Some(open) = rest.find('"') {
            for w in words(&rest[..open]) {
                terms.push(Term { text: w, phrase: false });
            }
            let after = &rest[open + 1..];
            let (inside, next) = match after.find('"') {
                Some(close) => (&after[..close], &after[close + 1..]),
                None => (after, ""),
            };
            let ws = words(inside);
            match ws.len() {
                0 => {}
                1 => terms.push(Term { text: ws[0].clone(), phrase: false }),
                _ => terms.push(Term { text: ws.join(" "), phrase: true }),
            }
            rest = next;
        }
        for w in words(rest) {
            terms.push(Term { text: w, phrase: false });
        }
        // The same word twice adds nothing.
        let mut seen = Vec::<Term>::new();
        for t in terms {
            if !seen.contains(&t) {
                seen.push(t);
            }
        }
        Query { terms: seen }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// An SQLite FTS5 query: every term must be there; the last word may be the start of a
    /// longer word (so results come while typing), and so may words of four letters or more.
    pub fn fts(&self) -> Option<String> {
        if self.terms.is_empty() {
            return None;
        }
        let last = self.terms.len() - 1;
        let parts: Vec<String> = self
            .terms
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let quoted = format!("\"{}\"", t.text.replace('"', ""));
                if !t.phrase && (i == last || t.text.chars().count() >= 4) {
                    format!("{quoted}*")
                } else {
                    quoted
                }
            })
            .collect();
        Some(parts.join(" AND "))
    }

    /// Does the text contain every term (ignoring case)?
    pub fn matches(&self, text: &str) -> bool {
        if self.terms.is_empty() {
            return false;
        }
        let flat = flatten(text);
        self.terms.iter().all(|t| flat.contains(&t.text))
    }

    /// How many of the terms the text contains.
    pub fn count_in(&self, text: &str) -> usize {
        let flat = flatten(text);
        self.terms.iter().filter(|t| flat.contains(&t.text)).count()
    }

    /// The text with the terms wrapped in MARK_START…MARK_END (where a word starts).
    pub fn mark(&self, text: &str) -> String {
        let spans = self.spans(text);
        if spans.is_empty() {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len() + spans.len() * 6);
        let mut i = 0;
        for (s, e) in spans {
            out.extend(&chars[i..s]);
            out.push(MARK_START);
            out.extend(&chars[s..e]);
            out.push(MARK_END);
            i = e;
        }
        out.extend(&chars[i..]);
        out
    }

    /// Character ranges of the matches, in order, not overlapping.
    fn spans(&self, text: &str) -> Vec<(usize, usize)> {
        let chars: Vec<char> = text.chars().collect();
        let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
        let mut found: Vec<(usize, usize)> = Vec::new();
        for t in &self.terms {
            let pattern: Vec<char> = t.text.chars().collect();
            if pattern.is_empty() {
                continue;
            }
            let mut i = 0;
            while i + pattern.len() <= lower.len() {
                let starts_word = i == 0 || !lower[i - 1].is_alphanumeric();
                if starts_word && matches_at(&lower, i, &pattern, t.phrase) {
                    // Mark the whole word for a word typed in part ("transcri" → "transcript").
                    let mut end = i + span_len(&lower, i, &pattern);
                    if !t.phrase {
                        while end < lower.len() && lower[end].is_alphanumeric() {
                            end += 1;
                        }
                    }
                    found.push((i, end));
                    i = end;
                } else {
                    i += 1;
                }
            }
        }
        found.sort();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (s, e) in found {
            match merged.last_mut() {
                Some(last) if s <= last.1 => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        merged
    }

    /// The part of a long text around the first match, about `width` characters, marked.
    pub fn excerpt(&self, text: &str, width: usize) -> String {
        let clean: String = collapse_space(text);
        let chars: Vec<char> = clean.chars().collect();
        if chars.len() <= width {
            return self.mark(&clean);
        }
        let first = self.spans(&clean).first().map(|s| s.0).unwrap_or(0);
        let mut start = first.saturating_sub(width / 3);
        // Start at a word.
        while start > 0 && start < first && chars[start - 1].is_alphanumeric() {
            start += 1;
        }
        let end = (start + width).min(chars.len());
        let mut out = String::new();
        if start > 0 {
            out.push('…');
        }
        out.push_str(&self.mark(&chars[start..end].iter().collect::<String>()));
        if end < chars.len() {
            out.push('…');
        }
        out
    }
}

/// Compare words with any run of non-letters between them as one space (for phrases).
fn matches_at(lower: &[char], i: usize, pattern: &[char], phrase: bool) -> bool {
    if !phrase {
        return lower[i..].starts_with(pattern);
    }
    span_len_opt(lower, i, pattern).is_some()
}

fn span_len(lower: &[char], i: usize, pattern: &[char]) -> usize {
    span_len_opt(lower, i, pattern).unwrap_or(pattern.len())
}

fn span_len_opt(lower: &[char], i: usize, pattern: &[char]) -> Option<usize> {
    let mut a = i;
    let mut b = 0;
    while b < pattern.len() {
        if a >= lower.len() {
            return None;
        }
        if pattern[b] == ' ' {
            if lower[a].is_alphanumeric() {
                return None;
            }
            while a < lower.len() && !lower[a].is_alphanumeric() {
                a += 1;
            }
            b += 1;
        } else if lower[a] == pattern[b] {
            a += 1;
            b += 1;
        } else {
            return None;
        }
    }
    Some(a - i)
}

/// Lower case, with every run of non-letters as one space (so phrases match across lines).
pub fn flatten(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out
}

pub fn collapse_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// FTS5 snippet markers for SQL: snippet(t, col, MARKS…).
pub const SQL_MARKS: &str = "char(57344), char(57345), '…'";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_words_and_phrases() {
        let q = Query::parse(r#"Ray "hit the road" jack ray"#);
        assert_eq!(q.terms.len(), 3);
        assert_eq!(q.terms[1], Term { text: "hit the road".into(), phrase: true });
        assert_eq!(q.fts().unwrap(), r#""ray" AND "hit the road" AND "jack"*"#);
        assert!(Query::parse("  ,, ").is_empty());
    }

    #[test]
    fn matches_and_marks() {
        let q = Query::parse("transcri \"hit the road\"");
        let text = "A transcript: Hit\nthe road, Jack!";
        assert!(q.matches(text));
        let marked = q.mark(text);
        assert_eq!(marked, "A \u{E000}transcript\u{E001}: \u{E000}Hit\nthe road\u{E001}, Jack!");
        assert!(!Query::parse("road jill").matches(text));
        // Only where a word starts.
        assert_eq!(Query::parse("ack").mark("Jack"), "Jack");
    }

    #[test]
    fn excerpts_around_the_match() {
        let q = Query::parse("needle");
        let text = format!("{} needle {}", "hay ".repeat(100), "straw ".repeat(100));
        let e = q.excerpt(&text, 60);
        assert!(e.starts_with('…') && e.ends_with('…'));
        assert!(e.contains("\u{E000}needle\u{E001}"));
    }
}
