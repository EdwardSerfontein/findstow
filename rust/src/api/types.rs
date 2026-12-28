//! What Findstow shows: results grouped by where they come from, and a preview of each.

/// Kinds of places a result comes from (one group each).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// Libstow and Sitestow highlights and notes, and Libstow bookmarks.
    Highlights,
    /// Reelstow podcast and YouTube transcripts, and episode titles and notes.
    Podcasts,
    /// Sitestow reading list.
    Articles,
    /// Songs and videos in your folders: titles, artists, albums and lyrics.
    Songs,
    /// Markdown files in your folders.
    Notes,
    /// Sites copied with Sitestow.
    Websites,
    /// Inside Libstow's books (Wikipedia and others), searched by Kiwix.
    Books,
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub source: Source,
    /// What it is: "Transcript", "Highlight", "Note", "Article", "Song", "Page"…
    pub kind: String,
    pub title: String,
    /// Where it is: the show, the book, the site, the folder.
    pub subtitle: String,
    /// The text around the match; matches are wrapped in U+E000…U+E001.
    pub snippet: String,
    /// The exact spot, in words: "at 12:34", "line 42", "paragraph 7". Empty when none.
    pub place: String,
    /// Opaque; give it back to preview and open.
    pub target: String,
}

#[derive(Debug, Clone)]
pub struct HitGroup {
    pub source: Source,
    /// All matches, of which `hits` are the first.
    pub total: u32,
    pub hits: Vec<Hit>,
    /// Why a source can't be searched ("Libstow has no books yet"), else empty.
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct PreviewLine {
    /// A time, line number or similar, shown before the text. May be empty.
    pub label: String,
    /// Matches are wrapped in U+E000…U+E001.
    pub text: String,
    /// The line the result points at.
    pub focus: bool,
}

#[derive(Debug, Clone)]
pub struct PreviewAction {
    /// Give it to open_result.
    pub id: String,
    pub label: String,
    /// The first action is what Enter and double-click do.
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub struct Preview {
    pub title: String,
    pub subtitle: String,
    pub lines: Vec<PreviewLine>,
    pub actions: Vec<PreviewAction>,
    /// A file on disk this is about, when there is one.
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct IndexStatus {
    pub working: bool,
    /// What the indexer is doing now, or how the last pass ended.
    pub message: String,
    pub notes: u32,
    pub songs: u32,
    pub songs_with_lyrics: u32,
    /// Songs with an artist and title that have no lyrics and weren't looked up yet.
    pub songs_lyrics_unchecked: u32,
    pub last_done: i64,
}

#[derive(Debug, Clone)]
pub struct Settings {
    /// Folders searched for Markdown files and songs.
    pub folders: Vec<String>,
    /// Look up missing lyrics on LRCLIB (lrclib.net).
    pub online_lyrics: bool,
}

/// Can a source be searched on this PC?
#[derive(Debug, Clone)]
pub struct SourceInfo {
    pub source: Source,
    pub available: bool,
    /// "3 books", "Reelstow isn't installed"…
    pub detail: String,
}
