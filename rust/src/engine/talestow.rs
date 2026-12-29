//! Talestow: the scenes and story notes of the books being written. They are Markdown files
//! (`<books folder>\<book>\Manuscript\<title> [id].md`), kept in Findstow's index of notes,
//! and open in Talestow at the words that were found.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::paths;

fn json(path: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The folder Talestow keeps books in.
pub fn library() -> Option<PathBuf> {
    let home = paths::talestow_home();
    let chosen = json(&home.join("settings.json"))
        .and_then(|s| s.get("library").and_then(|l| l.as_str()).map(String::from))
        .filter(|l| !l.trim().is_empty())
        .map(PathBuf::from);
    let usual = if std::env::var_os("TALESTOW_HOME").is_some_and(|h| !h.is_empty()) {
        Some(home.join("Books"))
    } else {
        dirs::document_dir().map(|d| d.join("Talestow"))
    };
    chosen.or(usual).filter(|d| d.is_dir())
}

/// What to leave out of a Talestow folder: earlier versions, exports, backups and deleted books.
pub fn skips(dir: &Path, name: &str, library: Option<&Path>) -> bool {
    if library == Some(dir) {
        return matches!(name, "Backups" | "Deleted books");
    }
    matches!(name, "Versions" | "Exports") && dir.join("book.json").is_file() && dir.join("Manuscript").is_dir()
}

/// A scene or story note, from its file.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// The book's folder name, which Talestow's links use.
    pub book: String,
    pub id: String,
    pub title: String,
    /// "Scene" or "Story note".
    pub kind: &'static str,
}

pub fn text_of(path: &str, library: &Path) -> Option<Text> {
    let parts: Vec<String> =
        Path::new(path).strip_prefix(library).ok()?.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let [book, folder, file] = parts.as_slice() else { return None };
    let kind = match folder.as_str() {
        "Manuscript" => "Scene",
        "Story" => "Story note",
        _ => return None,
    };
    let (title, id) = file.strip_suffix("].md")?.rsplit_once('[')?;
    if id.len() != 8 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        return None;
    }
    Some(Text { book: book.clone(), id: id.into(), title: title.trim().into(), kind })
}

/// Titles and trash of the books, each read once per search.
#[derive(Default)]
pub struct Books {
    seen: HashMap<String, (String, HashSet<String>)>,
}

impl Books {
    fn get(&mut self, library: &Path, book: &str) -> &(String, HashSet<String>) {
        self.seen.entry(book.to_string()).or_insert_with(|| {
            let j = json(&library.join(book).join("book.json")).unwrap_or_default();
            let title = j.get("title").and_then(|t| t.as_str()).filter(|t| !t.is_empty()).unwrap_or(book);
            let trash = j.get("trash").and_then(|t| t.as_array()).into_iter().flatten();
            let trash = trash.filter_map(|i| i.get("id")?.as_str().map(String::from)).collect();
            (title.to_string(), trash)
        })
    }

    pub fn title(&mut self, library: &Path, book: &str) -> String {
        self.get(library, book).0.clone()
    }

    pub fn in_trash(&mut self, library: &Path, t: &Text) -> bool {
        self.get(library, &t.book).1.contains(&t.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_scenes_from_other_files() {
        let lib = std::env::temp_dir().join(format!("findstow-tales-{}", std::process::id()));
        let book = lib.join("The Last Lighthouse");
        std::fs::create_dir_all(book.join("Manuscript")).unwrap();
        std::fs::write(book.join("book.json"), r#"{"title":"The Last Lighthouse!","trash":[{"id":"zzzzzzzz"}]}"#).unwrap();
        let scene = book.join("Manuscript").join("Landfall [again] [1caom11r].md");
        let t = text_of(&scene.to_string_lossy(), &lib).unwrap();
        assert_eq!((t.title.as_str(), t.id.as_str(), t.kind), ("Landfall [again]", "1caom11r", "Scene"));
        assert_eq!(text_of(&book.join("Manuscript").join("notes.md").to_string_lossy(), &lib), None);
        assert_eq!(text_of(r"C:\Elsewhere\Manuscript\A [1caom11r].md", &lib), None);
        let mut books = Books::default();
        assert_eq!(books.title(&lib, &t.book), "The Last Lighthouse!");
        assert!(!books.in_trash(&lib, &t));
        assert!(books.in_trash(&lib, &Text { id: "zzzzzzzz".into(), ..t }));
        assert!(skips(&book, "Versions", Some(&lib)) && !skips(&book, "Manuscript", Some(&lib)));
        assert!(skips(&lib, "Backups", Some(&lib)) && !skips(&lib, "Versions", Some(&lib)));
        std::fs::remove_dir_all(&lib).unwrap();
    }
}
