<div align="center">
  <img src="docs/assets/icon.png" width="112" height="112" alt="Catchword">
  <h1>Catchword</h1>
  <p><strong>A small Markdown editor for the Mac</strong></p>
  <p><a href="https://ikrishg.github.io/catchword/">Website</a> &nbsp; <a href="https://github.com/ikrishg/catchword/releases/latest">Download</a> &nbsp; <a href="docs/typora.md">Compared with Typora</a> &nbsp; <a href="CHANGELOG.md">Changes</a></p>
</div>

<p align="center"><img src="docs/assets/hero.webp" width="720" alt="Catchword with a travel note open: a heading, a list with ticked boxes and a timetable, all as finished text"></p>

A Markdown file opens as a finished page. The marks show only in the line you are writing.

<p align="center"><img src="docs/assets/marks.webp" width="720" alt="The same note with the cursor in the first paragraph, which now shows its Markdown"></p>

Printers used to set the first word of the next page at the foot of this one. They called it a catchword. Here the foot of the window shows the next heading, and a click takes you there.

## Install

```sh
brew install --cask ikrishg/tap/catchword
```

Or take the disk image from the [latest release](https://github.com/ikrishg/catchword/releases/latest). It needs macOS 13 or later and runs on Apple silicon and Intel.

## What it does

- **Reads well.** Headings, lists, tables, callouts, footnotes, pictures and code in colour, in light and dark.
- **Edits in place.** Tick a box with a click. Change a table cell where it stands. Return, Tab and the arrows do what you expect in lists and tables.
- **Draws maths and diagrams.** LaTeX and Mermaid, natively, in the page.
- **Saves by itself**, about half a second after a change. A new file has no name until you want one.
- **Shares the file.** If another program changes it, both sides are kept. If you both changed the same line, it asks.
- **Stays out of the way.** The sidebar, outline, folder search, focus and typewriter modes are in the menus until you want them.
- **Exports** PDF with bookmarks, HTML and PNG. With [Pandoc](https://pandoc.org) installed, Word, EPUB, LaTeX and more.
- **Speaks and listens.** VoiceOver, input methods, and text that runs from right to left.
- **Looks as you like.** [Themes](docs/themes.md) are short text files.

It makes no network calls, with one exception: pictures from the web, in a file where you allow them. HTML in a file is never run.

<p align="center"><img src="docs/assets/dark.webp" width="720" alt="A note on sound in dark mode, with formulas, a flow chart and a block of Python"></p>

## Shortcuts

| | |
| --- | --- |
| Tick the line | <kbd>⌘</kbd> <kbd>↩</kbd> |
| Heading 1 to 6, paragraph | <kbd>⌘</kbd> <kbd>1</kbd> to <kbd>6</kbd>, <kbd>⌘</kbd> <kbd>0</kbd> |
| Link | <kbd>⌘</kbd> <kbd>K</kbd> |
| Table | <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>T</kbd> |
| Move a line or a table row | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>↑</kbd> <kbd>↓</kbd> |
| Plain Markdown | <kbd>⌘</kbd> <kbd>/</kbd> |
| Open quickly | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>O</kbd> |
| Go to a heading | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>J</kbd> |
| Outline, files | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>1</kbd>, <kbd>2</kbd> |
| Search the folder | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>F</kbd> |
| Focus, typewriter | <kbd>F8</kbd>, <kbd>F9</kbd> |

The rest are in the menus.

## How it works

**The file is the truth.** The text view holds the file's own characters. Marks are hidden by giving them no glyph, so saving never rebuilds the Markdown and cannot change what you did not touch.

**Saving cannot lose the other side.** The new version is written beside the old one and the two are swapped in one step. What comes out is compared with what was expected, and if another program got in between, the swap is undone. A version that loses is kept in File > Kept Versions.

**It is native.** Rust and AppKit, on the Mac's own text system, with no web view. That brings spelling, input methods and VoiceOver along. A 1 MB file opens in about 0.2 seconds, and a key takes about 25 ms in it. Files of 5 MB and more work, but typing in them lags.

| Part | What is in it |
| --- | --- |
| `src/doc.rs`, `merge.rs`, `watch.rs` | Saving, merging by line, noticing changes on disk |
| `src/markdown.rs`, `edit.rs` | What each line looks like, and what commands do to it |
| `src/editor.rs`, `undo.rs` | The text view, and undo that survives changes from outside |
| `src/draw.rs`, `diagram.rs` | Maths and diagrams |
| `src/window.rs`, `side.rs`, `app.rs` | Windows, sidebar, menus |
| `src/export.rs`, `pdf.rs`, `pandoc.rs` | Export and import |
| `src/dev.rs` | Runs the real window from a script, for tests |

## Build it

You need [Rust](https://rustup.rs) and the Xcode command line tools.

```sh
git clone https://github.com/ikrishg/catchword && cd catchword
scripts/install.sh   # builds, and puts the app in ~/Applications
cargo test --lib
```

[Contributing](CONTRIBUTING.md) says more. [Security](SECURITY.md) says how to report a hole.

## Licence

[GPL-3.0-only](LICENSE) © 2027 [Krish Gupta](https://github.com/ikrishg). What it is built with is in [THIRD-PARTY.md](THIRD-PARTY.md). Maths is laid out by [RaTeX](https://crates.io/crates/ratex-layout) and diagrams by [naiad](https://crates.io/crates/naiad).
