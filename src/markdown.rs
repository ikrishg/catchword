//! Turns Markdown source into one description per line. Nothing here changes
//! the text: a line only says which characters are marks, and what the rest
//! should look like. Offsets are UTF-16 units from the start of the line, so an
//! unchanged line compares equal wherever it moves to.

use crate::code;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

#[path = "shown.rs"]
mod shown;
pub use shown::SHOWN;

pub const BOLD: u32 = 1;
pub const ITALIC: u32 = 2;
pub const STRIKE: u32 = 4;
pub const CODE: u32 = 8;
pub const LINK: u32 = 16;
pub const HTML: u32 = 32;
pub const IMAGE: u32 = 64;
pub const HILITE: u32 = 256;
pub const SUP: u32 = 512;
pub const SUB: u32 = 1024;
pub const UNDER: u32 = 2048;
/// A key on a keyboard.
pub const KEY: u32 = 4096;
/// Marks that show only while the cursor is in the line.
pub const MARK: u32 = 128;
/// The term of a definition list.
pub const TERM: u32 = 1 << 16;
/// A note written in the line, `^[like this]`.
pub const INOTE: u32 = 1 << 17;
/// An abbreviation that has been defined; its run's `link` holds what it stands for.
pub const ABBR: u32 = 1 << 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Header,
    Delimiter,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Blank,
    Para,
    Heading(u8),
    /// The `===` or `---` under a heading.
    Underline,
    Code {
        first: bool,
        last: bool,
    },
    Fence {
        open: bool,
    },
    Row(RowKind),
    Rule,
    /// `[toc]` alone in a paragraph.
    Toc,
    Html,
    Meta,
    /// `[!NOTE]` and its like, by their place in `ALERTS`.
    Alert(u8),
}

pub const ALERTS: [&str; 5] = ["Note", "Tip", "Important", "Warning", "Caution"];

/// Lines of the code block at `i`, fences left out. A fence finds the block beside it.
pub fn code_span(p: &Parsed, i: usize) -> Option<Range<usize>> {
    let code = |i: usize| p.lines.get(i).is_some_and(|l| matches!(l.kind, Kind::Code { .. }));
    let i = match p.lines.get(i)?.kind {
        Kind::Code { .. } => i,
        Kind::Fence { open: true } => i + 1,
        Kind::Fence { open: false } => i.checked_sub(1)?,
        _ => return None,
    };
    if !code(i) {
        return None;
    }
    let a = (0..=i).rev().take_while(|j| code(*j)).last()?;
    let z = (i..p.lines.len()).take_while(|j| code(*j)).last()?;
    Some(a..z + 1)
}

/// The contents of those lines, without the indent that belongs to the block
/// and without the fences. Line numbers are drawn only, so they are not here.
pub fn code_text(src: &str, p: &Parsed, span: Range<usize>) -> String {
    let units: Vec<u16> = src.encode_utf16().collect();
    span.map(|i| {
        let l = &p.lines[i];
        let a = (p.starts[i] + l.prefix).min(units.len());
        let z = (p.starts[i] + l.len.max(l.prefix)).min(units.len());
        String::from_utf16_lossy(&units[a..z])
    })
    .collect::<Vec<_>>()
    .join("\n")
}

/// The number of a line of code in its block, from 1; none for other lines.
/// Only drawn: the text of the file has no numbers in it.
pub fn code_number(kinds: impl Fn(usize) -> Option<Kind>, i: usize) -> Option<usize> {
    let mut n = 1;
    let mut j = i;
    loop {
        match kinds(j)? {
            Kind::Code { first: true, .. } => return Some(n),
            Kind::Code { .. } if j > 0 && matches!(kinds(j - 1), Some(Kind::Code { .. })) => {
                j -= 1;
                n += 1;
            }
            Kind::Code { .. } => return Some(n),
            _ if j == i => return None,
            _ => return Some(n),
        }
    }
}

/// What to read beyond GitHub's Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extras {
    pub highlight: bool,
    /// `x^2^` and `H~2~O`; then one `~` no longer strikes out.
    pub scripts: bool,
    pub emoji: bool,
    pub math: bool,
    /// Every formula block numbered, not only those with a `\label`.
    pub numbers: bool,
    /// `Term` and, under it, `: what it means`.
    pub definitions: bool,
    /// `*[HTML]: Hyper Text Markup Language`, and the short form wherever it stands.
    pub abbreviations: bool,
    /// `^[a note written in the line]`.
    pub notes: bool,
    /// `%% a comment %%`, and `%%` alone on a line to start and end one of several lines.
    pub comments: bool,
    /// `> [!NOTE]-` and `> [!NOTE]+`: a callout that folds, shut or open.
    pub callouts: bool,
    /// `[[Note]]`, `[[Note#Heading]]` and `[[Note|words]]`: a link to a note by its name.
    pub wiki: bool,
}

impl Default for Extras {
    fn default() -> Extras {
        Extras { highlight: true, scripts: false, emoji: true, math: true, numbers: false, definitions: true, abbreviations: true, notes: true, comments: true, callouts: true, wiki: true }
    }
}

impl Extras {
    /// None of the kinds that go beyond what GitHub shows as Markdown.
    pub const PLAIN: Extras =
        Extras { highlight: false, scripts: false, emoji: true, math: true, numbers: false, definitions: false, abbreviations: false, notes: false, comments: false, callouts: false, wiki: false };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(String),
    /// Offset of the character between the brackets, and whether it is ticked.
    Task {
        at: usize,
        done: bool,
    },
    /// The name of a footnote, before its text.
    Note(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub flags: u32,
    pub link: Option<Rc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellSpan {
    /// From just after the pipe that opens the cell to the pipe that closes it.
    pub outer: Range<usize>,
    /// The same without the spaces at either end.
    pub inner: Range<usize>,
    /// `[ ]` or `[x]` alone in a cell.
    pub task: Option<bool>,
}

/// A stretch of source that is shown as a drawing in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub range: Range<usize>,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Picture(Rc<Picture>),
    Emoji(&'static str),
    /// `<br>`
    Break,
    /// TeX, and whether it stands on its own.
    Math(Rc<str>, bool),
    /// The language after the backticks, and the source.
    Diagram(Rc<str>, Rc<str>),
    /// `<iframe>`: a web page inside the page, shown as a link to it.
    Embed(Rc<str>),
    /// `<video>` or `<audio>`.
    Media(Rc<Media>),
}

/// A video or a sound, as its tag says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Media {
    pub src: String,
    pub video: bool,
    /// A picture to show before it plays.
    pub poster: Option<String>,
}

/// How a line of an HTML block is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// As source: not HTML, or HTML with a tag that is not shown.
    #[default]
    No,
    /// As what it says.
    Words,
    /// Shown, but it has only tags, so it takes no room.
    Bare,
}

/// Where a line is in a block that is drawn as one thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    /// Holds the drawing.
    First,
    Middle,
    Last,
}

/// Languages whose code is drawn as a diagram.
pub const DIAGRAMS: [&str; 3] = ["mermaid", "sequence", "flow"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub src: String,
    pub alt: String,
    /// In points, or in hundredths of the column.
    pub width: Option<Measure>,
    pub height: Option<Measure>,
    /// Per cent of its own size.
    pub zoom: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Points(u32),
    Percent(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub objects: Vec<Object>,
    /// Length with and without the line ending.
    pub full: usize,
    pub len: usize,
    pub kind: Kind,
    pub depth: u8,
    pub quote: u8,
    /// One more than the place in `ALERTS` of the callout this line is in.
    pub alert: u8,
    /// On the first line of a callout that folds, or the summary of a
    /// `<details>`: whether it starts open.
    pub callout: Option<bool>,
    /// On the summary of a `<details>`: how many lines under it are in it.
    pub holds: usize,
    /// For a line of HTML: whether it is shown as what it says.
    pub shown: Shown,
    /// Where `align` on an HTML tag puts the line.
    pub align: Align,
    /// Indent, `>`, list marker and checkbox: never shown as text.
    pub prefix: usize,
    pub marker: Option<Marker>,
    pub runs: Vec<Run>,
    pub cells: Vec<CellSpan>,
    /// Comes straight after a heading, so a blank line takes less room.
    pub tight: bool,
    pub part: Part,
    /// Runs from right to left, or follows a line that does.
    pub rtl: bool,
    /// Has letters that run from right to left somewhere.
    pub mixed: bool,
    /// It has an Indic vowel sign, or the like, stuck to a letter that runs from
    /// right to left. Nobody writes that, and the Mac never finishes such a line
    /// if something in it is hidden, so it shows its source.
    pub odd: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub lines: Range<usize>,
    pub aligns: Vec<Align>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub line: usize,
    pub level: u8,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub lines: Vec<Line>,
    /// UTF-16 offset of each line.
    pub starts: Vec<usize>,
    pub tables: Vec<Table>,
    pub headings: Vec<Heading>,
    /// The headings of the whole file, where this is a part of one with a contents list.
    pub toc: Option<Vec<Heading>>,
    /// Each abbreviation defined here, and what it stands for.
    pub abbrs: Vec<(String, String)>,
}

impl Parsed {
    /// The headings for a table of contents: all but a title that stands alone
    /// at the top, which would only name the page it is on.
    pub fn contents(&self) -> std::ops::Range<usize> {
        let all = self.toc.as_ref().unwrap_or(&self.headings);
        let title = all.first().is_some_and(|h| h.level == 1) && all.len() > 1 && all[1..].iter().all(|h| h.level > 1);
        usize::from(title)..all.len()
    }

    pub fn list(&self) -> &[Heading] {
        &self.toc.as_ref().unwrap_or(&self.headings)[self.contents()]
    }

    /// The lines that are drawn as one thing with this one, or only itself.
    pub fn together(&self, i: usize) -> Range<usize> {
        let part = |i: usize| self.lines.get(i).map_or(Part::None, |l| l.part);
        if part(i) == Part::None {
            return i..i + 1;
        }
        let (mut a, mut z) = (i, i);
        while part(a) != Part::First && a > 0 {
            a -= 1;
        }
        while part(z) != Part::Last && z + 1 < self.lines.len() {
            z += 1;
        }
        a..z + 1
    }

    /// The line holding a UTF-16 offset. The end of the text belongs to the last line.
    pub fn line_at(&self, at: usize) -> usize {
        self.starts.partition_point(|s| *s <= at).saturating_sub(1)
    }
}

struct Raw {
    start: usize,
    end: usize,
    next: usize,
    kind: Kind,
    depth: u8,
    quote: u8,
    prefix: usize,
    marker: Option<(Marker, usize)>,
    spans: Vec<(Range<usize>, u32, Option<Rc<str>>)>,
    objects: Vec<(Range<usize>, What)>,
    alert: u8,
    callout: Option<bool>,
    cells: Vec<(Range<usize>, Range<usize>, Option<bool>)>,
    part: Part,
    holds: usize,
    shown: Shown,
    align: Align,
}

fn split(text: &str) -> Vec<Raw> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut push = |start: usize, end: usize, next: usize| {
        let blank = text[start..end].trim().is_empty();
        out.push(Raw {
            start,
            end,
            next,
            kind: if blank { Kind::Blank } else { Kind::Para },
            depth: 0,
            quote: 0,
            prefix: 0,
            marker: None,
            spans: Vec::new(),
            objects: Vec::new(),
            alert: 0,
            callout: None,
            cells: Vec::new(),
            part: Part::None,
            holds: 0,
            shown: Shown::No,
            align: Align::Left,
        });
    };
    while i < b.len() {
        let n = match b[i] {
            b'\n' => 1,
            b'\r' if b.get(i + 1) == Some(&b'\n') => 2,
            b'\r' => 1,
            _ => {
                i += 1;
                continue;
            }
        };
        push(start, i, i + n);
        i += n;
        start = i;
    }
    push(start, b.len(), b.len());
    out
}

/// Splits a table row on the pipes that are not escaped.
fn cells(row: &str, from: usize) -> Vec<(Range<usize>, Range<usize>, Option<bool>)> {
    let b = row.as_bytes();
    let mut pipes = Vec::new();
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'|' => pipes.push(i),
            _ => {}
        }
        i += 1;
    }
    let lead = row[from..].len() - row[from..].trim_start().len() + from;
    let mut start = from;
    if pipes.first() == Some(&lead) {
        start = lead + 1;
        pipes.remove(0);
    }
    let mut outers = Vec::new();
    for p in pipes {
        outers.push(start..p);
        start = p + 1;
    }
    if !row[start..].trim().is_empty() || outers.is_empty() {
        outers.push(start..row.len());
    }
    outers
        .into_iter()
        .map(|o| {
            let s = &row[o.clone()];
            let a = o.start + (s.len() - s.trim_start().len());
            let z = (o.start + s.trim_end().len()).max(a);
            let task = match &row[a..z] {
                "[ ]" => Some(false),
                "[x]" | "[X]" => Some(true),
                _ => None,
            };
            (o, a..z, task)
        })
        .collect()
}

/// Bare web addresses, which CommonMark leaves as plain text.
fn bare_urls(s: &str, from: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = from;
    while let Some(p) = s[at..].find("http").map(|p| p + at) {
        at = p + 4;
        let rest = &s[p..];
        let head = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            continue;
        };
        if s[..p].chars().next_back().is_some_and(char::is_alphanumeric) {
            continue;
        }
        let stop = rest.find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '|' | '"' | '`')).unwrap_or(rest.len());
        let mut url = &rest[..stop];
        loop {
            let t = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', ']']);
            let t = if t.ends_with(')') && t.matches(')').count() > t.matches('(').count() { &t[..t.len() - 1] } else { t };
            if t.len() == url.len() {
                break;
            }
            url = t;
        }
        if url.len() > head {
            out.push(p..p + url.len());
            at = p + url.len();
        }
    }
    // `www.` and mail addresses, as GitHub finds them.
    let edge = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || matches!(c, '*' | '_' | '~' | '(' | '|'));
    for (p, _) in s.match_indices("www.").filter(|m| m.0 >= from) {
        if !edge(s[..p].chars().next_back()) {
            continue;
        }
        let end = s[p..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '|' | '"' | '`')).map_or(s.len(), |i| p + i);
        let mut url = s[p..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~']);
        while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
            url = &url[..url.len() - 1];
        }
        if url.len() > 6 && url[4..].contains('.') {
            out.push(p..p + url.len());
        }
    }
    for (p, _) in s.match_indices('@').filter(|m| m.0 > from) {
        let name = s[..p].len() - s[..p].trim_end_matches(|c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')).len();
        let host = &s[p + 1..];
        let host = &host[..host.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))).unwrap_or(host.len())];
        let host = host.trim_end_matches('.');
        let r = p - name..p + 1 + host.len();
        let good = name > 0 && host.contains('.') && !host.ends_with(['-', '_']) && !host.contains("..");
        if good && r.start >= from && !s[..r.start].ends_with(['/', ':']) && !out.iter().any(|o: &Range<usize>| o.start < r.end && r.start < o.end) {
            out.push(r);
        }
    }
    out
}

/// `==marked==`
fn highlights(s: &str, from: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut at = from;
    let pair = |i: usize| b[i..].starts_with(b"==") && b.get(i + 2) != Some(&b'=') && (i == 0 || b[i - 1] != b'=');
    while let Some(a) = s.get(at..).and_then(|t| t.find("==")).map(|i| at + i) {
        at = a + 2;
        while b.get(at) == Some(&b'=') {
            at += 1;
        }
        if !pair(a) || b.get(a + 2).is_none_or(u8::is_ascii_whitespace) {
            continue;
        }
        let end = (a + 3..s.len().saturating_sub(1)).find(|i| b[*i] == b'=' && pair(*i) && !b[*i - 1].is_ascii_whitespace());
        if let Some(z) = end {
            out.push(a..z + 2);
            at = z + 2;
        }
    }
    out
}

/// `x^2^` and `H~2~O`: one mark on each side and no space within.
fn scripts(s: &str, from: usize, mark: char) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    for (i, c) in s.char_indices().skip_while(|c| c.0 < from) {
        if c.is_whitespace() {
            open = None;
        } else if c == mark {
            if s[..i].ends_with(mark) || s[i + 1..].starts_with(mark) || s[..i].ends_with(['[', '\\']) {
                open = None;
            } else if let Some(a) = open.take().filter(|a| a + 1 < i) {
                out.push(a..i + 1);
            } else {
                open = Some(i);
            }
        }
    }
    out
}

fn emoji(s: &str, from: usize) -> Vec<(Range<usize>, &'static str)> {
    let mut out = Vec::new();
    let mut at = from;
    while let Some(a) = s.get(at..).and_then(|t| t.find(':')).map(|i| at + i) {
        at = a + 1;
        let n = s[at..].find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))).unwrap_or(s.len() - at);
        if n > 0
            && s[at + n..].starts_with(':')
            && !s[..a].ends_with(|c: char| c.is_ascii_alphanumeric() || c == ':')
            && let Some(e) = emojis::get_by_shortcode(&s[at..at + n])
        {
            out.push((a..at + n + 1, e.as_str()));
            at += n + 1;
        }
    }
    out
}

/// The attributes of a tag such as `<img src="a.png" width=200>`.
pub fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag.trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
    rest = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let n = rest.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(rest.len());
        if n == 0 {
            if rest.is_empty() {
                return out;
            }
            rest = &rest[1..];
            continue;
        }
        let name = rest[..n].to_ascii_lowercase();
        rest = rest[n..].trim_start();
        let mut value = "";
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let (v, after) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => r[1..].split_once(q).unwrap_or((&r[1..], "")),
                _ => r.split_at(r.find(char::is_whitespace).unwrap_or(r.len())),
            };
            (value, rest) = (v, after);
        }
        out.push((name, unescape(value)));
    }
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn picture_tag(tag: &str) -> Option<Picture> {
    if !tag.get(..4)?.eq_ignore_ascii_case("<img") || !tag[4..].starts_with(|c: char| c.is_whitespace()) {
        return None;
    }
    let size = |v: &str| {
        let v = v.trim();
        let n = v.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok().filter(|n| *n >= 1.0 && *n < 20_000.0)? as u32;
        Some(if v.ends_with('%') { Measure::Percent(n) } else { Measure::Points(n) })
    };
    let mut p = Picture::default();
    for (k, v) in attributes(tag) {
        match k.as_str() {
            "src" => p.src = v,
            "alt" => p.alt = v,
            "width" => p.width = size(&v),
            "height" => p.height = size(&v),
            "style" => {
                for (k, v) in v.split(';').filter_map(|d| d.split_once(':')) {
                    match k.trim() {
                        "width" => p.width = size(v),
                        "height" => p.height = size(v),
                        "zoom" => p.zoom = size(v).and_then(|z| if let Measure::Percent(n) = z { Some(n) } else { None }),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (!p.src.is_empty()).then_some(p)
}

fn tag_flags(name: &str) -> Option<u32> {
    Some(match name {
        "u" | "ins" => UNDER,
        "mark" => HILITE,
        "sub" => SUB,
        "sup" => SUP,
        "kbd" => KEY,
        "b" | "strong" => BOLD,
        "i" | "em" | "cite" | "var" => ITALIC,
        "s" | "del" | "strike" => STRIKE,
        _ => return None,
    })
}

struct Item {
    /// Column where the item's own text starts, for code inside lists.
    column: usize,
}

enum Open {
    Link { range: Range<usize>, inner: Option<Range<usize>>, flags: u32, url: Rc<str>, auto: bool },
    Other,
}

/// The inline styles whose marks come in pairs around the words they style.
const PAIRED: u32 = BOLD | ITALIC | STRIKE | HILITE | UNDER | LINK | CODE | KEY | SUP | SUB | IMAGE;

/// The link that holds `rel`, including its marks.
pub fn link_span(l: &Line, rel: usize) -> Option<Range<usize>> {
    l.runs.iter().find(|r| r.flags & LINK != 0 && r.range.start <= rel && rel <= r.range.end).map(|r| r.range.clone())
}

/// Whether `caret` is in `span` or beside it. A caret parked after a trailing
/// mark is past the span, not on it.
fn on_span(span: &Range<usize>, caret: usize, len: usize) -> bool {
    span.start <= caret && caret <= span.end && (caret < span.end || span.end < len)
}

/// The span of the pair mark at `rel`, including its marks. None when `rel` is
/// not a pair mark, so a heading's `#`s stay with the line.
pub fn pair_span(l: &Line, rel: usize) -> Option<Range<usize>> {
    let runs = &l.runs;
    let n = runs.iter().position(|r| r.flags & MARK != 0 && r.range.contains(&rel))?;
    let s = runs[n].flags & !MARK;
    if s == 0 {
        return link_span(l, rel);
    }
    if s & !PAIRED != 0 {
        return None;
    }
    // Pair marks of this style in the order they appear. Plain text is often
    // missing from runs, so a closer must not look at the next styled run.
    let flags = MARK | s;
    let same: Vec<usize> = runs.iter().enumerate().filter(|(_, r)| r.flags == flags).map(|(i, _)| i).collect();
    let k = same.iter().position(|&i| i == n)?;
    let partner = if k % 2 == 0 { k.checked_add(1) } else { Some(k - 1) };
    partner.and_then(|p| same.get(p)).map(|&p| {
        let (a, b) = if n <= p { (n, p) } else { (p, n) };
        runs[a].range.start..runs[b].range.end
    })
}

/// Whether the pair mark at `rel` shows while the cursor stands at `caret` in
/// the same line: only the marks of a span the cursor is in or touches do. A
/// heading's `#`s and other marks that are not a pair show with the line.
/// Nested marks stay with their own span.
pub fn pair_live(l: &Line, rel: usize, caret: usize) -> bool {
    pair_span(l, rel).is_none_or(|r| on_span(&r, caret, l.len))
}

/// The wiki links of a text, `[[Note#Heading|words]]`: where each stands, in
/// bytes, and the name and heading in it. Code holds none.
pub fn wiki_links(text: &str, extras: Extras) -> Vec<(Range<usize>, String)> {
    let extras = Extras { wiki: true, ..extras };
    let (calm, options, _) = reading(calm_of(text, extras), extras);
    Parser::new_ext(&calm, options)
        .into_offset_iter()
        .filter_map(|(e, r)| match e {
            Event::Start(Tag::Link { link_type: LinkType::WikiLink { .. }, dest_url, .. }) => Some((r, dest_url.to_string())),
            _ => None,
        })
        .collect()
}

pub fn parse(text: &str) -> Parsed {
    parse_with(text, Extras::default())
}

/// What the common reader is asked to know.
pub fn options(extras: Extras) -> Options {
    let o = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    let o = if extras.math { o | Options::ENABLE_MATH } else { o };
    let o = if extras.wiki { o | Options::ENABLE_WIKILINKS } else { o };
    if extras.definitions { o | Options::ENABLE_DEFINITION_LIST } else { o }
}

/// Reads a part of a text. `lead` stands in front of it and is left out.
pub fn parse_part(text: &str, lead: &str, extras: Extras) -> Parsed {
    if lead.is_empty() {
        return parse_with(text, extras);
    }
    let mut p = parse_with(&format!("{lead}{text}"), extras);
    let n = lead.matches('\n').count();
    let before = p.starts.get(n).copied().unwrap_or(0);
    p.lines.drain(..n);
    p.starts.drain(..n);
    p.starts.iter_mut().for_each(|s| *s -= before);
    p.tables.retain(|t| t.lines.end > n);
    p.tables.iter_mut().for_each(|t| t.lines = t.lines.start.saturating_sub(n)..t.lines.end - n);
    p.headings.retain(|h| h.line >= n);
    p.headings.iter_mut().for_each(|h| h.line -= n);
    p
}

/// Whether the text ends in a list item that holds only a task box.
fn bare_task_at_end(text: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or_default();
    let t = line.trim_start_matches([' ', '>']).trim_start();
    let after = match t.strip_prefix(['-', '*', '+']) {
        Some(a) => a,
        None => {
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            match t[n..].strip_prefix(['.', ')']) {
                Some(a) if n > 0 => a,
                _ => return false,
            }
        }
    };
    after.starts_with(' ') && matches!(after.trim_start_matches(' '), "[ ]" | "[x]" | "[X]")
}

/// The text as the reader gets it: masked for maths when that is on.
fn calm_of(text: &str, extras: Extras) -> Cow<'_, str> {
    if extras.math { masked(text) } else { Cow::Borrowed(text) }
}

/// The `-` or `+` after `[!NOTE]` and its like: where it is in the text, and
/// whether the callout starts open. Only a line that holds nothing else counts,
/// so a fenced example of the syntax is left as it is.
pub fn foldable(text: &str) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let t = line.trim_end_matches(['\n', '\r']);
        let body = t.trim_start_matches([' ', '\t', '>']);
        let body = body.strip_prefix(['-', '*', '+']).filter(|r| r.starts_with(' ')).map_or(body, str::trim_start);
        let ticks = body.bytes().take_while(|c| matches!(c, b'`' | b'~')).count();
        if ticks >= 3 {
            let c = body.as_bytes()[0];
            match fence {
                None => fence = Some((c, ticks)),
                Some((f, n)) if f == c && ticks >= n && body[ticks..].trim().is_empty() => fence = None,
                _ => {}
            }
            continue;
        }
        if fence.is_some() || !t.trim_start().starts_with('>') {
            continue;
        }
        let rest = t.trim_start_matches([' ', '\t', '>']);
        let Some(rest) = rest.strip_prefix("[!") else { continue };
        let Some((name, after)) = rest.split_once(']') else { continue };
        if !ALERTS.iter().any(|a| a.eq_ignore_ascii_case(name)) {
            continue;
        }
        if let Some(sign @ ('-' | '+')) = after.chars().next()
            && after[1..].trim().is_empty()
        {
            out.push((start + t.len() - after.len(), sign == '+'));
        }
    }
    out
}

/// The text with the sign of each foldable callout made a space, so the reader
/// takes it for a callout. Each is one byte and stays one byte.
fn unfolded(calm: Cow<'_, str>) -> Cow<'_, str> {
    if !calm.contains("[!") {
        return calm;
    }
    let found = foldable(&calm);
    if found.is_empty() {
        return calm;
    }
    let mut bytes = calm.into_owned().into_bytes();
    for (at, _) in found {
        bytes[at] = b' ';
    }
    // Only one ASCII byte was replaced by another.
    Cow::Owned(String::from_utf8(bytes).unwrap_or_default())
}

/// What to read a text with, and where its front matter is. Front matter is
/// only what stands at the very top. The reader finds a `---` block anywhere,
/// so when there is one further down, the text is read without front matter and
/// the top block, if any, is blanked out (byte for byte) and set apart by hand.
pub fn reading(calm: Cow<'_, str>, extras: Extras) -> (Cow<'_, str>, Options, Option<Range<usize>>) {
    let calm = if extras.callouts { unfolded(calm) } else { calm };
    let mut options = options(extras);
    if !(calm.contains("\n---") || calm.contains("\n+++")) {
        return (calm, options, None);
    }
    let starts: Vec<Range<usize>> =
        Parser::new_ext(&calm, options).into_offset_iter().filter(|(e, _)| matches!(e, Event::Start(Tag::MetadataBlock(_)))).map(|(_, r)| r.start.min(calm.len())..r.end.min(calm.len())).collect();
    if starts.iter().all(|r| r.start == 0) {
        return (calm, options, None);
    }
    options -= Options::ENABLE_YAML_STYLE_METADATA_BLOCKS | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    let front = starts.into_iter().find(|r| r.start == 0);
    let mut calm = calm;
    if let Some(r) = &front {
        let mut bytes = calm.as_bytes().to_vec();
        bytes[r.clone()].iter_mut().for_each(|b| {
            if *b != b'\n' {
                *b = b' '
            }
        });
        // Only ASCII spaces replaced ASCII or the bytes of whole characters, so it stays text.
        calm = Cow::Owned(String::from_utf8(bytes).unwrap_or_default());
    }
    (calm, options, front)
}

pub fn parse_with(text: &str, extras: Extras) -> Parsed {
    let mut raw = split(text);
    let mut tables = Vec::new();
    let mut headings: Vec<Heading> = Vec::new();
    let b = text.as_bytes();

    let (calm, options, front) = reading(calm_of(text, extras), extras);
    // The reader sees `- [ ]` as a task only once something follows it, so a box
    // typed at the very end of a text would stay a bullet. Give it a line end.
    let calm = if bare_task_at_end(text) { Cow::Owned(format!("{calm}\n")) } else { calm };

    let line_of = |raw: &[Raw], at: usize| raw.partition_point(|l| l.start <= at).saturating_sub(1);
    // Lines a block covers, without blank lines at the end.
    let cover = |raw: &[Raw], r: &Range<usize>| {
        let a = line_of(raw, r.start);
        let mut z = line_of(raw, r.end.saturating_sub(1).max(r.start)) + 1;
        while z > a + 1 && text[raw[z - 1].start..raw[z - 1].end].trim().is_empty() {
            z -= 1;
        }
        a..z
    };
    // Bytes of indent and `>` at the start of a line. `max` limits the indent.
    let lead = |l: &Raw, quote: u8, max: usize| {
        let s = &b[l.start..l.end];
        let mut i = 0;
        for _ in 0..quote {
            let mut j = i;
            while j < s.len() && matches!(s[j], b' ' | b'\t') {
                j += 1;
            }
            if s.get(j) != Some(&b'>') {
                break;
            }
            i = j + 1;
            if s.get(i) == Some(&b' ') {
                i += 1;
            }
        }
        let mut width = 0;
        while i < s.len() && width < max && matches!(s[i], b' ' | b'\t') {
            width += if s[i] == b'\t' { 4 } else { 1 };
            i += 1;
        }
        i
    };
    fn span(raw: &mut [Raw], r: Range<usize>, flags: u32, link: Option<Rc<str>>) {
        if r.is_empty() {
            return;
        }
        let mut i = raw.partition_point(|l| l.start <= r.start).saturating_sub(1);
        while i < raw.len() && raw[i].start < r.end {
            let (s, e) = (r.start.max(raw[i].start), r.end.min(raw[i].end));
            if s < e {
                raw[i].spans.push((s..e, flags, link.clone()));
            }
            i += 1;
        }
    }

    /// Takes back what was said of exactly this stretch.
    fn unspan(raw: &mut [Raw], r: &Range<usize>) {
        let i = raw.partition_point(|l| l.start <= r.start).saturating_sub(1);
        if let Some(l) = raw.get_mut(i) {
            l.spans.retain(|s| s.0 != *r || s.1 != HTML);
        }
    }

    // Only what lies in one line can be drawn in it.
    fn object(raw: &mut [Raw], r: Range<usize>, what: What) {
        let i = raw.partition_point(|l| l.start <= r.start).saturating_sub(1);
        if let Some(l) = raw.get_mut(i)
            && r.end <= l.end
            && r.start < r.end
            && l.objects.last().is_none_or(|o| o.0.end <= r.start)
        {
            l.objects.push((r, what));
        }
    }

    /// Makes one drawing of several lines. The first one holds it.
    fn whole(raw: &mut [Raw], lines: Range<usize>, what: What) {
        let z = lines.end - 1;
        if lines.len() < 2 || raw[lines.start].marker.is_some() {
            return;
        }
        for i in lines.clone() {
            raw[i].part = if i == lines.start {
                Part::First
            } else if i == z {
                Part::Last
            } else {
                Part::Middle
            };
        }
        let l = &mut raw[lines.start];
        l.objects = vec![(l.start + l.prefix..l.end, what)];
    }

    if let Some(r) = &front {
        for i in cover(&raw, r) {
            raw[i].kind = Kind::Meta;
        }
    }

    let (mut quote, mut depth) = (0u8, 0u8);
    let mut items: Vec<Item> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    // The first line of each definition, whose `:` is not shown.
    let mut defined: Vec<usize> = Vec::new();
    let mut heading: Option<usize> = None;
    let mut last_end = 0;
    // Tags of inline HTML that wait for their end.
    let mut tags: Vec<(String, Range<usize>, Option<Rc<str>>)> = Vec::new();

    for (event, r) in Parser::new_ext(&calm, options).into_offset_iter() {
        let r = r.start.min(text.len())..r.end.min(text.len());
        // Text inside a link tells where its marks end and begin.
        if matches!(event, Event::Text(_) | Event::Code(_) | Event::InlineHtml(_) | Event::Start(Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Image { .. })) {
            for o in &mut open {
                if let Open::Link { inner, .. } = o {
                    let i = inner.get_or_insert(r.clone());
                    i.start = i.start.min(r.start);
                    i.end = i.end.max(r.end);
                }
            }
        }
        match event {
            Event::Start(tag) => {
                let block = |raw: &mut Vec<Raw>, kind: Kind| {
                    let lines = cover(raw, &r);
                    for l in &mut raw[lines.clone()] {
                        l.kind = kind;
                        l.quote = quote;
                        l.depth = depth;
                        if l.marker.is_none() {
                            l.prefix = lead(l, quote, usize::MAX);
                        }
                    }
                    lines
                };
                match tag {
                    Tag::BlockQuote(kind) => {
                        quote = quote.saturating_add(1);
                        let alert = kind.map_or(0, |k| k as u8 + 1);
                        for (n, l) in cover(&raw, &r).enumerate() {
                            if alert > 0 {
                                raw[l].alert = alert;
                                if n == 0 {
                                    raw[l].kind = Kind::Alert(alert - 1);
                                }
                            }
                            raw[l].quote = quote;
                            raw[l].depth = depth;
                            raw[l].prefix = raw[l].prefix.max(lead(&raw[l], quote, usize::MAX));
                        }
                    }
                    Tag::List(_) => depth = depth.saturating_add(1),
                    Tag::Item => {
                        let lines = cover(&raw, &r);
                        for l in lines.clone().skip(1) {
                            let l = &mut raw[l];
                            l.depth = depth;
                            l.quote = quote;
                            if l.kind != Kind::Blank {
                                l.prefix = lead(l, quote, usize::MAX);
                            }
                        }
                        let l = &mut raw[lines.start];
                        let s = &b[..l.end];
                        let from = r.start + s.get(r.start..).unwrap_or(&[]).iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
                        let mut i = from;
                        while i < s.len() && s[i].is_ascii_digit() {
                            i += 1;
                        }
                        let ordered = i > from;
                        i = (i + 1).min(l.end);
                        let marker = if ordered { Marker::Number(text[from.min(i)..i].to_owned()) } else { Marker::Bullet };
                        let mut spaces = 0;
                        while i < s.len() && matches!(s[i], b' ' | b'\t') && spaces < 4 {
                            i += 1;
                            spaces += 1;
                        }
                        l.kind = Kind::Para;
                        l.depth = depth;
                        l.quote = quote;
                        l.prefix = i - l.start;
                        l.marker = Some((marker, 0));
                        items.push(Item { column: i - l.start });
                    }
                    Tag::FootnoteDefinition(name) => {
                        depth = depth.saturating_add(1);
                        let lines = cover(&raw, &r);
                        for l in lines.clone() {
                            raw[l].depth = depth;
                            raw[l].quote = quote;
                        }
                        let l = &mut raw[lines.start];
                        let s = &text[l.start..l.end];
                        if let Some(i) = s.find("]:") {
                            l.kind = Kind::Para;
                            l.prefix = (i + 2 + usize::from(s[i + 2..].starts_with(' '))).min(s.len());
                            l.marker = Some((Marker::Note(name.to_string()), 0));
                        }
                        items.push(Item { column: 4 });
                    }
                    Tag::DefinitionListTitle => {
                        block(&mut raw, Kind::Para);
                        span(&mut raw, r.clone(), TERM, None);
                    }
                    Tag::DefinitionListDefinition => {
                        depth = depth.saturating_add(1);
                        let lines = cover(&raw, &r);
                        for l in lines.clone() {
                            raw[l].depth = depth;
                            raw[l].quote = quote;
                        }
                        defined.push(lines.start);
                    }
                    Tag::Paragraph => {
                        block(&mut raw, Kind::Para);
                    }
                    Tag::Heading { level, .. } => {
                        let lines = block(&mut raw, Kind::Heading(level as u8));
                        heading = Some(headings.len());
                        headings.push(Heading { line: lines.start, level: level as u8, text: String::new() });
                        let l = &raw[lines.start];
                        let from = l.start + l.prefix;
                        let s = &text[from..l.end];
                        let body = s.trim_start_matches('#');
                        if lines.len() > 1 {
                            raw[lines.end - 1].kind = Kind::Underline;
                        } else if s.starts_with('#') && !body.trim().is_empty() {
                            let a = l.end - body.trim_start().len();
                            // Closing #s count only after a space.
                            let t = body.trim_end();
                            let cut = t.trim_end_matches('#');
                            let z = if cut.len() < t.len() && cut.ends_with([' ', '\t']) { cut.trim_end() } else { t };
                            let z = l.end - body.len() + z.len();
                            let end = l.end;
                            if a <= z {
                                span(&mut raw, from..a, MARK, None);
                                span(&mut raw, z..end, MARK, None);
                            }
                        }
                    }
                    Tag::CodeBlock(kind) => {
                        let lines = block(&mut raw, Kind::Code { first: false, last: false });
                        let column = items.last().map_or(0, |i| i.column);
                        let fenced = matches!(kind, CodeBlockKind::Fenced(_));
                        let lang = if let CodeBlockKind::Fenced(i) = &kind { code::lang(i) } else { None };
                        let extra = if fenced { 0 } else { 4 };
                        for i in lines.clone() {
                            if raw[i].marker.is_none() {
                                raw[i].prefix = lead(&raw[i], quote, column + extra);
                            }
                        }
                        let (mut a, mut z) = (lines.start, lines.end);
                        if fenced {
                            raw[a].kind = Kind::Fence { open: true };
                            a += 1;
                            let t = text[raw[z - 1].start + raw[z - 1].prefix..raw[z - 1].end].trim();
                            if z > a && t.len() >= 3 && (t.bytes().all(|c| c == b'`') || t.bytes().all(|c| c == b'~')) {
                                z -= 1;
                                raw[z].kind = Kind::Fence { open: false };
                            }
                        }
                        for (i, l) in raw.iter_mut().enumerate().take(z).skip(a) {
                            l.kind = Kind::Code { first: i == a, last: i + 1 == z };
                        }
                        if let CodeBlockKind::Fenced(i) = &kind {
                            let name = i.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
                            let math = name == "math" && extras.math;
                            // Only a block that is closed: one being typed is still text.
                            if (math || DIAGRAMS.contains(&&*name)) && z < lines.end && z > a {
                                let src: String = raw[a..z].iter().map(|l| &text[(l.start + l.prefix).min(l.end)..l.end]).collect::<Vec<_>>().join("\n");
                                if !src.trim().is_empty() {
                                    let what = if math { What::Math(src.trim().into(), true) } else { What::Diagram(name.into(), src.into()) };
                                    whole(&mut raw, lines.clone(), what);
                                }
                            }
                        }
                        if let Some(lang) = lang {
                            let mut state = code::State::default();
                            for l in &mut raw[a..z] {
                                let from = (l.start + l.prefix).min(l.end);
                                for (r, f) in code::colour(lang, &text[from..l.end], &mut state) {
                                    l.spans.push((from + r.start..from + r.end, f, None));
                                }
                            }
                        }
                    }
                    Tag::HtmlBlock => {
                        let lines = block(&mut raw, Kind::Html);
                        shown::show(&mut raw, text, lines.clone());
                        for i in lines {
                            if raw[i].shown != Shown::No {
                                continue;
                            }
                            // A picture on a line of its own.
                            let l = &raw[i];
                            let s = text[l.start..l.end].trim();
                            if s.ends_with('>')
                                && s.matches('<').count() == 1
                                && let Some(p) = picture_tag(s)
                            {
                                let a = l.end - text[l.start..l.end].trim_start().len();
                                object(&mut raw, a..a + s.len(), What::Picture(Rc::new(p)));
                            }
                        }
                    }
                    Tag::MetadataBlock(_) => {
                        block(&mut raw, Kind::Meta);
                    }
                    Tag::Table(aligns) => {
                        let lines = block(&mut raw, Kind::Row(RowKind::Body));
                        for (n, l) in raw[lines.clone()].iter_mut().enumerate() {
                            l.kind = Kind::Row(match n {
                                0 => RowKind::Header,
                                1 => RowKind::Delimiter,
                                _ => RowKind::Body,
                            });
                            l.cells = cells(&text[l.start..l.end], l.prefix);
                            // The backslash that keeps a pipe from ending the cell.
                            for (i, _) in text[l.start..l.end].match_indices("\\|") {
                                let i = l.start + i;
                                l.spans.push((i..i + 1, MARK, None));
                            }
                        }
                        let aligns = aligns
                            .iter()
                            .map(|a| match a {
                                Alignment::Center => Align::Center,
                                Alignment::Right => Align::Right,
                                _ => Align::Left,
                            })
                            .collect();
                        tables.push(Table { lines, aligns });
                    }
                    Tag::Strong => {
                        open.push(Open::Other);
                        span(&mut raw, r.clone(), BOLD, None);
                        span(&mut raw, r.start..r.start + 2, MARK, None);
                        span(&mut raw, r.end - 2..r.end, MARK, None);
                    }
                    Tag::Emphasis => {
                        open.push(Open::Other);
                        span(&mut raw, r.clone(), ITALIC, None);
                        span(&mut raw, r.start..r.start + 1, MARK, None);
                        span(&mut raw, r.end - 1..r.end, MARK, None);
                    }
                    Tag::Strikethrough => {
                        open.push(Open::Other);
                        let n = if b[r.start..].starts_with(b"~~") { 2 } else { 1 };
                        span(&mut raw, r.clone(), if n == 1 && extras.scripts { SUB } else { STRIKE }, None);
                        span(&mut raw, r.start..r.start + n, MARK, None);
                        span(&mut raw, r.end - n..r.end, MARK, None);
                    }
                    Tag::Link { link_type, dest_url, .. } => {
                        let auto = matches!(link_type, LinkType::Autolink | LinkType::Email);
                        let url = match link_type {
                            LinkType::Email => format!("mailto:{dest_url}").into(),
                            // A note by its name, marked so that it is not taken for an address.
                            LinkType::WikiLink { .. } => crate::wiki::link(&dest_url).into(),
                            _ => dest_url.as_ref().into(),
                        };
                        open.push(Open::Link { range: r.clone(), inner: None, flags: LINK, url, auto });
                    }
                    Tag::Image { dest_url, .. } => {
                        open.push(Open::Link { range: r.clone(), inner: None, flags: IMAGE, url: dest_url.as_ref().into(), auto: false });
                    }
                    _ => {}
                }
            }
            Event::End(tag) => match tag {
                TagEnd::BlockQuote(_) => quote = quote.saturating_sub(1),
                TagEnd::List(_) => depth = depth.saturating_sub(1),
                TagEnd::Item => {
                    items.pop();
                }
                TagEnd::Heading(_) => heading = None,
                TagEnd::FootnoteDefinition => {
                    depth = depth.saturating_sub(1);
                    items.pop();
                }
                TagEnd::DefinitionListDefinition => depth = depth.saturating_sub(1),
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough => {
                    open.pop();
                }
                TagEnd::Link | TagEnd::Image => {
                    if let Some(Open::Link { range, inner, flags, url, auto }) = open.pop() {
                        span(&mut raw, range.clone(), flags, Some(url.clone()));
                        if flags == IMAGE {
                            let alt = inner.clone().map(|i| text[i].to_owned()).unwrap_or_default();
                            object(&mut raw, range.clone(), What::Picture(Rc::new(Picture { src: url.to_string(), alt, ..Picture::default() })));
                        }
                        if auto {
                            span(&mut raw, range.start..range.start + 1, MARK, None);
                            span(&mut raw, range.end - 1..range.end, MARK, None);
                        } else if let Some(inner) = inner.filter(|i| !text[i.clone()].trim().is_empty()) {
                            span(&mut raw, range.start..inner.start, MARK, None);
                            span(&mut raw, inner.end..range.end, MARK, None);
                        }
                    }
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some(h) = heading {
                    headings[h].text.push_str(&t);
                }
                let escaped = r.start > 0 && last_end < r.start && b[r.start - 1] == b'\\' && b.get(r.start).is_some_and(u8::is_ascii_punctuation);
                if escaped {
                    span(&mut raw, r.start - 1..r.start, MARK, None);
                }
            }
            Event::Code(t) => {
                if let Some(h) = heading {
                    headings[h].text.push_str(&t);
                }
                let s = &text[r.clone()];
                let n = s.len() - s.trim_start_matches('`').len();
                if n > 0 && s.len() > 2 * n {
                    span(&mut raw, r.clone(), CODE, None);
                    span(&mut raw, r.start..r.start + n, MARK, None);
                    span(&mut raw, r.end - n..r.end, MARK, None);
                }
            }
            Event::InlineHtml(t) => {
                span(&mut raw, r.clone(), HTML, None);
                if let Some(p) = picture_tag(&t) {
                    object(&mut raw, r.clone(), What::Picture(Rc::new(p)));
                }
                let name: String = t.trim_start_matches(['<', '/']).chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
                if name == "br" {
                    object(&mut raw, r.clone(), What::Break);
                } else if matches!(name.as_str(), "video" | "audio" | "iframe") {
                    // A video, a sound or a page inside the page, among words.
                    unspan(&mut raw, &r);
                    span(&mut raw, r.clone(), MARK, None);
                    if let Some(what) = shown::inline(&t) {
                        if let What::Embed(u) = &what {
                            span(&mut raw, r.clone(), LINK, Some(u.clone()));
                        }
                        object(&mut raw, r.clone(), what);
                    }
                } else if t.starts_with("</") {
                    if let Some(i) = tags.iter().rposition(|t| t.0 == name) {
                        let (_, a, link) = tags.swap_remove(i);
                        tags.truncate(i);
                        let f = tag_flags(&name).unwrap_or(LINK);
                        span(&mut raw, a.start..r.end, f, link);
                        for m in [a, r.clone()] {
                            unspan(&mut raw, &m);
                            span(&mut raw, m, MARK, None);
                        }
                    }
                } else if !t.ends_with("/>") {
                    let link = (name == "a").then(|| attributes(&t).into_iter().find(|a| a.0 == "href").map(|a| a.1.into())).flatten();
                    if tag_flags(&name).is_some() || link.is_some() {
                        tags.push((name, r.clone(), link));
                    }
                }
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                let n = if b[r.start..].starts_with(b"$$") { 2 } else { 1 };
                let src = text.get(r.start + n..r.end.saturating_sub(n)).unwrap_or_default();
                if let Some(h) = heading {
                    headings[h].text.push_str(src);
                }
                span(&mut raw, r.clone(), HTML, None);
                let (a, z) = (line_of(&raw, r.start), line_of(&raw, r.end.saturating_sub(1).max(r.start)));
                if a == z {
                    object(&mut raw, r.clone(), What::Math(src.trim().into(), n == 2));
                } else if n == 2 && r.start == raw[a].start + raw[a].prefix && text[r.end..raw[z].end].trim().is_empty() && raw[a].marker.is_none() && raw[a].kind == Kind::Para {
                    // Between the marks it is like code.
                    let own = |l: &Raw| text[(l.start + l.prefix).min(l.end)..l.end].trim() == "$$";
                    let (top, foot) = (own(&raw[a]), own(&raw[z]));
                    for i in a..=z {
                        raw[i].kind = match i {
                            _ if i == a && top => Kind::Fence { open: true },
                            _ if i == z && foot => Kind::Fence { open: false },
                            _ => Kind::Code { first: i == a + usize::from(top), last: i + usize::from(foot) == z },
                        };
                        raw[i].spans.retain(|s| s.1 != HTML);
                    }
                    let inner: String = raw[a..=z].iter().map(|l| &text[(l.start + l.prefix).min(l.end)..l.end]).collect::<Vec<_>>().join("\n");
                    let inner = inner.trim().trim_start_matches("$$").trim_end_matches("$$").trim();
                    whole(&mut raw, a..z + 1, What::Math(inner.into(), true));
                }
            }
            Event::FootnoteReference(name) => {
                span(&mut raw, r.clone(), SUP | LINK, Some(format!("#fn-{name}").into()));
                span(&mut raw, r.start..r.start + 2, MARK, None);
                span(&mut raw, r.end - 1..r.end, MARK, None);
            }
            Event::SoftBreak | Event::HardBreak => {
                // The backslash that breaks a line is a mark.
                if text[r.start..].starts_with('\\') {
                    span(&mut raw, r.start..r.start + 1, MARK, None);
                }
                if let Some(h) = heading {
                    headings[h].text.push(' ');
                }
            }
            Event::Rule => {
                let i = line_of(&raw, r.start);
                let l = &mut raw[i];
                l.kind = Kind::Rule;
                l.quote = quote;
                l.depth = depth;
                if l.marker.is_none() {
                    l.prefix = lead(l, quote, usize::MAX);
                }
            }
            Event::TaskListMarker(done) => {
                let i = line_of(&raw, r.start);
                let l = &mut raw[i];
                let at = r.start + 1 - l.start;
                l.marker = Some((Marker::Task { at, done }, at));
                let mut p = r.end;
                if matches!(b.get(p), Some(b' ' | b'\t')) && p < l.end {
                    p += 1;
                }
                l.prefix = p - l.start;
            }
            _ => {}
        }
        last_end = r.end.max(last_end);
        // A start tag covers text that has not been read yet.
        if let Some(Open::Other | Open::Link { .. }) = open.last() {
            last_end = last_end.min(r.end);
        }
    }

    for i in defined {
        let q = raw[i].quote;
        let at = lead(&raw[i], q, 3);
        let l = &mut raw[i];
        if b.get(l.start + at) == Some(&b':') {
            let spaces = b[l.start + at + 1..l.end].iter().take(4).take_while(|c| matches!(c, b' ' | b'\t')).count();
            l.prefix = at + 1 + spaces;
        }
    }
    if extras.callouts {
        for (at, open) in foldable(text) {
            let i = line_of(&raw, at);
            if raw.get(i).is_some_and(|l| matches!(l.kind, Kind::Alert(_))) {
                raw[i].callout = Some(open);
            }
        }
    }
    let abbrs = if extras.abbreviations { abbreviation_lines(text, &mut raw) } else { Vec::new() };
    if extras.comments {
        comments(text, &mut raw, &mut headings);
    }

    for i in 0..raw.len() {
        let apart = |j: Option<usize>| j.and_then(|j| raw.get(j)).is_none_or(|l| l.kind != Kind::Para);
        if raw[i].kind == Kind::Para && raw[i].depth == 0 && raw[i].quote == 0 && text[raw[i].start..raw[i].end].trim().eq_ignore_ascii_case("[toc]") && apart(i.checked_sub(1)) && apart(Some(i + 1)) {
            raw[i].kind = Kind::Toc;
            raw[i].spans.clear();
        }
    }
    for l in &mut raw {
        if !matches!(l.kind, Kind::Para | Kind::Heading(_) | Kind::Row(RowKind::Header | RowKind::Body)) {
            continue;
        }
        let s = &text[l.start..l.end];
        for u in bare_urls(s, l.prefix) {
            let r = l.start + u.start..l.start + u.end;
            let taken = |x: &(Range<usize>, u32, Option<Rc<str>>)| x.1 & (CODE | LINK | HTML | IMAGE | code::COMMENT) != 0 && x.0.start < r.end && r.start < x.0.end;
            if !l.spans.iter().any(taken) {
                let to = &s[u];
                let to = if to.starts_with("http") {
                    to.into()
                } else if to.contains('@') {
                    format!("mailto:{to}")
                } else {
                    format!("http://{to}")
                };
                l.spans.push((r, LINK, Some(to.into())));
            }
        }
        let clear = |spans: &[(Range<usize>, u32, Option<Rc<str>>)], r: &Range<usize>| {
            let within = |x: &(Range<usize>, u32, Option<Rc<str>>)| x.1 & (CODE | HTML | IMAGE | MARK | code::COMMENT) != 0 && x.0.start < r.end && r.start < x.0.end;
            // Inside the address of a link counts as well: its marks cover it.
            !spans.iter().any(within)
        };
        if extras.highlight {
            for r in highlights(s, l.prefix) {
                let r = l.start + r.start..l.start + r.end;
                let (a, z) = (r.start..r.start + 2, r.end - 2..r.end);
                if clear(&l.spans, &a) && clear(&l.spans, &z) {
                    l.spans.push((r, HILITE, None));
                    l.spans.push((a, MARK, None));
                    l.spans.push((z, MARK, None));
                }
            }
        }
        if extras.scripts {
            for (c, f) in [('^', SUP), ('~', SUB)] {
                for r in scripts(s, l.prefix, c) {
                    let r = l.start + r.start..l.start + r.end;
                    let (a, z) = (r.start..r.start + 1, r.end - 1..r.end);
                    if clear(&l.spans, &a) && clear(&l.spans, &z) {
                        l.spans.push((r, f, None));
                        l.spans.push((a, MARK, None));
                        l.spans.push((z, MARK, None));
                    }
                }
            }
        }
        if extras.emoji {
            for (r, e) in emoji(s, l.prefix) {
                let r = l.start + r.start..l.start + r.end;
                let taken = |x: &(Range<usize>, u32, Option<Rc<str>>)| x.1 & LINK != 0 && x.2.as_ref().is_some_and(|u| u.contains(&text[r.clone()])) && x.0.start < r.end && r.start < x.0.end;
                if clear(&l.spans, &r) && !l.spans.iter().any(taken) {
                    let at = l.objects.partition_point(|o| o.0.start < r.start);
                    l.objects.insert(at, (r, What::Emoji(e)));
                }
            }
        }
    }

    if extras.notes {
        inline_notes(text, &mut raw);
    }
    if !abbrs.is_empty() {
        abbreviated(text, &mut raw, &abbrs);
    }

    shown::details(&mut raw, text);
    finish(text, raw, tables, headings, abbrs)
}

/// Bytes of quote marks and indent at the start of a line.
fn quote_lead(s: &[u8], quote: u8) -> usize {
    let mut i = 0;
    for _ in 0..quote {
        let mut j = i;
        while j < s.len() && matches!(s[j], b' ' | b'\t') {
            j += 1;
        }
        if s.get(j) != Some(&b'>') {
            break;
        }
        i = j + 1;
        if s.get(i) == Some(&b' ') {
            i += 1;
        }
    }
    while i < s.len() && matches!(s[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

/// Lines of the kinds that hold running words.
fn words_line(l: &Raw) -> bool {
    l.part == Part::None && matches!(l.kind, Kind::Para | Kind::Heading(_) | Kind::Row(RowKind::Header | RowKind::Body))
}

/// Whether some span of these kinds touches `r`.
fn touches(l: &Raw, r: &Range<usize>, flags: u32) -> bool {
    l.spans.iter().any(|x| x.1 & flags != 0 && x.0.start < r.end && r.start < x.0.end)
}

/// A line that says what an abbreviation stands for, `*[HTML]: Hyper Text Markup Language`.
fn abbreviation(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix("*[")?;
    let (name, after) = rest.split_once("]:")?;
    let what = after.trim();
    (!name.is_empty() && !name.trim().is_empty() && !what.is_empty()).then_some((name, what))
}

/// Finds the lines that define abbreviations and sets them apart as notes.
fn abbreviation_lines(text: &str, raw: &mut [Raw]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in raw.iter_mut() {
        if l.kind != Kind::Para || l.part != Part::None || l.marker.is_some() {
            continue;
        }
        let from = (l.start + l.prefix).min(l.end);
        let Some((name, what)) = abbreviation(text[from..l.end].trim_end()) else { continue };
        if !out.iter().any(|a| a.0 == name) {
            out.push((name.to_owned(), what.to_owned()));
        }
        l.spans.clear();
        l.objects.clear();
        l.spans.push((from..l.end, code::COMMENT, None));
    }
    out
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Marks each whole word that is a defined abbreviation.
fn abbreviated(text: &str, raw: &mut [Raw], abbrs: &[(String, String)]) {
    for l in raw.iter_mut().filter(|l| words_line(l)) {
        let from = (l.start + l.prefix).min(l.end);
        let s = &text[from..l.end];
        let mut found: Vec<Range<usize>> = Vec::new();
        for (name, _) in abbrs {
            for (i, _) in s.match_indices(name.as_str()) {
                let r = from + i..from + i + name.len();
                let before = text[..r.start].chars().next_back().is_none_or(|c| !word_char(c));
                let after = text[r.end..].chars().next().is_none_or(|c| !word_char(c));
                if before && after && !touches(l, &r, CODE | HTML | IMAGE | LINK | MARK | INOTE | code::COMMENT) && !found.iter().any(|f| f.start < r.end && r.start < f.end) {
                    found.push(r);
                }
            }
        }
        l.spans.extend(found.into_iter().map(|r| (r, ABBR, None)));
    }
}

/// Where a `%%` in the line stands as a mark, and not in code or a link.
fn comment_marks(text: &str, l: &Raw) -> Vec<usize> {
    let from = (l.start + l.prefix).min(l.end);
    let s = &text.as_bytes()[from..l.end];
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < s.len() {
        if s[i] == b'%' && s[i + 1] == b'%' && (i == 0 || s[i - 1] != b'\\') && !touches(l, &(from + i..from + i + 2), CODE | HTML | IMAGE | LINK) {
            out.push(from + i);
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// Sets comments apart: `%% one line %%`, and lines between two `%%` that each
/// stand alone. A comment with no end is not one, so a stray `%%` hides nothing.
fn comments(text: &str, raw: &mut [Raw], headings: &mut Vec<Heading>) {
    let body = |l: &Raw| text[(l.start + l.prefix).min(l.end)..l.end].trim();
    let plain = |l: &Raw| l.part == Part::None && matches!(l.kind, Kind::Para | Kind::Blank | Kind::Heading(_));
    let mut done = vec![false; raw.len()];
    let mut i = 0;
    while i < raw.len() {
        if plain(&raw[i]) && body(&raw[i]) == "%%" {
            let end = (i + 1..raw.len()).take_while(|&k| plain(&raw[k])).find(|&k| body(&raw[k]).ends_with("%%"));
            if let Some(k) = end {
                for j in i..=k {
                    let l = &mut raw[j];
                    if l.kind != Kind::Blank {
                        l.kind = Kind::Para;
                    }
                    l.marker = None;
                    l.alert = 0;
                    l.cells.clear();
                    l.objects.clear();
                    l.spans.clear();
                    // A list marker stays out of it, and so does the indent.
                    l.prefix = quote_lead(&text.as_bytes()[l.start..l.end], l.quote);
                    let from = (l.start + l.prefix).min(l.end);
                    if from < l.end {
                        l.spans.push((from..l.end, code::COMMENT, None));
                    }
                    done[j] = true;
                    headings.retain(|h| h.line != j);
                }
                i = k + 1;
                continue;
            }
        }
        i += 1;
    }
    for (i, l) in raw.iter_mut().enumerate() {
        if done[i] || !words_line(l) {
            continue;
        }
        let marks = comment_marks(text, l);
        for pair in marks.as_chunks::<2>().0 {
            let r = pair[0]..pair[1] + 2;
            if r.len() <= 4 {
                continue;
            }
            l.spans.retain(|x| !(x.0.start >= r.start && x.0.end <= r.end));
            l.objects.retain(|o| o.0.end <= r.start || o.0.start >= r.end);
            l.spans.push((r, code::COMMENT, None));
        }
    }
}

/// Finds `^[a note]` in a line, with its brackets balanced and closed.
fn inline_notes(text: &str, raw: &mut [Raw]) {
    for l in raw.iter_mut().filter(|l| words_line(l)) {
        let from = (l.start + l.prefix).min(l.end);
        let s = &text[from..l.end];
        let b = s.as_bytes();
        let mut found: Vec<Range<usize>> = Vec::new();
        let mut i = 0;
        while i + 1 < b.len() {
            let r = from + i;
            if b[i] == b'^' && b[i + 1] == b'[' && (i == 0 || b[i - 1] != b'\\') && !touches(l, &(r..r + 2), CODE | HTML | IMAGE | LINK | code::COMMENT) {
                let (mut depth, mut j) = (0, i + 1);
                while j < b.len() {
                    match b[j] {
                        b'\\' => j += 1,
                        b'[' => depth += 1,
                        b']' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j < b.len() && !s[i + 2..j].trim().is_empty() {
                    found.push(from + i..from + j + 1);
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
        for r in found {
            l.spans.push((r, INOTE, None));
        }
    }
}

/// The text with what is inside `$$` blocks made plain, letter for letter, so
/// that nothing in there is taken for a list or for emphasis.
pub fn masked(text: &str) -> Cow<'_, str> {
    if !text.contains("$$") {
        return Cow::Borrowed(text);
    }
    let mut out: Option<Vec<u8>> = None;
    let mut fence: Option<(u8, usize)> = None;
    let mut open: Option<usize> = None;
    // The kind of HTML block the line is in: all raw text, no fence and no maths.
    let mut html: Option<u8> = None;
    // Whether the line before was paragraph text, which some HTML cannot break.
    let mut prose = false;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let (from, t) = (at, line.trim());
        at += line.len();
        if let Some(k) = html {
            if html_ends(k, line) {
                html = None;
            }
            continue;
        }
        if let Some(a) = open {
            if t.is_empty() {
                // Maths ends with its paragraph; this was something else.
                open = None;
            } else if t.ends_with("$$") {
                let z = from + line.trim_end().len() - 2;
                let o = out.get_or_insert_with(|| text.as_bytes().to_vec());
                for c in &mut o[a..z] {
                    if !c.is_ascii_whitespace() {
                        *c = b'x';
                    }
                }
                // White space at the start of a line could still mean code.
                open = None;
            }
            continue;
        }
        let mark = t.bytes().next().filter(|c| matches!(c, b'`' | b'~'));
        let run = mark.map_or(0, |m| t.bytes().take_while(|c| *c == m).count());
        let after = prose;
        prose = false;
        match fence {
            Some((m, n)) => {
                if mark == Some(m) && run >= n && t.len() == run {
                    fence = None;
                }
            }
            None if run >= 3 => fence = mark.map(|m| (m, run)),
            None if t.starts_with("$$") && !t[2..].contains("$$") => open = Some(from + line.find("$$").unwrap_or(0) + 2),
            None => match html_starts(line, after) {
                Some(k) if !html_ends(k, line) => html = Some(k),
                Some(_) => {}
                None => prose = !t.is_empty() && !t.starts_with('#'),
            },
        }
    }
    // Only ASCII letters were put in, whole characters at a time or byte by byte.
    out.map_or(Cow::Borrowed(text), |o| String::from_utf8(o).map_or(Cow::Borrowed(text), Cow::Owned))
}

/// The kind of HTML block, 1 to 7 as CommonMark numbers them, that `line`
/// starts; `prose` says the line before was paragraph text, which kind 7 cannot break.
fn html_starts(line: &str, prose: bool) -> Option<u8> {
    let lead = line.bytes().take_while(|c| *c == b' ').count();
    let t = line[lead..].trim_end_matches(['\n', '\r']);
    if lead > 3 || !t.starts_with('<') {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let b = lower.as_bytes();
    // A tag name ends at white space, `>`, `/>` or the end of the line.
    let named = |n: &str, at: usize| {
        lower[at..].starts_with(n)
            && match &lower[at + n.len()..] {
                "" => true,
                r => r.starts_with([' ', '\t', '>']) || r.starts_with("/>"),
            }
    };
    if ["script", "pre", "style", "textarea"].iter().any(|n| named(n, 1)) {
        return Some(1);
    }
    if t.starts_with("<!--") {
        return Some(2);
    }
    if t.starts_with("<?") {
        return Some(3);
    }
    if t.starts_with("<![CDATA[") {
        return Some(5);
    }
    if b.get(1) == Some(&b'!') && b.get(2).is_some_and(u8::is_ascii_alphabetic) {
        return Some(4);
    }
    const BLOCK: [&str; 62] = [
        "address",
        "article",
        "aside",
        "base",
        "basefont",
        "blockquote",
        "body",
        "caption",
        "center",
        "col",
        "colgroup",
        "dd",
        "details",
        "dialog",
        "dir",
        "div",
        "dl",
        "dt",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "frame",
        "frameset",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "head",
        "header",
        "hr",
        "html",
        "iframe",
        "legend",
        "li",
        "link",
        "main",
        "menu",
        "menuitem",
        "nav",
        "noframes",
        "ol",
        "optgroup",
        "option",
        "p",
        "param",
        "search",
        "section",
        "summary",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "title",
        "tr",
        "track",
        "ul",
    ];
    let at = if b.get(1) == Some(&b'/') { 2 } else { 1 };
    if BLOCK.iter().any(|n| named(n, at)) {
        return Some(6);
    }
    (!prose && whole_tag(t.trim_end())).then_some(7)
}

/// Whether `t` is one whole open or closing tag and nothing else.
fn whole_tag(t: &str) -> bool {
    let b = t.as_bytes();
    let name = |i: usize| if b.get(i).is_some_and(u8::is_ascii_alphabetic) { i + 1 + b[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'-').count() } else { 0 };
    let space = |i: usize| i + b[i..].iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
    if t.starts_with("</") {
        let i = name(2);
        return i > 0 && space(i) + 1 == b.len() && b[b.len() - 1] == b'>';
    }
    let mut i = name(1);
    if i == 0 {
        return false;
    }
    loop {
        let s = space(i);
        // An attribute needs white space before it.
        let n = if s > i && b.get(s).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'_' | b':')) {
            s + 1 + b[s + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'-')).count()
        } else {
            0
        };
        if n == 0 {
            i = s;
            break;
        }
        i = n;
        let e = space(i);
        if b.get(e) != Some(&b'=') {
            continue;
        }
        let v = space(e + 1);
        i = match b.get(v) {
            Some(q @ (b'"' | b'\'')) => match b[v + 1..].iter().position(|c| c == q) {
                Some(p) => v + p + 2,
                None => return false,
            },
            Some(_) => {
                let p = b[v..].iter().take_while(|c| !c.is_ascii_whitespace() && !matches!(c, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')).count();
                if p == 0 {
                    return false;
                }
                v + p
            }
            None => return false,
        };
    }
    if b.get(i) == Some(&b'/') {
        i += 1;
    }
    b.get(i) == Some(&b'>') && i + 1 == b.len()
}

/// Whether `line` ends an HTML block of kind `k`.
fn html_ends(k: u8, line: &str) -> bool {
    match k {
        1 => {
            let lower = line.to_ascii_lowercase();
            ["</script>", "</pre>", "</style>", "</textarea>"].iter().any(|e| lower.contains(e))
        }
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => line.trim().is_empty(),
    }
}

/// The direction of the first letter that has one.
pub fn right_to_left(s: &str) -> Option<bool> {
    s.chars().find_map(|c| match c {
        '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}' => Some(true),
        c if c.is_alphabetic() => Some(false),
        _ => None,
    })
}

fn odd(s: &str) -> bool {
    let turned = |c: char| right_to_left(c.encode_utf8(&mut [0; 4])) == Some(true);
    !s.is_ascii() && s.chars().zip(s.chars().skip(1)).any(|(a, b)| turned(a) && matches!(b, '\u{900}'..='\u{109F}' | '\u{1700}'..='\u{1CFF}'))
}

fn finish(text: &str, raw: Vec<Raw>, tables: Vec<Table>, headings: Vec<Heading>, abbrs: Vec<(String, String)>) -> Parsed {
    let mut lines = Vec::with_capacity(raw.len());
    let mut starts = Vec::with_capacity(raw.len());
    let mut at = 0;
    let mut rtl = false;
    for l in raw {
        let s = &text[l.start..l.end];
        let map: Option<Vec<u32>> = (!s.is_ascii()).then(|| {
            let mut m = vec![0; s.len() + 1];
            let mut u = 0;
            for (i, c) in s.char_indices() {
                m[i..i + c.len_utf8()].fill(u);
                u += c.len_utf16() as u32;
            }
            m[s.len()] = u;
            m
        });
        let to = |i: usize| map.as_ref().map_or(i, |m| m[i] as usize);
        let rel = |r: &Range<usize>| to(r.start - l.start)..to(r.end - l.start);
        let len = to(s.len());

        let mut cuts: Vec<usize> = l.spans.iter().flat_map(|(r, ..)| [r.start, r.end]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut runs: Vec<Run> = Vec::new();
        // Spans in the order they start, so only the open ones are looked at.
        let mut spans: Vec<&(Range<usize>, u32, Option<Rc<str>>)> = l.spans.iter().collect();
        spans.sort_by_key(|x| x.0.start);
        let mut next = 0;
        let mut live: Vec<&(Range<usize>, u32, Option<Rc<str>>)> = Vec::new();
        for w in cuts.windows(2) {
            live.retain(|x| x.0.end > w[0]);
            while next < spans.len() && spans[next].0.start <= w[0] {
                live.push(spans[next]);
                next += 1;
            }
            let flags = live.iter().fold(0, |f, x| f | x.1);
            if flags != 0 {
                let link = live.iter().rev().find_map(|x| x.2.clone());
                runs.push(Run { range: rel(&(w[0]..w[1])), flags, link });
            }
        }
        let marker = l.marker.map(|(m, _)| match m {
            Marker::Task { at, done } => Marker::Task { at: to(at), done },
            m => m,
        });
        let tight = lines.last().is_some_and(|p: &Line| matches!(p.kind, Kind::Heading(_) | Kind::Underline));
        let words = !matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Html | Kind::Meta);
        if words && !matches!(l.kind, Kind::Row(RowKind::Body | RowKind::Delimiter)) {
            rtl = right_to_left(s.get(l.prefix..).unwrap_or_default()).unwrap_or(rtl);
        }
        let rtl = rtl && words;
        lines.push(Line {
            objects: l.objects.into_iter().map(|(r, what)| Object { range: rel(&r), what }).collect(),
            tight,
            full: len + (l.next - l.end),
            len,
            kind: l.kind,
            depth: l.depth,
            quote: l.quote,
            part: l.part,
            rtl,
            odd: odd(s),
            mixed: !s.is_ascii() && s.chars().any(|c| right_to_left(c.encode_utf8(&mut [0; 4])) == Some(true)),
            alert: l.alert,
            callout: l.callout,
            holds: l.holds,
            shown: l.shown,
            align: l.align,
            prefix: to(l.prefix.min(s.len())),
            marker,
            runs,
            cells: l.cells.into_iter().map(|(o, i, task)| CellSpan { outer: to(o.start)..to(o.end), inner: to(i.start)..to(i.end), task }).collect(),
        });
        starts.push(at);
        at += len + (l.next - l.end);
    }
    Parsed { lines, starts, tables, headings, toc: None, abbrs }
}

/// The source of a picture at another size, in per cent of its own.
pub fn resized(p: &Picture, zoom: u32) -> String {
    if zoom == 100 && !p.src.contains([' ', '(', ')', '<', '>']) && !p.alt.contains([']', '[']) {
        return format!("![{}]({})", p.alt, p.src);
    }
    let safe = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let size = if zoom == 100 { String::new() } else { format!(" style=\"zoom:{zoom}%\"") };
    format!("<img src=\"{}\" alt=\"{}\"{size}>", safe(&p.src), safe(&p.alt))
}

/// A value from the front matter, such as `typora-root-url`.
pub fn front_matter(text: &str, key: &str) -> Option<String> {
    let body = text.strip_prefix("---")?.split_once('\n')?.1;
    for l in body.lines().take_while(|l| !matches!(l.trim_end(), "---" | "...")) {
        if let Some(v) = l.strip_prefix(key).and_then(|v| v.strip_prefix(':')) {
            return Some(v.trim().trim_matches(['"', '\'']).to_owned()).filter(|v| !v.is_empty());
        }
    }
    None
}

/// What a line of front matter is drawn as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaPart {
    /// The `---` that opens or closes the block: quiet.
    Fence,
    /// A line with a key; the key, in UTF-16 units from the line's start, is bold.
    Key(Range<usize>),
    /// A value that goes on, a list item, a comment, a blank line.
    Plain,
}

/// How one line of front matter, without its ending, is set. Only the look
/// depends on it; the text is never changed.
pub fn meta_part(line: &str) -> MetaPart {
    let t = line.trim_end();
    if matches!(t, "---" | "...") {
        return MetaPart::Fence;
    }
    let mut at = line.len() - line.trim_start().len();
    // `- key: value`, a list of maps.
    while let Some(rest) = line[at..].strip_prefix("- ") {
        at += 2 + rest.len() - rest.trim_start().len();
    }
    let rest = &line[at..];
    let Some((key, after)) = rest.split_once(':') else { return MetaPart::Plain };
    let ok = !key.is_empty() && !key.starts_with(['#', '"', '\'']) && !key.contains(char::is_whitespace) && (after.is_empty() || after.starts_with([' ', '\t']));
    if !ok {
        return MetaPart::Plain;
    }
    let from = line[..at].encode_utf16().count();
    MetaPart::Key(from..from + key.encode_utf16().count())
}

/// Words a reader sees: no marks, no link addresses.
pub fn words(text: &str, parsed: &Parsed) -> usize {
    let mut count = 0;
    let units: Vec<u16> = text.encode_utf16().collect();
    for (l, start) in parsed.lines.iter().zip(&parsed.starts) {
        if matches!(l.kind, Kind::Blank | Kind::Fence { .. } | Kind::Rule | Kind::Toc | Kind::Underline | Kind::Row(RowKind::Delimiter) | Kind::Meta) {
            continue;
        }
        let mut shown = String::new();
        let mut at = l.prefix;
        let mut take = |r: Range<usize>| {
            if r.start < r.end {
                shown.push_str(&String::from_utf16_lossy(&units[start + r.start..start + r.end]));
            }
        };
        // A comment is not words of the page.
        for m in l.runs.iter().filter(|r| r.flags & MARK != 0 || r.flags & code::COMMENT != 0 && !matches!(l.kind, Kind::Code { .. })) {
            take(at..m.range.start);
            at = at.max(m.range.end);
        }
        take(at..l.len);
        let row = !l.cells.is_empty();
        count += words_in(&if row { shown.replace('|', " ") } else { shown });
    }
    count
}

/// Words in plain text. A Chinese or Japanese character counts as one.
pub fn words_in(s: &str) -> usize {
    let wide = |c: char| matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}');
    let own = s.chars().filter(|c| wide(*c)).count();
    own + s.split(|c: char| c.is_whitespace() || wide(c)).filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_lines_are_set_by_their_part() {
        use MetaPart::*;
        assert_eq!(meta_part("---"), Fence);
        assert_eq!(meta_part("--- "), Fence);
        assert_eq!(meta_part("title: Hello"), Key(0..5));
        assert_eq!(meta_part("tags:"), Key(0..4));
        assert_eq!(meta_part("  nested: 1"), Key(2..8));
        assert_eq!(meta_part("- name: a"), Key(2..6));
        assert_eq!(meta_part("é: 1"), Key(0..1));
        assert_eq!(meta_part("url: http://x.y"), Key(0..3));
        assert_eq!(meta_part("- plain item"), Plain);
        assert_eq!(meta_part("# comment: no"), Plain);
        assert_eq!(meta_part("some words: here"), Plain);
        assert_eq!(meta_part("http://x.y"), Plain);
        assert_eq!(meta_part(""), Plain);
    }

    fn shown(src: &str) -> Vec<String> {
        let p = parse(src);
        let u: Vec<u16> = src.encode_utf16().collect();
        p.lines
            .iter()
            .zip(&p.starts)
            .map(|(l, s)| (l.prefix..l.len).filter(|i| !l.runs.iter().any(|r| r.flags & MARK != 0 && r.range.contains(i))).map(|i| u[s + i]).collect::<Vec<_>>())
            .map(|v| String::from_utf16_lossy(&v))
            .collect()
    }

    fn runs(src: &str) -> String {
        let p = parse(src);
        let u: Vec<u16> = src.encode_utf16().collect();
        let mut out = Vec::new();
        for (l, at) in p.lines.iter().zip(&p.starts) {
            for r in &l.runs {
                let t = String::from_utf16_lossy(&u[at + r.range.start..at + r.range.end]);
                out.push(format!("{t}:{}{}", r.flags, r.link.as_ref().map(|l| format!("({l})")).unwrap_or_default()));
            }
        }
        out.join(" ")
    }

    #[test]
    fn reads_more_than_the_basics() {
        assert_eq!(runs("a ==b== c == d == `==x==`"), "==:384 b:256 ==:384 `:136 ==x==:8 `:136");
        assert_eq!(runs("H<sub>2</sub>O <kbd>é</kbd> <x>"), "<sub>:1152 2:1024 </sub>:1152 <kbd>:4224 é:4096 </kbd>:4224 <x>:32");
        assert_eq!(runs("www.a.b, x@y.zz (www.c.d)"), "www.a.b:16(http://www.a.b) x@y.zz:16(mailto:x@y.zz) www.c.d:16(http://www.c.d)");
        assert_eq!(runs("a[^n]\n\n[^n]: b"), "[^:656(#fn-n) n:528(#fn-n) ]:656(#fn-n)");
        let p = parse("> [!WARNING]\n> hot\n\n[^n]: b\n\n    more\n\n:tada: a:b:c :no: 10:30:20<br>x");
        assert_eq!((p.lines[0].kind, p.lines[1].alert, p.lines[1].kind), (Kind::Alert(3), 4, Kind::Para));
        assert_eq!((p.lines[3].marker.clone(), p.lines[3].prefix, p.lines[5].depth), (Some(Marker::Note("n".into())), 6, 1));
        assert_eq!(p.lines[7].objects, [Object { range: 0..6, what: What::Emoji("🎉") }, Object { range: 26..30, what: What::Break }]);
        let p = parse_with("x^2^ H~2~ ~~no~~", Extras { scripts: true, ..Extras::default() });
        assert!(p.lines[0].runs.iter().any(|r| r.flags == SUP) && p.lines[0].runs.iter().any(|r| r.flags == SUB) && p.lines[0].runs.iter().any(|r| r.flags == STRIKE));
    }

    #[test]
    fn only_the_marks_of_the_span_with_the_cursor_show() {
        let p = parse("**Rule:** read the chapter and *this* too");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert_eq!(marks.len(), 4);
        // On "chapter" no mark shows.
        let at = 20;
        assert!(marks.iter().all(|m| !pair_live(l, *m, at)));
        // In or beside "Rule:" its two marks show, and not those of "this".
        for c in [0, 2, 7, 9] {
            let shown: Vec<bool> = marks.iter().map(|m| pair_live(l, *m, c)).collect();
            assert_eq!(shown, [true, true, false, false], "caret {c}");
        }
        let c = 32;
        let shown: Vec<bool> = marks.iter().map(|m| pair_live(l, *m, c)).collect();
        assert_eq!(shown, [false, false, true, true]);
    }

    #[test]
    fn a_link_keeps_its_marks_until_the_cursor_is_on_it() {
        let p = parse("see [Catchword](https://krishg.com) here");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert!(!marks.is_empty());
        assert!(marks.iter().all(|m| !pair_live(l, *m, 1)), "on see");
        let on = l.runs.iter().find(|r| r.flags & LINK != 0).unwrap().range.start + 2;
        assert!(marks.iter().all(|m| pair_live(l, *m, on)), "on the link");
        assert!(marks.iter().all(|m| !pair_live(l, *m, l.len.saturating_sub(1))), "on here");
    }

    #[test]
    fn a_key_keeps_its_tags_until_the_cursor_is_on_it() {
        let p = parse("Press <kbd>S</kbd> then keep writing");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().all(|m| !pair_live(l, *m, 1)), "on Press");
        let on = l.runs.iter().find(|r| r.flags & KEY != 0 && r.flags & MARK == 0).unwrap().range.start;
        assert!(marks.iter().all(|m| pair_live(l, *m, on)), "on the key");
        assert!(marks.iter().all(|m| !pair_live(l, *m, l.len.saturating_sub(1))), "on writing");
    }

    #[test]
    fn code_and_scripts_keep_their_marks_until_the_cursor_is_on_them() {
        let p = parse("see `tick` and H<sub>2</sub>O and x<sup>2</sup> too");
        let l = &p.lines[0];
        let marks: Vec<(usize, u32)> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| (r.range.start, r.flags & !MARK)).collect();
        assert!(marks.iter().any(|(_, s)| *s & CODE != 0));
        assert!(marks.iter().any(|(_, s)| *s & SUB != 0));
        assert!(marks.iter().any(|(_, s)| *s & SUP != 0));
        assert!(marks.iter().all(|(m, _)| !pair_live(l, *m, 1)), "on see");
        let code = l.runs.iter().find(|r| r.flags & CODE != 0 && r.flags & MARK == 0).unwrap().range.start;
        let shown: Vec<bool> = marks.iter().map(|(m, _)| pair_live(l, *m, code)).collect();
        assert!(shown.iter().zip(&marks).all(|(on, (_, s))| *on == (*s & CODE != 0)), "on code");
        let sub = l.runs.iter().find(|r| r.flags & SUB != 0 && r.flags & MARK == 0).unwrap().range.start;
        let shown: Vec<bool> = marks.iter().map(|(m, _)| pair_live(l, *m, sub)).collect();
        assert!(shown.iter().zip(&marks).all(|(on, (_, s))| *on == (*s & SUB != 0)), "on sub");
    }

    #[test]
    fn a_triple_mark_pairs_up() {
        let p = parse("***x*** and more");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert_eq!(marks.len(), 4);
        assert!(marks.iter().all(|m| !pair_live(l, *m, 12)));
        // Nested marks stay with their own span: the outer italic at 0, both on x.
        let shown = |c| marks.iter().map(|m| pair_live(l, *m, c)).collect::<Vec<_>>();
        assert_eq!(shown(0), [true, false, false, true]);
        assert!(shown(3).iter().all(|x| *x), "on x");
        assert_eq!(shown(7), [true, false, false, true]);
    }

    #[test]
    fn inline_source_shows_only_for_the_span_the_caret_is_on() {
        let p = parse("**<kbd>S</kbd>**");
        let l = &p.lines[0];
        let marks: Vec<(usize, u32)> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| (r.range.start, r.flags & !MARK)).collect();
        let shown = |c| marks.iter().map(|(m, _)| pair_live(l, *m, c)).collect::<Vec<_>>();
        assert_eq!(shown(0), [true, false, false, true], "on the bold marks");
        assert!(shown(7).iter().all(|x| *x), "on the key");
        let p = parse("hello <kbd>S</kbd>");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert!(marks.iter().all(|m| pair_live(l, *m, 11)), "on the key");
        assert!(marks.iter().all(|m| !pair_live(l, *m, l.len)), "after the last tag");
        let p = parse("see ![alt](pic.png) here");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert!(marks.iter().all(|m| !pair_live(l, *m, 1)), "on see");
        assert!(marks.iter().all(|m| pair_live(l, *m, 6)), "on the picture");
        let p = parse("# Heading hashes stay");
        let l = &p.lines[0];
        assert!(pair_live(l, 0, 4), "heading hashes stay with the active heading");
        let p = parse("[Catchword](https://krishg.com)");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        assert!(marks.iter().all(|m| !pair_live(l, *m, l.len)), "after a trailing link");
    }

    #[test]
    fn two_spans_of_the_same_style_keep_their_own_marks() {
        fn shown(src: &str, caret: usize) -> Vec<bool> {
            let p = parse(src);
            let l = &p.lines[0];
            l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| pair_live(l, r.range.start, caret)).collect()
        }
        fn check(src: &str, first: &str, between: &str, second: &str) {
            let marks = shown(src, 0).len();
            assert!(marks >= 4, "{src}");
            let on_first = shown(src, src.find(first).unwrap());
            assert_eq!(on_first, [true, true].into_iter().chain(std::iter::repeat_n(false, marks - 2)).collect::<Vec<_>>(), "{src} on {first}");
            assert!(shown(src, src.find(between).unwrap()).iter().all(|x| !*x), "{src} on {between}");
            let on_second = shown(src, src.rfind(second).unwrap());
            assert_eq!(on_second, std::iter::repeat_n(false, marks - 2).chain([true, true]).collect::<Vec<_>>(), "{src} on {second}");
        }
        check("Press <kbd>S</kbd> and <kbd>T</kbd> end", "S", "and", "T");
        check("**boldone** and **boldtwo**", "boldone", "and", "boldtwo");
        check("`codeone` and `codetwo`", "codeone", "and", "codetwo");
        check("==hione== and ==hitwo==", "hione", "and", "hitwo");
        check("H<sub>2</sub>O and H<sub>3</sub>O", "2", "and", "3");
        let p = parse("Press <kbd>S</kbd> then keep writing");
        let l = &p.lines[0];
        let marks: Vec<usize> = l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| r.range.start).collect();
        let on = l.runs.iter().find(|r| r.flags & KEY != 0 && r.flags & MARK == 0).unwrap().range.start;
        assert!(marks.iter().all(|m| pair_live(l, *m, on)), "one key still pairs");
        assert!(marks.iter().all(|m| !pair_live(l, *m, 1)), "one key stays drawn off the span");
    }

    #[test]
    fn indented_items_keep_their_numbers() {
        let p = parse("   1. a\n   2. b\n");
        let n: Vec<_> = p.lines.iter().map(|l| (l.marker.clone(), l.prefix)).collect();
        assert_eq!(n[..2], [(Some(Marker::Number("1.".into())), 6), (Some(Marker::Number("2.".into())), 6)]);
    }

    #[test]
    fn knows_which_way_words_run() {
        let p = parse("# **שלום** x\n\nabc שלום\n\n- [x] 1 نص\n- 12\n\n```\nنص\n```\n\n| 1 |\n| - |\n| a |\n");
        assert_eq!(p.lines.iter().map(|l| u8::from(l.rtl)).collect::<Vec<_>>(), [1, 1, 0, 0, 1, 1, 1, 0, 0, 0, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn finds_maths_and_diagrams() {
        let m = |s: &str, d| What::Math(s.into(), d);
        let p = parse("It is $x^2$ and costs $5 or $6.\n\n$$a_b*c*d$$\n\n$$\n- a &= *b* \\\\\n    1. c\n$$\n\nafter *it*\n");
        assert_eq!(p.lines[0].objects, [Object { range: 6..11, what: m("x^2", false) }]);
        assert_eq!(p.lines[2].objects, [Object { range: 0..11, what: m("a_b*c*d", true) }]);
        assert_eq!(p.lines[4].objects, [Object { range: 0..2, what: m("- a &= *b* \\\\\n1. c", true) }]);
        assert_eq!(p.lines[4..8].iter().map(|l| l.part).collect::<Vec<_>>(), [Part::First, Part::Middle, Part::Middle, Part::Last]);
        assert_eq!((p.together(6), p.together(3), p.together(9)), (4..8, 3..4, 9..10));
        assert!(p.lines[5].runs.iter().all(|r| r.flags & ITALIC == 0) && p.lines[9].runs.iter().any(|r| r.flags & ITALIC != 0));
        let p = parse("```mermaid\ngraph TD\nA-->B\n```\n\n```mermaid\nstill typing\n\n```math\n");
        assert_eq!(p.lines[0].objects, [Object { range: 0..10, what: What::Diagram("mermaid".into(), "graph TD\nA-->B".into()) }]);
        assert_eq!(p.lines[5].part, Part::None);
        assert_eq!(parse("```math\nx\n```").lines[0].objects, [Object { range: 0..7, what: m("x", true) }]);
        // In code it stays code, and the text keeps its length.
        let p = parse("```\n$$\n- x\n$$\n```\n\n$$\nनमस्ते\n$$\n");
        assert!(p.lines[1].part == Part::None && p.lines[6].part == Part::First);
        for t in ["$$\nनमस्ते *é*\n$$", "$$ x\ny $$ z", "$$", "$$\n\n$$"] {
            assert_eq!(masked(t).len(), t.len());
        }
        assert!(parse_with("$x$", Extras { math: false, ..Extras::default() }).lines[0].objects.is_empty());
    }

    #[test]
    fn masks_maths_after_html() {
        // Whether the `- a` in `$$` was taken for maths and masked.
        let found = |t: &str| !masked(t).contains("- a");
        // A fence inside an HTML block is raw HTML; the block ends at the blank line (#43).
        let t = "<div>\n```\n</div>\n\n$$\n- a * b *\n$$\n";
        assert_eq!(masked(t), "<div>\n```\n</div>\n\n$$\nx x x x x\n$$\n");
        assert_eq!(parse(t).lines[4].part, Part::First);
        // The kinds that end on a line of their own.
        for t in ["<pre>\n```\n\n</pre>\n", "<!--\n~~~\n-->\n", "<?x\n```\n?>\n", "<!X\n```\n>\n", "<![CDATA[\n```\n]]>\n"] {
            assert!(found(&format!("{t}\n$$\n- a\n$$\n")), "{t}");
        }
        // A whole tag alone is a block, but not in the middle of a paragraph.
        assert!(found("<my-box class=\"a\">\n```\n\n$$\n- a\n$$\n"));
        assert!(!found("text\n<my-box>\n```\n\n$$\n- a\n$$\n"));
        // A real fence still hides maths, and so does a fence after the HTML block.
        assert!(!found("```\n$$\n- a\n$$\n```\n"));
        assert!(!found("<div>\n</div>\n\n```\n$$\n- a\n$$\n```\n"));
        // HTML with no fence: maths after it is found, and `$$` inside it is left alone.
        assert_eq!(masked("<div>\n$$\n- b\n$$\n</div>\n\n$$\n- a\n$$\n"), "<div>\n$$\n- b\n$$\n</div>\n\n$$\nx x\n$$\n");
        // Indented four spaces it is code, not HTML.
        assert!(!found("    <div>\n```\n\n$$\n- a\n$$\n```\n"));
    }

    #[test]
    fn counts_other_scripts() {
        assert_eq!(words_in("two words"), 2);
        assert_eq!(words_in("你好 world, おは"), 5);
        assert_eq!(words_in("नमस्ते दुनिया"), 2);
    }

    #[test]
    fn finds_pictures() {
        let p = parse("a ![b *c*](d%20e.png) é <img src='f.png' width=\"200\" alt=\"x &amp; y\"/>\n\n<p align=center>\n  <img src=g.svg style=\"zoom:50%;height:20px\">\n</p>\n");
        let pics: Vec<_> = p
            .lines
            .iter()
            .flat_map(|l| &l.objects)
            .map(|o| {
                (
                    o.range.clone(),
                    match &o.what {
                        What::Picture(p) => (**p).clone(),
                        _ => unreachable!(),
                    },
                )
            })
            .collect();
        assert_eq!(pics.len(), 3);
        assert_eq!((pics[0].0.clone(), pics[0].1.src.as_str(), pics[0].1.alt.as_str()), (2..21, "d%20e.png", "b *c*"));
        assert_eq!(pics[1].1, Picture { src: "f.png".into(), alt: "x & y".into(), width: Some(Measure::Points(200)), ..Picture::default() });
        assert_eq!(pics[1].0.start, 24);
        assert_eq!((pics[2].1.zoom, pics[2].1.height), (Some(50), Some(Measure::Points(20))));
        let small = resized(&pics[1].1, 50);
        assert_eq!(small, r#"<img src="f.png" alt="x &amp; y" style="zoom:50%">"#);
        assert!(matches!(&parse(&small).lines[0].objects[0].what, What::Picture(p) if p.zoom == Some(50) && p.alt == "x & y"));
        assert_eq!(front_matter("---\ntypora-root-url: ../x\n---\n", "typora-root-url").as_deref(), Some("../x"));
    }

    fn kinds(text: &str) -> Vec<Kind> {
        parse(text).lines.iter().map(|l| l.kind).collect()
    }

    #[test]
    fn front_matter_is_only_at_the_top() {
        let meta = |k: &[Kind]| k.iter().filter(|k| **k == Kind::Meta).count();
        assert_eq!(meta(&kinds("---\ntitle: a\n---\n\nhi\n")), 3);
        assert_eq!(meta(&kinds("hi\n\n---\ntitle: a\n---\n")), 0);
        assert_eq!(meta(&kinds("\n---\ntitle: a\n---\n")), 0);
        // A block at the top stays front matter when another comes later.
        let k = kinds("---\ntitle: a\n---\n\nhi\n\n---\nb: c\n---\n");
        assert_eq!(meta(&k), 3);
        assert_eq!(k[..3], [Kind::Meta; 3]);
        assert_eq!(kinds("hi\n\n---\ntitle: a\n---\n")[2], Kind::Rule);
    }

    #[test]
    fn blanking_front_matter_keeps_every_byte_in_place() {
        let tail = "\n# Head\n\nwords\n\n---\nb: c\n---\n";
        let (plain, wide) = (kinds(&format!("---\ntitle: ab\n---\n{tail}")), kinds(&format!("---\ntitle: éü日\n---\n{tail}")));
        assert_eq!(plain, wide);
        assert!(wide.contains(&Kind::Para) && wide.iter().any(|k| matches!(k, Kind::Heading(_))));
        assert_eq!(parse(&format!("---\ntitle: éü日\n---\n{tail}")).headings.len(), parse(&format!("---\ntitle: ab\n---\n{tail}")).headings.len());
    }

    #[test]
    fn a_later_part_has_no_front_matter() {
        let extras = Extras::default();
        let text = "---\ntitle: a\n---\nafter\n";
        let top = parse_part(text, "", extras);
        assert_eq!(top.lines.iter().filter(|l| l.kind == Kind::Meta).count(), 3);
        // A part that starts further in is read after a blank line.
        let later = parse_part(text, "\n", extras);
        assert_eq!(later.lines.len(), top.lines.len());
        assert!(later.lines.iter().all(|l| l.kind != Kind::Meta));
    }

    #[test]
    fn hides_marks() {
        assert_eq!(shown("# Hi **you** `x` ##"), ["Hi you x"]);
        assert_eq!(shown("a [b *c*](http://d) \\*e"), ["a b c *e"]);
        assert_eq!(shown("~~a~~ ~b~ <https://x.y>"), ["a b https://x.y"]);
        assert_eq!(shown("> - [x] नमस्ते **दुनिया** 👩🏽‍💻"), ["नमस्ते दुनिया 👩🏽‍💻"]);
        assert_eq!(shown("**a\nb**"), ["a", "b"]);
        assert_eq!(shown("#"), ["#"]);
        assert_eq!(shown("[](x)"), ["[](x)"]);
        assert_eq!(shown("a *b \\* c* d"), ["a b * c d"]);
    }

    #[test]
    fn a_task_box_typed_at_the_end_is_a_task() {
        let task = |done| Some(Marker::Task { at: 3, done });
        assert_eq!(parse("- [ ]").lines[0].marker, task(false));
        assert_eq!(parse("- [x]").lines[0].marker, task(true));
        assert_eq!(parse("- [X]").lines[0].marker, task(true));
        assert_eq!(parse("- [ ] ").lines[0].marker, task(false));
        let p = parse("- a\n- [ ]");
        assert_eq!(p.lines.len(), 2);
        assert_eq!(p.lines[1].marker, task(false));
        assert_eq!(p.lines[1].prefix, 5);
        assert_eq!(parse("> - [ ]").lines[0].marker, Some(Marker::Task { at: 5, done: false }));
        // Not a box: no list item, or more than a box.
        assert_eq!(parse("[ ]").lines[0].marker, None);
        assert_eq!(parse("-[ ]").lines[0].marker, None);
        assert_eq!(parse("- [ ]x").lines[0].marker, Some(Marker::Bullet));
    }

    #[test]
    fn list_items_and_tasks() {
        let p = parse("- [ ] a\n  - [x] b\n    more\n12. c\n- \n");
        assert_eq!(p.lines[0].marker, Some(Marker::Task { at: 3, done: false }));
        assert_eq!(p.lines[1].marker, Some(Marker::Task { at: 5, done: true }));
        assert_eq!((p.lines[1].depth, p.lines[2].depth), (2, 2));
        assert_eq!(p.lines[2].prefix, 4);
        assert_eq!(p.lines[3].marker, Some(Marker::Number("12.".into())));
        assert_eq!(p.lines[4].marker, Some(Marker::Bullet));
    }

    #[test]
    fn table_cells() {
        let p = parse("| Done | `a\\|b` |\n| :-- | --: |\n| [ ] | é |\n| [x] |\n");
        assert_eq!(p.tables.len(), 1);
        assert_eq!(p.tables[0].lines, 0..4);
        assert_eq!(p.tables[0].aligns, [Align::Left, Align::Right]);
        assert_eq!(p.lines[0].cells.len(), 2);
        assert_eq!(p.lines[2].cells[0].task, Some(false));
        assert_eq!(p.lines[2].cells[1].inner, 8..9);
        assert_eq!(p.lines[3].cells[0].task, Some(true));
        assert!(p.lines[0].runs.iter().any(|r| r.range == (11..12) && r.flags & MARK != 0));
        assert!(parse("| a | b |\n| - |\n").tables.is_empty());
    }

    #[test]
    fn urls() {
        let p = parse("see https://a.b/c_d?e=1&f=2. (http://x.y/z) `http://no`\n");
        let l: Vec<_> = p.lines[0].runs.iter().filter_map(|r| r.link.as_deref()).collect();
        assert_eq!(l, ["https://a.b/c_d?e=1&f=2", "http://x.y/z"]);
    }

    #[test]
    fn lengths_add_up() {
        for s in ["", "a", "a\n", "\r\n\r\na\rb", "é\u{2028}x\n👍", "\0\n```\nx"] {
            let p = parse(s);
            assert_eq!(p.lines.iter().map(|l| l.full).sum::<usize>(), s.encode_utf16().count(), "{s:?}");
        }
    }

    #[test]
    fn code_and_quotes() {
        let p = parse("```rust\nfn\n```\n\n> q\n> > r\n\n- a\n\n  ```\n    x\n  ```\n");
        assert_eq!(p.lines[0].kind, Kind::Fence { open: true });
        assert_eq!(p.lines[1].kind, Kind::Code { first: true, last: true });
        assert_eq!(p.lines[2].kind, Kind::Fence { open: false });
        assert_eq!((p.lines[4].quote, p.lines[5].quote), (1, 2));
        assert_eq!(p.lines[10].prefix, 2);
    }

    #[test]
    fn code_lines_are_numbered_in_their_block() {
        let p = parse("```rust\na\nb\n\nc\n```\n\n```\nx\n```\n\n    y\n    z\n");
        let n = |i: usize| code_number(|j| p.lines.get(j).map(|l| l.kind), i);
        let all: Vec<_> = (0..p.lines.len()).map(n).collect();
        assert_eq!(all[..6], [None, Some(1), Some(2), Some(3), Some(4), None]);
        assert_eq!(all[7..10], [None, Some(1), None]);
        assert_eq!(all[11..13], [Some(1), Some(2)]);
    }

    #[test]
    fn a_code_block_is_copied_without_its_fences() {
        let src = "```rust\nlet a = 1;\nlet b = 2;\n```\n";
        let p = parse(src);
        let span = code_span(&p, 1).expect("the first line of code");
        assert_eq!(span, 1..3);
        assert_eq!(code_text(src, &p, span), "let a = 1;\nlet b = 2;");
        // A fence finds the block beside it.
        assert_eq!(code_span(&p, 0), Some(1..3));
        assert_eq!(code_span(&p, 3), Some(1..3));
        // Words outside a block are not a block.
        let p = parse("hello\n");
        assert_eq!(code_span(&p, 0), None);
    }

    #[test]
    fn a_code_block_in_a_list_is_copied_without_its_indent() {
        let src = "- item\n\n  ```\n    x\n    y\n  ```\n";
        let p = parse(src);
        let i = p.lines.iter().position(|l| matches!(l.kind, Kind::Code { first: true, .. })).unwrap();
        let span = code_span(&p, i).unwrap();
        assert_eq!(code_text(src, &p, span), "  x\n  y");
    }

    #[test]
    fn an_indented_code_block_is_copied_without_the_indent_that_makes_it_code() {
        let src = "    y\n    z\n";
        let p = parse(src);
        let span = code_span(&p, 0).unwrap();
        assert_eq!(code_text(src, &p, span), "y\nz");
    }

    #[test]
    fn word_count() {
        let s = "# One two\n\n- [ ] [three](http://x) **four**\n";
        assert_eq!(words(s, &parse(s)), 4);
    }

    #[test]
    fn five_thousand_lines_parse_fast() {
        let s = "- [ ] some **bold** text with `code` and a [link](https://example.com/x)\n".repeat(5000);
        let t = std::time::Instant::now();
        let p = parse(&s);
        assert_eq!(p.lines.len(), 5001);
        eprintln!("parsed in {:?}", t.elapsed());
    }

    /// Odd input must never panic: the parser runs on every keystroke.
    #[test]
    fn survives_noise() {
        let parts = [
            "*", "**", "_", "`", "```", "~~", "[", "](", ")", "|", "\n", "\r\n", "- ", "[ ] ", "# ", "> ", "\t", "    ", "é", "👍", "नि", "<b>", "\\", "1. ", "---", "a", " ", "| - |", "![",
            "http://x",
        ];
        let mut seed = 7u64;
        for _ in 0..30_000 {
            let mut s = String::new();
            for _ in 0..14 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push_str(parts[(seed % parts.len() as u64) as usize]);
            }
            let p = parse(&s);
            assert_eq!(p.lines.iter().map(|l| l.full).sum::<usize>(), s.encode_utf16().count());
            for l in &p.lines {
                assert!(l.prefix <= l.len, "{s:?}");
                for r in &l.runs {
                    assert!(r.range.start <= r.range.end && r.range.end <= l.len, "{s:?}");
                }
            }
            words(&s, &p);
        }
    }

    fn on(s: &str) -> Parsed {
        parse_with(s, Extras::default())
    }

    fn word(l: &Line, s: &str, flag: u32) -> Option<String> {
        let u: Vec<u16> = s.encode_utf16().collect();
        l.runs.iter().find(|r| r.flags & flag != 0).map(|r| String::from_utf16_lossy(&u[r.range.clone()]))
    }

    #[test]
    fn a_definition_list_is_drawn_as_a_term_and_its_meaning() {
        let s = "Apple\n: A fruit\n    and more\n\nPear\n\n:   Another\n";
        let p = on(s);
        assert_eq!(word(&p.lines[0], s, TERM).as_deref(), Some("Apple"));
        // The colon is a mark of the line's start, not shown; the meaning is set in.
        assert_eq!((p.lines[1].prefix, p.lines[1].depth, p.lines[0].depth), (2, 1, 0));
        assert_eq!((p.lines[2].prefix, p.lines[2].depth), (4, 1));
        assert_eq!((p.lines[6].prefix, p.lines[6].depth), (4, 1));
        assert!(p.lines.iter().all(|l| l.kind == Kind::Para || l.kind == Kind::Blank));
        // Off, a paragraph as before.
        let p = parse_with(s, Extras { definitions: false, ..Extras::default() });
        assert!(p.lines.iter().all(|l| l.runs.is_empty() && l.depth == 0));
    }

    #[test]
    fn an_abbreviation_is_known_where_it_stands() {
        let s = "The HTML, not HTMLS or `HTML`.\n\n*[HTML]: Hyper Text Markup Language\n";
        let p = on(s);
        assert_eq!(p.abbrs, [("HTML".to_owned(), "Hyper Text Markup Language".to_owned())]);
        assert_eq!(p.lines[0].runs.iter().filter(|r| r.flags & ABBR != 0).count(), 1);
        assert_eq!(word(&p.lines[0], s, ABBR).as_deref(), Some("HTML"));
        // The line that says it is a note, and the file is as it was.
        assert!(p.lines[2].runs.iter().all(|r| r.flags == code::COMMENT));
        assert_eq!(p.lines[2].runs[0].range, 0..p.lines[2].len);
        assert!(parse_with(s, Extras { abbreviations: false, ..Extras::default() }).lines.iter().all(|l| l.runs.iter().all(|r| r.flags & (ABBR | code::COMMENT) == 0)));
    }

    #[test]
    fn a_note_in_the_line_is_one_run() {
        let s = "a^[one [two] three] b ^[open\n`^[c]` \\^[d]";
        let p = on(s);
        assert_eq!(word(&p.lines[0], s, INOTE).as_deref(), Some("^[one [two] three]"));
        assert_eq!(p.lines[0].runs.iter().filter(|r| r.flags & INOTE != 0).count(), 1);
        assert!(p.lines[1].runs.iter().all(|r| r.flags & INOTE == 0));
    }

    #[test]
    fn a_comment_is_dimmed_and_hides_nothing_else() {
        let s = "a %% *b* :tada: == c %% d ==e==\n\n%%\n# not a heading\n- not a list\n%%\n\n`%%` x %%\n\n%%\nnever ends\n\n# Real\n";
        let p = on(s);
        assert_eq!(word(&p.lines[0], s, code::COMMENT).as_deref(), Some("%% *b* :tada: == c %%"));
        assert!(p.lines[0].objects.is_empty());
        assert_eq!(p.lines[0].runs.iter().filter(|r| r.flags & HILITE != 0 && r.flags & MARK == 0).count(), 1);
        for i in 2..=5 {
            assert_eq!((p.lines[i].kind, p.lines[i].marker.is_none()), (Kind::Para, true), "{i}");
        }
        assert_eq!(p.lines[3].runs[0].flags, code::COMMENT);
        assert_eq!(p.headings.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["Real"]);
        // Nothing to end it, so nothing is a comment; nor is a lone pair in code.
        assert!(p.lines[7].runs.iter().all(|r| r.flags & code::COMMENT == 0));
        assert!(p.lines[9..].iter().all(|l| l.runs.iter().all(|r| r.flags & code::COMMENT == 0)));
    }

    #[test]
    fn a_callout_that_folds_says_so() {
        let s = "> [!NOTE]-\n> a\n\n> [!TIP]+ \n> b\n\n> [!NOTE]\n> c\n\n```\n> [!NOTE]-\n```\n\n> [!NOTE]- title\n";
        let p = on(s);
        let got: Vec<(Kind, Option<bool>)> = p.lines.iter().map(|l| (l.kind, l.callout)).filter(|k| matches!(k.0, Kind::Alert(_))).collect();
        assert_eq!(got, [(Kind::Alert(0), Some(false)), (Kind::Alert(1), Some(true)), (Kind::Alert(0), None)]);
        assert!(parse_with(s, Extras { callouts: false, ..Extras::default() }).lines.iter().all(|l| l.callout.is_none() && !matches!(l.kind, Kind::Alert(_)) || l.kind == Kind::Alert(0)));
        assert_eq!(foldable(s).iter().map(|f| f.1).collect::<Vec<_>>(), [false, true]);
    }

    /// What the new kinds do to a file that uses none of them: nothing.
    #[test]
    fn files_that_use_none_of_the_new_kinds_read_as_before() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![dir.join("README.md"), dir.join("CHANGELOG.md"), dir.join("docs/features.md"), dir.join("CONTRIBUTING.md"), dir.join("SECURITY.md")];
        files.extend(std::fs::read_dir(dir.join("docs")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "md")));
        let off = Extras { definitions: false, abbreviations: false, notes: false, comments: false, callouts: false, ..Extras::default() };
        let mut n = 0;
        for f in files {
            let Ok(s) = std::fs::read_to_string(&f) else { continue };
            if s.contains("%%") || s.contains("^[") || s.contains("*[") || s.contains("]-") || s.contains("]+") {
                continue;
            }
            n += 1;
            let (a, b) = (parse_with(&s, off), parse_with(&s, Extras::default()));
            // Only a line that starts with a colon, under a term, reads differently.
            let defs = s.lines().any(|l| l.starts_with(':'));
            assert!(defs || format!("{a:?}") == format!("{b:?}"), "{}", f.display());
        }
        assert!(n >= 3);
    }

    #[test]
    fn a_comment_is_not_counted() {
        let s = "one two %% three four %% five\n\n%%\nsix\n%%\n\n*[A]: seven\n";
        assert_eq!(words(s, &parse(s)), 3);
        let off = Extras { comments: false, abbreviations: false, ..Extras::default() };
        assert!(words(s, &parse_with(s, off)) > 3);
    }
}
