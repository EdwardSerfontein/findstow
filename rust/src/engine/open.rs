//! Where a result points, and opening it at that spot: in the Stow app it came from (by a
//! `reelstow://`, `sitestow://` or `libstow://` link given to the app), in the browser, or in
//! the editor at the right line.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::paths;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t")]
pub enum Target {
    /// A line of a Reelstow transcript.
    Transcript { episode: i64, at_ms: i64 },
    /// A Reelstow episode (its title or notes matched).
    Episode { episode: i64 },
    /// A Sitestow reading-list article; `block` is a highlight's paragraph.
    Article { id: i64, block: Option<i64>, highlight: Option<i64> },
    /// A Libstow highlight or page note.
    LibHighlight { book: String, path: String, id: i64 },
    /// A page of a Libstow book (a bookmark or a full-text result).
    LibPage { book: String, path: String, title: String },
    /// A page of a site copied with Sitestow.
    Page { file: String, url: String, db: String },
    /// A Markdown file; `line` counts from 1.
    Note { file: String, line: u32 },
    /// A scene or story note of a book in Talestow (`book` is its folder's name).
    Tale { file: String, line: u32, book: String, id: String },
    /// A song or video.
    Song { file: String },
}

impl Target {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn decode(s: &str) -> Result<Target> {
        serde_json::from_str(s).context("reading the result")
    }
}

/// %-encode everything but letters, digits and `-._~`.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `scheme://what?k=v&…`, the values %-encoded; empty values are left out.
pub fn app_link(scheme: &str, what: &str, params: &[(&str, String)]) -> String {
    let query: Vec<String> = params
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}={}", encode_component(v)))
        .collect();
    if query.is_empty() {
        format!("{scheme}://{what}")
    } else {
        format!("{scheme}://{what}?{}", query.join("&"))
    }
}

/// The link that opens a target in its Stow app, with the app's name.
pub fn link_for(target: &Target, find: &str) -> Option<(&'static str, String)> {
    let find = plain_words(find);
    Some(match target {
        Target::Transcript { episode, at_ms } => (
            "Reelstow",
            app_link("reelstow", "transcript", &[("episode", episode.to_string()), ("at", at_ms.to_string()), ("find", find)]),
        ),
        Target::Episode { episode } => ("Reelstow", app_link("reelstow", "episode", &[("id", episode.to_string())])),
        Target::Article { id, block, highlight } => (
            "Sitestow",
            app_link(
                "sitestow",
                "article",
                &[
                    ("id", id.to_string()),
                    ("block", block.map(|b| b.to_string()).unwrap_or_default()),
                    ("highlight", highlight.map(|b| b.to_string()).unwrap_or_default()),
                    // A highlight's place is exact; for a match, Sitestow finds the words itself.
                    ("find", if highlight.is_some() { String::new() } else { find }),
                ],
            ),
        ),
        Target::LibHighlight { book, path, id } => (
            "Libstow",
            app_link("libstow", "page", &[("book", book.clone()), ("path", path.clone()), ("highlight", id.to_string())]),
        ),
        Target::LibPage { book, path, .. } => (
            "Libstow",
            app_link("libstow", "page", &[("book", book.clone()), ("path", path.clone()), ("find", find)]),
        ),
        Target::Tale { book, id, .. } => (
            "Talestow",
            app_link("talestow", "scene", &[("book", book.clone()), ("id", id.clone()), ("find", find)]),
        ),
        _ => return None,
    })
}

/// The link that adds a result to one of Homestow's projects.
pub fn project_link(target: &Target, input: &str, p: &crate::api::types::Preview) -> String {
    let link = link_for(target, input).map(|(_, l)| l).unwrap_or_else(|| match target {
        Target::Note { file, .. } | Target::Song { file } | Target::Page { file, .. } => app_link("file", "open", &[("path", file.clone())]),
        _ => String::new(),
    });
    let focus: Vec<&str> = p.lines.iter().filter(|l| l.focus).map(|l| l.text.as_str()).collect();
    // Without the marks around the words found.
    let plain = |s: &str| s.replace(['\u{E000}', '\u{E001}'], "");
    let text: String = plain(&focus.join(" ")).chars().take(1500).collect();
    app_link("homestow", "add", &[("title", plain(&p.title)), ("from", plain(&p.subtitle)), ("text", text), ("link", link)])
}

/// Start a Stow app with a link; an app already open takes the link and comes forward.
pub fn launch_app(app: &str, link: &str) -> Result<()> {
    let exe = paths::app_exe(app).ok_or_else(|| anyhow!("{app} isn't installed on this PC."))?;
    let mut cmd = Command::new(&exe);
    cmd.arg(link).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().with_context(|| format!("starting {app}"))?;
    Ok(())
}

/// Open a file with the program Windows uses for it.
pub fn open_file(path: &str) -> Result<()> {
    if !Path::new(path).exists() {
        bail!("The file is no longer there: {path}");
    }
    #[cfg(windows)]
    {
        // explorer.exe opens a file with its default program and copes with any file name.
        Command::new("explorer.exe").arg(path).spawn().context("opening the file")?;
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open").arg(path).spawn().context("opening the file")?;
    }
    Ok(())
}

/// Show a file selected in its folder.
pub fn reveal(path: &str) -> Result<()> {
    if !Path::new(path).exists() {
        bail!("The file is no longer there: {path}");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path))
            .spawn()
            .context("opening the folder")?;
    }
    Ok(())
}

/// VS Code (or Notepad++), when installed, for opening a file at a line.
fn line_editor() -> Option<(std::path::PathBuf, bool)> {
    let local = dirs::data_local_dir()?;
    let mut candidates = vec![(local.join("Programs").join("Microsoft VS Code").join("Code.exe"), true)];
    for pf in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(pf) {
            let dir = std::path::PathBuf::from(dir);
            candidates.push((dir.join("Microsoft VS Code").join("Code.exe"), true));
            candidates.push((dir.join("Notepad++").join("notepad++.exe"), false));
        }
    }
    candidates.into_iter().find(|(p, _)| p.is_file())
}

/// The name of the program a note opens in at its line, or None when it opens without one.
pub fn line_editor_name() -> Option<&'static str> {
    line_editor().map(|(_, code)| if code { "VS Code" } else { "Notepad++" })
}

/// Open a text file at a line: in VS Code or Notepad++ when installed, else its default program.
pub fn open_at_line(path: &str, line: u32) -> Result<()> {
    if !Path::new(path).exists() {
        bail!("The file is no longer there: {path}");
    }
    match line_editor() {
        Some((exe, true)) => {
            Command::new(exe)
                .arg("--goto")
                .arg(format!("{path}:{line}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("starting VS Code")?;
        }
        Some((exe, false)) => {
            Command::new(exe).arg(format!("-n{line}")).arg(path).spawn().context("starting Notepad++")?;
        }
        None => open_file(path)?,
    }
    Ok(())
}

/// `file:///C:/…` for a path.
pub fn file_url(path: &str) -> String {
    let p = path.replace('\\', "/");
    let mut out = String::from("file:///");
    for seg in p.trim_start_matches('/').split('/').enumerate() {
        if seg.0 > 0 {
            out.push('/');
        }
        // Keep the drive's colon.
        if seg.0 == 0 && seg.1.len() == 2 && seg.1.ends_with(':') {
            out.push_str(seg.1);
        } else {
            out.push_str(&encode_component(seg.1));
        }
    }
    out
}

/// Open a saved web page in the default browser, scrolled to the first match where the
/// browser can (a `#:~:text=` link, which Edge, Chrome and Firefox follow).
/// The search as words to find on a page: quote marks dropped, spaces tidied.
fn plain_words(input: &str) -> String {
    input.replace(['"', '\u{201C}', '\u{201D}'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn open_page(path: &str, find: &str) -> Result<()> {
    let find = plain_words(find);
    let find = find.as_str();
    if !Path::new(path).exists() {
        bail!("The page is no longer there: {path}");
    }
    let mut url = file_url(path);
    if !find.trim().is_empty() {
        url.push_str("#:~:text=");
        url.push_str(&encode_component(find.trim()));
    }
    if let Some((exe, args)) = default_browser() {
        let mut cmd = Command::new(exe);
        let mut placed = false;
        for a in args {
            if a.contains("%1") {
                cmd.arg(a.replace("%1", &url));
                placed = true;
            } else {
                cmd.arg(a);
            }
        }
        if !placed {
            cmd.arg(&url);
        }
        if cmd.spawn().is_ok() {
            return Ok(());
        }
    }
    open_file(path)
}

/// The default browser's program and arguments ("%1" stands for the address).
fn default_browser() -> Option<(String, Vec<String>)> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};
        use winreg::RegKey;
        let choice = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice")
            .ok()?;
        let prog: String = choice.get_value("ProgId").ok()?;
        let cmd: String = RegKey::predef(HKEY_CLASSES_ROOT)
            .open_subkey(format!(r"{prog}\shell\open\command"))
            .ok()?
            .get_value("")
            .ok()?;
        let parts = split_command(&cmd);
        let (exe, rest) = parts.split_first()?;
        // Browsers installed from the Store have no plain program path here.
        if !Path::new(exe).is_file() {
            return None;
        }
        Some((exe.clone(), rest.to_vec()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Split a command line into parts, keeping "quoted parts" whole.
pub fn split_command(cmd: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    parts.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        parts.push(cur);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_links_and_urls() {
        let t = Target::Transcript { episode: 7, at_ms: 61_000 };
        let (app, link) = link_for(&t, "hit the road").unwrap();
        assert_eq!(app, "Reelstow");
        assert_eq!(link, "reelstow://transcript?episode=7&at=61000&find=hit%20the%20road");
        let t = Target::Tale { file: "x".into(), line: 3, book: "Ou Krismis".into(), id: "1caom11r".into() };
        assert_eq!(link_for(&t, "\"by die see\"").unwrap().1, "talestow://scene?book=Ou%20Krismis&id=1caom11r&find=by%20die%20see");
        use crate::api::types::{Preview, PreviewLine};
        let p = Preview {
            title: "a \u{E000}b\u{E001}".into(),
            subtitle: String::new(),
            lines: vec![PreviewLine { label: String::new(), text: "x \u{E000}y\u{E001}".into(), focus: true }],
            actions: vec![],
            path: String::new(),
        };
        let note = Target::Note { file: r"C:\n.md".into(), line: 1 };
        assert_eq!(project_link(&note, "b", &p), "homestow://add?title=a%20b&text=x%20y&link=file%3A%2F%2Fopen%3Fpath%3DC%253A%255Cn.md");
        let t = Target::Transcript { episode: 7, at_ms: 61_000 };
        assert_eq!(plain_words(" \"come  back\" "), "come back");
        assert_eq!(Target::decode(&t.encode()).unwrap(), t);
        assert_eq!(file_url(r"C:\Users\a b\x#1.html"), "file:///C:/Users/a%20b/x%231.html");
        assert_eq!(
            split_command(r#""C:\Program Files\Chrome\chrome.exe" --single-argument %1"#),
            vec![r"C:\Program Files\Chrome\chrome.exe", "--single-argument", "%1"]
        );
    }
}
