//! Reelstow's podcasts and followed YouTube channels: transcript lines (each an exact spot in
//! an episode) and episode titles and show notes. Read from Reelstow's podcasts.db.

use std::collections::HashMap;

use rusqlite::{params, Connection};

use super::open::Target;
use super::paths;
use super::query::{Query, SQL_MARKS};
use crate::api::types::{Hit, HitGroup, Preview, PreviewAction, PreviewLine, Source};

/// Results from one episode's transcript at most, so one long episode doesn't fill the list.
const PER_EPISODE: usize = 3;

fn db() -> Option<Connection> {
    paths::open_read_only(&paths::reelstow_home().join("podcasts.db"))
}

pub fn available() -> (bool, String) {
    let Some(c) = db() else {
        return (false, "Reelstow has no podcasts yet".into());
    };
    let shows: i64 = c.query_row("SELECT count(*) FROM shows", [], |r| r.get(0)).unwrap_or(0);
    let lines: i64 = c
        .query_row("SELECT count(DISTINCT episode_id) FROM transcript_lines", [], |r| r.get(0))
        .unwrap_or(0);
    if shows == 0 {
        return (false, "Follow a podcast or YouTube channel in Reelstow".into());
    }
    (true, format!("{}, {}", plural(shows, "show"), plural(lines, "transcript")))
}

pub fn plural(n: i64, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

pub fn format_ms(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn search(q: &Query, limit: usize) -> HitGroup {
    let mut group = HitGroup { source: Source::Podcasts, total: 0, hits: vec![], note: String::new() };
    let Some(fts) = q.fts() else { return group };
    let Some(c) = db() else {
        group.note = "Reelstow has no podcasts yet".into();
        return group;
    };
    // Episodes whose title, show or notes match.
    let mut episodes: Vec<Hit> = Vec::new();
    if let Ok(mut st) = c.prepare(&format!(
        "SELECT e.id, e.title, s.title, snippet(episode_fts, 2, {SQL_MARKS}, 16), e.file_path IS NOT NULL
         FROM episode_fts JOIN episodes e ON e.id = episode_fts.rowid JOIN shows s ON s.id = e.show_id
         WHERE episode_fts MATCH ?1 ORDER BY bm25(episode_fts, 10.0, 3.0, 1.0) LIMIT 200"
    )) {
        if let Ok(rows) = st.query_map([&fts], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?))
        }) {
            for (id, title, show, notes, downloaded) in rows.flatten() {
                episodes.push(Hit {
                    source: Source::Podcasts,
                    kind: if downloaded { "Episode".into() } else { "Episode (not downloaded)".into() },
                    title: q.mark(&title),
                    subtitle: show,
                    snippet: notes,
                    place: String::new(),
                    target: Target::Episode { episode: id }.encode(),
                });
            }
        }
    }
    // Transcript lines: the exact spot.
    let mut lines: Vec<Hit> = Vec::new();
    let mut line_total = 0usize;
    let mut per: HashMap<i64, usize> = HashMap::new();
    if let Ok(mut st) = c.prepare(&format!(
        "SELECT t.episode_id, t.start_ms, snippet(line_fts, 0, {SQL_MARKS}, 18), e.title, s.title
         FROM line_fts JOIN transcript_lines t ON t.id = line_fts.rowid
         JOIN episodes e ON e.id = t.episode_id JOIN shows s ON s.id = e.show_id
         WHERE line_fts MATCH ?1 ORDER BY rank LIMIT 2000"
    )) {
        if let Ok(rows) = st.query_map([&fts], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        }) {
            for (ep, at, text, title, show) in rows.flatten() {
                line_total += 1;
                let n = per.entry(ep).or_default();
                *n += 1;
                if *n > PER_EPISODE {
                    continue;
                }
                lines.push(Hit {
                    source: Source::Podcasts,
                    kind: "Transcript".into(),
                    title,
                    subtitle: show,
                    snippet: text,
                    place: format!("at {}", format_ms(at)),
                    target: Target::Transcript { episode: ep, at_ms: at }.encode(),
                });
            }
        }
    }
    // A phrase can run over two transcript lines: look for it in neighbouring pairs too.
    if lines.is_empty() && q.terms.iter().any(|t| t.phrase) {
        lines = across_lines(&c, q, limit);
        line_total = lines.len();
    }
    group.total = (episodes.len() + line_total) as u32;
    // Title matches first, then where they were said.
    group.hits = episodes.into_iter().chain(lines).take(limit).collect();
    group
}

/// Phrases said across two lines of a transcript (slow way, for when nothing else matched).
fn across_lines(c: &Connection, q: &Query, limit: usize) -> Vec<Hit> {
    let words: Vec<String> = q.terms.iter().flat_map(|t| t.text.split(' ').map(String::from).collect::<Vec<_>>()).collect();
    let Some(first) = words.first() else { return vec![] };
    let mut out = Vec::new();
    let Ok(mut st) = c.prepare(&format!(
        "SELECT t.episode_id, t.start_ms, t.text, e.title, s.title,
                (SELECT n.text FROM transcript_lines n WHERE n.episode_id = t.episode_id AND n.start_ms > t.start_ms ORDER BY n.start_ms LIMIT 1)
         FROM line_fts JOIN transcript_lines t ON t.id = line_fts.rowid
         JOIN episodes e ON e.id = t.episode_id JOIN shows s ON s.id = e.show_id
         WHERE line_fts MATCH ?1 LIMIT 5000"
    )) else {
        return out;
    };
    let Ok(rows) = st.query_map([format!("\"{}\"", first.replace('"', ""))], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    }) else {
        return out;
    };
    for (ep, at, text, title, show, next) in rows.flatten() {
        let both = format!("{text} {}", next.unwrap_or_default());
        if q.matches(&both) {
            out.push(Hit {
                source: Source::Podcasts,
                kind: "Transcript".into(),
                title,
                subtitle: show,
                snippet: q.excerpt(&both, 160),
                place: format!("at {}", format_ms(at)),
                target: Target::Transcript { episode: ep, at_ms: at }.encode(),
            });
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

fn episode_info(c: &Connection, id: i64) -> Option<(String, String, String, Option<String>, i64)> {
    c.query_row(
        "SELECT e.title, s.title, e.description, e.file_path, e.published FROM episodes e JOIN shows s ON s.id = e.show_id WHERE e.id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .ok()
}

pub fn preview(target: &Target, q: &Query) -> Option<Preview> {
    let c = db()?;
    match target {
        Target::Transcript { episode, at_ms } => {
            let (title, show, _, file, _) = episode_info(&c, *episode)?;
            let mut st = c
                .prepare(
                    "SELECT start_ms, text FROM (
                        SELECT start_ms, text FROM transcript_lines WHERE episode_id = ?1 AND start_ms < ?2 ORDER BY start_ms DESC LIMIT 8)
                     UNION ALL
                     SELECT start_ms, text FROM (
                        SELECT start_ms, text FROM transcript_lines WHERE episode_id = ?1 AND start_ms >= ?2 ORDER BY start_ms LIMIT 14)
                     ORDER BY start_ms",
                )
                .ok()?;
            let lines: Vec<PreviewLine> = st
                .query_map(params![episode, at_ms], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .ok()?
                .flatten()
                .map(|(at, text)| PreviewLine { label: format_ms(at), text: q.mark(&text), focus: at == *at_ms })
                .collect();
            let mut actions = vec![PreviewAction {
                id: "app".into(),
                label: format!("Open in Reelstow at {}", format_ms(*at_ms)),
                primary: true,
            }];
            if let Some(f) = file.as_ref().filter(|f| std::path::Path::new(f).exists()) {
                actions.push(PreviewAction { id: "file".into(), label: "Play the episode".into(), primary: false });
                actions.push(PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false });
                return Some(Preview { title, subtitle: show, lines, actions, path: f.clone() });
            }
            Some(Preview { title, subtitle: show, lines, actions, path: String::new() })
        }
        Target::Episode { episode } => {
            let (title, show, notes, file, _) = episode_info(&c, *episode)?;
            let text = super::sitestow::strip_tags(&notes);
            let lines = paragraphs(&text)
                .into_iter()
                .take(40)
                .map(|p| PreviewLine { label: String::new(), focus: q.count_in(&p) > 0, text: q.mark(&p) })
                .collect();
            let mut actions = vec![PreviewAction { id: "app".into(), label: "Open in Reelstow".into(), primary: true }];
            let path = file.filter(|f| std::path::Path::new(f).exists()).unwrap_or_default();
            if !path.is_empty() {
                actions.insert(0, PreviewAction { id: "file".into(), label: "Play the episode".into(), primary: true });
                actions[1].primary = false;
                actions.push(PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false });
            }
            Some(Preview { title: q.mark(&title), subtitle: show, lines, actions, path })
        }
        _ => None,
    }
}

pub fn paragraphs(text: &str) -> Vec<String> {
    text.split('\n').map(|p| p.trim()).filter(|p| !p.is_empty()).map(String::from).collect()
}

/// The file of an episode, for playing it.
pub fn episode_file(id: i64) -> Option<String> {
    let c = db()?;
    episode_info(&c, id)?.3
}
