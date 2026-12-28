//! Lyrics: reading timed (.lrc style) and plain lyrics, and — only when switched on in
//! Settings — looking up missing ones on LRCLIB (lrclib.net), a free, open lyrics database.

use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

use super::files;
use super::paths;
use super::query::Query;
use crate::api::types::PreviewLine;

/// "[01:02.50]text" → (62500, "text"). Lines without a time give None.
pub fn timed(line: &str) -> Option<(i64, &str)> {
    let rest = line.trim_start().strip_prefix('[')?;
    let (stamp, text) = rest.split_once(']')?;
    let (m, s) = stamp.split_once(':')?;
    let m: i64 = m.trim().parse().ok()?;
    let s: f64 = s.trim().parse().ok()?;
    // Further stamps on the same line ("[00:10][00:50]chorus") keep only the first time.
    let mut text = text;
    while let Some(r) = text.strip_prefix('[') {
        match r.split_once(']') {
            Some((_, t)) => text = t,
            None => break,
        }
    }
    Some((m * 60_000 + (s * 1000.0).round() as i64, text.trim()))
}

/// Is a line a .lrc header such as "[ar: Ray Charles]"?
fn header(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('[') && t.ends_with(']') && t[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

/// The words only: no times, no headers.
pub fn plain(body: &str) -> String {
    body.lines()
        .filter(|l| !header(l))
        .map(|l| timed(l).map(|(_, t)| t).unwrap_or(l.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// (time, text) of each lyric line; time is None for plain lyrics.
fn lines(body: &str) -> Vec<(Option<i64>, String)> {
    body.lines()
        .filter(|l| !header(l))
        .map(|l| match timed(l) {
            Some((t, x)) => (Some(t), x.to_string()),
            None => (None, l.trim().to_string()),
        })
        .collect()
}

/// The lyric line that best matches (index into `lines`).
fn best(ls: &[(Option<i64>, String)], q: &Query) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    // A phrase may run over two lines: look at each line with the next.
    // A match on the line itself beats one that needs the next line.
    for i in 0..ls.len() {
        let own = q.count_in(&ls[i].1);
        let mut score = own * 2;
        if own < q.terms.len() && i + 1 < ls.len() {
            let joined = q.count_in(&format!("{} {}", ls[i].1, ls[i + 1].1));
            if joined > own {
                score = score.max(joined * 2 - 1);
            }
        }
        if score > 0 && best.is_none_or(|(_, m)| score > m) {
            best = Some((i, score));
            if own == q.terms.len() {
                break;
            }
        }
    }
    best.map(|(i, _)| i)
}

/// When in the song the best-matching line is sung, for timed lyrics.
pub fn time_of(body: &str, q: &Query) -> Option<i64> {
    let ls = lines(body);
    best(&ls, q).and_then(|i| ls[i].0)
}

pub fn line_snippet(body: &str, q: &Query) -> String {
    let ls = lines(body);
    match best(&ls, q) {
        Some(i) => {
            let mut t = ls[i].1.clone();
            if let Some(next) = ls.get(i + 1).filter(|n| !n.1.is_empty()) {
                t = format!("{t} / {}", next.1);
            }
            q.mark(&t)
        }
        None => String::new(),
    }
}

pub fn preview_lines(body: &str, q: &Query) -> Vec<PreviewLine> {
    let ls = lines(body);
    let focus = best(&ls, q);
    ls.iter()
        .enumerate()
        .map(|(i, (t, text))| PreviewLine {
            label: t.map(super::reelstow::format_ms).unwrap_or_default(),
            text: q.mark(text),
            focus: Some(i) == focus,
        })
        .collect()
}

/// Lyrics already looked up for a song (None when never looked up or none were found).
pub fn stored(c: &Connection, artist: &str, title: &str) -> Option<String> {
    c.query_row(
        "SELECT lyrics FROM online_lyrics WHERE artist = ?1 AND title = ?2",
        params![artist.to_lowercase(), title.to_lowercase()],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .filter(|l| !l.is_empty())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

/// Ask LRCLIB for a song's lyrics: timed when it has them. Some("") when it has none.
fn look_up(client: &reqwest::blocking::Client, artist: &str, title: &str, duration: i64) -> anyhow::Result<String> {
    let found: Vec<Found> = client
        .get("https://lrclib.net/api/search")
        .query(&[("track_name", title), ("artist_name", artist)])
        .send()?
        .error_for_status()?
        .json()?;
    let close = |f: &&Found| duration <= 0 || f.duration.map(|d| (d - duration as f64).abs() <= 4.0).unwrap_or(true);
    let pick = found
        .iter()
        .filter(close)
        .find(|f| f.synced_lyrics.as_ref().is_some_and(|s| !s.is_empty()))
        .or_else(|| found.iter().filter(close).find(|f| f.plain_lyrics.as_ref().is_some_and(|s| !s.is_empty())));
    Ok(match pick {
        Some(f) if !f.instrumental => f
            .synced_lyrics
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| f.plain_lyrics.clone())
            .unwrap_or_default(),
        _ => String::new(),
    })
}

/// Look up lyrics for songs that have none (with an artist and a title), one a second.
pub fn fetch_missing(say: &dyn Fn(String)) {
    let todo: Vec<(i64, String, String, i64)> = files::with_db(|c| {
        let Ok(mut st) = c.prepare(
            "SELECT id, artist, title, duration FROM files f WHERE kind = 'media' AND body = '' AND artist <> '' AND title <> ''
             AND NOT EXISTS (SELECT 1 FROM online_lyrics o WHERE o.artist = lower(f.artist) AND o.title = lower(f.title))
             LIMIT 2000",
        ) else {
            return vec![];
        };
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map(|r| r.flatten().collect()).unwrap_or_default()
    });
    if todo.is_empty() {
        return;
    }
    let Ok(client) = reqwest::blocking::Client::builder()
        .user_agent(concat!("Findstow/", env!("CARGO_PKG_VERSION"), " (https://github.com/EdwardSerfontein/findstow)"))
        .timeout(Duration::from_secs(20))
        .build()
    else {
        return;
    };
    let mut failures = 0;
    let total = todo.len();
    for (i, (id, artist, title, duration)) in todo.into_iter().enumerate() {
        if !files::online_lyrics_on() {
            return;
        }
        say(format!("Looking up lyrics on LRCLIB… {} of {total}", i + 1));
        match look_up(&client, &artist, &title, duration) {
            Ok(found) => {
                failures = 0;
                files::with_db(|c| {
                    let _ = c.execute(
                        "INSERT OR REPLACE INTO online_lyrics(artist, title, lyrics, at) VALUES(?1, ?2, ?3, ?4)",
                        params![artist.to_lowercase(), title.to_lowercase(), found, paths::now_millis()],
                    );
                    if !found.is_empty() {
                        let _ = files::set_lyrics(c, id, &found);
                    }
                });
            }
            Err(_) => {
                failures += 1;
                if failures >= 5 {
                    say("LRCLIB can't be reached now; lyrics will be looked up later.".into());
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_timed_lyrics() {
        assert_eq!(timed("[01:02.50]Hello"), Some((62_500, "Hello")));
        assert_eq!(timed("[00:10.00][00:50.00]Chorus"), Some((10_000, "Chorus")));
        assert_eq!(timed("Hello"), None);
        let body = "[ar: Someone]\n[00:01.00]First line\n[00:04.00]Second line";
        assert_eq!(plain(body), "First line\nSecond line");
        let q = Query::parse("second");
        assert_eq!(time_of(body, &q), Some(4000));
        let p = preview_lines(body, &q);
        assert_eq!(p.len(), 2);
        assert!(p[1].focus && p[1].label == "0:04");
    }
}
