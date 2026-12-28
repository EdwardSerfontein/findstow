//! Inside Libstow's books: full-text search by Findstow's own kiwix-serve (the copy Libstow
//! installed), started the first time it's needed and stopped when Findstow closes.

use std::collections::HashMap;
use std::net::TcpListener;
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

use super::open::Target;
use super::paths;
use super::query::{Query, MARK_END, MARK_START};
use crate::api::types::{Hit, HitGroup, Preview, PreviewAction, Source};

struct Server {
    child: Child,
    port: u16,
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
/// Book id → "/content/<name>/", learnt from search results, for previews.
static PREFIX: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub struct Book {
    pub id: String,
    pub title: String,
}

fn kiwix_serve() -> std::path::PathBuf {
    paths::libstow_home().join("bin").join("kiwix").join("kiwix-serve.exe")
}

fn library_xml() -> std::path::PathBuf {
    paths::libstow_home().join("library.xml")
}

/// The ready books Libstow lists for kiwix-serve.
pub fn books() -> Vec<Book> {
    let Ok(xml) = std::fs::read_to_string(library_xml()) else { return vec![] };
    let Ok(doc) = roxmltree::Document::parse(&xml) else { return vec![] };
    doc.descendants()
        .filter(|n| n.tag_name().name() == "entry")
        .filter_map(|e| {
            let text = |tag: &str| e.children().find(|n| n.tag_name().name() == tag).and_then(|n| n.text()).map(|t| t.trim().to_string());
            let id = text("id")?.trim_start_matches("urn:uuid:").to_string();
            Some(Book { id, title: text("title").unwrap_or_else(|| "Book".into()) })
        })
        .collect()
}

pub fn available() -> (bool, String) {
    if !kiwix_serve().is_file() {
        return (false, "Libstow isn't set up on this PC".into());
    }
    match books().len() {
        0 => (false, "Libstow has no finished books yet".into()),
        1 => (true, "1 book".into()),
        n => (true, format!("{n} books")),
    }
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .no_proxy()
        .build()?)
}

/// The address of the running kiwix-serve, starting it when needed.
fn base_url() -> Result<String> {
    let mut guard = SERVER.lock().map_err(|_| anyhow!("book search is busy"))?;
    if let Some(s) = guard.as_mut() {
        if matches!(s.child.try_wait(), Ok(None)) {
            return Ok(format!("http://127.0.0.1:{}", s.port));
        }
        *guard = None;
    }
    let exe = kiwix_serve();
    if !exe.is_file() {
        bail!("Libstow isn't set up on this PC.");
    }
    let port = TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .context("no free network port for book search")?;
    let mut child = paths::hidden_command(&exe)
        .arg("--address=127.0.0.1")
        .arg(format!("--port={port}"))
        .arg("--monitorLibrary")
        .arg("--nosearchbar")
        .arg("--skipInvalid")
        .arg(format!("--attachToProcess={}", std::process::id()))
        .arg("--library")
        .arg(library_xml())
        .current_dir(exe.parent().unwrap_or(std::path::Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting book search")?;
    let base = format!("http://127.0.0.1:{port}");
    let started = Instant::now();
    let c = client()?;
    loop {
        if c.get(format!("{base}/catalog/v2/entries?count=1")).send().map(|r| r.status().is_success()).unwrap_or(false) {
            break;
        }
        if let Ok(Some(status)) = child.try_wait() {
            bail!("Book search stopped when starting ({status}).");
        }
        if started.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            bail!("Book search didn't start.");
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    *guard = Some(Server { child, port });
    Ok(base)
}

/// Stop kiwix-serve (when Findstow closes).
pub fn stop() {
    if let Ok(mut g) = SERVER.lock() {
        if let Some(mut s) = g.take() {
            let _ = s.child.kill();
        }
    }
}

pub fn search(input: &str, q: &Query, limit: usize) -> HitGroup {
    let mut group = HitGroup { source: Source::Books, total: 0, hits: vec![], note: String::new() };
    if q.is_empty() {
        return group;
    }
    let list = books();
    if list.is_empty() {
        group.note = available().1;
        return group;
    }
    let base = match base_url() {
        Ok(b) => b,
        Err(e) => {
            group.note = format!("{e:#}");
            return group;
        }
    };
    let Ok(c) = client() else { return group };
    let per_book = if list.len() == 1 { limit } else { (limit / 2).max(3) };
    let mut all: Vec<(usize, Hit)> = Vec::new();
    for b in &list {
        let resp = c
            .get(format!("{base}/search"))
            .query(&[
                ("books.id", b.id.as_str()),
                ("pattern", input.trim()),
                ("format", "xml"),
                ("start", "0"),
                ("pageLength", &per_book.to_string()),
            ])
            .send();
        let Ok(resp) = resp else { continue };
        if !resp.status().is_success() {
            continue; // a book without a full-text index
        }
        let Ok(body) = resp.text() else { continue };
        let Ok((total, hits)) = parse_results(&b.id, &b.title, &body) else { continue };
        group.total += total as u32;
        for (i, h) in hits.into_iter().enumerate() {
            all.push((i, h));
        }
    }
    // Alternate between books: the best of each first.
    all.sort_by_key(|(i, _)| *i);
    group.hits = all.into_iter().take(limit).map(|(_, h)| h).collect();
    group
}

pub fn parse_results(book_id: &str, book_title: &str, xml: &str) -> Result<(i64, Vec<Hit>)> {
    let doc = roxmltree::Document::parse(xml).context("reading search results")?;
    let channel = doc.descendants().find(|n| n.has_tag_name("channel")).context("reading search results")?;
    let total = channel
        .children()
        .find(|n| n.tag_name().name() == "totalResults")
        .and_then(|n| n.text())
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0);
    let mut hits = Vec::new();
    for item in channel.children().filter(|n| n.has_tag_name("item")) {
        let text = |tag: &str| {
            item.children().find(|n| n.tag_name().name() == tag).and_then(|n| n.text()).unwrap_or("").trim().to_string()
        };
        let link = text("link");
        let rest = link.strip_prefix("/content/").unwrap_or(&link);
        let (name, path) = rest.split_once('/').unwrap_or(("", rest));
        if !name.is_empty() {
            if let Ok(mut p) = PREFIX.lock() {
                p.get_or_insert_with(HashMap::new).insert(book_id.to_string(), format!("/content/{name}/"));
            }
        }
        let snippet = item
            .children()
            .find(|n| n.tag_name().name() == "description")
            .map(marked_text)
            .unwrap_or_default();
        let title = text("title");
        hits.push(Hit {
            source: Source::Books,
            kind: "Book page".into(),
            title: title.clone(),
            subtitle: book_title.to_string(),
            snippet: super::query::collapse_space(&snippet),
            place: String::new(),
            target: Target::LibPage { book: book_id.to_string(), path: path.to_string(), title }.encode(),
        });
    }
    Ok((total, hits))
}

/// All text inside a node, words inside <b> elements marked.
fn marked_text(node: roxmltree::Node) -> String {
    let mut out = String::new();
    for d in node.descendants().filter(|n| n.is_text()) {
        let t = d.text().unwrap_or("");
        if d.parent().map(|p| p.has_tag_name("b")).unwrap_or(false) {
            out.push(MARK_START);
            out.push_str(t);
            out.push(MARK_END);
        } else {
            out.push_str(t);
        }
    }
    out
}

pub fn preview(target: &Target, q: &Query) -> Option<Preview> {
    let Target::LibPage { book, path, title } = target else { return None };
    let book_title = books()
        .into_iter()
        .find(|b| &b.id == book)
        .map(|b| b.title)
        .or_else(|| super::libstow::book_title(book))
        .unwrap_or_else(|| "Book".into());
    let mut lines = Vec::new();
    let prefix = PREFIX.lock().ok().and_then(|p| p.as_ref().and_then(|m| m.get(book).cloned()));
    if let (Some(prefix), Ok(base)) = (prefix, base_url()) {
        if let Ok(html) = client().and_then(|c| Ok(c.get(format!("{base}{prefix}{path}")).send()?.text()?)) {
            let body = html
                .split_once("<body")
                .and_then(|(_, b)| b.split_once('>').map(|(_, rest)| rest))
                .unwrap_or(&html);
            let text = super::sitestow::strip_tags(&strip_blocks(body));
            lines = super::sitestow::excerpts(&text, q, 4, 320);
        }
    }
    if lines.is_empty() {
        lines.push(crate::api::types::PreviewLine {
            label: String::new(),
            text: "Open it in Libstow to read the page.".into(),
            focus: false,
        });
    }
    Some(Preview {
        title: title.clone(),
        subtitle: format!("Libstow · {book_title}"),
        lines,
        actions: vec![PreviewAction { id: "app".into(), label: "Open in Libstow".into(), primary: true }],
        path: String::new(),
    })
}

/// Drop <script> and <style> elements.
fn strip_blocks(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    while i < html.len() {
        let next = ["<script", "<style"].iter().filter_map(|t| lower[i..].find(t).map(|p| (p + i, *t))).min();
        match next {
            Some((at, tag)) => {
                out.push_str(&html[i..at]);
                let close = format!("</{}>", &tag[1..]);
                i = lower[at..].find(&close).map(|p| at + p + close.len()).unwrap_or(html.len());
            }
            None => {
                out.push_str(&html[i..]);
                break;
            }
        }
    }
    out
}
