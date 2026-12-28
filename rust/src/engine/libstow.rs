//! Libstow's highlights, page notes and bookmarks (from libstow.db).

use std::collections::HashMap;

use rusqlite::Connection;

use super::open::Target;
use super::paths;
use super::query::Query;
use crate::api::types::{Hit, Preview, PreviewAction, PreviewLine};
use crate::api::types::Source;

fn db() -> Option<Connection> {
    paths::open_read_only(&paths::libstow_home().join("libstow.db"))
}

/// Book id → title, for every book in the library.
pub fn book_titles(c: &Connection) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Ok(mut st) = c.prepare("SELECT id, info FROM books") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (id, info) in rows.flatten() {
                let title = serde_json::from_str::<serde_json::Value>(&info)
                    .ok()
                    .and_then(|v| v.get("title").and_then(|t| t.as_str()).map(String::from))
                    .unwrap_or_else(|| "Book".into());
                out.insert(id, title);
            }
        }
    }
    out
}

pub fn book_title(id: &str) -> Option<String> {
    book_titles(&db()?).remove(id)
}

pub fn has_marks() -> bool {
    db().map(|c| {
        c.query_row("SELECT (SELECT count(*) FROM highlights) + (SELECT count(*) FROM bookmarks)", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            > 0
    })
    .unwrap_or(false)
}

pub fn search(q: &Query) -> Vec<Hit> {
    let Some(c) = db() else { return vec![] };
    let titles = book_titles(&c);
    let book = |id: &str| titles.get(id).cloned().unwrap_or_else(|| "Book".into());
    let mut out = Vec::new();
    if let Ok(mut st) = c.prepare("SELECT id, book_id, path, page_title, text, note FROM highlights ORDER BY at DESC") {
        if let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        }) {
            for (id, book_id, path, page, text, note) in rows.flatten() {
                if !q.matches(&format!("{text}\n{note}\n{page}")) {
                    continue;
                }
                let page_note = text.trim().is_empty();
                let in_note = !note.is_empty() && (page_note || q.count_in(&note) > q.count_in(&text));
                out.push(Hit {
                    source: Source::Highlights,
                    kind: if page_note {
                        "Page note".into()
                    } else if in_note {
                        "Note on a highlight".into()
                    } else {
                        "Highlight".into()
                    },
                    title: q.mark(&page),
                    subtitle: format!("Libstow · {}", book(&book_id)),
                    snippet: q.excerpt(if in_note { &note } else { &text }, 200),
                    place: String::new(),
                    target: Target::LibHighlight { book: book_id, path, id }.encode(),
                });
            }
        }
    }
    if let Ok(mut st) = c.prepare("SELECT book_id, path, title FROM bookmarks ORDER BY at DESC") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
            for (book_id, path, title) in rows.flatten() {
                if !q.matches(&title) {
                    continue;
                }
                out.push(Hit {
                    source: Source::Highlights,
                    kind: "Bookmark".into(),
                    title: q.mark(&title),
                    subtitle: format!("Libstow · {}", book(&book_id)),
                    snippet: String::new(),
                    place: String::new(),
                    target: Target::LibPage { book: book_id, path, title }.encode(),
                });
            }
        }
    }
    out
}

pub fn preview(target: &Target, q: &Query) -> Option<Preview> {
    let c = db()?;
    let titles = book_titles(&c);
    match target {
        Target::LibHighlight { book, id, .. } => {
            let (page, text, note): (String, String, String) = c
                .query_row("SELECT page_title, text, note FROM highlights WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .ok()?;
            let mut lines = Vec::new();
            if !text.trim().is_empty() {
                lines.push(PreviewLine { label: String::new(), text: q.mark(&text), focus: true });
            }
            if !note.trim().is_empty() {
                lines.push(PreviewLine { label: "Note".into(), text: q.mark(&note), focus: text.trim().is_empty() });
            }
            Some(Preview {
                title: page,
                subtitle: format!("Libstow · {}", titles.get(book).cloned().unwrap_or_default()),
                lines,
                actions: vec![PreviewAction { id: "app".into(), label: "Open in Libstow".into(), primary: true }],
                path: String::new(),
            })
        }
        _ => None,
    }
}
