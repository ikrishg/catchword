<div align="center">
  <img src="docs/assets/icon.png" width="112" height="112" alt="Catchword">
  <h1>Catchword</h1>
  <p><strong>A small Markdown editor for the Mac</strong></p>
  <p><a href="docs/features.md">Everything it does</a> &nbsp; <a href="CHANGELOG.md">Changes</a></p>
</div>

<p align="center"><img src="docs/assets/hero.webp" width="720" alt="Catchword with a travel note open: a heading, a list with ticked boxes and a timetable, all as finished text"></p>

A Markdown file opens as a finished page. The marks of a span show only while the caret or selection is on that span.

<p align="center"><img src="docs/assets/marks.webp" width="720" alt="The same note with the caret on Meridian, which now shows its italic marks while the bold time and the link stay drawn"></p>

Printers used to set the first word of the next page at the foot of this one. They called it a catchword. Here the foot of the window shows the next heading, and a click takes you there.

## Install

There is no download yet. The first signed release is on its way; until then, [build it](#build-it). It needs macOS 13 or later and runs on Apple silicon and Intel.

## What it does

- **Reads well.** Headings, lists, tables, callouts, footnotes, pictures and code in colour, in light and dark. Beyond GitHub's Markdown: definition lists, abbreviations, notes in the line, comments and callouts that fold, each with a switch in Settings.
- **Shows what it reads.** Help > Markdown Sample opens one page with every kind of Markdown it understands, offline, as a read only copy; Links, Footnotes, Emoji and Markdown View are in the Help menu, and a ? beside each kind in Settings leads to its section.
- **Edits in place.** Tick a box with a click. Change a table cell where it stands. Choose a new table's size from a grid, and drag a table's corner to add or take away rows and columns. Return, Tab and the arrows do what you expect in lists and tables.
- **Draws maths and diagrams.** LaTeX and Mermaid, natively, in the page.
- **Pictures follow their files.** Right-click a picture to rename its file, move it or put it in the Bin, and every link to it in the file follows, as one step to undo. Other files that show it are named first, and never changed. A GIF that moves plays, unless Reduce Motion is on.
- **Looks closely.** Double-click a picture or a diagram, or choose View > Look Closely, and it fills the window to zoom and move around in. The arrows go on to the next one; Copy, Save and Open in Preview are at the foot.
- **Saves by itself**, about half a second after a change. A new file has no name until you want one.
- **Shares the file.** If another program changes it, both sides are kept. If you both changed the same line, it asks.
- **Stays out of the way.** Each file has its own window. The outline and focus mode are in the menus until you want them. The word count stays at the foot.
- **Remembers your place.** A file opens where you left it, even if another program edited it, and Control-Command-[ and ] go back and forward after following links. Settings can turn the first off.
- **Shares** the file, a PDF of it or the selected text through the Mac's share menu: File > Share, or the button in the title bar.
- **Shows what changed.** View > Show Changes marks, word by word, what differs from the file as opened, the last Git commit, another file, a kept version, or the file as another program left it. Step from change to change and take any one back; the text itself is never touched until you do.
- **Knows where a link goes.** Point at a link to see its true address or the start of the section or file it leads to, with a warning when its words name another site; copy a heading's link; list the links that lead nowhere. Nothing is fetched.
- **Links notes by name.** `[[Note]]`, `[[Note#Heading]]` and `[[Note|words]]` open a note of the same folder (or the folder chosen with Open Folder), with a list of names and headings as you type; Find > Links to This File… lists the files that link here; renaming a note lists every link it would correct and changes nothing until you say so. Each file it would change keeps its earlier text in its versions. A switch in Settings turns it off, and a file with no folder has none to look in.
- **Opens from anywhere.** `catchword notes.md:20` from Terminal (Catchword > Install Command in Terminal…, only if you ask), `catchword://open?path=…` links that can show a file and never change one, and Services in Finder and other apps.
- **Shows in Finder.** Space on a Markdown file shows the finished page, and its icon shows the first lines.
- **Exports** PDF with bookmarks, HTML and PNG. Print and PDF have margins, a header and a foot you choose, and pages that end between lines, rows and blocks. With [Pandoc](https://pandoc.org) installed, Word, EPUB, LaTeX and more.
- **Speaks and listens.** VoiceOver, input methods, and text that runs from right to left.
- **Set for reading.** Settings > Page sets the width of the text, the space between lines, any font on your Mac for reading text, straight edges and hyphens; a pinch changes the text size of one window; Increase Contrast is followed.
- **Two looks.** Rose Pine Dawn in light appearance, Ayu Dark in dark, following the Mac or the Appearance menu.

It makes no network calls, with two exceptions: a Markdown file you ask it to open from an address, and pictures and video from the web, in a file where you allow them. It can run an upload command for a picture, but only one you name in Settings, after asking; none is set at first. HTML in a file is never run: common tags such as `<details>`, centred blocks and local video are drawn natively, and an embedded page is a link to it.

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
| Open from Address | <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>L</kbd> |
| Search in Folder | <kbd>⇧</kbd> <kbd>⌘</kbd> <kbd>F</kbd> |
| Go to a heading | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>J</kbd> |
| Fold, unfold | <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Fold all, unfold all | <kbd>⇧</kbd> <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Outline | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>1</kbd> |
| Back, Forward after a link | <kbd>⌃</kbd> <kbd>⌘</kbd> <kbd>[</kbd> <kbd>]</kbd> |
| Focus | <kbd>F8</kbd> |
| Reading Mode | <kbd>⌘</kbd> <kbd>R</kbd> |
| Move while reading | <kbd>Space</kbd>, <kbd>⇧</kbd> <kbd>Space</kbd>, the arrows, <kbd>J</kbd> and <kbd>K</kbd> |
| Present | <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>P</kbd> |
| Look Closely at a picture or diagram | <kbd>⌥</kbd> <kbd>⌘</kbd> <kbd>Y</kbd> |

The rest are in the menus.

## How it works

**The file is the truth.** The text view holds the file's own characters. Marks are hidden by giving them no glyph, so saving never rebuilds the Markdown and cannot change what you did not touch.

**Saving cannot lose the other side.** The new version is written beside the old one and the two are swapped in one step. What comes out is compared with what was expected, and if another program got in between, the swap is undone. A version that loses is kept in File > Kept Versions.

**It is native.** Rust and AppKit, on the Mac's own text system, with no web view. That brings spelling, input methods and VoiceOver along. Only the part of a long file near the screen is laid out, so a 10 MB file opens in about half a second and a key takes about 20 ms, wherever you are in it.

| Part | What is in it |
| --- | --- |
| `src/doc.rs`, `merge.rs`, `watch.rs` | Saving, merging by line, noticing changes on disk |
| `src/markdown.rs`, `edit.rs` | What each line looks like, and what commands do to it |
| `src/book.rs`, `text.rs`, `long.rs` | Long files: the text in pieces, where it can be cut, and the part that is in the view |
| `src/editor.rs`, `undo.rs` | The text view, and undo that survives changes from outside |
| `src/draw.rs`, `diagram.rs` | Maths and diagrams |
| `src/window.rs`, `app.rs` | Windows, menus |
| `src/zoom.rs`, `pictures.rs` | Looking closely at a picture; where pictures are and their pixels |
| `src/picfiles.rs`, `named.rs`, `upload.rs` | Renaming, moving, binning and uploading a picture's file, and the links that follow it |
| `src/export.rs`, `pdf.rs`, `pandoc.rs` | Export and import |
| `src/finder.rs`, `glance.rs` | Quick Look in Finder: the preview and the icon |
| `packaging/Markdown Sample.md`, `src/help.rs` | The page Help opens, and the tests that it shows every kind |
| `src/dev.rs` | Runs the real window from a script, for tests |

## Build it

You need [Rust](https://rustup.rs) and the Xcode command line tools.

```sh
git clone https://github.com/ikrishg/catchword && cd catchword
scripts/install.sh   # builds, and puts the app in ~/Applications
cargo test
```

[Contributing](CONTRIBUTING.md) says more. [Security](SECURITY.md) says how to report a hole.

## Licence

[GPL-3.0-only](LICENSE) © 2026 [Krish Gupta](https://github.com/ikrishg). What it is built with is in [THIRD-PARTY.md](THIRD-PARTY.md). Maths is laid out by [RaTeX](https://crates.io/crates/ratex-layout) and diagrams by [naiad](https://crates.io/crates/naiad).
