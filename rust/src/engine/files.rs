//! Findstow's own index of files in your folders: Markdown notes (their text) and songs and
//! videos (title, artist, album and lyrics, from the file's tags or a .lrc file beside it).
//! Kept in findstow.db and brought up to date in the background.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use super::lyrics;
use super::open::Target;
use super::paths;
use super::query::{Query, SQL_MARKS};
use super::talestow;
use crate::api::types::{Hit, HitGroup, IndexStatus, Preview, PreviewAction, PreviewLine, Source};

const NOTE_EXT: &[&str] = &["md", "markdown"];
const MEDIA_EXT: &[&str] = &["mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma", "aiff", "mp4", "m4v", "mov", "mkv", "webm"];
/// Larger notes are left out (they are rarely notes).
const MAX_NOTE: u64 = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 14;
/// Folders never searched.
const SKIP_DIRS: &[&str] = &["node_modules", "$recycle.bin", "appdata", "target", "build", ".git", ".sitestow", "__pycache__", "site-packages", ".venv", "venv", "windows", "program files"];
/// How often the folders are looked at again.
pub const RESCAN_EVERY: Duration = Duration::from_secs(10 * 60);

static DB: OnceLock<Mutex<Connection>> = OnceLock::new();
static WORKING: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicBool = AtomicBool::new(false);
static MESSAGE: Mutex<String> = Mutex::new(String::new());

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS files(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,              -- 'note' or 'media'
    modified INTEGER NOT NULL,
    size INTEGER NOT NULL,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT NOT NULL DEFAULT '',
    duration INTEGER NOT NULL DEFAULT 0, -- seconds
    body TEXT NOT NULL DEFAULT '',   -- a note's text, a song's lyrics (as found, maybe timed)
    lyrics_from TEXT NOT NULL DEFAULT '' -- 'tag', 'lrc', 'lrclib' or ''
);
CREATE VIRTUAL TABLE IF NOT EXISTS files_fts USING fts5(
    title, artist, album, body, tokenize = 'unicode61 remove_diacritics 2'
);
-- Lyrics found online, kept apart so a changed file keeps them.
CREATE TABLE IF NOT EXISTS online_lyrics(
    artist TEXT NOT NULL,
    title TEXT NOT NULL,
    lyrics TEXT NOT NULL,            -- '' when LRCLIB has none
    at INTEGER NOT NULL,
    PRIMARY KEY(artist, title)
);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS recent(query TEXT PRIMARY KEY, at INTEGER NOT NULL);
";

pub fn open_db(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    c.execute_batch(SCHEMA)?;
    Ok(c)
}

pub fn db() -> &'static Mutex<Connection> {
    DB.get_or_init(|| {
        let c = open_db(&paths::index_db()).or_else(|_| open_db(Path::new(":memory:"))).expect("an index");
        Mutex::new(c)
    })
}

pub fn with_db<T>(f: impl FnOnce(&Connection) -> T) -> T {
    let guard = db().lock().unwrap_or_else(|e| e.into_inner());
    f(&guard)
}

// ------------------------------------------------------------------ settings

pub fn setting(key: &str) -> Option<String> {
    with_db(|c| c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten())
}

pub fn set_setting(key: &str, value: &str) {
    with_db(|c| {
        let _ = c.execute("INSERT OR REPLACE INTO settings(key, value) VALUES(?1, ?2)", params![key, value]);
    });
}

/// The folders searched when none were chosen: Documents, Desktop, Music and Reelstow's
/// download folder.
pub fn default_folders() -> Vec<String> {
    let mut out: Vec<PathBuf> = Vec::new();
    out.extend(dirs::document_dir());
    out.extend(dirs::desktop_dir());
    out.extend(dirs::audio_dir());
    if let Some(d) = reelstow_download_dir() {
        out.push(d);
    }
    let mut seen = HashSet::new();
    out.into_iter()
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().to_string())
        .filter(|p| seen.insert(p.to_lowercase()))
        .collect()
}

/// Where Reelstow saves downloads.
fn reelstow_download_dir() -> Option<PathBuf> {
    let c = paths::open_read_only(&paths::reelstow_home().join("reelstow.db"));
    let chosen: Option<String> = c.and_then(|c| {
        c.query_row("SELECT value FROM settings WHERE key = 'output_dir'", [], |r| r.get(0)).ok()
    });
    chosen
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::download_dir().map(|d| d.join("Reelstow")))
}

pub fn folders() -> Vec<String> {
    match setting("folders") {
        Some(json) => serde_json::from_str(&json).unwrap_or_else(|_| default_folders()),
        None => default_folders(),
    }
}

pub fn set_folders(list: &[String]) {
    set_setting("folders", &serde_json::to_string(list).unwrap_or_else(|_| "[]".into()));
    wake();
}

// ------------------------------------------------------------------ indexing

/// Ask the indexer to look at the folders now.
pub fn wake() {
    WAKE.store(true, Ordering::SeqCst);
}

fn set_message(m: impl Into<String>) {
    if let Ok(mut g) = MESSAGE.lock() {
        *g = m.into();
    }
}

/// Start the indexer thread (once).
pub fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        WAKE.store(false, Ordering::SeqCst);
        WORKING.store(true, Ordering::SeqCst);
        let r = scan_all();
        if online_lyrics_on() {
            lyrics::fetch_missing(&|m| set_message(m));
        }
        WORKING.store(false, Ordering::SeqCst);
        match r {
            Ok((notes, songs)) => {
                set_setting("last_scan", &paths::now_millis().to_string());
                set_message(format!("{notes} notes and {songs} songs and videos"));
            }
            Err(e) => set_message(format!("Couldn't look through the folders: {e:#}")),
        }
        let mut waited = Duration::ZERO;
        while waited < RESCAN_EVERY && !WAKE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(500));
            waited += Duration::from_millis(500);
        }
    });
}

pub fn online_lyrics_on() -> bool {
    setting("online_lyrics").as_deref() == Some("1")
}

/// Is a file only in the cloud (OneDrive "available online")? Reading it would download it.
fn cloud_only(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x40000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x400000;
        meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

fn hidden(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & (0x2 | 0x4) != 0 // hidden or system
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

/// Every note and media file under the folders: (path, kind, modified, size).
fn walk(roots: &[String]) -> Vec<(String, &'static str, i64, i64)> {
    let tales = talestow::library();
    let mut out = Vec::new();
    let mut seen_dirs = HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (PathBuf::from(r), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if !seen_dirs.insert(dir.to_string_lossy().to_lowercase()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.starts_with('~') {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if ft.is_dir() {
                if depth < MAX_DEPTH && !hidden(&meta) && !SKIP_DIRS.contains(&name.to_lowercase().as_str()) && !cloud_only(&meta) && !talestow::skips(&dir, &name, tales.as_deref()) {
                    stack.push((e.path(), depth + 1));
                }
                continue;
            }
            let ext = Path::new(&name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let kind = if NOTE_EXT.contains(&ext.as_str()) {
                if meta.len() > MAX_NOTE {
                    continue;
                }
                "note"
            } else if MEDIA_EXT.contains(&ext.as_str()) {
                "media"
            } else {
                continue;
            };
            if cloud_only(&meta) {
                continue;
            }
            out.push((e.path().to_string_lossy().to_string(), kind, paths::modified_millis(&meta), meta.len() as i64));
        }
    }
    out
}

/// Bring the index up to date; returns (notes, songs).
pub fn scan_all() -> Result<(u32, u32)> {
    let mut roots = folders();
    // Books written in Talestow are always searched, like the other Stow apps' data.
    roots.extend(talestow::library().map(|d| d.to_string_lossy().to_string()));
    set_message("Looking through your folders…");
    let found = walk(&roots);
    let known: std::collections::HashMap<String, (i64, i64)> = with_db(|c| {
        let mut st = c.prepare("SELECT path, modified, size FROM files").unwrap();
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    });
    let present: HashSet<&str> = found.iter().map(|f| f.0.as_str()).collect();
    // Files that are gone (or in a folder no longer searched).
    let gone: Vec<String> = known.keys().filter(|p| !present.contains(p.as_str())).cloned().collect();
    with_db(|c| -> Result<()> {
        let tx = c.unchecked_transaction()?;
        for p in &gone {
            tx.execute("DELETE FROM files_fts WHERE rowid = (SELECT id FROM files WHERE path = ?1)", [p])?;
            tx.execute("DELETE FROM files WHERE path = ?1", [p])?;
        }
        tx.commit()?;
        Ok(())
    })?;
    let changed: Vec<&(String, &str, i64, i64)> =
        found.iter().filter(|(p, _, m, s)| known.get(p) != Some(&(*m, *s))).collect();
    let total = changed.len();
    for (i, (path, kind, modified, size)) in changed.into_iter().enumerate() {
        if i % 20 == 0 && total > 20 {
            set_message(format!("Reading files… {i} of {total}"));
        }
        let entry = if *kind == "note" { read_note(path) } else { read_media(path) };
        let Some(mut e) = entry else { continue };
        if e.kind == "media" && e.body.is_empty() {
            if let Some(l) = with_db(|c| lyrics::stored(c, &e.artist, &e.title)) {
                e.body = l;
                e.lyrics_from = "lrclib".into();
            }
        }
        with_db(|c| put(c, path, *modified, *size, &e))?;
    }
    Ok(with_db(|c| {
        let n = |k: &str| c.query_row("SELECT count(*) FROM files WHERE kind = ?1", [k], |r| r.get::<_, u32>(0)).unwrap_or(0);
        (n("note"), n("media"))
    }))
}

#[derive(Debug, Default, Clone)]
pub struct Entry {
    pub kind: &'static str,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: i64,
    pub body: String,
    pub lyrics_from: String,
}

pub fn put(c: &Connection, path: &str, modified: i64, size: i64, e: &Entry) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM files_fts WHERE rowid = (SELECT id FROM files WHERE path = ?1)", [path])?;
    tx.execute(
        "INSERT INTO files(path, kind, modified, size, title, artist, album, duration, body, lyrics_from)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(path) DO UPDATE SET kind=?2, modified=?3, size=?4, title=?5, artist=?6, album=?7, duration=?8, body=?9, lyrics_from=?10",
        params![path, e.kind, modified, size, e.title, e.artist, e.album, e.duration, e.body, e.lyrics_from],
    )?;
    let id: i64 = tx.query_row("SELECT id FROM files WHERE path = ?1", [path], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO files_fts(rowid, title, artist, album, body) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![id, e.title, e.artist, e.album, lyrics::plain(&e.body)],
    )?;
    tx.commit()?;
    Ok(())
}

/// Give a song lyrics found online.
pub fn set_lyrics(c: &Connection, id: i64, lyrics_text: &str) -> Result<()> {
    let (title, artist, album): (String, String, String) =
        c.query_row("SELECT title, artist, album FROM files WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    c.execute("UPDATE files SET body = ?2, lyrics_from = 'lrclib' WHERE id = ?1", params![id, lyrics_text])?;
    c.execute("DELETE FROM files_fts WHERE rowid = ?1", [id])?;
    c.execute(
        "INSERT INTO files_fts(rowid, title, artist, album, body) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![id, title, artist, album, lyrics::plain(lyrics_text)],
    )?;
    Ok(())
}

pub fn read_note(path: &str) -> Option<Entry> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string();
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Some(Entry { kind: "note", title: note_title(&text).unwrap_or(stem), body: text, ..Default::default() })
}

/// A Markdown note's first heading (after any front matter).
fn note_title(text: &str) -> Option<String> {
    let mut lines = text.lines().peekable();
    if lines.peek().map(|l| l.trim() == "---").unwrap_or(false) {
        lines.next();
        for l in lines.by_ref() {
            if l.trim() == "---" {
                break;
            }
        }
    }
    for l in lines.take(40) {
        let t = l.trim();
        if let Some(h) = t.strip_prefix('#') {
            let h = h.trim_start_matches('#').trim();
            if !h.is_empty() {
                return Some(h.to_string());
            }
        }
    }
    None
}

pub fn read_media(path: &str) -> Option<Entry> {
    use lofty::prelude::*;
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut e = Entry { kind: "media", title: stem.clone(), ..Default::default() };
    if let Ok(tagged) = lofty::probe::Probe::open(path).and_then(|p| p.read()) {
        e.duration = tagged.properties().duration().as_secs() as i64;
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title().filter(|t| !t.trim().is_empty()) {
                e.title = t.trim().to_string();
            }
            e.artist = tag.artist().map(|a| a.trim().to_string()).unwrap_or_default();
            e.album = tag.album().map(|a| a.trim().to_string()).unwrap_or_default();
            if let Some(l) = tag.get_string(&lofty::tag::ItemKey::Lyrics).filter(|l| !l.trim().is_empty()) {
                e.body = l.replace("\r\n", "\n").replace('\r', "\n");
                e.lyrics_from = "tag".into();
            }
        }
    }
    // A .lrc file beside the song (what many players use) wins: it has the times.
    let lrc = Path::new(path).with_extension("lrc");
    if lrc.is_file() {
        if let Ok(b) = std::fs::read(&lrc) {
            e.body = String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').replace("\r\n", "\n");
            e.lyrics_from = "lrc".into();
        }
    }
    Some(e)
}

pub fn status() -> IndexStatus {
    let (notes, songs, with_lyrics, unchecked) = with_db(|c| {
        let n = |sql: &str| c.query_row(sql, [], |r| r.get::<_, u32>(0)).unwrap_or(0);
        (
            n("SELECT count(*) FROM files WHERE kind = 'note'"),
            n("SELECT count(*) FROM files WHERE kind = 'media'"),
            n("SELECT count(*) FROM files WHERE kind = 'media' AND body <> ''"),
            n("SELECT count(*) FROM files f WHERE kind = 'media' AND body = '' AND artist <> '' AND title <> ''
               AND NOT EXISTS (SELECT 1 FROM online_lyrics o WHERE o.artist = lower(f.artist) AND o.title = lower(f.title))"),
        )
    });
    IndexStatus {
        working: WORKING.load(Ordering::SeqCst),
        message: MESSAGE.lock().map(|m| m.clone()).unwrap_or_default(),
        notes,
        songs,
        songs_with_lyrics: with_lyrics,
        songs_lyrics_unchecked: unchecked,
        last_done: setting("last_scan").and_then(|s| s.parse().ok()).unwrap_or(0),
    }
}

// ------------------------------------------------------------------ searching

/// The line (from 1) of a note that best matches.
pub fn best_line(text: &str, q: &Query) -> u32 {
    let mut best: Option<(usize, usize)> = None;
    for (i, line) in text.lines().enumerate() {
        let n = q.count_in(line);
        if n > 0 && best.is_none_or(|(_, m)| n > m) {
            best = Some((i, n));
            if n == q.terms.len() {
                break;
            }
        }
    }
    best.map(|(i, _)| i as u32 + 1).unwrap_or(1)
}

fn folder_label(path: &str) -> String {
    let p = Path::new(path);
    let parent = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        let h = home.to_string_lossy().to_string();
        if parent.to_lowercase().starts_with(&h.to_lowercase()) {
            return format!("~{}", &parent[h.len()..]);
        }
    }
    parent
}

pub fn search(q: &Query, kind: &str, limit: usize) -> HitGroup {
    let source = if kind == "note" { Source::Notes } else { Source::Songs };
    let mut group = HitGroup { source, total: 0, hits: vec![], note: String::new() };
    let Some(fts) = q.fts() else { return group };
    let tales = if kind == "note" { talestow::library() } else { None };
    let mut books = talestow::Books::default();
    with_db(|c| {
        group.total = c
            .query_row(
                "SELECT count(*) FROM files_fts JOIN files f ON f.id = files_fts.rowid WHERE files_fts MATCH ?1 AND f.kind = ?2",
                params![fts, kind],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let Ok(mut st) = c.prepare(&format!(
            "SELECT f.path, f.title, f.artist, f.album, snippet(files_fts, 3, {SQL_MARKS}, 18), f.body, f.lyrics_from
             FROM files_fts JOIN files f ON f.id = files_fts.rowid
             WHERE files_fts MATCH ?1 AND f.kind = ?2
             ORDER BY bm25(files_fts, 10.0, 6.0, 3.0, 1.0) LIMIT ?3"
        )) else {
            return;
        };
        let Ok(rows) = st.query_map(params![fts, kind, limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        }) else {
            return;
        };
        for (path, title, artist, album, snippet, body, from) in rows.flatten() {
            if kind == "note" {
                let line = best_line(&body, q);
                let tale = tales.as_deref().and_then(|lib| Some((lib, talestow::text_of(&path, lib)?)));
                if let Some((lib, t)) = tale {
                    if books.in_trash(lib, &t) {
                        group.total = group.total.saturating_sub(1);
                        continue;
                    }
                    group.hits.push(Hit {
                        source,
                        kind: t.kind.into(),
                        title: q.mark(&t.title),
                        subtitle: format!("Talestow · {}", books.title(lib, &t.book)),
                        snippet: if q.count_in(&body) > 0 { line_snippet(&body, line, q) } else { snippet },
                        place: String::new(),
                        target: Target::Tale { file: path, line, book: t.book, id: t.id }.encode(),
                    });
                    continue;
                }
                group.hits.push(Hit {
                    source,
                    kind: "Markdown".into(),
                    title: q.mark(&title),
                    subtitle: folder_label(&path),
                    snippet: if q.count_in(&body) > 0 { line_snippet(&body, line, q) } else { snippet },
                    place: format!("line {line}"),
                    target: Target::Note { file: path, line }.encode(),
                });
            } else {
                let in_lyrics = q.count_in(&lyrics::plain(&body)) > 0 && q.count_in(&format!("{title} {artist} {album}")) < q.terms.len();
                let at = if in_lyrics { lyrics::time_of(&body, q) } else { None };
                let who = [artist.as_str(), album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                group.hits.push(Hit {
                    source,
                    kind: if in_lyrics { "Lyrics".into() } else if is_video(&path) { "Video".into() } else { "Song".into() },
                    title: q.mark(&title),
                    subtitle: if who.is_empty() { folder_label(&path) } else { q.mark(&who) },
                    snippet: if in_lyrics { lyrics::line_snippet(&body, q) } else { String::new() },
                    place: at.map(|ms| format!("at {}", super::reelstow::format_ms(ms))).unwrap_or_default(),
                    target: Target::Song { file: path }.encode(),
                });
                let _ = from;
            }
        }
    });
    group
}

fn is_video(path: &str) -> bool {
    let ext = Path::new(path).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "m4v" | "mov" | "mkv" | "webm")
}

/// The matching line of a note, marked, with a little of the next if it's short.
fn line_snippet(body: &str, line: u32, q: &Query) -> String {
    let l = body.lines().nth(line as usize - 1).unwrap_or("");
    q.excerpt(l.trim(), 200)
}

pub fn preview(target: &Target, q: &Query) -> Option<Preview> {
    match target {
        Target::Note { file, line } | Target::Tale { file, line, .. } => {
            let (title, body): (String, String) = with_db(|c| {
                c.query_row("SELECT title, body FROM files WHERE path = ?1", [file], |r| Ok((r.get(0)?, r.get(1)?))).ok()
            })?;
            let from = line.saturating_sub(6).max(1);
            let lines = body
                .lines()
                .enumerate()
                .skip(from as usize - 1)
                .take(26)
                .map(|(i, t)| PreviewLine { label: (i + 1).to_string(), text: q.mark(t), focus: i as u32 + 1 == *line })
                .collect();
            let editor = super::open::line_editor_name();
            if let Target::Tale { id, .. } = target {
                return Some(Preview {
                    title: title.trim_end_matches(&format!(" [{id}]")).to_string(),
                    subtitle: file.clone(),
                    lines,
                    actions: vec![
                        PreviewAction { id: "app".into(), label: "Open in Talestow".into(), primary: true },
                        PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false },
                    ],
                    path: file.clone(),
                });
            }
            Some(Preview {
                title,
                subtitle: file.clone(),
                lines,
                actions: vec![
                    PreviewAction {
                        id: "line".into(),
                        label: match editor {
                            Some(e) => format!("Open at line {line} in {e}"),
                            None => "Open the file".into(),
                        },
                        primary: true,
                    },
                    PreviewAction { id: "file".into(), label: "Open with its usual program".into(), primary: false },
                    PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false },
                ],
                path: file.clone(),
            })
        }
        Target::Song { file } => {
            let (title, artist, album, duration, body, from): (String, String, String, i64, String, String) = with_db(|c| {
                c.query_row(
                    "SELECT title, artist, album, duration, body, lyrics_from FROM files WHERE path = ?1",
                    [file],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .ok()
            })?;
            let mut lines = Vec::new();
            let info = [artist.as_str(), album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
            if body.trim().is_empty() {
                lines.push(PreviewLine { label: String::new(), text: "No lyrics for this one.".into(), focus: false });
            } else {
                lines = lyrics::preview_lines(&body, q);
                if from == "lrclib" {
                    lines.push(PreviewLine { label: String::new(), text: "Lyrics from LRCLIB (lrclib.net)".into(), focus: false });
                }
            }
            let _ = duration;
            Some(Preview {
                title,
                subtitle: if info.is_empty() { file.clone() } else { info },
                lines,
                actions: vec![
                    PreviewAction { id: "file".into(), label: if is_video(file) { "Play the video".into() } else { "Play".into() }, primary: true },
                    PreviewAction { id: "folder".into(), label: "Show in folder".into(), primary: false },
                ],
                path: file.clone(),
            })
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ recent searches

pub fn recent() -> Vec<String> {
    with_db(|c| {
        let Ok(mut st) = c.prepare("SELECT query FROM recent ORDER BY at DESC LIMIT 8") else { return vec![] };
        st.query_map([], |r| r.get::<_, String>(0)).map(|r| r.flatten().collect()).unwrap_or_default()
    })
}

pub fn add_recent(q: &str) {
    let q = q.trim();
    if q.is_empty() {
        return;
    }
    with_db(|c| {
        let _ = c.execute("INSERT OR REPLACE INTO recent(query, at) VALUES(?1, ?2)", params![q, paths::now_millis()]);
        let _ = c.execute("DELETE FROM recent WHERE query NOT IN (SELECT query FROM recent ORDER BY at DESC LIMIT 30)", []);
    });
}

pub fn clear_recent() {
    with_db(|c| {
        let _ = c.execute("DELETE FROM recent", []);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_and_finds_notes_and_lyrics() {
        let c = open_db(Path::new(":memory:")).unwrap();
        let note = Entry {
            kind: "note",
            title: "Garden plans".into(),
            body: "# Garden plans\n\nPlant tomatoes in spring.\nWater the basil daily.".into(),
            ..Default::default()
        };
        put(&c, r"C:\notes\garden.md", 1, 10, &note).unwrap();
        let song = Entry {
            kind: "media",
            title: "Hit the Road Jack".into(),
            artist: "Ray Charles".into(),
            body: "[00:01.00]Hit the road, Jack\n[00:05.50]And don't you come back no more".into(),
            lyrics_from: "lrc".into(),
            ..Default::default()
        };
        put(&c, r"C:\music\jack.mp3", 1, 10, &song).unwrap();
        let fts = Query::parse("basil").fts().unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM files_fts WHERE files_fts MATCH ?1", [&fts], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert_eq!(best_line(&note.body, &Query::parse("basil")), 4);
        assert_eq!(note_title("---\ntags: x\n---\n\n## Hello\n"), Some("Hello".into()));
        // Timestamps aren't indexed as words.
        let fts = Query::parse("\"come back\"").fts().unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM files_fts WHERE files_fts MATCH ?1", [&fts], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert_eq!(lyrics::time_of(&song.body, &Query::parse("come back")), Some(5500));
    }
}
