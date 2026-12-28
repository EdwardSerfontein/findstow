//! Index the folders once, then search: `cargo run --release --example find_check -- <words>…`
//! (each argument is one search). Set FINDSTOW_HOME to keep the index out of the real one.
use rust_lib_findstow::api::app;
use rust_lib_findstow::engine::files;

fn main() {
    let t = std::time::Instant::now();
    let r = files::scan_all();
    println!("scan: {r:?} in {:?}", t.elapsed());
    for s in app::sources() {
        println!("source {:?}: {} ({})", s.source, s.available, s.detail);
    }
    for input in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        let mut groups = app::search(input.clone(), None, 4);
        let b = app::search_books(input.clone(), 3);
        if b.total > 0 || !b.note.is_empty() {
            groups.push(b);
        }
        println!("\n== {input} ({:?})", t.elapsed());
        for g in &groups {
            println!("  [{:?}] {} total {}", g.source, g.total, g.note);
            for h in &g.hits {
                let show = |s: &str| s.replace('\u{E000}', "[").replace('\u{E001}', "]");
                println!("    {} | {} | {} | {}\n      {}", h.kind, show(&h.title), show(&h.subtitle), h.place, show(&h.snippet));
            }
            if let Some(h) = g.hits.first() {
                match app::preview(h.target.clone(), input.clone()) {
                    Ok(p) => {
                        println!("    preview: {} — {} ({} lines) actions: {:?}", p.title.replace(['\u{E000}', '\u{E001}'], ""), p.subtitle, p.lines.len(), p.actions.iter().map(|a| a.label.clone()).collect::<Vec<_>>());
                        for l in p.lines.iter().filter(|l| l.focus).take(1) {
                            println!("      focus {}: {}", l.label, l.text.replace('\u{E000}', "[").replace('\u{E001}', "]"));
                        }
                    }
                    Err(e) => println!("    preview error: {e:#}"),
                }
            }
        }
    }
}
