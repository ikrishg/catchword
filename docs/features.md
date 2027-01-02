# What Catchword does

- **yes**: it works
- **partly**: the note says how
- **not yet**: missing

| Area | Feature | | Note |
| --- | --- | --- | --- |
| **Reading and writing** |  |  |  |
|  | Live preview, marks show at the cursor | yes | Marks of a span show only while the caret or selection is on that span |
|  | Plain Markdown view | yes |  |
|  | Headings, `#` and underlined | yes |  |
|  | Paragraphs and line breaks | yes |  |
|  | Quotes, nested | yes |  |
|  | Bullet and numbered lists, nested | yes | Adding, removing or moving an item puts the numbers below it in order, in the same undo step, in nested lists and quotes too. A list keeps its start, and one written 1. 1. 1. stays so |
|  | Task lists, ticked by a click | yes | Also in a table cell that holds nothing else. In reading mode, ticking is a setting |
|  | Code blocks | yes |  |
|  | Code blocks: colours by language | yes | 70 languages under 517 names, including the names GitHub accepts after the backticks; comments, strings and the language's own words |
|  | Code blocks: line numbers | yes | Settings > Code; drawn beside the lines only, never part of the text or what is copied. A wrapped line keeps its number on the first row, and each continuation is marked so it does not look like a missing number |
|  | Code blocks: copy the contents | yes | Edit > Copy As > Code Block |
|  | Code blocks: a copy button on the block under the pointer | yes | Copies the block, without the fences or the line numbers. When a long line wraps or scrolls, the button stays clear of the letters |
|  | Code blocks: long lines scroll instead of wrapping | yes | Settings > Code; wrap by default, or scroll sideways in the block. The page itself never scrolls sideways |
|  | Tables, with alignment | yes |  |
|  | Table: add, delete and move rows and columns | yes | Return adds a row, and so does Tab in the last cell |
|  | Table: choose its size when it is made | yes | From a grid, by pointer or arrow keys |
|  | Table: set the alignment | yes |  |
|  | Table: drag to change its size | yes | A handle at the far corner adds or takes away rows and columns |
|  | Table: wide ones scroll sideways in their own frame | yes | The page itself never scrolls sideways |
|  | Table: sort the rows by a column | yes | A click on a heading sorts what you see, and a second click turns the order around; typing in that heading keeps the order shown; a click on a word in a sorted table puts the caret in that cell; the file stays as it is until Table > Sort Rows by Column writes the new order, as one undo step |
|  | Table: heading row stays in view while a long table scrolls | yes | The heading stays at the top of the view, and follows a wide table's sideways scroll; a body row under it shows whole or not at all, and is never cut through |
|  | Table: copy as CSV | yes | Edit > Copy As > Table as CSV; a view sort is copied in the order shown |
|  | Footnotes | yes | A click goes to the text of the note; pointing at a reference, or the cursor on it, shows the note's words beside the line |
|  | Horizontal rules | yes |  |
|  | YAML front matter | yes | TOML as well |
|  | `[toc]` | yes | A Contents line; a click opens the heading popover. Leaves out a title that stands alone at the top |
|  | Callouts (GitHub alerts) | yes |  |
|  | Callouts that fold | yes | `> [!NOTE]-` starts shut and `> [!NOTE]+` starts open, with the sign alone after the bracket. In the window the callout folds like a heading and a `-` one is shut when the file is first shown; in HTML export it is a `<details>` that opens on a click; in PDF it is printed open, since paper cannot be opened. A title after the sign is not read. GitHub shows it as an ordinary quote. Settings > Not on GitHub |
|  | Definition lists | yes | A term on a line and `: its meaning` under it, more than one if you like: the term is bold and the meaning set in, and HTML export writes `<dl>`. GitHub shows it as plain text. Settings > Not on GitHub |
|  | Abbreviations | yes | `*[HTML]: Hyper Text Markup Language` anywhere in the file; each whole word `HTML` elsewhere gets a dotted line, and resting the pointer on it says what it stands for (`<abbr>` in HTML export). The defining line is dimmed in the window and left out of PDF and HTML. In a very long file, opened in parts, a definition reaches only the part it is in. GitHub shows it as plain text. Settings > Not on GitHub |
|  | Notes in the line | yes | `^[a note written where it is meant]`, on one line, with its brackets balanced. In the window and in PDF it stays in place, smaller and quiet, with its marks; HTML export turns it into a numbered footnote at the foot of the page. GitHub shows it as plain text. Settings > Not on GitHub |
|  | Comments | yes | `%% on one line %%`, or `%%` alone on a line to `%%` alone on another. Dimmed in the window; left out of PDF, HTML and the word count. A `%%` with no partner is plain text, and nothing in code is a comment. `<!-- … -->` is not this: it is still a note for the speaker when presenting, and stays in HTML as the browser's own comment. GitHub shows `%%` as plain text. Settings > Not on GitHub |
|  | Links, reference links, bare addresses | yes |  |
|  | Links to headings and other Markdown files | yes | A link to a missing file offers to make it |
|  | Links to other local files | yes | Relative to the file, from `/`, from `~/` or as `file://` addresses. A PDF, a picture or any other file opens in the app the Mac has for it, and a folder opens in Finder. Links and aliases are judged by where they lead. Apps and anything in them, packages, scripts, web pages (`.html`) and SVG drawings, which run scripts in the browser, installers, files marked as programs and any kind of file Catchword does not know ask first and say what they are; Cancel is the default. A link to a file that isn't there says so. Other kinds of address, such as `javascript:`, are never followed |
|  | See where a link goes | yes | Point at a link and a box beside it says where it leads: a web address as it is written, a place in this file or in another Markdown file by its heading and first words, another file by its name and place, a file that is not there as not there yet. When a link's words name a site (`apple.com`) but it leads to another, the box says so, in the warning colour. Nothing is fetched from the web: only files on this Mac are read, and a long file shows only a heading's name |
|  | Copy Link to a heading | yes | Edit > Copy As > Link to Heading, or right-click a heading, copies `#` and its name in the form a link to it is written, such as `#second-part` (the same name the outline and HTML export use; a repeated heading is `#name-1`). It is the short form, good inside the file; a link from another file is that with the file's name before it |
|  | List broken links | yes | Find > Broken Links… lists the links in this file that lead nowhere, each with its line and why: a heading or footnote that is not there, a file that is not there, a Markdown file with no such heading, or an address that is refused. Choosing one goes to it. Web addresses are never looked at, so a web link that has gone stale is not in the list, and neither are pictures or `#eq-` names |
|  | Emphasis, strong, code, strikethrough | yes |  |
|  | Highlight, superscript, subscript | yes | Each can be turned off; `x^2^` and `H~2~O` start off. In Settings, what GitHub shows as plain text is set apart under Not on GitHub |
|  | Underline, `<kbd>` and other inline HTML | yes | `u` `kbd` `mark` `sub` `sup` `b` `i` `s` `a` `br` `img`; others show as source |
|  | HTML blocks, video and embeds | partly | Shown as source, never run |
|  | Emoji names, with completion | yes |  |
| **Editing** |  |  |  |
|  | Undo and redo | yes | Back to when the file was opened, however many steps; also after another program changed the file |
|  | Auto pair | yes |  |
|  | Smart punctuation | yes | Off until turned on; changes what is in the file |
|  | Shortcuts for headings, lists, quotes, code and styles | yes | Mostly the same keys. Text size keeps the Mac's own, so raising a heading is Control-Command-= |
|  | Select or delete a word, line or styled words | yes |  |
|  | Move, copy or delete a line | yes | Control-Command with the arrows moves, Shift-Command-D copies, Shift-Command-Delete deletes. Moving and deleting work on table rows too |
|  | Indent and outdent lists | yes |  |
|  | Paste rich text as Markdown | yes |  |
|  | Copy as Markdown, HTML, plain and rich text | yes |  |
|  | Text snippets | yes | Type a snippet's word, then Edit > Snippets > Expand Snippet (Control-Option-Command-S); one undo step. Kept in a plain text file, `Snippets.txt` in Catchword's folder in Application Support, opened by Edit Snippets…, so it can be edited anywhere or be a link into a synced folder. A snippet can hold the date and time, the clipboard and where the cursor goes. Never expanded by itself |
|  | Spelling | yes | The Mac's own |
|  | Find and replace | yes | A small overlay in the top right, with Replace and Replace All. Case, Whole Words and Regex are switches |
|  | Find with regular expressions | yes | In the Find overlay and in Search in Folder: Case, Whole Words and Regex are switches, `$1` and `${name}` put groups in the replacement, and Replace All is one undo step. A pattern that is not valid is told in words; no pattern can freeze the app. Find > Find with Pattern… still finds in the open file |
| **Pictures** |  |  |  |
|  | Local pictures | yes | GIFs show their first frame. Any size of file: a large picture is read at screen size, so it does not fill the memory |
|  | Pictures from the web | partly | Only `https:` addresses, and only after you allow it for that file; a plain `http:` address is never fetched and says so. Any size of file: it is downloaded to a file and read at screen size |
|  | `<img>` with a size | yes | Width, height and `zoom`; also from the picture's menu |
|  | A folder for pictures, set in the front matter | yes |  |
|  | Drop or paste a picture, choose where it goes | yes |  |
|  | Look closely at a picture | yes | Double-click a picture (or a click while reading), right-click > Look Closely, or View > Look Closely (Option-Command-Y, on the picture the caret is on, or else the first in view) fills the window with it, in its own pixels up to 6000 on the longest side. Pinch zooms; the wheel of a mouse zooms; on a trackpad a scroll moves the picture, and with Command, Option or Control held it zooms; `+`, `-`, `0` (fit) and `1` (actual size) zoom by key; a drag moves it, and a double-click goes to the actual size and back. The arrows go to the next and the previous picture or diagram of the file, Escape, Space or Done goes back. Copy, Save… and Open in Preview are at the foot (Command-C and Command-S too); Preview opens the picture's own file. A small picture starts no larger than eight times its size, and pixels stay square when zoomed far in. In a file opened in parts, the arrows go through the part in view |
|  | Rename, move or delete a picture's file | not yet |  |
|  | Upload pictures | not yet | Not planned: Catchword uses no services |
| **Maths and diagrams** |  |  |  |
|  | LaTeX maths, inline and in blocks | partly | `$…$`, `$$…$$` and ```` ```math ````, laid out by RaTeX with KaTeX's fonts and drawn natively. What KaTeX knows works, and chemistry with `\ce`, and the common commands of the `physics` package (`\abs`, `\norm`, `\dv`, `\pdv`, `\expval`, `\comm`, `\vb`, `\grad` and more). A block with `\label{name}` is numbered, and `$\eqref{name}$` or `$\ref{name}$` shows its number, or a red (??) for a name no block has; Settings > Maths numbers every block. The numbers count by block down the file, are the same on screen, in PDF and in HTML (where a reference links to its formula), and are never written into the file. Command-click on a reference goes to its formula in the window (a plain click while reading does too), and in a PDF a reference is a link to it, as in HTML; in a long file opened in parts only formulas in the part in view are reached. Other packages do not work. Maths shows its source while the cursor is in it, with the finished formula, or what is wrong with it, in a box beside the line and never over it |
|  | Mermaid diagrams | partly | Drawn natively by naiad, a port of Mermaid 13, in the colours of your theme, or in Mermaid's `default`, `neutral`, `dark`, `forest` or `base` theme when the diagram sets one in an `init` directive or its front matter. Command-click a link in a diagram to follow it, by the same rules as links in text: web and mail links open, `#heading` goes there, another Markdown file opens here, and other local files open in their own app, programs and scripts only after asking. Right-click a diagram to save it as SVG or PNG, in the light look (the PNG at twice its size, on the light paper). Double-click it, or right-click > Look Closely, to fill the window with it, drawn sharp at any size; it is the same view as for pictures, with Copy (as PNG), Save as SVG or PNG and Open in Preview. Links in exported diagrams do nothing |
|  | `sequence` and `flow` diagrams | yes | Both are drawn as Mermaid diagrams. `flow` takes flowchart.js's words: its kinds of node, `yes`/`no` and `path1`… branches, and `:>` links; directions such as `(right)` are left to the layout |
| **Files** |  |  |  |
|  | Autosave | yes | Always on |
|  | Versions and recovery | partly | A copy is kept whenever something could be lost |
|  | Changes made by another program | yes | Both sides are merged or kept |
|  | See what changed | yes | View > Show Changes compares the page with the file as it was opened in this window, the last Git commit, another file, a kept version, or the file as it was before another program last changed it. New words are tinted, and words taken away are drawn struck through, in the second ink, where they were; it is word by word, inside the lines that differ, and a line moved is one change taken away and one added. Only the look changes: the text, its steps and what is copied, saved, printed or exported stay as they were, and Hide Changes puts the look back. The comparison is found again after each edit; in a file over about 60,000 characters it waits for a quarter of a second without typing, and the marks are not drawn until it has. Words taken away are not drawn in table cells, code blocks or lines with a picture, formula or diagram, which show only the tint of the new words (so a deletion there has no mark, though Next Change still goes to it and says what was taken away); where words were taken away at the very start of a line, a small minus in the margin marks the place. The Markdown source view shows only the tint. What is compared with is held in memory, so it is gone when the window is closed |
|  | Go from change to change, take one back | yes | View > Next Change and Previous Change (Option-Command-Down and Up) select the next or the previous change and say what was there (they go round at the ends). Take Back Change puts the earlier words back where the selection or caret is in a change, as one step that Undo takes back; marks never add steps of their own. Before Another Program’s Change keeps only the last such change in this window; File… and Kept Version… ask for a file, which must read as text |
|  | Compare with the last Git commit | yes | View > Show Changes > Last Git Commit compares with the committed file (`HEAD`, not the index), found with the Mac's own Git. It asks the Mac's developer tools first, so the offer to install them never opens, and it uses no network. A file that is not in a Git folder, is not committed, or is not UTF-8 in the commit, is said so and nothing is shown. A commit with Windows line endings against a file with the other kind does not make every line a change |
|  | New, Save As, Duplicate, Rename, Move | yes |  |
|  | Open recent, reopen a closed file | yes |  |
|  | Tabs | not yet | Each file opens in its own window. File > Close All closes every window |
|  | Files come back at the next start | yes | Each in its own window |
|  | Folder sidebar with tree and list | not yet | Files open from File > Open, Open Quickly, or a folder chosen with Open Folder |
|  | Search in a folder | yes | Find > Search in Folder (Shift-Command-F); matching files and lines, without a sidebar. Case, Whole Words and Regex are switches; a pattern that is not valid is told in words |
|  | Open quickly | yes | Shift-Command-O; Catchword's type and colours |
|  | Open from an address | yes | File > Open from Address… (Option-Command-L). Asks first, and says from where. Only `https:` addresses are fetched; `http:` is refused. A GitHub page becomes the raw file. It opens for reading, and after a restart it comes back for reading, not as an unnamed draft; Save As keeps a copy. The file on the web is not changed |
|  | Open from Terminal | yes | Catchword > Install Command in Terminal… links `catchword` into `~/.local/bin`, only when you choose it, with no password; the same item takes it away. `catchword notes.md` opens a file (one that is not there is made, empty); `notes.md:20` opens it at line 20; several names open a window each; `catchword .` chooses that folder for Open Quickly and Search in Folder, as File > Open Folder does; text piped in opens as a new file with no name. It never replaces a file of yours at that place |
|  | Links: `catchword://open?path=…&line=20` | yes | Shows a Markdown or text file that is there, at the line if given. A link can only open: it never makes, changes or removes a file, and it refuses folders, programs and other kinds of file |
|  | Services | yes | Open in Catchword (for Markdown and text files in Finder and other apps) and New Catchword File with Selection (for text in any app) |
|  | One click to make Catchword the app for Markdown files | not yet | Finder's Get Info > Open with does it for now |
|  | Quick Look in Finder | yes | Space on a Markdown file shows the finished page, as in Reading Mode: tables, code in colour, maths, diagrams and local pictures, in light or dark as the Mac is. The file's icon shows its first lines on a light page. Both are drawn by Catchword itself, with no web view, in two extensions inside the app that have no network access; pictures from the web are never fetched there. Settings are not read, so the look is the one Catchword starts with. A file over 512 KB shows its first 512 KB and says the rest is not shown |
|  | Several encodings | yes | UTF-8, UTF-16, Windows-1252, Shift JIS, GB18030, Big5 and EUC-KR, found by themselves and saved in their own bytes; File > Reopen with Encoding when the guess is wrong. A letter the encoding can't hold stops the save and is named. Files no encoding reads exactly open read only |
| **Views** |  |  |  |
|  | Outline | yes | A heading popover from the outline button, View > Outline, Go to Heading, or a click on Contents |
|  | Fold headings, lists and code | yes | A mark appears beside a heading, a list item with lines under it, or a code block when the pointer is near; a click closes it to its first line, and the dots after it or the mark open it again. View > Folding has Fold and Unfold for what holds the cursor (Option-Command-Left and Right), Fold All and Unfold All for the headings (Shift-Option-Command-Left and Right), and Fold to Level. A heading closes up to the next heading as high as it; a code block keeps its first line. Find, Search in Folder, Go to Heading, going to a line and Undo open the fold that hides what they reach; the arrow keys step over a closed one. A change that would reach into hidden lines, such as Delete at the end of a closed heading or a selection that ends inside a fold, opens the fold first, so nothing hidden changes unseen; cutting a closed section from the start of its heading cuts all of it. VoiceOver says what was folded or opened. Folding never changes the file: what is folded is still saved, copied, printed and exported in full, and folds are not kept after the window closes. In a file over 512 KB, folds cost a little: with every heading closed, a key takes about a quarter longer and scrolling is slower; past a closed section of more than about 128 KB the page may not scroll on smoothly, and Go to Heading or the scroller reaches what follows |
|  | Focus mode | yes | F8; on most keyboards with fn |
|  | Read only | yes | View > Read Only keeps a writable file from being changed; the foot says Read only. A right-click offers Copy, and not Cut, Paste or other edits |
|  | Reading mode | yes | View > Reading Mode (Command-R): no cursor, marks never show, and Space, Shift-Space, the arrows, J and K move through the page. A click does not move the insertion point, and a click on a table heading does not sort the view, so leaving keeps marks hidden unless the caret or selection is already on that span. A right-click offers Copy, and not Cut, Paste or other edits. Edit > Cut and Edit > Paste are unavailable; Edit > Copy still copies the selection. Settings > Reading can open files this way, allow ticking a box, and show how far you are and the minutes left |
|  | Opens where you left it | yes | A file opens with the top of the view at the place you left it, found again by its words, so it still works after another program has edited the file; if the words are gone it opens at the top. Kept on this Mac only (never in the file), for the last 200 files. Something that takes the file elsewhere as it opens, such as a link to a heading or `catchword notes.md:20`, wins. Settings > Opening turns it off |
|  | Back and Forward across links | yes | View > Back (Control-Command-[) and Forward (Control-Command-]) return to where a link was followed from, as in a browser, and across files: a link to a heading, a footnote or another Markdown file leaves a place to come back to. The place is the top of the view, found again by its words if the file changed; a place whose words are gone says so. Not kept after quitting. Only following a link leaves a place, not the outline or searching. Settings > Opening does not turn these off: they only do what you ask |
|  | Highlights, notes and bookmarks | yes | Select a passage and choose Edit > Highlight, Add Note or Bookmark. A bookmark on a heading shows the heading as it is read. Edit > Remove Mark takes a mark off the passage, and a mark can also be taken off from the list. The Markdown file is not changed. They stay on this Mac, follow the words after an edit, and follow a rename or a move; if the words are gone, the mark says it lost its place. View > Marks lists them in a popover, the same kind of place as the outline. File > Export > Marks as Markdown writes them out |
|  | Slides | yes | View > Present (Option-Command-P) shows the file full screen, one section to a page, split at headings or at a rule (`---`). A section taller than the screen continues on the next slide, cut between blocks where it can be. A heading stays with the first piece of the block under it, and each piece of a split code fence is still a code block. The words use the screen, so they can be read from across a room. The current look is used: Rose Pine Dawn in light, Ayu Dark in dark. A comment `<!-- … -->` is a note. Notes show on a second screen only; with one screen they stay hidden on the presenting screen. Space, the arrows, J and K, and a click move; a click on the last slide stays; Escape leaves, and the same shortcut leaves as well |
|  | Full screen | yes |  |
|  | Zoom | yes | As text size |
|  | Always on top | yes | View, Keep on Top |
|  | Word count | yes | Always at the foot; View > Word Count still gives characters, lines and reading time |
|  | Characters, lines, reading time, selection | yes |  |
|  | Light and dark | yes |  |
|  | Your own themes | not yet | Two looks come with the app, Rose Pine Dawn and Ayu Dark, and there is no way to add more |
| **Out and in** |  |  |  |
|  | Print | yes |  |
|  | Choose margins, header and footer for a PDF | not yet | It takes the paper from Page Setup |
|  | PDF, with bookmarks | yes | Links work as well |
|  | Slides as PDF | yes | File > Export > Slides as PDF: one section to a page. A section taller than the page continues on the next page, at a normal size. A heading stays with the first piece of the block under it, and each piece of a split code fence is still a code block |
|  | HTML, styled and plain | yes | A styled page carries its pictures, whatever their size; a picture shown more than once is carried once, even when its size cannot be read, and can still be saved from the page; scripts in the text are not run |
|  | Picture of the page | yes | PNG. A page too long for one picture becomes several, numbered in order and cut between blocks where it can be |
|  | Share | yes | File > Share, or the Share button at the right of the title bar. Choose first what to send: the Markdown file, a PDF of it, or the selected text (as Markdown); then the Mac's share menu opens with it (AirDrop, Mail, Messages and the rest). A file with changes not yet saved, or with no name, goes as a copy of the text you see, and the file on disk is left alone. Selected Text is unavailable until something is selected. Hidden in Focus mode along with the other title bar buttons; the menu item stays |
|  | Word, EPUB, LaTeX and others through Pandoc | yes | If Pandoc is installed. Also OpenDocument, RTF, reStructuredText, MediaWiki, Textile and OPML |
|  | Import through Pandoc | yes |  |
| **The rest** |  |  |  |
|  | VoiceOver | yes | It reads the finished text, says headings and ticks, and leaves the marks out, in a long file as well as a short one |
|  | Input methods | yes |  |
|  | Right-to-left text | yes | Each line goes the way of its first letter, and a table as a whole |
|  | Very large files | partly | A file opens however large it is; memory and disk are the only bounds, and if one runs out the file on disk stays as it was and the window says so. Opening and typing cost the same at any size, because only the part near the screen is laid out. Autosave of a large file does not hold up typing. Printing, PDF and PNG lay out everything first, about 3 seconds for 1 MB and 25 for 10 MB. Dragging a selection keeps loading more text and growing the selection for as long as the drag goes on, past the part that was first in the view. Shift-click and Select All reach everything |
|  | Other languages in menus | not yet | English only |
|  | Windows and Linux | not yet | Mac only |
