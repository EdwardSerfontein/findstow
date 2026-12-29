//! What the Flutter side calls.

use anyhow::{anyhow, bail, Result};

use super::types::*;
use crate::engine::open::{self, Target};
use crate::engine::query::Query;
use crate::engine::{books, files, libstow, paths, reelstow, sitestow};

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

/// Open the index and start keeping it up to date.
pub fn start() {
    let _ = files::db();
    files::start();
}

/// Stop Findstow's book search (kiwix-serve) when the window closes.
pub fn shutdown() {
    books::stop();
}

/// The order groups are shown in.
const ORDER: [Source; 7] =
    [Source::Highlights, Source::Podcasts, Source::Articles, Source::Notes, Source::Songs, Source::Websites, Source::Books];

/// Search everything but the books (which are slower: see `search_books`). Groups with no
/// matches are left out, unless `only` asks for that group.
pub fn search(input: String, only: Option<Source>, limit: u32) -> Vec<HitGroup> {
    let q = Query::parse(&input);
    if q.is_empty() {
        return vec![];
    }
    let limit = limit.max(1) as usize;
    let want = |s: Source| only.is_none_or(|o| o == s);
    let mut groups: Vec<HitGroup> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        if want(Source::Highlights) {
            let q = &q;
            handles.push(scope.spawn(move || {
                let mut hits = libstow::search(q);
                hits.extend(sitestow::search_highlights(q));
                HitGroup { source: Source::Highlights, total: hits.len() as u32, hits: hits.into_iter().take(limit).collect(), note: String::new() }
            }));
        }
        if want(Source::Podcasts) {
            let q = &q;
            handles.push(scope.spawn(move || reelstow::search(q, limit)));
        }
        if want(Source::Articles) {
            let q = &q;
            handles.push(scope.spawn(move || sitestow::search_articles(q, limit)));
        }
        if want(Source::Notes) {
            let q = &q;
            handles.push(scope.spawn(move || files::search(q, "note", limit)));
        }
        if want(Source::Songs) {
            let q = &q;
            handles.push(scope.spawn(move || files::search(q, "media", limit)));
        }
        if want(Source::Websites) {
            let q = &q;
            handles.push(scope.spawn(move || sitestow::search_copies(q, limit)));
        }
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    groups.retain(|g| g.total > 0 || only == Some(g.source));
    groups.sort_by_key(|g| ORDER.iter().position(|s| *s == g.source));
    if only == Some(Source::Books) {
        return vec![search_books(input, limit as u32)];
    }
    groups
}

/// Keep a search in the recent list (when one of its results is opened).
pub fn remember_search(input: String) {
    files::add_recent(&input);
}

/// Search inside Libstow's books (starts Findstow's own Kiwix search the first time).
pub fn search_books(input: String, limit: u32) -> HitGroup {
    let q = Query::parse(&input);
    books::search(&input, &q, limit.max(1) as usize)
}

/// What can be searched on this PC.
pub fn sources() -> Vec<SourceInfo> {
    let st = files::status();
    let (pod_ok, pod) = reelstow::available();
    let (art_ok, art) = sitestow::articles_available();
    let (web_ok, web) = sitestow::copies_available();
    let (book_ok, book) = books::available();
    let marks = libstow::has_marks();
    vec![
        SourceInfo {
            source: Source::Highlights,
            available: true,
            detail: if marks { "Libstow and Sitestow".into() } else { "Highlight text in Libstow or Sitestow".into() },
        },
        SourceInfo { source: Source::Podcasts, available: pod_ok, detail: pod },
        SourceInfo { source: Source::Articles, available: art_ok, detail: art },
        SourceInfo { source: Source::Notes, available: st.notes > 0, detail: reelstow::plural(st.notes as i64, "Markdown file") },
        SourceInfo {
            source: Source::Songs,
            available: st.songs > 0,
            detail: format!("{}, {} with lyrics", reelstow::plural(st.songs as i64, "song or video").replace("song or videos", "songs and videos"), st.songs_with_lyrics),
        },
        SourceInfo { source: Source::Websites, available: web_ok, detail: web },
        SourceInfo { source: Source::Books, available: book_ok, detail: book },
    ]
}

pub fn preview(target: String, input: String) -> Result<Preview> {
    let t = Target::decode(&target)?;
    let q = Query::parse(&input);
    let p = match &t {
        Target::Transcript { .. } | Target::Episode { .. } => reelstow::preview(&t, &q),
        Target::Article { .. } | Target::Page { .. } => sitestow::preview(&t, &q),
        Target::LibHighlight { .. } => libstow::preview(&t, &q),
        Target::LibPage { .. } => books::preview(&t, &q),
        Target::Note { .. } | Target::Tale { .. } | Target::Song { .. } => files::preview(&t, &q),
    };
    let mut p = p.ok_or_else(|| anyhow!("This is no longer there."))?;
    if paths::app_exe("Homestow").is_some() {
        p.actions.push(PreviewAction { id: "project".into(), label: "Add to a project".into(), primary: false });
    }
    Ok(p)
}

/// Do one of a preview's actions; returns what happened, in words.
pub fn open_result(target: String, input: String, action: String) -> Result<String> {
    let t = Target::decode(&target)?;
    match (action.as_str(), &t) {
        ("app", _) => {
            let (app, link) = open::link_for(&t, &input).ok_or_else(|| anyhow!("This can't be opened in an app."))?;
            open::launch_app(app, &link)?;
            Ok(format!("Opened in {app}"))
        }
        ("project", _) => {
            let p = preview(target, input.clone())?;
            open::launch_app("Homestow", &open::project_link(&t, &input, &p))?;
            Ok("Choose the project in Homestow".into())
        }
        ("line", Target::Note { file, line }) => {
            open::open_at_line(file, *line)?;
            Ok(match open::line_editor_name() {
                Some(e) => format!("Opened at line {line} in {e}"),
                None => "Opened".into(),
            })
        }
        ("page", Target::Page { file, .. }) => {
            let q = Query::parse(&input);
            let find = q.terms.iter().max_by_key(|t| t.text.len()).map(|t| t.text.clone()).unwrap_or_default();
            open::open_page(file, &find)?;
            Ok("Opened in your browser".into())
        }
        ("file", _) | ("folder", _) => {
            let path = match &t {
                Target::Note { file, .. } | Target::Tale { file, .. } | Target::Song { file } | Target::Page { file, .. } => file.clone(),
                Target::Transcript { episode, .. } | Target::Episode { episode } => {
                    reelstow::episode_file(*episode).ok_or_else(|| anyhow!("The episode isn't downloaded."))?
                }
                _ => bail!("There's no file for this."),
            };
            if action == "file" {
                open::open_file(&path)?;
                Ok("Opened".into())
            } else {
                open::reveal(&path)?;
                Ok("Shown in its folder".into())
            }
        }
        _ => bail!("That can't be done with this result."),
    }
}

pub fn index_status() -> IndexStatus {
    files::status()
}

/// Look through the folders again now.
pub fn reindex() {
    files::wake();
}

pub fn get_settings() -> Settings {
    Settings { folders: files::folders(), online_lyrics: files::online_lyrics_on() }
}

pub fn set_folders(folders: Vec<String>) {
    files::set_folders(&folders);
}

/// The folders searched when none were chosen.
pub fn default_folders() -> Vec<String> {
    files::default_folders()
}

/// Let the user pick a folder.
pub fn pick_folder() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Choose a folder to search")
        .pick_folder()
        .map(|p| p.to_string_lossy().to_string())
}

pub fn set_online_lyrics(enabled: bool) {
    files::set_setting("online_lyrics", if enabled { "1" } else { "0" });
    if enabled {
        files::wake();
    }
}

#[flutter_rust_bridge::frb(sync)]
pub fn recent_searches() -> Vec<String> {
    files::recent()
}

pub fn clear_recent_searches() {
    files::clear_recent();
}
