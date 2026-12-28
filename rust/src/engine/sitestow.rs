//! Sitestow: the reading list (articles and their highlights, from reading.db) and copied
//! websites (each copy's own `.sitestow/state.db` holds the text of its pages).

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::open::Target;
use super::paths;
use super::query::{Query, SQL_MARKS};
use crate::api::types::{Hit, HitGroup, Preview, PreviewAction, PreviewLine, Source};

fn reading_db() -> Option<Connection> {
    paths::open_read_only(&paths::sitestow_home().join("reading.db"))
}

/// (name, folder) of every copied site.
pub fn copies() -> Vec<(String, PathBuf)> {
    let Some(c) = paths::open_read_only(&paths::sitestow_home().join("sitestow.db")) else {
        return vec![];
    };
    let Ok(mut st) = c.prepare("SELECT name, folder FROM projects ORDER BY name COLLATE NOCASE") else {
        return vec![];
    };
    st.query_map([], |r| Ok((r.get::<_, String>(0)?, PathBuf::from(r.get::<_, String>(1)?))))
        .map(|rows| rows.flatten().filter(|(_, f)| f.join(".sitestow").join("state.db").is_file()).collect())
        .unwrap_or_default()
}

pub fn articles_available() -> (bool, String) {
    let Some(c) = reading_db() else {
        return (false, "Sitestow's reading list is empty".into());
    };
    let n: i64 = c.query_row("SELECT count(*) FROM articles", [], |r| r.get(0)).unwrap_or(0);
    if n == 0 {
        return (false, "Save articles in Sitestow's reading list".into());
    }
    (true, super::reelstow::plural(n, "article"))
}

pub fn copies_available() -> (bool, String) {
    let c = copies();
    if c.is_empty() {
        return (false, "Copy a website with Sitestow".into());
    }
    (true, if c.len() == 1 { "1 copied site".into() } else { format!("{} copied sites", c.len()) })
}

/// The paragraph (block) of an article's text that best matches, counting from 0.
fn best_block(body: &str, q: &Query) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for (i, line) in body.split('\n').enumerate() {
        let n = q.count_in(line);
        if n > 0 && best.is_none_or(|(_, m)| n > m) {
            best = Some((i, n));
            if n == q.terms.len() {
                break;
            }
        }
    }
    best.map(|(i, _)| i)
}

pub fn search_articles(q: &Query, limit: usize) -> HitGroup {
    let mut group = HitGroup { source: Source::Articles, total: 0, hits: vec![], note: String::new() };
    let Some(fts) = q.fts() else { return group };
    let Some(c) = reading_db() else { return group };
    let Ok(mut st) = c.prepare(&format!(
        "SELECT a.id, a.title, a.site, snippet(article_fts, -1, {SQL_MARKS}, 18), article_fts.body, a.archived
         FROM article_fts JOIN articles a ON a.id = article_fts.rowid
         WHERE article_fts MATCH ?1 ORDER BY bm25(article_fts, 10.0, 2.0, 1.0, 1.0) LIMIT 500"
    )) else {
        return group;
    };
    let Ok(rows) = st.query_map([&fts], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, bool>(5)?,
        ))
    }) else {
        return group;
    };
    for (id, title, site, snippet, body, archived) in rows.flatten() {
        group.total += 1;
        if group.hits.len() >= limit {
            continue;
        }
        let block = best_block(&body, q);
        group.hits.push(Hit {
            source: Source::Articles,
            kind: if archived { "Article (archived)".into() } else { "Article".into() },
            title: q.mark(&title),
            subtitle: site,
            snippet,
            place: block.map(|b| format!("paragraph {}", b + 1)).unwrap_or_default(),
            target: Target::Article { id, block: block.map(|b| b as i64), highlight: None }.encode(),
        });
    }
    group
}

/// Reading-list highlights and their notes.
pub fn search_highlights(q: &Query) -> Vec<Hit> {
    let Some(c) = reading_db() else { return vec![] };
    let Ok(mut st) = c.prepare(
        "SELECT h.id, h.article_id, h.start_block, h.text, h.note, a.title, a.site
         FROM highlights h JOIN articles a ON a.id = h.article_id ORDER BY h.created_at DESC",
    ) else {
        return vec![];
    };
    let Ok(rows) = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    }) else {
        return vec![];
    };
    rows.flatten()
        .filter(|(_, _, _, text, note, title, _)| q.matches(&format!("{text}\n{note}\n{title}")))
        .map(|(id, article, block, text, note, title, site)| {
            let in_note = !note.is_empty() && q.count_in(&note) > q.count_in(&text);
            Hit {
                source: Source::Highlights,
                kind: if in_note { "Note on a highlight".into() } else { "Highlight".into() },
                title,
                subtitle: format!("Sitestow · {site}"),
                snippet: q.excerpt(if in_note { &note } else { &text }, 200),
                place: format!("paragraph {}", block + 1),
                target: Target::Article { id: article, block: Some(block), highlight: Some(id) }.encode(),
            }
        })
        .collect()
}

pub fn search_copies(q: &Query, limit: usize) -> HitGroup {
    let mut group = HitGroup { source: Source::Websites, total: 0, hits: vec![], note: String::new() };
    let Some(fts) = q.fts() else { return group };
    // (rank, hit) from every copy, best first.
    let mut all: Vec<(f64, Hit)> = Vec::new();
    for (name, folder) in copies() {
        let db = folder.join(".sitestow").join("state.db");
        let Some(c) = paths::open_read_only(&db) else { continue };
        let total: i64 = c
            .query_row("SELECT count(*) FROM pages_fts WHERE pages_fts MATCH ?1", [&fts], |r| r.get(0))
            .unwrap_or(0);
        group.total += total as u32;
        let Ok(mut st) = c.prepare(&format!(
            "SELECT url, local, title, snippet(pages_fts, 3, {SQL_MARKS}, 18), bm25(pages_fts, 0.0, 0.0, 8.0, 1.0)
             FROM pages_fts WHERE pages_fts MATCH ?1 ORDER BY 5 LIMIT ?2"
        )) else {
            continue;
        };
        let Ok(rows) = st.query_map(rusqlite::params![&fts, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?))
        }) else {
            continue;
        };
        for (url, local, title, snippet, rank) in rows.flatten() {
            let file = folder.join(&local);
            let title = if title.trim().is_empty() { url.clone() } else { title };
            all.push((
                rank,
                Hit {
                    source: Source::Websites,
                    kind: "Page".into(),
                    title: q.mark(&title),
                    subtitle: format!("{name} · {}", short_url(&url)),
                    snippet,
                    place: String::new(),
                    target: Target::Page {
                        file: file.to_string_lossy().into(),
                        url,
                        db: db.to_string_lossy().into(),
                    }
                    .encode(),
                },
            ));
        }
    }
    all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    group.hits = all.into_iter().take(limit).map(|(_, h)| h).collect();
    group
}

fn short_url(url: &str) -> String {
    let u = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let mut s: String = u.chars().take(70).collect();
    if u.chars().count() > 70 {
        s.push('…');
    }
    s
}

/// Plain text from a bit of HTML (show notes).
pub fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').to_lowercase();
                if t.starts_with("br") || t.starts_with("p") || t.starts_with("li") || t.starts_with("div") || t.starts_with("h") {
                    out.push('\n');
                }
            }
            c if in_tag => tag.push(c),
            c => out.push(c),
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

pub fn preview(target: &Target, q: &Query) -> Option<Preview> {
    match target {
        Target::Article { id, block, highlight } => {
            let c = reading_db()?;
            let (title, site, url, body, note): (String, String, String, String, String) = c
                .query_row(
                    "SELECT a.title, a.site, a.url, f.body, coalesce(h.note, '')
                     FROM articles a JOIN article_fts f ON f.rowid = a.id
                     LEFT JOIN highlights h ON h.id = ?2
                     WHERE a.id = ?1",
                    rusqlite::params![id, highlight.unwrap_or(-1)],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .ok()?;
            let blocks: Vec<&str> = body.split('\n').collect();
            let focus = block.map(|b| b as usize).or_else(|| best_block(&body, q)).unwrap_or(0);
            let from = focus.saturating_sub(3);
            let mut lines: Vec<PreviewLine> = blocks
                .iter()
                .enumerate()
                .skip(from)
                .take(12)
                .filter(|(_, t)| !t.trim().is_empty())
                .map(|(i, t)| PreviewLine { label: String::new(), text: q.mark(t), focus: i == focus })
                .collect();
            if !note.is_empty() {
                lines.insert(0, PreviewLine { label: "Note".into(), text: q.mark(&note), focus: false });
            }
            let _ = url;
            Some(Preview {
                title,
                subtitle: format!("Sitestow reading list · {site}"),
                lines,
                actions: vec![PreviewAction { id: "app".into(), label: "Open in Sitestow".into(), primary: true }],
                path: String::new(),
            })
        }
        Target::Page { file, url, db } => {
            let c = paths::open_read_only(Path::new(db))?;
            let (title, body): (String, String) = c
                .query_row("SELECT title, body FROM pages_fts WHERE url = ?1 LIMIT 1", [url], |r| Ok((r.get(0)?, r.get(1)?)))
                .ok()?;
            Some(Preview {
                title: if title.is_empty() { url.clone() } else { title },
                subtitle: url.clone(),
                lines: excerpts(&body, q, 4, 320),
                actions: vec![
                    PreviewAction { id: "page".into(), label: "Open the page".into(), primary: true },
                    PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false },
                ],
                path: file.clone(),
            })
        }
        _ => None,
    }
}

/// Up to `count` passages of a long text around its matches.
pub fn excerpts(body: &str, q: &Query, count: usize, width: usize) -> Vec<PreviewLine> {
    let chars: Vec<char> = body.chars().collect();
    let flat_lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut starts: Vec<usize> = Vec::new();
    let mut i = 0;
    let first_word: Vec<char> = q
        .terms
        .iter()
        .max_by_key(|t| t.text.len())
        .map(|t| t.text.split(' ').next().unwrap_or("").chars().collect())
        .unwrap_or_default();
    if !first_word.is_empty() {
        while i + first_word.len() <= flat_lower.len() && starts.len() < count {
            if flat_lower[i..].starts_with(&first_word) && (i == 0 || !flat_lower[i - 1].is_alphanumeric()) {
                starts.push(i);
                i += width;
            } else {
                i += 1;
            }
        }
    }
    if starts.is_empty() {
        starts.push(0);
    }
    starts
        .into_iter()
        .map(|s| {
            let a = s.saturating_sub(width / 3);
            let b = (a + width).min(chars.len());
            let piece: String = chars[a..b].iter().collect();
            let mut text = q.mark(&super::query::collapse_space(&piece));
            if a > 0 {
                text.insert(0, '…');
            }
            if b < chars.len() {
                text.push('…');
            }
            PreviewLine { label: String::new(), text, focus: false }
        })
        .collect()
}
