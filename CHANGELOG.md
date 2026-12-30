# Changes

## Unreleased

<<<<<<< HEAD
- While reading, Edit > Cut and Edit > Paste are unavailable. Edit > Copy still copies the selection. After leaving Reading Mode, Cut and Paste are available again on a writable file (#205)
||||||| parent of 15b1be0 (Say that Present is Option-Command-P, and that the same shortcut leaves.)
=======
- View > Present is Option-Command-P. The same shortcut starts a presentation and leaves it. Space, the arrows, J and K, and a click still move; Escape still leaves (#182)
>>>>>>> 15b1be0 (Say that Present is Option-Command-P, and that the same shortcut leaves.)
- In an OCaml, ML or SML code block, `(* … *)` is a comment and `//` is not. F# still colours both `//` and `(* … *)`. Colours cover 70 languages under 517 names (#212)
- The feature list and the change log now say that code colours cover 69 languages under 517 names, including the names GitHub accepts after the backticks (#176)
- View > Reading Mode is Command-R. Space, Shift-Space, the arrows, J and K still move the page while reading (#173)
- A right-click in Read Only offers Copy, and not Cut, Paste or other edits (#204)
- A second click on a table heading draws the rows in reverse order, each in its place, and the paragraph after the table stays below it. The file is not changed (#199)
- A right-click while reading offers Copy, and not Cut, Paste or other edits (#193)
- While presenting, a click on the slide goes to the next slide, and a click on the last slide stays there. Space, the arrows, J and K still move, and Escape still leaves (#183)
- A click while reading does not move the insertion point, so leaving Reading Mode keeps marks hidden unless the caret or selection is already on that span. A click on a table heading does not sort the view (#172, #192)
- A table row whose first cell is empty is the same height as the other rows, before and after a view sort (#166)
- Highlights, notes and bookmarks: select a passage and choose Edit > Highlight, Add Note or Bookmark. The Markdown file is not changed. They stay on this Mac, follow the words after an edit, and follow a rename or a move; if the words are gone, the mark says it lost its place. View > Marks lists them in a popover. File > Export > Marks as Markdown writes them out (#35)
- A bookmark on a heading shows the heading as it is read, without the hidden marks. The Markdown file is not changed (#187)
- A highlight, note or bookmark can be taken off from the list or from the passage. Edit > Remove Mark takes off the mark on the caret or selection. The Markdown file is not changed (#188)
- File > Open from Address… fetches a Markdown file from a web address after asking, and says from where. A GitHub page becomes the raw file. It opens in Reading Mode; Save As keeps a copy. The file on the web is not changed (#33)
- View > Present shows a file full screen, one section to a page, split at headings or at a rule (`---`). The current look is used. A comment `<!-- … -->` is a note for the speaker: notes show on a second screen only, and with one screen they stay hidden on the presenting screen. File > Export > Slides as PDF writes one section to a page (#36)
- View > Present lays a slide out for the screen, so the words can be read from across a room. The current look is still used (#181)
- Code blocks: a copy button appears on the block under the pointer and copies the block, without the fences or the line numbers. Settings > Code > Long lines in code blocks scroll lets a long line scroll sideways in the block instead of wrapping; the page itself never scrolls sideways (#9)
- View > Reading Mode reads without a cursor: nothing changes by accident, marks never show, and Space, Shift-Space, the arrows, J and K move through the page. Settings > Reading can open files this way, let a box be ticked, and show how far you are and the minutes left (#22)
- Find and replace take regular expressions in the open file and in Search in Folder. Case, Whole Words and Regex are switches on the Find overlay and on the Search in Folder panel. `$1`, `${name}` and `$0` put groups in the replacement. A pattern that is not valid is told in words, and none can freeze the app (#10)
- Tables: a click on a heading sorts the rows in the view, and a second click turns the order around; the file is not changed until Table > Sort Rows by Column writes the order. A long table keeps its heading row in view while the page scrolls, and a wide table's heading follows the sideways scroll. Copy as CSV copies the rows in the order shown (#8)
- A file opens however large it is. Memory and disk are the only bounds; if one runs out, the file on disk is left as it was and Catchword says so. Autosave of a large file does not hold up typing (#2)
- A picture shown more than once in a styled HTML export can be saved from the page, and the saved file is the picture. The export still carries the picture once (#159)
- A PNG whose size Catchword cannot read is still carried once when a styled HTML export shows it more than once (#160)
- File > Close All closes every Catchword window. Close and Close Window still close the current window, and an unsaved file still asks before it goes (#161)
- The feature list now says that dragging a selection in a long file keeps loading more text, past the part that was first in the view. Shift-click and Select All still reach the whole file (#162)
- VoiceOver can read the whole of a long file, including the start and the end, not only the part in the view (#42)
- In a long file, text or a picture dropped in the view, and a spelling correction chosen there, land where the pointer is, even when the selection is scrolled out of view. Backspace still does not delete at the wrong place (#44)
- Dragging a selection in a long file keeps loading more text and growing the selection for as long as the drag goes on, past the part that was first in the view (#41)
- Last saved files come back at the next start, each in its own window, even when Catchword is started by opening a file. A missing file is left out and the others still open (#102)
- Search in Folder is back, without a sidebar: Find > Search in Folder (Shift-Command-F) lists matching files and lines in the folder chosen with Open Folder, and choosing a result opens that file. If no folder is open, the panel says so.
- Find is a small overlay in the top right. Command-F opens it, Option-Command-F shows Replace and Replace All, and Escape closes it.
- View > Read Only keeps a writable file from being changed. The foot says Read only, and leaving Read Only brings the word count back.
- Open Quickly uses Catchword's type and colours.
- Clicking Contents opens the heading popover.
- Each file opens in its own window. There is no tab bar, and Settings no longer offers opening files in tabs. Files come back at the next start each in its own window (#145)
- There is no sidebar. The outline button and View > Outline open a heading popover; Go to Heading does the same. Files open from File > Open, Open Quickly, or a folder chosen with Open Folder (#145)
- The word count stays at the foot of the window, without a shortcut. View > Word Count still gives characters, lines and reading time, and a selection's count (#145)
- Backspace among a heading's hashes turns it into a paragraph at once, instead of only after the caret leaves the line (#145)
- Inline source shows only for the span the caret or selection is on: focusing a line leaves other keys, links, pictures, formulas and emoji drawn, nested marks stay with their own span, selecting a plain word does not dump the line's marks, and a caret parked after a trailing mark hides that mark again. Heading hashes still show while the heading is active (#144)
- Two spans of the same style on one line keep their own marks: the caret on the first key, bold, code, highlight or subscript shows only that span's marks, the caret between them shows none, and a line with one key still shows that key's tags only while the caret is on it.
- Files in other encodings: UTF-16 (with or without a byte order mark), Windows-1252, Shift JIS, GB18030, Big5 and EUC-KR open, are edited and are saved in the encoding they came in, with their byte order mark and line endings; only what was edited changes on disk. The encoding is found from the bytes, and File > Reopen with Encoding reads the file again in another when the guess is wrong, ticking the one in use. A file is only taken as an encoding whose writing gives back exactly the bytes it was read from, so nothing is changed that was not edited; a file no encoding reads so, such as a binary one, opens read only as before. When another program rewrites the file, UTF-16 is found again even when the new bytes are ASCII, and a UTF-16 file rewritten as ASCII is not kept as UTF-16. A file cut off in the middle of a letter opens read only instead of as Windows-1252. A letter the encoding can't hold, such as 日 in Windows-1252, is named under the text before anything is written, and the text stays in the window unsaved until it is taken out; copies kept in File > Kept Versions are written in UTF-8 when the encoding can't hold them (#16)
- Links to local files: a link to a PDF, a picture or any other file opens it in the app the Mac has for it, and a link to a folder opens it in Finder. Links are read relative to the file, or from `/`, `~/` or a `file://` address. Links and aliases are judged by where they lead. Apps and anything in them, packages, scripts, installers, files marked as programs and kinds of file Catchword does not know are never opened without asking: a warning says what the file is, and Cancel is the default. A link to a file that isn't there says so; one to a missing Markdown file still offers to make it. Other kinds of address, such as `javascript:`, are not followed (#15)
- Diagrams: ```` ```flow ```` blocks in flowchart.js's words are drawn, as Mermaid flowcharts; a Mermaid theme set in a diagram (`default`, `neutral`, `dark`, `forest` or `base`, in an `init` directive or front matter) is followed instead of the page's colours; and Command-click follows a link in a diagram by the rules for links in text. The Markdown is unchanged. Saving a diagram on its own as SVG or PNG is not done yet (part of #14)
- Numbered formulas: a maths block with `\label{name}` gets a number after it, counted by block down the file, and `$\eqref{name}$` or `$\ref{name}$` anywhere shows that number, or a red (??) when no block has the name; Settings > Maths > Number every formula block numbers them all. `\tag{x}` shows x instead, and `\notag` or `\nonumber` leaves a block out. The numbers are drawn only, never written into the file, and are the same in the window, in PDF and in HTML, where a reference is a link to its formula. Common commands of the `physics` package work, such as `\abs`, `\norm`, `\dv`, `\pdv`, `\expval`, `\comm`, `\vb` and `\grad`. A click on a reference in the window or in a PDF does not go to the formula yet (part of #13)
- Previews in place: pointing at a footnote reference, or putting the cursor on it, shows the note's words in a box beside the line; while the cursor is in a formula, inline or in a block, the finished formula shows beside it, or in red what is wrong with it. The box goes above the line, or below when there is no room, and never covers the lines being written; it is drawn only, so the Markdown is unchanged and it is never printed or exported. VoiceOver hears the note, and a formula's mistake, when the cursor brings them up (part of #12)
- Text snippets: type a snippet's word and choose Edit > Snippets > Expand Snippet (Control-Option-Command-S) to put its text in its place, as one undo step; with a selection, the selected word is expanded. Snippets are kept in a plain text file, `Snippets.txt` in `~/Library/Application Support/Catchword`, that Edit Snippets… makes with examples and opens; a line `:: word` starts each one. Their text can hold `{date}`, `{time}`, `{date:d MMMM y}`, `{clipboard}` and `{cursor}`. The file is read at each expansion, so it can be edited in any program, or be a link to a file in a synced folder. Nothing expands while typing (#11)
- Find with regular expressions: Find > Find with Pattern… (Control-Option-Command-F) finds and replaces in the open file, short or long, with Match Case, Whole Words and Regular Expression as switches; `$1`, `${name}` and `$0` put the groups in the replacement, and `\n` a line break. Replace All is one undo step. A pattern that is not valid is told in words and asked again, and none can freeze the app, as matching takes time in step with the length of the text. Next Pattern Match (Control-Option-Command-G) finds the next one again. The Find overlay and Search in Folder now take patterns as well (#10)
- Code blocks: Settings > Code > Line numbers numbers the lines of each code block from 1, in a column at the left of its band; the numbers are drawn only, so they are never in the file or in what is copied. Colours cover 69 languages under 517 names, including the names GitHub accepts after the backticks, such as Fortran, Pascal, Ada, Visual Basic, MATLAB, Julia, Nim, COBOL, assembly, WebAssembly, Verilog, VHDL, LaTeX and Vim script, besides those before (#9)
- Tables: Table > Sort Rows by Column, A to Z or Z to A, puts the rows under the heading in the order of the column with the cursor, as one undo step, each row kept as it is written; numbers sort as numbers (`9` before `10`, `1,200`, `$5`, `40%`), words without regard to capitals or marks of style, and empty cells go last. Edit > Copy As > Table as CSV copies the table with the cursor, one line to a row, with the words as they are shown (part of #8)
- A table's size: Table asks how many rows and columns from a grid, by pointer or arrow keys, instead of always making 3 by 3; and a handle at the far corner of the table with the cursor drags to add or take away rows at the bottom and columns at the right, one step a row's height or a column's width (60 pt at least), as one undo step. Rows or columns with something in them are only taken away after asking (#7)
- Numbered lists stay in order: adding, removing or moving an item puts the numbers below it in order, in the same undo step, in nested lists and in quotes as well. A list keeps the number it starts at, unless its first number is the one changed; a list written 1. 1. 1. on purpose stays so; lists the change did not touch are left as they are (#6)
- Pictures of any size: a picture from the web is no longer left out over 60 MB, and is downloaded to a file and read at screen size instead of being held whole in memory; a styled HTML export carries every local picture, however large, instead of leaving out those over 60 MB; and a page too long for one PNG is exported as several, `name-1.png`, `name-2.png` and on, each cut between two blocks of the text where one is in reach, instead of not being exported; when a file of one of those names is already there, nothing is written and the message says which (#5)
- Undo goes back to when the file was opened, however many steps that is, instead of forgetting the oldest 2,000 steps each time there were 20,000. Steps before the newest are packed together, about 70 bytes a step besides the words they changed, so 100,000 steps take a few megabytes; they still move with the text when another program changes the file (#4)
- Search in Folder leaves nothing out: every Markdown file is searched whatever its size, read a line at a time, and every matching line is listed, instead of stopping at 200 files, 50 lines a file, 20,000 files or 20 MB a file. Results appear in the sidebar as they are found instead of all at the end, and new rows are added to the list instead of the whole list being built again, so it stays quick with 100,000 results (#3)
- Saving and comparing with the disk work on the text's pieces instead of first copying the whole text into one string, so each save of a long file makes one copy fewer; a file not changed for a few seconds is not read again until its size, time or identity on disk changes, and a file being written by another program is only read when its size still matches (part of #2)
- PDF export no longer ends with an empty page when the text finishes near the foot of a page: a page at the end with no line, picture or rule on it is left out, and a page with only a picture or a rule stays (#55)
- `$$` maths after an HTML block that has a code fence line inside it is drawn as maths again: a fence inside HTML is raw HTML, and the HTML block ends where CommonMark says (#43)
- A right-click puts the cursor where it lands and selects nothing: beside a line, at the end of that line instead of selecting the line break; in a selection, the selection stays (#81)
- Escape closes the Open Quickly panel every time, with the cursor in the field or a row of the list in front (Command-Period too); while an input method is part way through a word, Escape still goes to it. Letters that match no file show "No matches" in the panel instead of an empty list (#80)
- The Find bar moves the text down by its own height only, keeping the gap above the first line, instead of leaving about twice its height of blank space; Find and Replace the same, and Done puts the text back (#78)
- Typing a table by hand forms a table: the pipe that closes the delimiter row (`|-|-|`, `|---|---|`, `| :--- | ---: |`) or ends any row goes in as it is instead of getting a backslash before it; a pipe typed inside a cell's text is still escaped (#79)
- After Return at the end of the file the caret is normal size on the new empty line, after a heading or anything else, instead of the Mac's small 12 pt caret until you type (#96)
- A `---` block that is not at the very top of the file is no longer taken for front matter: it is a rule, text and a key line like any other, without the band or the bold key; in a long file only the first part can have front matter (#114)
- A table too wide for the window scrolls sideways inside its own frame, with a trackpad or a sideways mouse wheel, and a thin bar under it shows where you are; its columns keep their width (none narrower than 60 points unless its words are) instead of being squeezed or having words broken, and moving the cursor into a cell out of sight scrolls the table to show it (#101)
- The title bar is in Catchword's own look: the file's name centred in the page's type and soft ink on the paper, a small dot after it while there are unsaved changes, no document icon or line under the bar, the traffic lights and outline button kept; Focus still hides the outline button and the name stays (#99)
- The sidebar sits at the right edge of the window, in the theme's own colours: Files, Outline and Search in a segmented control along its top, the outline in the page's type with each heading level a step smaller and indented, no arrows or boxes (Left and Right arrow still fold and open a heading, and a folded one ends in an ellipsis), and the row in front in the selection colour; drag its left edge to change its width (#97)
- Two looks only: Rose Pine Dawn in light appearance and Ayu Dark in dark. The Theme menu, the Themes folder and `.theme` files are gone, and a file left in the Themes folder is ignored (#103)
- Front matter has its own look and stays source text: the body font at a smaller size on a soft band, key names in bold, values in normal ink and the `---` lines quiet; nothing is hidden, and the line with the cursor looks the same (#98)
- The outline button in the title bar opens the sidebar on the outline, and closes it when pressed again, instead of a pop-up menu of headings; Go to Heading (Control-Command-J) opens the sidebar the same way, and the pop-up is gone (#88)
- Focus Mode no longer dims anything: it hides the sidebar, outline button, tab bar and the strip at the foot until only the text is left, and the same shortcut and menu item bring them back (#92)
- Typewriter Mode is removed, with its View menu item and F9 key; a saved Typewriter setting is ignored (#94, #95)
- In a paragraph, only the marks of the bold, italic or other span the cursor is in or beside show; a paragraph that starts with `**Rule:**` stays drawn while the cursor is on another word (#85)
- A task box typed as the last thing in a file (`- [ ]`) turns into a checkbox at once, instead of staying a bullet until you switch to source and back (#86)
- The Open panel only lets Markdown files (.md, .markdown, .mdown, .mkd, .mdx) be chosen; .txt and other files are greyed out (#100)
- In the table row with the cursor, only the cell with the cursor shows its marks (`**`, `~~`, `*`); the other cells draw as they do in any other row, without raw marks or text cut off
- The word count and the next heading no longer overlap at the foot; the heading is cut short with an ellipsis, or left out when the message needs the room
- The cursor is the normal size on a blank line after a heading
- Replace All in a long file takes a fraction of a second with thousands of matches, instead of freezing the window, and so do its undo and redo (#45)
- Long files open at once and typing in them does not lag: only the part near the screen is laid out. Find, the outline, footnotes and links still cover the whole file
- Printing and PDF export of a file with many tables no longer take minutes
- Word count of a long file is worked out in the background, and leaves out the number of characters
- A picture exported in dark appearance draws its diagrams dark, as the window does
- A long file name is cut off before the outline button
- A message at the foot of a narrow window is read whole, on more than one line
- The page starts below the Find and Replace bar, and no longer shows through it
- Tables keep to the text column; only one whose words cannot fit there uses the margins
- Words are underlined on a wrapped line that starts with hidden marks, with no stray dot in the margin
- HTML export lays out right-to-left paragraphs, lists, quotes and tables from the right
- The label of a missing picture keeps "(not found)" when the file name is long
- Search in Folder says when there are no results
- A space after <br> no longer indents the next line
- A short table cell no longer wraps in HTML export while the page has room for it
- A picture shown more than once is carried once in an HTML export
- Arrow keys step over hidden marks in one go again, as before the fix for underlines on wrapped lines
- Command-Delete deletes back to the start of the line on screen and no further: at the start of a line, only the line break, and never a list mark or a table cell before
- Tab with several list items selected indents them all, instead of replacing them with a tab; in a quote the indent goes after the `>`
- Return on an empty list item leaves a blank line, so the next paragraph is not part of the list; in a nested list it goes out one level
- Return on an empty line at the end of a quote leaves the quote
- Backspace at the start of a heading makes it a paragraph, instead of showing its `#`s
- Control-Return writes a Markdown line break (`<br>` in a table or heading) instead of an invisible U+2028; Backspace just after it takes the whole break away
- Curly quotes, dashes and dots leave HTML, comments, addresses, link titles, maths and front matter as typed
- Code Block and Maths Block inside such a block take its fences away, instead of adding a second pair
- Link on a link chooses its address, instead of putting a second link inside it
- Quote and the callouts, used inside a code block, quote the whole block and leave the code as it is
- Delete Word on a bold, italic, code or linked word takes the marks too, instead of leaving `****` behind
- Changing the kind of a nested list keeps its nesting and numbers each level from 1
- Copy As > Plain Text gives a table as one line to a row with tabs between cells, ready for a spreadsheet

## 1.0.0

The first release.

- Opens Markdown as a finished page; the marks show in the line with the cursor
- GitHub's Markdown: tables, task lists, callouts, footnotes, strikethrough. Also `[toc]`, front matter, highlight, emoji names and common inline HTML
- Pictures, LaTeX maths and Mermaid diagrams, drawn natively
- Saves by itself, merges changes made by other programs, and keeps whatever loses
- New files, tabs, sidebar with files, outline and folder search, Open Quickly
- Focus and typewriter modes, light and dark, themes
- Export to PDF, HTML and PNG, and to Word, EPUB and others through Pandoc
- VoiceOver, input methods, right-to-left text

[Everything it does](docs/features.md)
