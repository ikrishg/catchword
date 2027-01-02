---
title: Markdown Sample
tags: [help, sample]
---

# Markdown Sample

Every kind of Markdown Catchword understands, each shown once, so you can see it and try its switch. This page is a copy: it is read only, it needs no network, and nothing you do to it changes the page that came with the app. Choose View > Read Only to write in it, then File > Save As… to keep your copy. Close it and the next Help > Markdown Sample is fresh again.

Each section says where its switch is. Kinds that GitHub does not show are in Settings under **Not on GitHub**; open Settings (⌘,) and press the **?** beside a switch to come back to its section here.

## Contents

A line that says `[toc]` becomes a list of the headings of the page. A click on it opens the heading list.

[toc]

## Text and styles

A paragraph is lines of text up to a blank line. A line that ends with two spaces  
breaks here. *Emphasis*, **strong**, ***both***, `code`, and ~~strikethrough~~ work as on GitHub, and so do the underlined headings below.

Underlined heading
------------------

---

The line above is a horizontal rule, written `---`. A quote is a line that starts with `>`:

> A catchword is the first word of the next page, printed at the foot of this one.
>
> > Quotes nest.

## Links

A [link to the Catchword source](https://github.com/ikrishg/catchword), a [reference link][src], and a bare address: <https://github.com/ikrishg/catchword>. Nothing is fetched to show them; point at one and a box says where it leads.

A link to [another place on this page](#footnotes) goes there, and View > Back comes back. A link to another Markdown file opens it here, and a link to any other file on the Mac, written relative to this file, from `/` or from `~/`, opens it in the app the Mac has for it; programs and unknown kinds ask first.

Point at this one: [apple.com](https://example.org/). Its words name one site but it leads to another, so the box says so.

Find > Broken Links… lists the links of a file that lead nowhere, and Edit > Copy As > Link to Heading copies the link to a heading such as `#links`.

[src]: https://github.com/ikrishg/catchword "Catchword on GitHub"

## Wiki links

A name between double brackets is a link to a note in the same folder, by its name and without its ending: [[Markdown Sample]] leads to this page. Add `#` and a heading to go to it, as in [[Markdown Sample#Footnotes]], and `|` and words to say it your own way, as in [[Markdown Sample#Footnotes|the footnotes above]]. Point at one and a box shows the start of the note.

A name is looked for in the file's own folder first, and then in the folders under it; when a folder was chosen with File > Open Folder and this file is inside it, in that one. The note nearest the file wins when two have one name. A name with no note leads to an offer to make it, in this file's folder. A file that is not saved in a folder has none to look in, so its names lead nowhere.

Type `[[` and a few letters and a list of notes offers itself; after `#` it offers the headings of that note. Find > Links to This File… lists the files that link here, by a name or by an ordinary link, and a click goes to the line. Renaming a note offers to correct the links to it by its old name, lists every change, and changes nothing until you say so. Find > Broken Links… lists names with no note. In PDF and HTML a name is shown as its words (in PDF with the look of a link), and is a link only when it names a heading of the same file. GitHub shows double brackets as plain text, and Settings > Not on GitHub > Links by name turns them into plain text here too.

## Footnotes

A footnote is a small number in the text[^one] that leads to its note, and a second one[^two]. A click on the number goes to the note; pointing at it shows the note's words beside the line. Insert > Footnote (⌥⌘R) adds one.

[^one]: The note is written anywhere in the file, here under its paragraph.
[^two]: A note can be longer, and it keeps its line breaks.

## Emoji

Names between colons become the emoji: :tada: :rocket: :sparkles: :seedling:. Type `:ta` and a list of names offers itself. Settings > On GitHub > Emoji names turns it off, and the names show as they are written.

## Markdown view

Catchword shows the finished page, and the marks of a word show only while the caret or the selection is on it. Put the caret in this **strong** word and its stars appear. View > Show Markdown (⌘/) shows every mark of the file at once; choose it again to hide them. View > Reading Mode (⌘R) takes the caret away and turns pages with Space; leave it the same way.

## Page, spacing and fonts

This is not a kind of Markdown but how any page is set, and every choice shows at once in every open window. Settings has them under **Page**: the text size for windows that have none of their own, the width of the text (Narrow to as wide as the window), the space between lines (Tight to Airy), any font family on this Mac for reading text (code keeps its own), straight edges on both sides, and hyphens at the end of a line. Each has a **?** that comes back here.

The paragraph below is long on purpose: it is the best place to see a change. Straight edges and hyphenation are off until you turn them on. Uncharacteristically, unquestionably long words, such as “internationalisation” and “incomprehensibilities”, are what hyphens are for, and a narrow column shows them most.

View > Larger Text, Smaller Text and Actual Size (or a pinch on the trackpad) change only the window in front; View > Make This Text Size the Usual keeps that size for windows that have none of their own. With Increase Contrast on in the Mac's Accessibility settings the text, the second ink and the lines are drawn firmer, and the page follows Reduce Motion: a tick and a moving picture stay still.

## Lists and tasks

- A bullet
  - nested, and
  - nested again
- Another bullet

1. Numbered lists
2. keep their numbers in order
   1. when you add, remove or move an item

- [x] A task, ticked by a click
- [ ] A task not yet done
- [ ] Also in a **table cell**, when the cell holds nothing else

## Code blocks

```rust
/// Colours for 70 languages, drawn by Catchword itself.
fn main() {
    let words = ["catch", "word"];
    println!("{}", words.join(""));
}
```

```python
def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)
```

A button at the block's corner copies its contents. Settings > Code turns on line numbers and lets a very long line scroll sideways instead of wrapping; a long line follows: `the quick brown fox jumps over the lazy dog, again and again, until the line is far too long to fit in one row of this window`.

```sh
echo "a line of code that is long enough to wrap in a narrow window, so the setting for long lines has something to do"
```

## Tables

| Left | Centre | Right |
| :--- | :----: | ----: |
| one | two | 3 |
| four | five | 6 |
| seven | eight | 9 |

A click on a heading of a table sorts what you see, and a second click turns the order around; the file is not changed until Table > Sort Rows by Column. Insert > Table… chooses a size from a grid, and the handle at the far corner adds or takes away rows and columns. Edit > Copy As > Table as CSV copies it.

## Pictures

![A small picture, carried in the file itself](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAADAAAAAYCAIAAAAzn+mLAAAAwklEQVR42u3OiQrBABgA4D2jklpyJblaask5xxxDa2HMOWdrmbnvo6UkJEmSvI0H8X9P8CEX1HvS+o+64MEQUkyRnZncWOJLa3JuT02cmRFGyy5GwnOimxU8xY6v1ApUeKJWC/PlaJOLtdlEN0cJTFqkaSnNyFR2GM+PycI0zM2J8tJfXXvrW3djj7cUV+eACUeHeLL1zpb+1Ty4GUd3/eShnT3RxUuzeqs3H9Xui0AIQhCCEIQgBCEIQQhCEILQf4V+ckDgaqz3VJYAAAAASUVORK5CYII=)

A picture is a file beside this one, a web address (only `https:`, and only after you allow it for the file), or, as here, the data itself. Double-click it, or choose View > Look Closely (⌥⌘Y), to fill the window with it. An `<img>` tag can give a size: `<img src="…" width="120">`. A GIF or APNG that moves plays, unless Reduce Motion is on in the Mac's Accessibility settings. Right-click a picture in a file of its own to rename it, move it or put it in the Bin, and every link to it in this file follows, as one step to undo; Upload Picture… runs a command you name in Settings, and none is set at first.

## Maths

Inline maths sits in the line: $e^{i\pi} + 1 = 0$, or the sum $\sum_{k=1}^{n} k = \frac{n(n+1)}{2}$. A block stands on its own, and with `\label{name}` it gets a number that `\eqref{name}` can point to:

$$
\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2} \label{gauss}
$$

As equation $\eqref{gauss}$ shows. Chemistry uses `\ce`: $\ce{2H2 + O2 -> 2H2O}$. Settings > On GitHub > Maths between dollar signs turns maths off; Settings > Maths numbers every block.

```math
a^2 + b^2 = c^2
```

## Diagrams

A `mermaid` block is drawn in the colours of the theme. Double-click a diagram to look at it closely, or right-click it to save it.

```mermaid
flowchart LR
  A[Write] --> B{Catchword}
  B -->|draws| C[Page]
  B -->|draws| D[Diagram]
```

`sequence` and `flow` blocks are drawn too:

```sequence
Reader->Catchword: open the file
Catchword-->Reader: the finished page
```

```flow
st=>start: Open
op=>operation: Read
e=>end: Done
st->op->e
```

## Callouts

GitHub's alerts, each its own colour:

> [!NOTE]
> Something worth knowing.

> [!TIP]
> A way to do it better.

> [!IMPORTANT]
> Something needed to succeed.

> [!WARNING]
> Something that may go wrong.

> [!CAUTION]
> Something that may do harm.

## Callouts that fold

A callout with a minus after the bracket starts shut, and one with a plus starts open. Click its title, or the dots, to open or close it. GitHub shows both as an ordinary quote. Settings > Not on GitHub > Callouts that fold turns it off.

> [!NOTE]-
> This one started shut. Only the folding is new; the note is the same.

> [!TIP]+
> This one started open.

## Highlight

Write ==highlighted words== between two equals signs. Settings > Not on GitHub > Highlight turns it off; the signs then stay as they are written.

## Superscript and subscript

`x^2^` and `H~2~O` are x^2^ and H~2~O only while Settings > Not on GitHub > x^2^ and H~2~O is on. It starts off, because `^` and `~` are used for other things in many files, so until you turn it on they show as written, as above. GitHub shows them as plain text too.

## Definition lists

A term on a line, and under it a line that starts with a colon:

Markdown
: A way to write a page as plain text, and a program that reads it.
: A second meaning is allowed.

Catchword
: A small Markdown editor for the Mac.

GitHub shows this as plain text. Settings > Not on GitHub > Definition lists turns it off.

## Abbreviations

A line that starts with `*[` defines an abbreviation, anywhere in the file. Every whole word it names, here GFM, gets a dotted line, and resting the pointer on it says what it stands for. The defining line is dimmed and left out of PDF and HTML.

*[GFM]: GitHub Flavored Markdown

GitHub shows this as plain text. Settings > Not on GitHub > Abbreviations turns it off.

## Notes in the line

A note written where it is meant^[Like this one, on one line, with its brackets balanced.] stays quiet in the text, smaller, with its marks. HTML export turns it into a footnote at the foot of the page. GitHub shows it as plain text. Settings > Not on GitHub > Notes in the line turns it off.

## Comments

Words between two percent signs %% are for the writer: this sentence is dimmed here, and left out of PDF, HTML and the word count. %% A comment can also hold several lines:

%%
This whole paragraph is a comment, from the line that has only percent signs to the next one like it.
%%

`<!-- … -->` is not this: it is still a note for the speaker while presenting. GitHub shows `%%` as plain text. Settings > Not on GitHub > Comments turns it off.

## Inline HTML

A few tags work inside a line: <u>underline</u>, <kbd>⌘</kbd> <kbd>K</kbd>, <mark>mark</mark>, <sub>sub</sub> and <sup>sup</sup>, <b>b</b>, <i>i</i>, <s>s</s>, and a line break<br>with `br`. Other tags show as the text they are, and nothing in the file is ever run.

## HTML blocks

A block of the HTML GitHub allows is drawn as it shows there, and never run. `details` folds from its summary, `p` and `div` with `align` centre a line or set it right, and `img`, `a`, `br`, `kbd`, `sub` and `sup` work inside. Put the cursor in a line to see its tags.

<details>
<summary>A summary that opens</summary>

What is inside shows when the triangle beside the summary is clicked.

</details>

<p align="center">A centred line, with <kbd>Cmd</kbd> <kbd>?</kbd> and H<sub>2</sub>O.</p>

A `video` or `audio` tag shows a play sign, and plays in the page when it is clicked: a file on this Mac, or one from the web once pictures and video are allowed for the file. An `iframe` is never loaded; it is shown as a link to its page, which opens only when it is clicked.

A block with any other tag, a comment or a script is shown as its source.

<div class="note">
  <span>This block is shown as the text it is.</span>
</div>

## Front matter

The block of `---` lines at the top of this page is YAML front matter; TOML between `+++` lines is read as well. It holds facts about the file, such as a `title`, and is shown quietly above the page. A key named `typora-copy-images-to` in it says which folder a picture dropped on the page is copied to.
