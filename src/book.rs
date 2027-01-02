//! Where a long text can be cut, so that a part of it reads the same alone as
//! it does in its place. The window shows such parts, and headings and the
//! targets of links are collected from them one at a time.
//!
//! Only the outermost block matters for that: after a blank line, words at the
//! left edge end every list and quote. What can go on longer (a fence, a
//! comment, front matter) is followed here. A block that is larger than a part
//! is cut inside; `lead` is then what has to stand in front of the second half.

use crate::markdown::{Extras, masked};
use crate::text::Text;
use memchr::{memchr2, memmem};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A part has at least this many bytes, if the text is that long.
pub const PART: usize = 16 << 10;
/// From here on a part is cut inside its last block.
const MOST: usize = 64 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Hold {
    Fence(u8, usize),
    /// HTML up to these letters.
    Html(&'static str),
    /// HTML up to a blank line.
    Block,
    Meta(u8),
    Maths,
}

/// What is open at a place in the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    hold: Option<(Hold, String)>,
    /// The line before was blank, or there is none.
    blank: bool,
    /// A paragraph is open, so words go on with it.
    para: bool,
    /// The open items: the column their words start at, and the line that opened them.
    items: Vec<(usize, String)>,
    /// In a quote, with the line that says which callout it is.
    quote: Option<String>,
    table: Option<String>,
    /// In maths inside an item, where a dash is a minus.
    minus: bool,
    /// Half way through a line.
    middle: bool,
}

/// What stands in front of a part that starts inside a block.
#[derive(Debug, PartialEq, Eq)]
pub struct Inside {
    pub lead: String,
    state: State,
}

/// What a part tells the rest of the file.
#[derive(Debug, Default, PartialEq)]
pub struct Facts {
    /// Each with its place in UTF-16 units from the start of the part.
    pub headings: Vec<(usize, u8, String)>,
    pub notes: Vec<(usize, String)>,
    /// The names of links, and the lines that say where they lead.
    pub links: Vec<(String, String)>,
}

type Open = Option<Arc<Inside>>;

#[derive(Clone, Debug)]
pub struct Part {
    pub len: usize,
    pub units: usize,
    inside: Open,
    facts: Option<Arc<Facts>>,
    /// How many headings, so that counting them is quick.
    heads: usize,
    /// Never used again for another part, or for this one after a change.
    id: u64,
}

impl Part {
    fn new(text: &Text, r: Range<usize>, inside: Open) -> Part {
        static N: AtomicU64 = AtomicU64::new(0);
        Part { len: r.len(), units: text.unit_of(r.end) - text.unit_of(r.start), inside, facts: None, heads: 0, id: N.fetch_add(1, Ordering::Relaxed) }
    }

    fn know(&mut self, f: Option<Arc<Facts>>) {
        self.heads = f.as_ref().map_or(0, |f| f.headings.len());
        self.facts = f;
    }

    pub fn lead(&self) -> &str {
        self.inside.as_ref().map_or("", |i| &i.lead)
    }
}

/// A line's own start, within its indent: what it is, if it could end a paragraph.
fn digits(s: &[u8]) -> usize {
    s.iter().take_while(|c| c.is_ascii_digit()).count()
}

fn repeats(s: &[u8], c: u8) -> usize {
    s.iter().take_while(|x| **x == c).count()
}

fn blank(s: &[u8]) -> bool {
    s.iter().all(u8::is_ascii_whitespace)
}

/// Length of a list mark such as `-` or `12.`, and whether it can cut into a paragraph.
fn item(s: &[u8]) -> Option<(usize, bool)> {
    let n = digits(s);
    let (n, first) = if n > 0 && n < 10 && matches!(s.get(n), Some(b'.' | b')')) {
        (n + 1, &s[..n] == b"1")
    } else if matches!(s.first(), Some(b'-' | b'*' | b'+')) {
        (1, true)
    } else {
        return None;
    };
    let rest = &s[n..];
    (rest.is_empty() || matches!(rest[0], b' ' | b'\t' | b'\r')).then(|| (n, first && !blank(rest)))
}

fn rule(s: &[u8]) -> bool {
    let Some(c @ (b'-' | b'*' | b'_')) = s.first() else { return false };
    s.iter().filter(|x| *x == c).count() >= 3 && s.iter().all(|x| x == c || x.is_ascii_whitespace())
}

fn heading(s: &[u8]) -> bool {
    let n = repeats(s, b'#');
    (1..7).contains(&n) && s.get(n).is_none_or(u8::is_ascii_whitespace)
}

fn fence(s: &[u8]) -> Option<(u8, usize)> {
    let c = *s.first().filter(|c| matches!(c, b'`' | b'~'))?;
    let n = repeats(s, c);
    (n >= 3 && (c == b'~' || !s[n..].contains(&b'`'))).then_some((c, n))
}

const TAGS: &str = " address article aside base basefont blockquote body caption center col colgroup dd details dialog dir div dl dt fieldset figcaption figure footer form frame frameset h1 h2 h3 h4 h5 h6 head header hr html iframe legend li link main menu menuitem nav noframes ol optgroup option p param search section summary table tbody td tfoot th thead title tr track ul ";

/// What HTML a line opens, and whether it can cut into a paragraph.
fn html(s: &[u8]) -> Option<(Hold, bool)> {
    let t = s.strip_prefix(b"<")?;
    for (a, z) in [("pre", "</pre>"), ("style", "</style>"), ("script", "</script>"), ("textarea", "</textarea>")] {
        if t.get(..a.len()).is_some_and(|x| x.eq_ignore_ascii_case(a.as_bytes())) && t.get(a.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'>') {
            return Some((Hold::Html(z), true));
        }
    }
    for (a, z) in [("!--", "-->"), ("?", "?>"), ("![CDATA[", "]]>")] {
        if t.starts_with(a.as_bytes()) {
            return Some((Hold::Html(z), true));
        }
    }
    if t.first() == Some(&b'!') && t.get(1).is_some_and(u8::is_ascii_alphabetic) {
        return Some((Hold::Html(">"), true));
    }
    let t = t.strip_prefix(b"/").unwrap_or(t);
    let n = t.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'-').count();
    let name = std::str::from_utf8(&t[..n]).unwrap_or_default().to_ascii_lowercase();
    let after = &t[n..];
    if n > 0 && TAGS.contains(&format!(" {name} ")) && (after.is_empty() || after[0].is_ascii_whitespace() || after[0] == b'>' || after.starts_with(b"/>")) {
        return Some((Hold::Block, true));
    }
    // One whole tag of any other name, alone in its line.
    let whole = n > 0 && t[0].is_ascii_alphabetic() && after.trim_ascii_end().ends_with(b">") && after.iter().filter(|c| **c == b'>').count() == 1 && !after.contains(&b'<');
    whole.then_some((Hold::Block, false))
}

fn table_line(s: &[u8]) -> bool {
    s.contains(&b'-') && s.contains(&b'|') && s.iter().all(|c| matches!(c, b'|' | b'-' | b':' | b' ' | b'\t' | b'\r'))
}

fn note(s: &[u8]) -> bool {
    s.starts_with(b"[^") && memmem::find(s, b"]:").is_some_and(|i| i > 2 && !s[2..i].contains(&b']') && !s[2..i].contains(&b' '))
}

fn words(s: &[u8]) -> String {
    // A line that opens a block is short; of a very long one the start will do.
    let s = &s[..s.len().min(400)];
    String::from_utf8_lossy(s).trim_end().to_owned() + "\n"
}

impl State {
    fn fresh() -> State {
        State { blank: true, ..State::default() }
    }

    /// Whether the text can be cut before a line.
    fn clean(&self, s: &[u8]) -> bool {
        if self.hold.is_some() || self.middle || self.minus || s.first().is_none_or(u8::is_ascii_whitespace) {
            return false;
        }
        self.blank || heading(s) || fence(s).is_some() || !self.items.is_empty() && item(s).is_some()
    }

    fn lead(&self) -> String {
        if let Some((_, l)) = &self.hold {
            return l.clone();
        }
        if !self.items.is_empty() {
            return self.items.iter().map(|i| &*i.1).collect();
        }
        // A word on a line of its own keeps what follows in its paragraph.
        self.quote.clone().or_else(|| self.table.clone()).unwrap_or_else(|| if self.para { "x\n".into() } else { String::new() })
    }

    /// Takes in one line, without its ending. `closes` says whether front
    /// matter that starts here has an end.
    fn line(&mut self, s: &[u8], math: bool, last: impl Fn() -> String, closes: impl Fn(u8) -> bool) {
        if std::mem::take(&mut self.middle) {
            return;
        }
        let was_blank = std::mem::replace(&mut self.blank, blank(s));
        if let Some((h, _)) = &self.hold {
            let over = match h {
                Hold::Fence(c, n) => {
                    let t = s.trim_ascii_start();
                    s.len() - t.len() < 4 && repeats(t, *c) >= *n && blank(&t[repeats(t, *c)..])
                }
                Hold::Html(end) => ends(s, end),
                Hold::Block => self.blank,
                Hold::Meta(c) => {
                    let n = repeats(s, *c);
                    let n = if n == 3 || *c == b'+' { n } else { repeats(s, b'.') };
                    n == 3 && blank(&s[3..])
                }
                Hold::Maths => self.blank || s.trim_ascii().ends_with(b"$$"),
            };
            if over {
                self.hold = None;
                self.para = false;
            }
            return;
        }
        if self.minus {
            self.minus = !self.blank && !s.trim_ascii().ends_with(b"$$");
            if !self.blank {
                return;
            }
        }
        if self.blank {
            self.para = false;
            self.table = None;
            self.quote = None;
            return;
        }
        let mut indent = 0;
        let mut from = 0;
        for c in s {
            match c {
                b' ' => indent += 1,
                b'\t' => indent += 4 - indent % 4,
                _ => break,
            }
            from += 1;
        }
        let t = &s[from..];
        while self.items.last().is_some_and(|i| indent < i.0) {
            // Words right after an item's words belong to it, wherever they start.
            let opens = heading(t) || fence(t).is_some() || rule(t) || t[0] == b'>' || item(t).is_some() || note(t) || html(t).is_some_and(|h| h.1);
            if self.para && !was_blank && !opens {
                self.minus = math && t.starts_with(b"$$") && memmem::find(&t[2..], b"$$").is_none();
                return;
            }
            self.items.pop();
            self.para = false;
        }
        let outer = self.items.is_empty();
        let rel = indent - self.items.last().map_or(0, |i| i.0);
        if rel >= 4 {
            // Code, or more of a paragraph.
            return;
        }
        if t[0] == b'>' {
            if self.quote.is_none() && outer {
                let alert = t[1..].trim_ascii().starts_with(b"[!");
                self.quote = Some(if alert { words(t) } else { String::new() });
            }
            let inner = t[1..].trim_ascii();
            self.para = !(blank(inner) || heading(inner) || fence(inner).is_some() || rule(inner));
            self.table = None;
            return;
        }
        if heading(t) {
            (self.para, self.quote, self.table) = (false, None, None);
            return;
        }
        let fresh = !self.para || self.quote.is_some();
        if outer && indent == 0 && fresh && matches!(t[0], b'-' | b'+') && repeats(t, t[0]) == 3 && blank(&t[3..]) && closes(t[0]) {
            *self = State { hold: Some((Hold::Meta(t[0]), words(t) + "x\n")), ..State::default() };
            return;
        }
        if let Some((c, n)) = fence(t) {
            // Inside an item it ends with the item, and the item is what counts.
            if outer {
                *self = State { hold: Some((Hold::Fence(c, n), words(s))), ..State::default() };
            } else {
                self.para = false;
            }
            return;
        }
        if rule(t) && !(self.para && t[0] == b'-' && !t.contains(&b' ')) {
            (self.para, self.quote, self.table) = (false, None, None);
            return;
        }
        if let Some((n, _)) = item(t).filter(|i| fresh || i.1 || !outer) {
            let space = t[n..].iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
            let wide = if (1..5).contains(&space) && !blank(&t[n..]) { space } else { 1 };
            self.items.push((indent + n + wide, format!("{}{} x\n", " ".repeat(indent), String::from_utf8_lossy(&t[..n]))));
            (self.para, self.quote, self.table) = (!blank(&t[n..]), None, None);
            return;
        }
        if note(t) {
            self.items = vec![(4, words(t))];
            (self.para, self.quote, self.table) = (true, None, None);
            return;
        }
        if let Some((h, cuts)) = html(t)
            && (cuts || fresh)
        {
            if outer && !matches!(h, Hold::Html(z) if ends(&t[1..], z)) {
                *self = State { hold: Some((h, words(t))), ..State::default() };
            } else {
                (self.para, self.quote, self.table) = (false, None, None);
            }
            return;
        }
        if math && t.starts_with(b"$$") && memmem::find(&t[2..], b"$$").is_none() {
            if !outer {
                (self.minus, self.para) = (true, true);
                return;
            }
            *self = State { hold: Some((Hold::Maths, words(t))), ..State::default() };
            return;
        }
        if self.para && outer && self.table.is_none() && table_line(t) {
            self.table = Some(last() + &words(s));
        }
        if self.quote.is_some() && !self.para {
            self.quote = None;
        }
        self.para = true;
    }
}

fn ends(s: &[u8], end: &str) -> bool {
    let e = end.as_bytes();
    if e[0] == b'<' { s.windows(e.len()).any(|w| w.eq_ignore_ascii_case(e)) } else { memmem::find(s, e).is_some() }
}

/// Goes through a text line by line.
struct Lines<'a> {
    text: &'a Text,
    run: &'a [u8],
    /// Where `run` starts.
    at: usize,
}

impl<'a> Lines<'a> {
    fn new(text: &'a Text, at: usize) -> Lines<'a> {
        Lines { text, run: text.near(at), at }
    }

    /// The start of the line after a place, and how long the line ending is.
    fn next(&mut self, from: usize) -> (usize, usize) {
        let mut at = from;
        loop {
            if at >= self.at + self.run.len() {
                (self.run, self.at) = (self.text.near(at), at);
                if self.run.is_empty() {
                    return (at, 0);
                }
            }
            let run = &self.run[at - self.at..];
            let Some(i) = memchr2(b'\n', b'\r', run) else {
                at = self.at + self.run.len();
                continue;
            };
            let n = if run[i] == b'\r' && self.text_byte(at + i + 1) == Some(b'\n') { 2 } else { 1 };
            return (at + i + n, n);
        }
    }

    fn text_byte(&self, at: usize) -> Option<u8> {
        self.run.get(at - self.at).copied().or_else(|| self.text.near(at).first().copied())
    }

    fn get(&self, r: Range<usize>) -> Cow<'a, [u8]> {
        if r.start >= self.at && r.end <= self.at + self.run.len() { self.run[r.start - self.at..r.end - self.at].into() } else { self.text.bytes(r) }
    }
}

/// Whether front matter that opens before a place has words and an end.
fn closes(text: &Text, from: usize, c: u8) -> bool {
    let mut l = Lines::new(text, from);
    let end = |s: &[u8]| {
        let n = repeats(s, c);
        let n = if n == 3 || c == b'+' { n } else { repeats(s, b'.') };
        n == 3 && s[3..].iter().all(|x| matches!(x, b' ' | b'\r' | b'\n'))
    };
    let mut at = from;
    let mut first = true;
    while at < text.len() {
        let (next, _) = l.next(at);
        // Only the start of a line matters.
        let s = l.get(at..next.min(at + 200));
        if end(&s) {
            return !first;
        }
        if first && blank(&s) {
            return false;
        }
        first = false;
        at = next;
    }
    false
}

/// Where a stretch that is being read again meets what was known before.
struct Old<'a> {
    parts: &'a [Part],
    /// Where the first of them starts.
    at: usize,
}

impl Old<'_> {
    /// The part that starts at a place. Places are asked for in order.
    fn part(&mut self, at: usize) -> Option<&Part> {
        while self.at < at {
            let (p, rest) = self.parts.split_first()?;
            (self.parts, self.at) = (rest, self.at + p.len);
        }
        self.parts.first().filter(|_| self.at == at)
    }
}

struct Scan {
    parts: Vec<Part>,
    end: usize,
    /// What is open at the end, if it was given up there.
    open: Open,
    /// The rest is as it was known, or there is none.
    done: bool,
}

/// Finds the parts from a place on. It ends where it meets a part it knows, at
/// the first clean cut from `stop` on, or at any cut from `most` on.
fn scan(text: &Text, from: usize, inside: Open, mut old: Old, stop: usize, most: usize, math: bool) -> Scan {
    let mut parts = Vec::new();
    let mut state = inside.as_ref().map_or_else(State::fresh, |i| i.state.clone());
    let (mut start, mut open) = (from, inside);
    let mut lines = Lines::new(text, from);
    let (mut at, mut last) = (from, from..from);
    while at < text.len() {
        let (next, nl) = lines.next(at);
        let s = lines.get(at..next - nl);
        let clean = state.clean(&s);
        if at > start {
            let known = old.part(at).is_some_and(|p| p.inside.as_ref().map_or(clean, |i| i.state == state));
            if known || clean && (at - start >= PART || at >= stop) {
                parts.push(Part::new(text, start..at, open.take()));
                if known || at >= stop {
                    return Scan { parts, end: at, open: None, done: known };
                }
                (start, state) = (at, State::fresh());
            } else if at - start >= MOST {
                parts.push(Part::new(text, start..at, open));
                open = Some(Arc::new(Inside { lead: state.lead(), state: state.clone() }));
                if at >= most {
                    return Scan { parts, end: at, open, done: false };
                }
                start = at;
            }
        }
        state.line(&s, math, || words(&text.bytes(last.clone())), |c| at == 0 && closes(text, next, c));
        // A line without an end in sight is cut between two words.
        while next - start > 2 * MOST && next - at > MOST {
            let mut cut = start.max(at) + MOST;
            let b = text.bytes(cut..cut + 300);
            cut += b.iter().position(|c| *c == b' ').map_or_else(|| b.iter().position(|c| c & 0xC0 != 0x80).unwrap_or(0), |i| i + 1);
            parts.push(Part::new(text, start..cut, open));
            let mut inner = state.clone();
            let lead = if inner.hold.is_some() || inner.table.is_some() { inner.lead() } else { "x\n".into() };
            inner.middle = true;
            open = Some(Arc::new(Inside { lead, state: inner }));
            start = cut;
            let known = old.part(cut).is_some_and(|p| p.inside == open);
            if known || cut >= most {
                return Scan { parts, end: cut, open, done: known };
            }
        }
        (last, at) = (at..next - nl, next);
    }
    if at > start || text.is_empty() {
        parts.push(Part::new(text, start..at, open));
    }
    Scan { parts, end: at, open: None, done: true }
}

/// All parts of a text. A long one is read in several places at once; where a
/// place turns out to be inside a block, it is read again from there.
fn all(text: &Text, math: bool) -> Vec<Part> {
    let n = if text.len() < 8 << 20 { 1 } else { std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) };
    let mut from = vec![0];
    for i in 1..n {
        let first = text.len() / n * i;
        let (mut at, mut was) = (first, false);
        let mut lines = Lines::new(text, at);
        while at < (first + (1 << 20)).min(text.len()) {
            let (next, nl) = lines.next(at);
            let s = lines.get(at..next - nl);
            if was && s.first().is_some_and(|c| !c.is_ascii_whitespace()) {
                from.push(at);
                break;
            }
            was = at > first && blank(&s);
            at = next;
        }
    }
    let each: Vec<Scan> = std::thread::scope(|s| {
        let all: Vec<_> = (0..from.len())
            .map(|i| {
                let (a, z) = (from[i], from.get(i + 1).copied().unwrap_or(usize::MAX));
                s.spawn(move || scan(text, a, None, Old { parts: &[], at: 0 }, z, usize::MAX, math))
            })
            .collect();
        all.into_iter().map(|t| t.join().expect("reading a text does not fail")).collect()
    });
    let mut out: Vec<Part> = Vec::new();
    let mut at = 0;
    for (a, s) in from.into_iter().zip(each) {
        if a > at {
            unreachable!("a stretch ends at or after the start of the next one");
        }
        if a == at {
            out.extend(s.parts);
            at = s.end;
        } else if s.end > at {
            // The stretch before ran on into this one.
            let again = scan(text, at, None, Old { parts: &s.parts, at: a }, s.end, usize::MAX, math);
            out.extend(again.parts);
            at = again.end;
            if again.done && at < s.end {
                let mut old = Old { parts: &s.parts, at: a };
                old.part(at);
                out.extend_from_slice(old.parts);
                at = s.end;
            }
        }
    }
    out
}

fn facts(text: &str, lead: &str, extras: Extras) -> Facts {
    let mut f = Facts::default();
    let all = if lead.is_empty() { Cow::Borrowed(text) } else { Cow::Owned(format!("{lead}{text}")) };
    let (calm, o, _) = crate::markdown::reading(if extras.math { masked(&all) } else { Cow::Borrowed(&*all) }, extras);
    let p = Parser::new_ext(&calm, o);
    let mut links: Vec<_> =
        p.reference_definitions().iter().filter(|d| d.1.span.start >= lead.len()).map(|(k, d)| (d.span.start, k.to_owned(), all[d.span.clone()].trim_end().to_owned() + "\n")).collect();
    links.sort();
    f.links = links.into_iter().map(|l| (l.1, l.2)).collect();
    // Places come in order, so units are counted once.
    let (mut seen, mut units) = (lead.len(), 0);
    let mut unit = |at: usize| {
        let line = all[..at].rfind(['\n', '\r']).map_or(0, |i| i + 1).max(seen);
        units += all[seen..line].encode_utf16().count();
        seen = line;
        units
    };
    let mut open = false;
    for (e, r) in p.into_offset_iter() {
        match e {
            Event::Start(Tag::Heading { level, .. }) if r.start >= lead.len() => {
                f.headings.push((unit(r.start), level as u8, String::new()));
                open = true;
            }
            Event::Start(Tag::FootnoteDefinition(n)) if r.start >= lead.len() => f.notes.push((unit(r.start), n.to_string())),
            Event::End(TagEnd::Heading(_)) => open = false,
            Event::Text(t) | Event::Code(t) if open => f.headings.last_mut().expect("one is open").2.push_str(&t),
            Event::InlineMath(_) | Event::DisplayMath(_) if open => {
                let n = if all[r.start..].starts_with("$$") { 2 } else { 1 };
                f.headings.last_mut().expect("one is open").2.push_str(all.get(r.start + n..r.end.saturating_sub(n)).unwrap_or_default());
            }
            Event::SoftBreak | Event::HardBreak if open => f.headings.last_mut().expect("one is open").2.push(' '),
            _ => {}
        }
    }
    f
}

/// A text with its parts, and what they say about it as a whole.
pub struct Book {
    pub text: Text,
    parts: Vec<Part>,
    extras: Extras,
    /// The parts from this byte on have not been looked at since a change
    /// before them, such as a new fence.
    stale: Option<(usize, Open)>,
    turn: u64,
    /// The names of all links, and of all footnotes with a `^`, once asked for.
    names: OnceCell<HashSet<String>>,
}

/// A name as links compare it.
fn name(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Work that can be done away from the window, on a copy.
pub enum Job {
    Parts { text: Text, from: usize, open: Open, old: Vec<Part>, math: bool, turn: u64 },
    Facts { text: Text, list: Vec<(u64, Range<usize>, Open)>, extras: Extras },
}

pub enum Done {
    Parts { from: usize, parts: Vec<Part>, turn: u64 },
    Facts(HashMap<u64, Arc<Facts>>),
}

impl Job {
    pub fn run(self) -> Done {
        match self {
            Job::Parts { text, from, open, old, math, turn } => {
                let s = scan(&text, from, open, Old { parts: &old, at: from }, usize::MAX, usize::MAX, math);
                let mut parts = s.parts;
                let mut rest = Old { parts: &old, at: from };
                if s.end < text.len() && rest.part(s.end).is_some() {
                    parts.extend_from_slice(rest.parts);
                }
                Done::Parts { from, parts, turn }
            }
            Job::Facts { text, list, extras } => {
                let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).max(1);
                let each = list.len().div_ceil(n).max(1);
                let text = &text;
                let read = move |l: &[(u64, Range<usize>, Open)]| -> Vec<_> {
                    l.iter().map(|(id, r, i)| (*id, Arc::new(facts(&text.string(r.clone()), i.as_ref().map_or("", |i| &i.lead), extras)))).collect()
                };
                std::thread::scope(|s| {
                    let all: Vec<_> = list.chunks(each).map(|l| s.spawn(move || read(l))).collect();
                    Done::Facts(all.into_iter().flat_map(|t| t.join().expect("reading a text does not fail")).collect())
                })
            }
        }
    }
}

/// One heading of the whole text.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// UTF-16 units from the start of the text.
    pub at: usize,
    pub level: u8,
    pub text: String,
}

impl Book {
    pub fn new(text: Text, extras: Extras) -> Book {
        let parts = all(&text, extras.math);
        Book { text, parts, extras, stale: None, turn: 0, names: OnceCell::new() }
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The part a byte is in, and where that starts. The end belongs to the last.
    pub fn part_at(&self, byte: usize) -> (usize, usize) {
        let mut at = 0;
        for (i, p) in self.parts.iter().enumerate() {
            if at + p.len > byte || i + 1 == self.parts.len() {
                return (i, at);
            }
            at += p.len;
        }
        (0, 0)
    }

    pub fn change(&mut self, r: Range<usize>, new: &[u8]) {
        self.turn += 1;
        self.names.take();
        // A change can also undo the cut before it.
        let (i, _) = self.part_at(r.start);
        let i = i.saturating_sub(1);
        let start: usize = self.parts[..i].iter().map(|p| p.len).sum();
        // The first part that is wholly behind the change.
        let (mut j, mut end) = (i, start);
        while j < self.parts.len() && (end < r.end || end <= start) {
            end += self.parts[j].len;
            j += 1;
        }
        self.text.replace(r.clone(), new);
        let shift = |at: usize| at - r.len() + new.len();
        let before = self.parts[i].inside.clone();
        if let Some((s, open)) = &mut self.stale {
            if *s >= r.end {
                *s = shift(*s);
            } else if *s >= start {
                (*s, *open) = (start, before);
            }
        }
        let end = shift(end);
        let inside = self.parts[i].inside.clone();
        let s = scan(&self.text, start, inside, Old { parts: &self.parts[j..], at: end }, usize::MAX, end + (512 << 10), self.extras.math);
        self.put(i, start, s);
    }

    /// Puts parts that were just found in the place of the old ones from `i` on.
    fn put(&mut self, i: usize, start: usize, s: Scan) {
        // How far the old parts go that these stand for; the text has changed
        // since, but not behind the end of them.
        let left = self.text.len() - s.end;
        let (mut j, mut behind) = (self.parts.len(), 0);
        while j > i && self.parts[j - 1].len > 0 && behind + self.parts[j - 1].len <= left {
            j -= 1;
            behind += self.parts[j].len;
        }
        let mut new = s.parts;
        if behind < left {
            // It stopped inside an old part. The rest of that is one for now.
            new.push(Part::new(&self.text, s.end..self.text.len() - behind, s.open.clone()));
        }
        self.parts.splice(i..j, new);
        if !s.done && s.end < self.text.len() && self.stale.as_ref().is_none_or(|t| t.0 >= start) {
            self.stale = Some((s.end, s.open));
        }
    }

    /// The next thing to do in the background, if there is any.
    pub fn job(&self) -> Option<Job> {
        if let Some((from, open)) = &self.stale {
            let (i, _) = self.part_at(*from);
            return Some(Job::Parts { text: self.text.clone(), from: *from, open: open.clone(), old: self.parts[i..].to_vec(), math: self.extras.math, turn: self.turn });
        }
        let mut at = 0;
        let mut list = Vec::new();
        for p in &self.parts {
            if p.facts.is_none() {
                list.push((p.id, at..at + p.len, p.inside.clone()));
                if list.len() == 2048 {
                    break;
                }
            }
            at += p.len;
        }
        (!list.is_empty()).then(|| Job::Facts { text: self.text.clone(), list, extras: self.extras })
    }

    /// Takes in what a job found. False if the text has changed too much since.
    pub fn done(&mut self, d: Done) -> bool {
        self.names.take();
        match d {
            Done::Parts { turn, .. } if turn != self.turn => return false,
            Done::Parts { from, parts, .. } => {
                let (i, _) = self.part_at(from);
                self.parts.splice(i.., parts);
                self.stale = None;
            }
            Done::Facts(mut f) => {
                for p in self.parts.iter_mut().filter(|p| p.facts.is_none()) {
                    p.know(f.remove(&p.id));
                }
            }
        }
        true
    }

    /// Does all of it at once.
    pub fn finish(&mut self) {
        while let Some(j) = self.job() {
            let d = j.run();
            self.done(d);
        }
    }

    /// Reads the parts in a stretch now, if that has not been done.
    pub fn read(&mut self, r: Range<usize>) {
        let mut at = 0;
        for p in &mut self.parts {
            if at < r.end && at + p.len > r.start && p.facts.is_none() {
                let f = facts(&self.text.string(at..at + p.len), p.lead(), self.extras);
                p.know(Some(Arc::new(f)));
            }
            at += p.len;
        }
    }

    fn each(&self) -> impl Iterator<Item = (usize, &Facts)> {
        let mut at = 0;
        self.parts.iter().filter_map(move |p| {
            at += p.units;
            p.facts.as_ref().map(|f| (at - p.units, &**f))
        })
    }

    /// The words of a heading, whose links may be named in another part.
    fn said(&self, text: &str) -> String {
        if !text.contains('[') {
            return text.to_owned();
        }
        let names = self.names.get_or_init(|| self.each().flat_map(|(_, f)| f.links.iter().map(|l| name(&l.0)).chain(f.notes.iter().map(|n| format!("^{}", n.1.to_lowercase())))).collect());
        let mut out = String::new();
        let mut rest = text;
        while let Some(a) = rest.find('[') {
            out.push_str(&rest[..a]);
            rest = &rest[a..];
            let label = |s: &str| s.strip_prefix('[').and_then(|s| s.find([']', '[']).filter(|z| s.as_bytes()[*z] == b']')).map(|z| z + 2);
            let Some(n) = label(rest) else {
                out.push('[');
                rest = &rest[1..];
                continue;
            };
            let (words, after) = (&rest[1..n - 1], &rest[n..]);
            let second = label(after).map(|m| (&after[1..m - 1], m));
            let (known, len) = match second {
                Some((k, m)) if !k.starts_with('^') => (names.contains(&name(if k.is_empty() { words } else { k })), n + m),
                _ => (names.contains(&name(words)), n),
            };
            if !known {
                out.push_str(&rest[..n]);
                rest = after;
                continue;
            }
            if !words.starts_with('^') {
                out.push_str(words);
            }
            rest = &rest[len..];
        }
        out + rest
    }

    pub fn head_count(&self) -> usize {
        self.parts.iter().map(|p| p.heads).sum()
    }

    pub fn head(&self, n: usize) -> Option<Head> {
        let (mut left, mut at) = (n, 0);
        for p in &self.parts {
            if left < p.heads {
                let (u, level, text) = p.facts.as_ref()?.headings.get(left)?;
                return Some(Head { at: at + u, level: *level, text: self.said(text) });
            }
            left -= p.heads;
            at += p.units;
        }
        None
    }

    pub fn heads(&self) -> Vec<Head> {
        self.each().flat_map(|(at, f)| f.headings.iter().map(move |(u, level, text)| Head { at: at + u, level: *level, text: self.said(text) })).collect()
    }

    /// Where each heading starts and how high it is, without its words.
    pub fn head_places(&self) -> Vec<(usize, u8)> {
        self.each().flat_map(|(at, f)| f.headings.iter().map(move |(u, level, _)| (at + u, *level))).collect()
    }

    /// How many headings start before a unit.
    pub fn heads_before(&self, unit: usize) -> usize {
        let (mut n, mut at) = (0, 0);
        for p in &self.parts {
            if at + p.units > unit {
                return n + p.facts.as_ref().map_or(0, |f| f.headings.partition_point(|h| at + h.0 < unit));
            }
            n += p.heads;
            at += p.units;
        }
        n
    }

    /// Where the text of a footnote is.
    pub fn note(&self, name: &str) -> Option<usize> {
        self.each().find_map(|(at, f)| f.notes.iter().find(|n| n.1 == name).map(|n| at + n.0))
    }

    /// What has to stand in front of a stretch that starts at a cut for it to
    /// read as it does in its place: links and footnotes of other parts that it
    /// uses, then what it is inside of.
    pub fn lead(&self, r: Range<usize>, text: &str) -> String {
        let mut wanted: HashMap<String, bool> = HashMap::new();
        let mut from = 0;
        while let Some(a) = text[from..].find('[').map(|i| from + i) {
            from = a + 1;
            // Names are short; the end of the line is not the end of one.
            let near = &text[from..];
            if let Some(z) = near.find([']', '[']).filter(|z| *z > 0 && *z < 1000 && near.as_bytes()[*z] == b']') {
                wanted.insert(name(&near[..z]), true);
            }
        }
        let mut out = String::new();
        if !wanted.is_empty() {
            let mut at = 0;
            let mut notes = String::new();
            for p in &self.parts {
                // Those inside are read with the text, unless one before them has the name.
                let own = at >= r.start && at < r.end;
                at += p.len;
                let Some(f) = &p.facts else { continue };
                for (k, l) in &f.links {
                    if wanted.remove(&name(k)).is_some() && !own {
                        out.push_str(l);
                    }
                }
                for (_, n) in &f.notes {
                    if !own && wanted.remove(&format!("^{}", n.to_lowercase())).is_some() {
                        notes.push_str(&format!("[^{n}]: x\n\n"));
                    }
                }
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&notes);
            if !notes.is_empty() {
                // Words at the edge end the last note; code after it is not part of it.
                out.push_str("x\n\n");
            }
        }
        let (i, _) = self.part_at(r.start);
        out.push_str(self.parts.get(i).map_or("", Part::lead));
        // Front matter is only at the top, so what starts further down says so.
        if out.is_empty() && r.start > 0 {
            out.push('\n');
        }
        out
    }

    /// The stretch of whole parts around a byte with about `size` bytes, more
    /// of them behind it than before.
    pub fn around(&self, byte: usize, size: usize) -> Range<usize> {
        let (i, start) = self.part_at(byte);
        let (mut a, mut z) = (start, start + self.parts.get(i).map_or(0, |p| p.len));
        let (mut lo, mut hi) = (i, i + 1);
        let least = size / 4;
        while z - a < size && (lo > 0 || hi < self.parts.len()) || lo > 0 && byte - a < least || hi < self.parts.len() && z - byte < least {
            if hi < self.parts.len() && (lo == 0 || z - byte.min(z) <= byte - a) {
                z += self.parts[hi].len;
                hi += 1;
            } else {
                lo -= 1;
                a -= self.parts[lo].len;
            }
        }
        a..z
    }

    /// The smallest stretch around another that starts and ends between blocks.
    pub fn whole_blocks(&self, r: Range<usize>) -> Range<usize> {
        let (i, mut a) = self.part_at(r.start);
        let mut lo = i;
        while lo > 0 && self.parts[lo].inside.is_some() {
            lo -= 1;
            a -= self.parts[lo].len;
        }
        let (mut hi, mut z) = self.part_at(r.end);
        while hi < self.parts.len() && (z < r.end || z == a || self.parts[hi].inside.is_some()) {
            z += self.parts[hi].len;
            hi += 1;
        }
        a..z
    }

    pub fn extras(&self) -> Extras {
        self.extras
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{Kind, Line, parse_part, parse_with};

    fn rng(mut s: u64) -> impl FnMut(usize) -> usize {
        move |n| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n.max(1) as u64) as usize
        }
    }

    /// Blocks as people write them, some of them awkward to cut near.
    fn block(rnd: &mut impl FnMut(usize) -> usize, n: usize) -> String {
        let w = ["river", "stone", "é", "👍", "**lamp**", "`x`", "[a]", "[b][c]", "word", "note[^1]", "_it_"];
        let mut some = |k: usize| (0..k).map(|_| w[rnd(w.len())]).collect::<Vec<_>>().join(" ");
        let (a, b, c) = (some(5), some(9), some(3));
        match rnd(24) {
            0 => format!("## {a} {n}\n\n"),
            1 => format!("{a}\n=====\n{b}\n\n"),
            2 => format!("- {a}\n- {b}\n  more {c}\n\n  - {c}\n\n    ```\n    # no\n\n    ```\n- [ ] {a}\n\n"),
            3 => format!("```rust\n{a}\n\n# not a heading\n- no\n```\n"),
            4 => format!("~~~~\n```\n\n{a}\n~~~\n~~~~\n\n"),
            5 => format!("> {a}\n{b}\n>\n> ```\n> {c}\n\n"),
            6 => format!("> [!NOTE]\n> {b}\n\n"),
            7 => format!("| a | b |\n| - | -: |\n| {a} | {c} |\n\n"),
            8 => format!("<!-- {a}\n\n# no\n\n-->\n{b}\n\n"),
            // No fence in here: `masked` takes that for a real one, in parts and in the whole.
            9 => format!("<div>\n- no\n</div>\n\n{c}\n\n"),
            10 => "<pre>\n\n- no\n\n</pre>\n\n".into(),
            11 => format!("$$\n- {c}\n$$\n\n"),
            12 => format!("1. {a}\n2. {b}\n\n\n3. {c}\n"),
            13 => "[c]: https://example.com/c\n\n".into(),
            14 => format!("[^1]: {a}\n\n    {b}\n\n"),
            15 => format!("---\n\n{b}\n---\n\n"),
            16 => format!("    code {c}\n\n    more\n\n"),
            17 => format!("{a}\n- {b}\n{c}\n# {a}\n"),
            18 => format!("{b}\r\n{b}\r\n\r\n"),
            19 => format!("<span>\n\n{b}\n\n"),
            20 => format!("* * *\n{a}\n\n"),
            _ => format!("{b} {a}\n{b}\n\n"),
        }
    }

    fn make(rnd: &mut impl FnMut(usize) -> usize, size: usize) -> String {
        let mut s = String::new();
        let mut n = 0;
        while s.len() < size {
            s.push_str(&block(rnd, n));
            n += 1;
        }
        s
    }

    /// What does not follow from the text of a part alone, and shows little.
    fn plain(l: &Line) -> Line {
        Line { tight: false, rtl: false, ..l.clone() }
    }

    fn check(b: &Book, s: &str, extras: Extras) {
        assert_eq!(b.parts.iter().map(|p| p.len).sum::<usize>(), s.len());
        assert_eq!(b.parts.iter().map(|p| p.units).sum::<usize>(), s.encode_utf16().count());
        let whole = parse_with(s, extras);
        let mut at = 0;
        let mut line = 0;
        for p in &b.parts {
            let t = &s[at..at + p.len];
            let own = parse_part(t, &b.lead(at..at + p.len, t), extras);
            // The last line of all but the last part is empty and not there in the whole.
            let n = own.lines.len() - usize::from(at + p.len < s.len());
            // Inside a block that was cut, a few looks differ, such as which line is its first.
            let n = if p.inside.is_some() { t.matches('\n').count() + t.matches('\r').count() - t.matches("\r\n").count() + usize::from(at + p.len == s.len()) } else { n };
            for (i, l) in own.lines.iter().take(n).enumerate().filter(|_| p.inside.is_none()) {
                let near = || s[at..].lines().skip(i.saturating_sub(3)).take(7).collect::<Vec<_>>();
                assert_eq!(plain(l), plain(&whole.lines[line + i]), "line {i} of a part at {at}: {:#?}", near());
            }
            line += n;
            at += p.len;
        }
        if b.parts.iter().any(|p| p.inside.is_some()) {
            return;
        }
        let heads: Vec<_> = whole.headings.iter().map(|h| Head { at: whole.starts[h.line], level: h.level, text: h.text.clone() }).collect();
        if let Some((a, z)) = b.heads().iter().zip(&heads).find(|(a, z)| a != z) {
            panic!("{a:?} {z:?}");
        }
        assert_eq!(b.heads().len(), heads.len());
        assert_eq!(b.head_count(), heads.len());
        for n in [0, heads.len() / 2, heads.len()] {
            assert_eq!(b.head(n).as_ref(), heads.get(n));
        }
        let mid = whole.starts[whole.starts.len() / 2];
        assert_eq!(b.heads_before(mid), heads.iter().filter(|h| h.at < mid).count());
    }

    #[test]
    fn parts_read_as_the_whole_does() {
        let extras = Extras::default();
        let mut rnd = rng(9);
        for _ in 0..if cfg!(debug_assertions) { 6 } else { 60 } {
            let s = make(&mut rnd, 600 << 10);
            let mut b = Book::new((&*s).into(), extras);
            assert!(b.parts.len() > 8 && b.parts.iter().all(|p| p.inside.is_none()), "{}", b.parts.len());
            b.finish();
            check(&b, &s, extras);
        }
    }

    #[test]
    fn parts_follow_changes() {
        // `masked` counts a fence inside HTML, and random changes make those.
        let extras = Extras { math: false, ..Extras::default() };
        let mut rnd = rng(21);
        for round in 0..if cfg!(debug_assertions) { 4 } else { 40 } {
            let mut s = make(&mut rnd, 1500 << 10);
            let mut b = Book::new((&*s).into(), extras);
            for k in 0..30 {
                let mut a = rnd(s.len());
                while !s.is_char_boundary(a) {
                    a -= 1;
                }
                if rnd(2) == 0 {
                    a = s[..a].rfind("\n\n").map_or(0, |i| i + 2);
                }
                let mut z = a + [0, 0, 3, 40, 90_000][rnd(5)];
                z = z.min(s.len());
                while !s.is_char_boundary(z) {
                    z += 1;
                }
                let new = match rnd(8) {
                    0 => "```\n".to_owned(),
                    1 => "<!--\n".into(),
                    2 => "\n\n".into(),
                    3 => make(&mut rnd, 70_000),
                    4 => String::new(),
                    _ => block(&mut rnd, k),
                };
                s.replace_range(a..z, &new);
                b.change(a..z, new.as_bytes());
                assert_eq!(b.parts.iter().map(|p| p.len).sum::<usize>(), s.len());
                assert_eq!(b.parts.iter().map(|p| p.units).sum::<usize>(), s.encode_utf16().count());
                assert!(b.parts.iter().all(|p| p.len > 0));
                if rnd(3) == 0 {
                    b.finish();
                }
            }
            b.finish();
            assert!(b.text == *s.as_bytes(), "round {round}");
            check(&b, &s, extras);
            // The same as if it had been opened like this.
            let mut at = 0;
            let fresh = Book::new((&*s).into(), extras);
            for p in &b.parts {
                if let Some(i) = &p.inside {
                    let mut st = State::fresh();
                    let (f, from) = fresh.part_at(at);
                    if let Some(i) = &fresh.parts[f].inside {
                        st = i.state.clone();
                    }
                    let mut l = Lines::new(&b.text, from);
                    let mut x = from;
                    let mut last = x..x;
                    while x < at {
                        let (n, nl) = l.next(x);
                        let t = l.get(x..n - nl);
                        if st.clean(&t) && x > from && st != State::fresh() && st.blank {
                            st = State::fresh();
                        }
                        st.line(&t, false, || words(&b.text.bytes(last.clone())), |c| x == 0 && closes(&b.text, n, c));
                        last = x..n - nl;
                        x = n;
                    }
                    assert_eq!(i.state.hold, st.hold, "at {at}");
                }
                at += p.len;
            }
        }
    }

    #[test]
    fn front_matter_is_only_in_the_first_part() {
        let extras = Extras::default();
        let block = "---\ntitle: a\n---\n\n";
        let s = format!("{block}{}", format!("{}\n\n{block}", "words and more\n".repeat(50)).repeat(2000));
        let b = Book::new((&*s).into(), extras);
        assert!(b.parts().len() > 3);
        let meta = |t: &str, lead: &str| parse_part(t, lead, extras).lines.iter().filter(|l| l.kind == Kind::Meta).count();
        let mut at = 0;
        for (n, p) in b.parts().iter().enumerate() {
            let t = &s[at..at + p.len];
            // Each part is read as it is in a window, so the first alone has front matter.
            assert_eq!(meta(t, &b.lead(at..at + p.len, t)), if n == 0 { 3 } else { 0 }, "part {n}");
            at += p.len;
        }
        // A later part that begins with a block of its own.
        let at = s[MOST..].find("\n---\n").map(|i| MOST + i + 1).unwrap();
        let t = &s[at..at + 40];
        assert!(t.starts_with("---\n"));
        assert_eq!(meta(t, &b.lead(at..at + 40, t)), 0);
    }

    #[test]
    fn a_block_larger_than_a_part_is_cut_inside() {
        let extras = Extras::default();
        let row = |i: usize| format!("| {i} | words |\n");
        type Good = fn(&Line) -> bool;
        let cases: [(String, Good); 5] = [
            ("```rust\n".to_owned() + &"let a = 1;\n\n".repeat(30_000) + "```\n\nend\n", |l| matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. })),
            ("| a | b |\n| - | - |\n".to_owned() + &(0..20_000).map(row).collect::<String>() + "\nend\n", |l| !l.cells.is_empty()),
            ("<!--\n".to_owned() + &"- no\n\n".repeat(40_000) + "-->\n\nend\n", |l| l.kind == Kind::Html || l.kind == Kind::Blank),
            ("- a\n".to_owned() + &"  - b\n\n    words\n".repeat(20_000) + "\nend\n", |l| l.depth > 0 || l.kind == Kind::Blank),
            ("words and more ".repeat(40_000), |l| l.kind == Kind::Para),
        ];
        for (s, good) in cases {
            let mut b = Book::new((&*s).into(), extras);
            b.finish();
            assert!(b.parts.len() > 3);
            let mut at = 0;
            for p in &b.parts[..b.parts.len() - 1] {
                let t = &s[at..at + p.len];
                assert!(p.len <= 3 * MOST);
                let own = parse_part(t, &b.lead(at..at + p.len, t), extras);
                let n = own.lines.len();
                assert_eq!(own.starts[0], 0);
                assert!(own.lines[..n - 1].iter().skip(3).all(|l| good(l) || l.len == 0), "at {at} {:?}", own.lines.iter().skip(3).find(|l| !good(l) && l.len > 0));
                at += p.len;
            }
            assert_eq!(b.whole_blocks(s.len() / 2..s.len() / 2).start, 0);
        }
    }

    #[test]
    fn an_empty_text_has_one_part() {
        let mut b = Book::new("".into(), Extras::default());
        assert_eq!(b.parts().len(), 1);
        b.change(0..0, b"a");
        b.change(0..1, b"");
        assert_eq!((b.parts().len(), b.text.len()), (1, 0));
    }
}
