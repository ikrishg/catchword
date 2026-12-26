# Catchword

A small Markdown reader and editor for the Mac. A file opens as finished text, and the Markdown marks of a line show only while the cursor is in it.

A catchword is the word old printers set at the foot of a page to lead into the next one. Here, the foot of the window shows the next heading. Click it to go there.

## What it does

- Opens `.md` files by double click, drag, Open or Open Recent, and reopens the last ones at the next start.
- Shows headings, lists, tables, code, quotes and links as finished text. Table cells are edited in place.
- Ticks a checkbox in the file when you click it, in lists and in tables. Command-Return ticks the line the cursor is in.
- Saves by itself, about half a second after a change. Undo works across saves.
- Takes in changes that another program makes to an open file. If both of you changed different lines, it keeps both. If you changed the same lines, it stops saving and asks.
- Has an outline (Shift-Command-O), find and replace, word count (Shift-Command-C), text size, light and dark, and a plain Markdown view (Command-/).

It makes no network calls. Web links open in your browser. HTML in a file is shown, never run. Pictures show as their description for now.

## Build and install

Needs Rust and the Xcode command line tools.

```sh
scripts/install.sh   # builds, signs for this Mac only, installs to ~/Applications
cargo test --lib     # saving, merging, reading and watching files
scripts/icon.sh      # draws the icon again from examples/icon.rs
```

## How it is made

| Part | What is in it |
| --- | --- |
| `src/doc.rs` | Reading and saving a file |
| `src/merge.rs` | Three-way merge by line |
| `src/markdown.rs` | What each line looks like, and which characters are marks |
| `src/watch.rs` | Noticing changes on disk |
| `src/editor.rs` | The text view |
| `src/window.rs`, `src/app.rs` | Windows, saving, menus |
| `src/dev.rs` | Runs the real window from a script, for tests (`--features dev`) |

**The file is the truth.** The text view holds the file's own characters. Marks are hidden by giving them no glyph, so saving never rebuilds the Markdown and cannot change what you did not touch.

**Saving.** The new version is written next to the old one and the two are swapped in one step. The version that comes out is compared with the one that was expected. If another program got in between, the swap is undone. A version that loses a conflict is kept in File > Kept Versions. So is yours if a program working from an older copy writes over a change you just saved.

### Why the Mac's own text system

The brief asked for a choice between AppKit's text system, through `objc2`, and GPUI. The hard part was one editable document with hidden marks, a checkbox and a wide table.

AppKit did all of it in a 100-line test: hidden marks through null glyphs, and table cells as real text by placing each cell's lines side by side. Input methods, Hindi shaping, spelling, undo, selection, find and VoiceOver come with it, and the app is about 1 MB. With GPUI each of those would have to be built or checked by hand, so once AppKit passed, GPUI was not tried.

It uses TextKit 1, because that version lets an app hide glyphs and place lines itself.

## Licence

Copyright © 2027 Krish Gupta. [GPL-3.0-only](LICENSE). The crates it is built with are listed in [THIRD-PARTY.md](THIRD-PARTY.md).
