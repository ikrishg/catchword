# Catchword and Typora, feature by feature

Checked against [Typora's own documentation](https://support.typora.io) on 26 December 2026, when Typora was at 1.14.

- **has it**: does the same job
- **differs**: does the job in another way, or part of it; the note says how
- **not yet**: missing

| Area | Typora | Catchword | Note |
| --- | --- | --- | --- |
| **Reading and writing** | | | |
| | Live preview, marks show at the cursor | has it | Marks show for the whole line the cursor is in |
| | Plain Markdown view | has it | |
| | Headings, `#` and underlined | has it | |
| | Paragraphs and line breaks | has it | |
| | Quotes, nested | has it | |
| | Bullet and numbered lists, nested | has it | Return counts on; items further down are not numbered again |
| | Task lists, ticked by a click | has it | Also in a table cell that holds nothing else |
| | Code blocks | has it | |
| | Code blocks: colours by language | differs | About 30 languages; comments, strings and the language's own words |
| | Code blocks: line numbers | not yet | |
| | Code blocks: copy the contents | has it | Edit > Copy As > Code Block |
| | Tables, with alignment | has it | |
| | Table: add, delete and move rows and columns | has it | Return adds a row, and so does Tab in the last cell |
| | Table: choose its size when it is made | differs | A new one is three by three |
| | Table: set the alignment | has it | |
| | Table: drag to change its size | differs | Rows and columns are added one at a time |
| | Footnotes | differs | A click goes to the text of the note; no preview |
| | Horizontal rules | has it | |
| | YAML front matter | has it | TOML as well |
| | `[toc]` | differs | Leaves out a title that stands alone at the top |
| | Callouts (GitHub alerts) | has it | |
| | Links, reference links, bare addresses | has it | |
| | Links to headings and other Markdown files | has it | A link to a missing file offers to make it |
| | Links to other local files | not yet | Only web, mail and Markdown links open |
| | Emphasis, strong, code, strikethrough | has it | |
| | Highlight, superscript, subscript | has it | Each can be turned off; `x^2^` and `H~2~O` start off |
| | Underline, `<kbd>` and other inline HTML | has it | `u` `kbd` `mark` `sub` `sup` `b` `i` `s` `a` `br` `img`; others show as source |
| | HTML blocks, video and embeds | differs | Shown as source, never run |
| | Emoji names, with completion | has it | |
| **Editing** | | | |
| | Undo and redo | has it | Also after another program changed the file |
| | Auto pair | has it | |
| | Smart punctuation | has it | Off until turned on; changes what is in the file |
| | Shortcuts for headings, lists, quotes, code and styles | has it | Mostly the same keys. Text size keeps the Mac's own, so raising a heading is Control-Command-= |
| | Select or delete a word, line or styled words | has it | |
| | Move, copy or delete a line | has it | Control-Command with the arrows moves, Shift-Command-D copies, Shift-Command-Delete deletes. Moving and deleting work on table rows too |
| | Indent and outdent lists | has it | |
| | Paste rich text as Markdown | has it | |
| | Copy as Markdown, HTML, plain and rich text | has it | |
| | Text snippets | not yet | |
| | Spelling | has it | The Mac's own |
| | Find and replace | has it | The Mac's own find bar |
| | Find with regular expressions | not yet | |
| **Pictures** | | | |
| | Local pictures | has it | GIFs show their first frame |
| | Pictures from the web | differs | Only after you allow it for that file |
| | `<img>` with a size | has it | Width, height and `zoom`; also from the picture's menu |
| | `typora-root-url`, `typora-copy-images-to` | has it | |
| | Drop or paste a picture, choose where it goes | has it | |
| | Rename, move or delete a picture's file | not yet | |
| | Upload pictures | not yet | Not planned: Catchword uses no services |
| **Maths and diagrams** | | | |
| | LaTeX maths, inline and in blocks | differs | `$…$`, `$$…$$` and ```` ```math ````, laid out by RaTeX with KaTeX's fonts and drawn natively. What KaTeX knows works, and chemistry with `\ce`; packages such as `physics`, automatic numbering across the file and `\label` with `\ref` do not. Inline maths shows its source while the cursor is in the line, without a preview |
| | Mermaid diagrams | differs | Drawn natively by naiad, a port of Mermaid 13, in the colours of your theme. Links in a diagram do nothing, and a Mermaid `theme` set in the diagram may look different |
| | `sequence` and `flow` diagrams | differs | `sequence` is drawn as a Mermaid diagram; `flow` stays as code |
| **Files** | | | |
| | Autosave | has it | Always on |
| | Versions and recovery | differs | A copy is kept whenever something could be lost |
| | Changes made by another program | has it | Both sides are merged or kept |
| | New, Save As, Duplicate, Rename, Move | has it | |
| | Open recent, reopen a closed file | has it | |
| | Tabs | has it | The Mac's own window tabs |
| | Files come back at the next start | has it | In the same tabs |
| | Folder sidebar with tree and list | differs | A tree only, without the same folders as the search; it stays hidden until asked for |
| | Search in a folder | has it | A capital letter makes case count. Markdown and text files as they are on disk, up to 20 MB each; hidden folders, linked ones and those that programs fill, such as `node_modules` and `build`, are left out |
| | Open quickly | has it | Shift-Command-O |
| | Several encodings | differs | UTF-8 only; other files open read-only |
| **Views** | | | |
| | Outline | has it | In the sidebar, or as a menu |
| | Focus mode, typewriter mode | has it | F8, F9; on most keyboards with fn |
| | Full screen | has it | |
| | Zoom | has it | As text size |
| | Always on top | has it | View, Keep on Top |
| | Word count | has it | On request |
| | Characters, lines, reading time, selection | has it | |
| | Light and dark | has it | |
| | Themes in CSS | differs | [Themes](themes.md) are short text files with fonts, sizes and colours. CSS needs a web view, and there is none |
| **Out and in** | | | |
| | Print | has it | |
| | Choose margins, header and footer for a PDF | not yet | It takes the paper from Page Setup |
| | PDF, with bookmarks | has it | Links work as well |
| | HTML, styled and plain | has it | A styled page carries its pictures; scripts in the text are not run |
| | Picture of the page | has it | PNG |
| | Word, EPUB, LaTeX and others through Pandoc | has it | If Pandoc is installed. Also OpenDocument, RTF, reStructuredText, MediaWiki, Textile and OPML |
| | Import through Pandoc | has it | |
| **The rest** | | | |
| | VoiceOver | has it | It reads the finished text, says headings and ticks, and leaves the marks out |
| | Input methods | has it | |
| | Right-to-left text | has it | Each line goes the way of its first letter, and a table as a whole |
| | Very large files | differs | 1 MB is quick; in 5 MB and more, typing lags; over 32 MB it does not open |
| | Other languages in menus | not yet | English only |
| | Windows and Linux | not yet | Mac only |
