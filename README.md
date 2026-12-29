# Findstow

One search across everything you keep on your Windows PC with the Stow apps, which opens each result at the exact spot.

Type a few words and Findstow searches all of these at once:

| What | Where it comes from | Opens at |
|---|---|---|
| Highlights and notes | [Libstow](https://github.com/EdwardSerfontein/libstow) and [Sitestow](https://github.com/EdwardSerfontein/sitestow) | the highlight, in its app |
| Podcast and YouTube transcripts, episode titles and show notes | [Reelstow](https://github.com/EdwardSerfontein/reelstow) | the transcript, at the second it was said |
| Saved articles (the reading list) | Sitestow | the paragraph, in the reader |
| Markdown notes (`.md`) | your folders | the line, in VS Code (or Notepad++) when installed |
| Songs and videos: titles, artists, albums and lyrics | your folders (Reelstow's downloads, Music…) | the song; timed lyrics show when the line is sung |
| Scenes and story notes of the books you write | [Talestow](https://github.com/EdwardSerfontein/talestow) | the words, in Talestow |
| Copied websites | Sitestow | the page in your browser, scrolled to the words |
| Inside your books (Wikipedia, Wikibooks, docs…) | Libstow, using Kiwix | the page in Libstow, with the words found |

Results come grouped, with the matching words marked and the exact spot named: "at 12:34", "line 42", "paragraph 7". The pane on the right shows the result in context: the transcript lines around the moment, the lines around the match in a note, or the lyrics with the matching line marked.

## Using it

- **Type** to search. Every word must be there; the last word can be the start of a longer one (`transcri` finds *transcript*). Put words in `"quotes"` for an exact phrase.
- **Up and Down arrows** move through the results. **Enter** opens the selected result at its spot. **Ctrl+Enter** shows its file in File Explorer. **Esc** clears the search.
- **Chips** under the search box show one kind of result at a time, with all its matches.
- **Recent searches** show when the box is empty.

The Stow apps open at the right spot when Findstow sends them a `reelstow://`, `sitestow://`, `libstow://` or `talestow://` link. If the app is already open, it comes forward and shows that spot.

**Add to a project** puts the selected result in one of [Homestow](https://github.com/EdwardSerfontein/homestow)'s projects. Homestow and the other apps can start a search here with a `findstow://search?q=` link.

## Lyrics

Lyrics are read from the song file's own tags or from a `.lrc` file beside it, which most players use. Timed `.lrc` lyrics let Findstow say when a line is sung.

Findstow can also look up missing lyrics on [LRCLIB](https://lrclib.net), a free, open lyrics database. This is **off** until you turn it on, from the start page or in Settings. When it's on, Findstow sends each song's artist and title, one a second, and keeps the lyrics in its own index on this PC. Your song files aren't changed.

## Privacy

Everything stays on your PC. Findstow reads the Stow apps' data without changing it, and keeps its own index in `%LOCALAPPDATA%\Findstow`. Files kept only online in OneDrive are skipped, so searching never downloads them. The only time Findstow goes online is the LRCLIB lookup, and only if you turn it on.

## Install

Download `Findstow-windows-x64.zip` from the [latest release](https://github.com/EdwardSerfontein/findstow/releases/latest), unzip it anywhere and run `findstow.exe`.

To build it yourself, you need Flutter (3.50 or later), Rust and Visual Studio with the C++ desktop workload:

```powershell
flutter build windows --release
powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1
```

The script copies the app to `%LOCALAPPDATA%\Programs\Findstow` and adds Desktop and Start menu shortcuts.

For testing, `FINDSTOW_HOME`, `REELSTOW_HOME`, `SITESTOW_HOME`, `LIBSTOW_HOME` and `TALESTOW_HOME` point Findstow at other data folders. `cargo run --release --example find_check -- "some words"` (in `rust/`) indexes and searches from the command line.

## How it works

Flutter for the window, Rust for the engine, joined with flutter_rust_bridge.

- Reelstow's, Sitestow's and copied sites' text are searched with the SQLite full-text indexes those apps already keep, opened read-only.
- Highlights, notes and bookmarks are small tables, so they're read whole.
- Markdown files and songs go into Findstow's own SQLite full-text index. Folders are looked through again every 10 minutes, and only changed files are read.
- Books are searched by Findstow's own copy of `kiwix-serve`, the one Libstow installed. It starts the first time it's needed and stops with Findstow.

## Licence

GPL-3.0. See [LICENSE](LICENSE).
