//! Turns Markdown source into one description per line. Nothing here changes
//! the text: a line only says which characters are marks, and what the rest
//! should look like. Offsets are UTF-16 units from the start of the line, so an
//! unchanged line compares equal wherever it moves to.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use std::rc::Rc;

pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 2;
pub const STRIKE: u16 = 4;
pub const CODE: u16 = 8;
pub const LINK: u16 = 16;
pub const HTML: u16 = 32;
pub const IMAGE: u16 = 64;
/// Marks that show only while the cursor is in the line.
pub const MARK: u16 = 128;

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
    Code { first: bool, last: bool },
    Fence { open: bool },
    Row(RowKind),
    Rule,
    /// `[toc]` alone in a paragraph.
    Toc,
    Html,
    Meta,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(String),
    /// Offset of the character between the brackets, and whether it is ticked.
    Task { at: usize, done: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub flags: u16,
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
}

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
    /// Indent, `>`, list marker and checkbox: never shown as text.
    pub prefix: usize,
    pub marker: Option<Marker>,
    pub runs: Vec<Run>,
    pub cells: Vec<CellSpan>,
    /// Comes straight after a heading, so a blank line takes less room.
    pub tight: bool,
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
}

impl Parsed {
    /// The headings for a table of contents: all but a title that stands alone
    /// at the top, which would only name the page it is on.
    pub fn contents(&self) -> std::ops::Range<usize> {
        let title = self.headings.first().is_some_and(|h| h.level == 1) && self.headings.len() > 1 && self.headings[1..].iter().all(|h| h.level > 1);
        usize::from(title)..self.headings.len()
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
    spans: Vec<(Range<usize>, u16, Option<Rc<str>>)>,
    objects: Vec<(Range<usize>, What)>,
    cells: Vec<(Range<usize>, Range<usize>, Option<bool>)>,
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
            cells: Vec::new(),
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
        let stop = rest
            .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '|' | '"' | '`'))
            .unwrap_or(rest.len());
        let mut url = &rest[..stop];
        loop {
            let t = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', ']']);
            let t = if t.ends_with(')') && t.matches(')').count() > t.matches('(').count() {
                &t[..t.len() - 1]
            } else {
                t
            };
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

struct Item {
    /// Column where the item's own text starts, for code inside lists.
    column: usize,
}

enum Open {
    Link { range: Range<usize>, inner: Option<Range<usize>>, flags: u16, url: Rc<str>, auto: bool },
    Other,
}

pub fn parse(text: &str) -> Parsed {
    let mut raw = split(text);
    let mut tables = Vec::new();
    let mut headings: Vec<Heading> = Vec::new();
    let b = text.as_bytes();

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;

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
    fn span(raw: &mut [Raw], r: Range<usize>, flags: u16, link: Option<Rc<str>>) {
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

    let (mut quote, mut depth) = (0u8, 0u8);
    let mut items: Vec<Item> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut heading: Option<usize> = None;
    let mut last_end = 0;

    for (event, r) in Parser::new_ext(text, options).into_offset_iter() {
        // Text inside a link tells where its marks end and begin.
        if matches!(
            event,
            Event::Text(_) | Event::Code(_) | Event::InlineHtml(_) | Event::Start(Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Image { .. })
        ) {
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
                    Tag::BlockQuote(_) => {
                        quote = quote.saturating_add(1);
                        for l in cover(&raw, &r) {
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
                        let mut i = r.start;
                        while i < s.len() && s[i].is_ascii_digit() {
                            i += 1;
                        }
                        let ordered = i > r.start;
                        i = (i + 1).min(l.end);
                        let marker = if ordered { Marker::Number(text[r.start..i].to_owned()) } else { Marker::Bullet };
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
                    }
                    Tag::HtmlBlock => {
                        for i in block(&mut raw, Kind::Html) {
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
                        span(&mut raw, r.clone(), STRIKE, None);
                        span(&mut raw, r.start..r.start + n, MARK, None);
                        span(&mut raw, r.end - n..r.end, MARK, None);
                    }
                    Tag::Link { link_type, dest_url, .. } => {
                        let auto = matches!(link_type, LinkType::Autolink | LinkType::Email);
                        let url = if link_type == LinkType::Email { format!("mailto:{dest_url}").into() } else { dest_url.as_ref().into() };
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
                let escaped = r.start > 0
                    && last_end < r.start
                    && b[r.start - 1] == b'\\'
                    && b.get(r.start).is_some_and(u8::is_ascii_punctuation);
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
            }
            Event::SoftBreak | Event::HardBreak => {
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

    for i in 0..raw.len() {
        let apart = |j: Option<usize>| j.and_then(|j| raw.get(j)).is_none_or(|l| l.kind != Kind::Para);
        if raw[i].kind == Kind::Para
            && raw[i].depth == 0
            && raw[i].quote == 0
            && text[raw[i].start..raw[i].end].trim().eq_ignore_ascii_case("[toc]")
            && apart(i.checked_sub(1))
            && apart(Some(i + 1))
        {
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
            let taken = |x: &(Range<usize>, u16, Option<Rc<str>>)| {
                x.1 & (CODE | LINK | HTML | IMAGE) != 0 && x.0.start < r.end && r.start < x.0.end
            };
            if !l.spans.iter().any(taken) {
                l.spans.push((r, LINK, Some(s[u].into())));
            }
        }
    }

    finish(text, raw, tables, headings)
}

fn finish(text: &str, raw: Vec<Raw>, tables: Vec<Table>, headings: Vec<Heading>) -> Parsed {
    let mut lines = Vec::with_capacity(raw.len());
    let mut starts = Vec::with_capacity(raw.len());
    let mut at = 0;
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
        let mut spans: Vec<&(Range<usize>, u16, Option<Rc<str>>)> = l.spans.iter().collect();
        spans.sort_by_key(|x| x.0.start);
        let mut next = 0;
        let mut live: Vec<&(Range<usize>, u16, Option<Rc<str>>)> = Vec::new();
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
        lines.push(Line {
            objects: l.objects.into_iter().map(|(r, what)| Object { range: rel(&r), what }).collect(),
            tight,
            full: len + (l.next - l.end),
            len,
            kind: l.kind,
            depth: l.depth,
            quote: l.quote,
            prefix: to(l.prefix.min(s.len())),
            marker,
            runs,
            cells: l
                .cells
                .into_iter()
                .map(|(o, i, task)| CellSpan { outer: to(o.start)..to(o.end), inner: to(i.start)..to(i.end), task })
                .collect(),
        });
        starts.push(at);
        at += len + (l.next - l.end);
    }
    Parsed { lines, starts, tables, headings }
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
        for m in l.runs.iter().filter(|r| r.flags & MARK != 0) {
            take(at..m.range.start);
            at = at.max(m.range.end);
        }
        take(at..l.len);
        let row = !l.cells.is_empty();
        count += shown
            .split(|c: char| c.is_whitespace() || (row && c == '|'))
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .count();
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(src: &str) -> Vec<String> {
        let p = parse(src);
        let u: Vec<u16> = src.encode_utf16().collect();
        p.lines
            .iter()
            .zip(&p.starts)
            .map(|(l, s)| {
                (l.prefix..l.len)
                    .filter(|i| !l.runs.iter().any(|r| r.flags & MARK != 0 && r.range.contains(i)))
                    .map(|i| u[s + i])
                    .collect::<Vec<_>>()
            })
            .map(|v| String::from_utf16_lossy(&v))
            .collect()
    }

    #[test]
    fn finds_pictures() {
        let p = parse("a ![b *c*](d%20e.png) é <img src='f.png' width=\"200\" alt=\"x &amp; y\"/>\n\n<p align=center>\n  <img src=g.svg style=\"zoom:50%;height:20px\">\n</p>\n");
        let pics: Vec<_> = p.lines.iter().flat_map(|l| &l.objects).map(|o| (o.range.clone(), match &o.what { What::Picture(p) => (**p).clone() })).collect();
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
        let parts = ["*", "**", "_", "`", "```", "~~", "[", "](", ")", "|", "\n", "\r\n", "- ", "[ ] ", "# ", "> ", "\t", "    ", "é", "👍", "नि", "<b>", "\\", "1. ", "---", "a", " ", "| - |", "![", "http://x"];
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
}
