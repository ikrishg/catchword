//! What the Format and Edit menus do, as plain changes to the text. Offsets
//! are UTF-16 units, as in `Parsed`.

use crate::markdown::*;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub range: Range<usize>,
    pub new: String,
    /// What is selected afterwards.
    pub select: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Bullet,
    Number,
    Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Puts a mark on both sides, or takes it away.
    Wrap(&'static str, &'static str),
    Clear,
    /// 0 is a paragraph.
    Heading(u8),
    Raise,
    Lower,
    Quote,
    List(List),
    /// A block between two lines such as "```".
    Fence(&'static str),
    Insert(&'static str),
    Alert(u8),
    Footnote,
    MoveLines(bool),
    CopyLines,
    DeleteLines,
    DeleteWord,
    DeleteStyled,
    Indent(bool),
    /// Tab and Shift-Tab: list items a level in or out.
    Nest(bool),
    NewTable(usize, usize),
    Row {
        below: bool,
    },
    Column {
        right: bool,
    },
    DeleteRow,
    DeleteColumn,
    DeleteTable,
    MoveRow(bool),
    MoveColumn(bool),
    Align(Option<Align>),
    /// The rows under the heading in the order of the column with the cursor,
    /// written to the file; `true` from the last to the first.
    Sort(bool),
    /// The table made this many rows under its heading and this many columns:
    /// rows and columns added or taken away at the end and the right.
    Resize {
        rows: usize,
        columns: usize,
    },
}

struct Text<'a> {
    u: Vec<u16>,
    p: &'a Parsed,
    nl: &'static str,
}

fn touched(p: &Parsed, sel: &Range<usize>) -> Range<usize> {
    let a = p.line_at(sel.start);
    let mut z = p.line_at(sel.end);
    if z > a && sel.end == p.starts[z] {
        z -= 1;
    }
    a..z + 1
}

fn len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl Text<'_> {
    fn get(&self, r: Range<usize>) -> String {
        self.u.get(r).map(String::from_utf16_lossy).unwrap_or_default()
    }

    /// Lines a selection touches. One that ends at the start of a line does
    /// not touch it.
    fn lines(&self, sel: &Range<usize>) -> Range<usize> {
        touched(self.p, sel)
    }

    fn span(&self, l: &Range<usize>) -> Range<usize> {
        self.p.starts[l.start]..self.p.starts[l.end - 1] + self.p.lines[l.end - 1].len
    }

    fn line(&self, i: usize) -> String {
        self.get(self.p.starts[i]..self.p.starts[i] + self.p.lines[i].len)
    }

    /// Rewrites whole lines, keeping the selection on what it was on.
    fn each(&self, sel: &Range<usize>, lines: Range<usize>, mut f: impl FnMut(usize, String) -> String) -> Change {
        let range = self.span(&lines);
        let mut new = String::new();
        let mut map = (sel.start, sel.end);
        let mut grown = 0isize;
        for i in lines.clone() {
            let old = self.line(i);
            let made = f(i, old.clone());
            let (at, end) = (self.p.starts[i], self.p.starts[i] + self.p.lines[i].len);
            // What is the same at the end of both lines says where the cursor goes.
            let (o, m): (Vec<u16>, Vec<u16>) = (old.encode_utf16().collect(), made.encode_utf16().collect());
            let tail = o.iter().rev().zip(m.iter().rev()).take_while(|(a, b)| a == b).count();
            let by = m.len() as isize - o.len() as isize;
            for (s, d) in [(sel.start, &mut map.0), (sel.end, &mut map.1)] {
                if (at..=end).contains(&s) {
                    let start = (at as isize + grown) as usize;
                    *d = if end - s <= tail { start + m.len() - (end - s) } else { start + (s - at).min(m.len() - tail) };
                }
            }
            grown += by;
            if i > lines.start {
                new.push_str(&self.get(self.p.starts[i - 1] + self.p.lines[i - 1].len..at));
            }
            new.push_str(&made);
        }
        let stop = range.start + len(&new);
        Change { range, new, select: map.0.min(stop)..map.1.min(stop).max(map.0.min(stop)) }
    }

    fn word(&self, at: usize) -> Range<usize> {
        let ok = |i: usize| {
            self.u.get(i).is_some_and(|u| {
                char::from_u32(u32::from(*u)).is_none_or(|c| c.is_alphanumeric() || matches!(c, '_' | '\'' | '’') || ('\u{900}'..'\u{E00}').contains(&c) || ('\u{300}'..'\u{370}').contains(&c))
            })
        };
        let (mut a, mut z) = (at, at);
        while a > 0 && ok(a - 1) {
            a -= 1;
        }
        while ok(z) {
            z += 1;
        }
        a..z
    }
}

/// The address to choose where Link is asked for on a link already there, as
/// links cannot hold one another: an empty range in it where there is none to
/// show. None where a new link may be made, and Err where neither will do.
pub fn link_at(text: &str, p: &Parsed, sel: Range<usize>) -> Option<Result<Range<usize>, ()>> {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
    let byte = |unit: usize| {
        let mut n = 0;
        text.char_indices()
            .find(|(_, c)| {
                let here = n;
                n += c.len_utf16();
                here >= unit
            })
            .map_or(text.len(), |x| x.0)
    };
    let unit = |byte: usize| len(&text[..byte]);
    let (a, z) = (byte(sel.start), byte(sel.end));
    // Within it, or holding some of it.
    let meets = |r: &Range<usize>| a < r.end && r.start < z.max(a + 1) && !(a == z && a == r.start);
    let o = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES | Options::ENABLE_GFM | Options::ENABLE_MATH;
    let mut events = Parser::new_ext(text, o).into_offset_iter();
    while let Some((e, r)) = events.next() {
        let (kind, image) = match e {
            Event::Start(Tag::Link { link_type, .. }) => (link_type, false),
            Event::Start(Tag::Image { link_type, .. }) => (link_type, true),
            Event::FootnoteReference(_) if meets(&r) => return Some(Err(())),
            _ => continue,
        };
        // A picture can be the words of a link, when all of it is chosen.
        if !meets(&r) || image && a <= r.start && r.end <= z {
            continue;
        }
        return Some(match kind {
            LinkType::Inline => {
                // Past the words, which may hold brackets of their own.
                let mut words = r.start + if image { 2 } else { 1 };
                for (_, inner) in events.by_ref().take_while(|x| x.1.start < r.end && x.1 != r) {
                    words = words.max(inner.end);
                }
                address(&text[..r.end], words).map(|x| unit(x.start)..unit(x.end)).ok_or(())
            }
            LinkType::Autolink | LinkType::Email => Ok(unit(r.start + 1)..unit(r.end - 1)),
            _ => Err(()),
        });
    }
    // Addresses that are links with no marks, and links written in HTML.
    let i = p.line_at(sel.start);
    let (l, s) = (p.lines.get(i)?, p.starts[i]);
    let from = sel.start.checked_sub(s)?;
    let to = sel.end - s;
    let run = l.runs.iter().find(|r| r.flags & LINK != 0 && r.flags & (MARK | SUP) == 0 && r.range.start < from && to.max(from) < r.range.end)?;
    let range = s + run.range.start..s + run.range.end;
    let said = &text[byte(range.start)..byte(range.end)];
    Some(if said.contains("://") || said.starts_with("www.") || said.contains('@') { Ok(range) } else { Err(()) })
}

/// Where the address stands in `[words](address "title")`, `words` being at or
/// before the end of the words.
fn address(link: &str, words: usize) -> Option<Range<usize>> {
    let mut at = words + link.get(words..)?.find("](")? + 2;
    at += link[at..].len() - link[at..].trim_start_matches(|c: char| c.is_whitespace() || c == '>').len();
    if let Some(r) = link[at..].strip_prefix('<') {
        return Some(at + 1..at + 1 + r.find('>')?);
    }
    let (mut deep, mut escaped) = (0, false);
    let end = link[at..].char_indices().find(|&(_, c)| {
        if std::mem::take(&mut escaped) {
            return false;
        }
        match c {
            '\\' => escaped = true,
            '(' => deep += 1,
            ')' if deep == 0 => return true,
            ')' => deep -= 1,
            _ => return c.is_whitespace(),
        }
        false
    })?;
    Some(at..at + end.0)
}

/// The word at a place, or an empty range.
pub fn word_at(text: &str, p: &Parsed, at: usize) -> Range<usize> {
    Text { u: text.encode_utf16().collect(), p, nl: "\n" }.word(at)
}

/// The styled stretch around a place with its marks, or the whole line.
pub fn styled_at(p: &Parsed, at: usize) -> Range<usize> {
    let i = p.line_at(at);
    let (l, s) = (&p.lines[i], p.starts[i]);
    let rel = at - s;
    match styled(l, rel) {
        Some(r) => s + r.start..s + r.end,
        None => match l.cells.iter().find(|c| c.outer.end >= rel) {
            Some(c) => s + c.inner.start..s + c.inner.end,
            None => s + l.prefix..s + l.len.max(l.prefix),
        },
    }
}

/// What Command-Delete takes away with the cursor at `at`: back to the start
/// of its line on screen, `from`, but never into the line before, its list
/// mark or quote, or the cell before. At the start of a line only the line
/// break goes, and nothing where a mark or a cell begins.
pub fn to_line_start(p: &Parsed, at: usize, from: usize, source: bool) -> Option<Range<usize>> {
    let i = p.line_at(at);
    let (l, s) = (p.lines.get(i)?, p.starts[i]);
    let rel = at.checked_sub(s)?;
    let edge = s + match l.cells.iter().find(|c| c.outer.end >= rel) {
        _ if source => 0,
        Some(c) if c.inner.start <= rel => c.inner.start,
        Some(_) => return None,
        None if l.cells.is_empty() => l.prefix.min(rel),
        None => return None,
    };
    let start = if from < at { from.max(edge) } else { edge };
    if start < at {
        return Some(start..at);
    }
    let bare = source || l.cells.is_empty() && l.prefix == 0;
    (rel == 0 && bare && i > 0).then(|| s - (p.lines[i - 1].full - p.lines[i - 1].len)..s)
}

/// Runs that touch each other, around a place, if any of them is styled.
fn styled(l: &Line, rel: usize) -> Option<Range<usize>> {
    let k = l.runs.iter().position(|r| r.range.start <= rel && rel <= r.range.end && r.flags != MARK)?;
    let (mut a, mut z) = (k, k);
    while a > 0 && l.runs[a - 1].range.end == l.runs[a].range.start {
        a -= 1;
    }
    while z + 1 < l.runs.len() && l.runs[z + 1].range.start == l.runs[z].range.end {
        z += 1;
    }
    Some(l.runs[a].range.start..l.runs[z].range.end)
}

/// The list mark at the start of a line, after `skip` bytes: its length.
fn mark(s: &str) -> usize {
    let t = s.trim_start_matches([' ', '\t']);
    let indent = s.len() - t.len();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let m = if t.starts_with(['-', '*', '+']) {
        1
    } else if digits > 0 && t[digits..].starts_with(['.', ')']) {
        digits + 1
    } else {
        return 0;
    };
    let rest = &t[m..];
    let sp = rest.len() - rest.trim_start_matches(' ').len();
    if sp == 0 && !rest.is_empty() {
        return 0;
    }
    let mut n = indent + m + sp.clamp(0, 4);
    let after = &s[n..];
    if ["[ ]", "[x]", "[X]"].iter().any(|b| after.starts_with(b)) && (after.len() == 3 || after[3..].starts_with(' ')) {
        n += (4).min(after.len());
    }
    n
}

fn bare_heading(s: &str) -> (usize, String) {
    let t = s.trim_start_matches(' ');
    let n = t.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&n) && (t.len() == n || t[n..].starts_with([' ', '\t'])) {
        let body = t[n..].trim();
        let cut = body.trim_end_matches('#');
        let body = if cut.is_empty() || cut.ends_with(' ') { cut.trim_end() } else { body };
        return (n, body.to_owned());
    }
    (0, s.to_owned())
}

/// The lines of the code or maths block that line `i` is in, fences and all.
fn block(p: &Parsed, i: usize) -> Option<Range<usize>> {
    let joins = |a: usize, b: usize| {
        matches!(
            (p.lines[a].kind, p.lines[b].kind),
            (Kind::Fence { open: true }, Kind::Code { .. } | Kind::Fence { open: false }) | (Kind::Code { .. }, Kind::Code { first: false, .. } | Kind::Fence { open: false })
        )
    };
    if !matches!(p.lines.get(i)?.kind, Kind::Code { .. } | Kind::Fence { .. }) {
        return None;
    }
    let (mut a, mut z) = (i, i + 1);
    while a > 0 && joins(a - 1, a) {
        a -= 1;
    }
    while z < p.lines.len() && joins(z - 1, z) {
        z += 1;
    }
    Some(a..z)
}

/// Lines widened so that no code or maths block is cut in two.
fn whole_blocks(p: &Parsed, ls: Range<usize>) -> Range<usize> {
    block(p, ls.start).map_or(ls.start, |b| b.start)..block(p, ls.end - 1).map_or(ls.end, |b| b.end)
}

/// Code Block and Maths Block: take the fences away from a block the selection
/// is in, or put them around the lines it touches.
fn fence(t: &Text, sel: Range<usize>, f: &str) -> Option<Change> {
    let math = f == "$$";
    let ls = t.lines(&sel);
    let said = |i: usize| t.get(t.p.starts[i] + t.p.lines[i].prefix.min(t.p.lines[i].len)..t.p.starts[i] + t.p.lines[i].len).trim().to_owned();
    if let Some(b) = block(t.p, ls.start).filter(|b| ls.end <= b.end) {
        let head = said(b.start);
        let ours = if math { head.starts_with("$$") || head.trim_start_matches(['`', '~']).trim_start().to_ascii_lowercase().starts_with("math") } else { !head.starts_with("$$") };
        // A fence of the other kind would only become part of what is shown.
        return if ours { unfence(t, sel, b) } else { None };
    }
    if math {
        let one = said(ls.start);
        if ls.len() == 1 && one.len() >= 4 && one.starts_with("$$") && one.ends_with("$$") {
            // With more marks than two it is not one formula, and no mark could go.
            if one.matches("$$").count() != 2 {
                return None;
            }
            return Some(t.each(&sel, ls, |_, s| s.replacen("$$", "", 2)));
        }
        // Maths with a blank line in it, or none yet, is not read as a block,
        // but its two marks are still there to take away.
        // The marks of a block that is read as one are never half of such a pair,
        // and neither is a mark that closes one opened higher up.
        let mark = |i: usize| i < t.p.lines.len() && block(t.p, i).is_none() && said(i) == "$$";
        let pair = |a: usize, z: usize| mark(a) && mark(z) && (0..a).filter(|i| mark(*i)).count() % 2 == 0;
        if ls.len() > 1 && pair(ls.start, ls.end - 1) {
            return unfence(t, sel, ls);
        }
        if ls.start > 0 && pair(ls.start - 1, ls.end) {
            return unfence(t, sel, ls.start - 1..ls.end + 1);
        }
        if ls.clone().any(|i| matches!(t.p.lines[i].kind, Kind::Code { .. } | Kind::Fence { .. })) {
            return None;
        }
    }
    let ls = whole_blocks(t.p, ls);
    // Longer than any fence inside, so that it is this one that holds them.
    let inner = ls.clone().map(|i| said(i).bytes().take_while(|b| *b == b'`').count()).max().unwrap_or(0);
    let f = if !math && inner >= 3 { "`".repeat(inner + 1) } else { f.to_owned() };
    let r = t.span(&ls);
    let body = t.get(r.clone());
    let nl = t.nl;
    let close = f.trim_end_matches(char::is_alphabetic);
    let new = format!("{f}{nl}{body}{nl}{close}");
    let at = r.start + len(&f) + nl.len();
    // An empty block of code asks for its language first.
    let select = if body.is_empty() && !math { r.start + len(&f)..r.start + len(&f) } else { at..at + len(&body) };
    Some(Change { range: r, new, select })
}

/// The block on lines `b` without what made it one: its fences, or the indent
/// of a block that has none.
fn unfence(t: &Text, sel: Range<usize>, b: Range<usize>) -> Option<Change> {
    let first = t.line(b.start);
    let at = ["```", "~~~", "$$"].iter().filter_map(|m| first.find(m)).min();
    // Each line that stays, and how far its words have moved.
    let mut kept: Vec<(usize, String, isize)> = b.clone().map(|i| (i, t.line(i), 0)).collect();
    if let Some(at) = at {
        let (head, rest) = first.split_at(at);
        let z = b.end - 1;
        let close = t.line(z);
        let alone = |s: &str| {
            let s = s.trim_start_matches(['>', ' ', '\t']);
            s.starts_with("$$") && s[2..].trim().is_empty() || (s.starts_with("```") || s.starts_with("~~~")) && s.trim_end().trim_start_matches(['`', '~']).is_empty()
        };
        if z > b.start && (matches!(t.p.lines[z].kind, Kind::Fence { open: false }) || alone(&close)) {
            kept.pop();
        } else if rest.starts_with("$$")
            && let Some(x) = kept.last_mut().filter(|_| z > b.start)
            && let Some(cut) = x.1.trim_end().strip_suffix("$$")
        {
            x.1 = cut.trim_end().to_owned();
        }
        // The words of a `$$ x` line stay; a fence alone on its line goes.
        if let Some(words) = rest.strip_prefix("$$").map(str::trim_start).filter(|w| !w.is_empty()) {
            let made = format!("{head}{words}");
            kept[0].2 = len(&made) as isize - len(&first) as isize;
            kept[0].1 = made;
        } else {
            kept.remove(0);
            // A list mark or the like before the fence moves to the next line.
            if !head.trim_matches(['>', ' ', '\t']).is_empty() {
                match kept.first_mut() {
                    Some(k) => {
                        let made = format!("{head}{}", k.1.trim_start_matches(['>', ' ', '\t']));
                        k.2 = len(&made) as isize - len(&k.1) as isize;
                        k.1 = made;
                    }
                    None => kept.push((b.start, head.trim_end().to_owned(), 0)),
                }
            }
        }
    } else {
        for (i, s, by) in &mut kept {
            let q = past_quote(s, t.p.lines[*i].quote);
            let rest = &s[q..];
            let have = rest.bytes().take(4).take_while(|b| *b == b' ').count();
            let cut = if have == 0 && rest.starts_with('\t') { 1 } else { have };
            s.replace_range(q..q + cut, "");
            *by = -(cut as isize);
        }
    }
    let range = t.span(&b);
    let mut new = String::new();
    let mut to = Vec::new();
    for (n, (i, s, by)) in kept.iter().enumerate() {
        to.push((*i, range.start + len(&new), len(s), *by));
        new.push_str(s);
        if n + 1 < kept.len() {
            new.push_str(&t.get(t.p.starts[*i] + t.p.lines[*i].len..t.p.starts[*i] + t.p.lines[*i].full));
        }
    }
    if new == t.get(range.clone()) {
        return None;
    }
    let (end, grown) = (range.start + len(&new), len(&new) as isize - range.len() as isize);
    let map = |s: usize| {
        if s < range.start {
            return s;
        }
        if s > range.end {
            return (s as isize + grown) as usize;
        }
        let i = t.p.line_at(s);
        match to.iter().find(|x| x.0 >= i) {
            Some(&(j, at, n, by)) if j == i => at + ((s - t.p.starts[i]) as isize + by).clamp(0, n as isize) as usize,
            Some(x) => x.1,
            None => end,
        }
    };
    Some(Change { select: map(sel.start)..map(sel.end), range: range.clone(), new })
}

/// Delete Word takes with it the marks that would be left around nothing,
/// which would then show as they are written.
fn delete_word(t: &Text, at: usize) -> Option<Change> {
    let i = t.p.line_at(at);
    let (l, s) = (&t.p.lines[i], t.p.starts[i]);
    let word = t.word(at);
    let (mut a, mut z) = (word.start.saturating_sub(s), word.end.saturating_sub(s));
    let hidden = |k: usize| l.runs.iter().any(|r| r.flags & MARK != 0 && r.range.contains(&k));
    // `_` is part of a word, but not where it is a mark.
    while a < z && hidden(a) {
        a += 1;
    }
    while a < z && hidden(z - 1) {
        z -= 1;
    }
    if a == z {
        return None;
    }
    // What the word was read as, such as bold: its own marks say the same.
    let flags = l.runs.iter().find(|r| r.range.contains(&a)).map_or(0, |r| r.flags);
    let said = |r: &Range<usize>| t.get(s + r.start..s + r.end);
    let before = |k: usize| l.runs.iter().find(|r| r.flags & MARK != 0 && r.range.end == k && r.flags & !MARK & !flags == 0);
    let after = |k: usize| l.runs.iter().find(|r| r.flags & MARK != 0 && r.range.start == k && r.flags & !MARK & !flags == 0);
    while let (Some(x), Some(y)) = (before(a), after(z)) {
        let (open, close) = (said(&x.range), said(&y.range));
        let pair = open == close && x.flags == y.flags || open.starts_with('<') && close.starts_with("</") || open == "[" && close.starts_with(']') || open == "![" && close.starts_with(']');
        if !pair {
            break;
        }
        (a, z) = (x.range.start, y.range.end);
    }
    let (mut range, mut new) = (s + a..s + z, String::new());
    // With a mark left on one side only, the space next to it moves outside,
    // as emphasis cannot start or end with one.
    let marks = |m: &str| !m.is_empty() && m.chars().all(|c| matches!(c, '*' | '_' | '~' | '='));
    let space = |u: &u16| *u == 32 || *u == 9;
    let (mut open, mut close) = (a, z);
    while let Some(x) = before(open).filter(|x| marks(&said(&x.range))) {
        open = x.range.start;
    }
    while let Some(y) = after(close).filter(|y| marks(&said(&y.range))) {
        close = y.range.end;
    }
    let trail = t.u[s + z..s + l.len].iter().take_while(|u| space(u)).count();
    let lead = t.u[s..s + a].iter().rev().take_while(|u| space(u)).count();
    if open < a && close == z && trail > 0 {
        range = s + open..s + z + trail;
        new = t.get(s + z..s + z + trail) + &t.get(s + open..s + a);
    } else if close > z && open == a && lead > 0 {
        range = s + a - lead..s + close;
        new = t.get(s + z..s + close) + &t.get(s + a - lead..s + a);
    }
    let cursor = if new.is_empty() {
        range.start
    } else if open < a {
        range.start + len(&new)
    } else {
        range.start + close - z
    };
    Some(Change { select: cursor..cursor, range, new })
}

/// The words of a selection as a spreadsheet takes a table: a line to a row
/// and a tab between cells. `shown` gives the characters of a stretch that can
/// be seen.
pub fn plain_words(p: &Parsed, sel: Range<usize>, shown: impl Fn(Range<usize>) -> String) -> String {
    let ls = touched(p, &sel);
    if !ls.clone().any(|i| matches!(p.lines[i].kind, Kind::Row(_))) {
        return shown(sel);
    }
    let cut = |a: usize, z: usize| {
        let (a, z) = (a.max(sel.start), z.min(sel.end));
        if a < z { shown(a..z) } else { String::new() }
    };
    let mut out = String::new();
    for i in ls {
        let (l, s) = (&p.lines[i], p.starts[i]);
        match l.kind {
            // The line under the headings is not a row.
            Kind::Row(RowKind::Delimiter) => {}
            Kind::Row(_) => {
                // Up to the pipe that closes the row, which would be a tab.
                let last = l.cells.last().map_or(l.len, |c| c.outer.end);
                out.push_str(&cut(s, s + last).replace('\n', " "));
                out.push_str(&cut(s + l.len, s + l.full));
            }
            _ => out.push_str(&cut(s, s + l.full)),
        }
    }
    out
}

pub fn run(text: &str, p: &Parsed, sel: Range<usize>, cmd: Cmd) -> Option<Change> {
    let t = Text { u: text.encode_utf16().collect(), p, nl: if text.contains("\r\n") { "\r\n" } else { "\n" } };
    if p.lines.is_empty() {
        return None;
    }
    // Never between the two halves of a line ending.
    let out = |i: usize| if i > 0 && t.u.get(i) == Some(&10) && t.u[i - 1] == 13 { i - 1 } else { i };
    let sel = out(sel.start)..out(sel.end);
    match cmd {
        Cmd::Wrap(a, z) => wrap(&t, sel, a, z),
        Cmd::Clear => clear(&t, sel),
        Cmd::Heading(_) | Cmd::Raise | Cmd::Lower => heading(&t, sel, cmd),
        Cmd::Quote => {
            // A `>` inside a block of code would only be more code.
            let ls = whole_blocks(p, t.lines(&sel));
            let all = ls.clone().all(|i| t.line(i).trim_start().starts_with('>') || p.lines[i].kind == Kind::Blank);
            Some(t.each(&sel, ls, |_, s| match (all, s.trim_start().strip_prefix('>')) {
                (true, Some(r)) => r.strip_prefix(' ').unwrap_or(r).to_owned(),
                (true, None) => s,
                (false, _) if s.is_empty() => ">".into(),
                (false, _) => format!("> {s}"),
            }))
        }
        Cmd::List(kind) => list(&t, sel, kind),
        Cmd::Fence(f) => fence(&t, sel, f),
        Cmd::Insert(s) => {
            let i = p.line_at(sel.end);
            let nl = t.nl;
            let s = s.replace('\n', nl);
            let (at, l) = (p.starts[i], &p.lines[i]);
            if l.kind == Kind::Blank {
                let n = at + len(&s);
                return Some(Change { range: at..at + l.len, new: s, select: n..n });
            }
            let at = at + l.len;
            let new = format!("{nl}{nl}{s}{}", if p.lines.get(i + 1).is_none_or(|n| n.kind == Kind::Blank) { "" } else { nl });
            let n = at + len(new.trim_end_matches(['\r', '\n']));
            Some(Change { range: at..at, new, select: n..n })
        }
        Cmd::Alert(n) => {
            let ls = whole_blocks(p, t.lines(&sel));
            let first = ls.start;
            let head = format!("> [!{}]", ALERTS[n as usize].to_uppercase());
            if let Kind::Alert(_) = p.lines[first].kind {
                return Some(t.each(&sel, first..first + 1, |_, _| head.clone()));
            }
            let nl = t.nl;
            let mut c = t.each(&sel, ls, |_, s| format!("> {}", s.trim_start_matches("> ")));
            let by = len(&head) + nl.len();
            c.new = format!("{head}{nl}{}", c.new);
            c.select = c.select.start + by..c.select.end + by;
            Some(c)
        }
        Cmd::Footnote => {
            let mut n = 1;
            while text.contains(&format!("[^{n}]")) {
                n += 1;
            }
            let nl = t.nl;
            let rest = t.get(sel.end..t.u.len());
            let body = rest.trim_end_matches(['\n', '\r']);
            let near = p.lines.iter().rev().find(|l| l.kind != Kind::Blank).is_some_and(|l| matches!(l.marker, Some(Marker::Note(_))));
            let gap = if near { nl.to_owned() } else { format!("{nl}{nl}") };
            let new = format!("[^{n}]{body}{gap}[^{n}]: {nl}");
            let at = sel.end + len(&new) - nl.len();
            Some(Change { range: sel.end..t.u.len(), new, select: at..at })
        }
        Cmd::MoveLines(up) => {
            let ls = t.lines(&sel);
            if ls.clone().any(|i| !p.lines[i].cells.is_empty()) && ls.len() == 1 {
                return run(text, p, sel, Cmd::MoveRow(up));
            }
            let other = if up { ls.start.checked_sub(1)? } else { Some(ls.end).filter(|e| *e < p.lines.len())? };
            if other + 1 == p.lines.len() && p.lines[other].full == 0 {
                return None;
            }
            let (a, b) = if up { (other..other + 1, ls) } else { (ls, other..other + 1) };
            let (ra, rb) = (t.span(&a), t.span(&b));
            let (x, y, mid) = (t.get(ra.clone()), t.get(rb.clone()), t.get(ra.end..rb.start));
            let by = if up { -(rb.start as isize - ra.start as isize) } else { (len(&y) + mid.len()) as isize };
            let go = |s: usize| (s as isize + by).max(0) as usize;
            Some(Change { range: ra.start..rb.end, new: format!("{y}{mid}{x}"), select: go(sel.start)..go(sel.end) })
        }
        Cmd::CopyLines => {
            let ls = t.lines(&sel);
            let mut nl = t.nl.to_owned();
            for tb in &p.tables {
                if ls.end <= tb.lines.start || ls.start >= tb.lines.start + 2 {
                    continue;
                }
                // A second heading row, or a second line under it, would end the
                // table. A whole one can be copied, with a line between them.
                if ls.start > tb.lines.start || ls.end < tb.lines.end {
                    return None;
                }
                if ls.end == tb.lines.end {
                    nl = t.nl.repeat(2);
                }
            }
            let r = t.span(&ls);
            let s = t.get(r.clone());
            let by = len(&s) + nl.len();
            Some(Change { range: r.end..r.end, new: format!("{nl}{s}"), select: sel.start + by..sel.end + by })
        }
        Cmd::DeleteLines => {
            let ls = t.lines(&sel);
            if ls.len() == 1 && !p.lines[ls.start].cells.is_empty() {
                return run(text, p, sel, Cmd::DeleteRow);
            }
            let mut r = t.span(&ls);
            if let Some(n) = p.starts.get(ls.end) {
                r.end = *n;
            } else if ls.start > 0 {
                r.start = p.starts[ls.start - 1] + p.lines[ls.start - 1].len;
            }
            Some(Change { select: r.start..r.start, range: r, new: String::new() })
        }
        Cmd::DeleteWord => delete_word(&t, sel.start),
        Cmd::DeleteStyled => {
            let r = styled_at(p, sel.start);
            (!r.is_empty()).then(|| Change { select: r.start..r.start, range: r, new: String::new() })
        }
        Cmd::Indent(back) => {
            let ls = t.lines(&sel);
            let n = match &p.lines[ls.start].marker {
                Some(Marker::Number(n)) => n.len() + 1,
                Some(_) => 2,
                None => 4,
            };
            let c = t.each(&sel, ls, |_, s| {
                if back {
                    let have = s.bytes().take_while(|b| *b == b' ').count().min(n);
                    if have == 0 { s.strip_prefix('\t').map(str::to_owned).unwrap_or(s) } else { s[have..].to_owned() }
                } else if s.is_empty() {
                    s
                } else {
                    format!("{}{s}", " ".repeat(n))
                }
            });
            Some(c)
        }
        Cmd::Nest(back) => nest(&t, sel, back),
        Cmd::NewTable(rows, columns) => {
            let row = |s: &str| format!("|{}", format!("{s}|").repeat(columns));
            let nl = t.nl;
            let mut s = format!("{}{nl}{}", row("  "), row(" --- "));
            (1..rows).for_each(|_| s.push_str(&format!("{nl}{}", row("  "))));
            let i = p.line_at(sel.end);
            let (at, l) = (p.starts[i], &p.lines[i]);
            let blank = l.kind == Kind::Blank;
            let from = if blank { at } else { at + l.len };
            let lead = if !blank {
                format!("{nl}{nl}")
            } else if i > 0 && p.lines[i - 1].kind != Kind::Blank {
                nl.to_owned()
            } else {
                String::new()
            };
            let end = if p.lines.get(i + 1).is_none_or(|n| n.kind == Kind::Blank) { "" } else { nl };
            let at = from + lead.len() + 2;
            Some(Change { range: from..if blank { from + l.len } else { from }, new: format!("{lead}{s}{end}"), select: at..at })
        }
        _ => table(&t, sel, cmd),
    }
}

/// Moves every list item the selection touches, and the lines that belong to
/// them, by the width of the first one's mark. The spaces go after any `>`.
fn nest(t: &Text, sel: Range<usize>, back: bool) -> Option<Change> {
    let ls = t.lines(&sel);
    let n = nest_width(t.p, &sel)?;
    let is_item = |i: usize| matches!(t.p.lines[i].marker, Some(Marker::Bullet | Marker::Number(_) | Marker::Task { .. }));
    let indent = |i: usize| {
        let s = t.line(i);
        s[past_quote(&s, t.p.lines[i].quote)..].bytes().take_while(|b| matches!(b, b' ' | b'\t')).count()
    };
    // A line under an item goes out only if the item it belongs to can.
    let held = |i: usize| {
        let mine = indent(i);
        (0..i).rev().find(|j| is_item(*j) && t.p.lines[*j].quote == t.p.lines[i].quote && indent(*j) < mine).is_none_or(|j| indent(j) == 0)
    };
    Some(t.each(&sel, ls, |i, s| {
        let l = &t.p.lines[i];
        let item = is_item(i);
        if !(item || l.depth > 0 && l.kind != Kind::Blank) || back && !item && held(i) {
            return s;
        }
        let (q, rest) = s.split_at(past_quote(&s, l.quote));
        if !back {
            return format!("{q}{}{rest}", " ".repeat(n));
        }
        let have = rest.bytes().take_while(|b| *b == b' ').count().min(n);
        let rest = if have == 0 { rest.strip_prefix('\t').unwrap_or(rest) } else { &rest[have..] };
        format!("{q}{rest}")
    }))
}

/// How far Tab moves the list items a selection touches: the width of the
/// first one's mark. None where it touches no item.
pub fn nest_width(p: &Parsed, sel: &Range<usize>) -> Option<usize> {
    touched(p, sel).find_map(|i| match &p.lines[i].marker {
        Some(Marker::Number(n)) => Some(n.len() + 1),
        Some(Marker::Bullet | Marker::Task { .. }) => Some(2),
        _ => None,
    })
}

/// Bytes taken by the `>` marks at the start of a line.
fn past_quote(s: &str, quote: u8) -> usize {
    let mut q = 0;
    for _ in 0..quote {
        let Some(r) = s[q..].trim_start_matches([' ', '\t']).strip_prefix('>') else { break };
        q = s.len() - r.strip_prefix(' ').unwrap_or(r).len();
    }
    q
}

/// What the line after an item starts with: the same mark, the next number,
/// an empty box.
pub fn next_mark(prefix: &str, marker: &Marker) -> String {
    let mut p = prefix.to_owned();
    match marker {
        Marker::Task { at, .. } => p.replace_range(*at..*at + 1, " "),
        Marker::Number(n) => {
            let k: u64 = n.trim_end_matches(['.', ')']).parse().unwrap_or(0);
            let new = format!("{}{}", k + 1, n.chars().next_back().unwrap_or('.'));
            p = p.replacen(n.as_str(), &new, 1);
        }
        Marker::Note(_) => p.clear(),
        Marker::Bullet => {}
    }
    p
}

/// A line left empty on purpose, with a blank line on any side where the
/// neighbour would otherwise take it in. `bare` is what the blank lines hold.
fn set_apart(t: &Text, i: usize, start: &str, bare: &str, above: bool) -> Change {
    let (at, l) = (t.p.starts[i], &t.p.lines[i]);
    let nl = t.nl;
    let below = t.p.lines.get(i + 1).is_some_and(|n| n.kind != Kind::Blank);
    let head = if above { format!("{bare}{nl}{start}") } else { start.to_owned() };
    let cursor = at + len(&head);
    let new = if below && above { format!("{head}{nl}{bare}") } else { head };
    Change { range: at..at + l.len, new, select: cursor..cursor }
}

/// Return on an empty item: it goes out one level, and at the top the list
/// ends, with a blank line so that what is typed next is not part of it.
pub fn end_item(text: &str, p: &Parsed, i: usize) -> Change {
    let t = Text { u: text.encode_utf16().collect(), p, nl: if text.contains("\r\n") { "\r\n" } else { "\n" } };
    let l = &p.lines[i];
    let line = t.line(i);
    let q = &line[..past_quote(&line, l.quote)];
    let indent = |s: &str, quote: u8| s[past_quote(s, quote)..].bytes().take_while(|b| matches!(b, b' ' | b'\t')).count();
    let mine = indent(&line, l.quote);
    if matches!(l.marker, Some(Marker::Note(_))) {
        return set_apart(&t, i, q, q.trim_end(), false);
    }
    for j in (0..i).rev() {
        let o = &p.lines[j];
        if o.quote != l.quote || (o.depth == 0 && o.kind != Kind::Blank) {
            break;
        }
        let s = t.line(j);
        if let Some(m) = &o.marker
            && indent(&s, o.quote) < mine
        {
            let new = next_mark(&t.get(p.starts[j]..p.starts[j] + o.prefix), m);
            let at = p.starts[i];
            let cursor = at + len(&new);
            return Change { range: at..at + l.len, new, select: cursor..cursor };
        }
    }
    let above = i > 0 && p.lines[i - 1].kind != Kind::Blank;
    set_apart(&t, i, q, q.trim_end(), above)
}

/// Return on an empty line at the end of a quote goes out of it, one level,
/// with a blank line so that what is typed next is not part of it. None in
/// the middle of a quote, where the quote carries on.
pub fn end_quote(text: &str, p: &Parsed, i: usize) -> Option<Change> {
    let l = p.lines.get(i)?;
    if l.quote == 0 || l.marker.is_some() || l.kind != Kind::Blank && l.prefix < l.len {
        return None;
    }
    let t = Text { u: text.encode_utf16().collect(), p, nl: if text.contains("\r\n") { "\r\n" } else { "\n" } };
    let line = t.line(i);
    if !line.trim_end().ends_with('>') || p.lines.get(i + 1).is_some_and(|n| n.quote >= l.quote) {
        return None;
    }
    let out = &line[..line.rfind('>')?];
    Some(set_apart(&t, i, out, out.trim_end(), i > 0 && p.lines[i - 1].quote >= l.quote))
}

/// Backspace among a heading's hashes, or where its words begin, makes it a
/// paragraph. `at` is the cursor. The start of the line is left alone, so
/// Backspace there still joins with the line above.
pub fn unhead(text: &str, p: &Parsed, at: usize) -> Option<Change> {
    let i = p.line_at(at);
    let l = p.lines.get(i)?;
    if !matches!(l.kind, Kind::Heading(_)) {
        return None;
    }
    let t = Text { u: text.encode_utf16().collect(), p, nl: "\n" };
    let (line, start) = (t.line(i), l.prefix);
    let rest = line.get(start..)?;
    let (n, body) = bare_heading(rest);
    // The indent, the #s and the spaces after them.
    let marks = rest.trim_start_matches(' ').trim_start_matches('#').trim_start_matches([' ', '\t']);
    let from = p.starts[i] + start;
    let words = from + rest.len() - marks.len();
    (n > 0 && at > from && at <= words).then(|| Change { range: from..p.starts[i] + l.len, new: body, select: from..from })
}

/// Control-Return: a line break that Markdown reads as one. `<br>` where a
/// line cannot be cut (a table cell, a heading), a backslash at the end of the
/// line elsewhere. In code it is a new line. None where neither would do.
pub fn line_break(text: &str, p: &Parsed, sel: Range<usize>) -> Option<Change> {
    let i = p.line_at(sel.start);
    let l = p.lines.get(i)?;
    let t = Text { u: text.encode_utf16().collect(), p, nl: if text.contains("\r\n") { "\r\n" } else { "\n" } };
    let (at, line) = (p.starts[i], t.line(i));
    let before = t.get(at..sel.start);
    let made = |new: &str| {
        let new = new.to_owned();
        let n = sel.start + len(&new);
        Some(Change { range: sel.clone(), new, select: n..n })
    };
    if !l.cells.is_empty() {
        let inside = |x: usize| x.checked_sub(at).and_then(|x| l.cells.iter().position(|c| c.outer.start <= x && x <= c.outer.end));
        return match inside(sel.start) {
            Some(c) if inside(sel.end) == Some(c) && l.kind != Kind::Row(RowKind::Delimiter) => made("<br>"),
            _ => None,
        };
    }
    let words = before.len() > l.prefix && !before[l.prefix..].trim_matches(['#', ' ', '\t']).is_empty();
    if matches!(l.kind, Kind::Heading(_)) {
        return if words && p.line_at(sel.end) == i { made("<br>") } else { None };
    }
    // What the next line starts with to stay in the same quote and item.
    let q = past_quote(&line, l.quote);
    let cont = match &l.marker {
        Some(Marker::Note(_)) => format!("{}    ", &line[..q]),
        Some(Marker::Task { at, .. }) => format!("{}{}", &line[..q], " ".repeat(at - 1 - q)),
        Some(_) => format!("{}{}", &line[..q], " ".repeat(l.prefix - q)),
        None => line[..l.prefix.min(line.len())].to_owned(),
    };
    // Not where a backslash would be read as itself, or is there already.
    let after = t.get(sel.end..p.starts[p.line_at(sel.end)] + p.lines[p.line_at(sel.end)].len);
    let ends_word = after.chars().next().is_none_or(char::is_whitespace);
    let plain = !matches!(l.kind, Kind::Para)
        || !words
        || before.matches('`').count() % 2 == 1
        || before.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
        || read_by_program(text, p, sel.start, true, ends_word);
    let new = format!("{}{}{cont}", if plain { "" } else { "\\" }, t.nl);
    // Spaces left at the start of the next line would be hidden, with the
    // cursor before them: what was typed there would take the break apart.
    let spaces = if plain { 0 } else { after.len() - after.trim_start_matches([' ', '\t']).len() };
    let n = sel.start + len(&new);
    Some(Change { range: sel.start..sel.end + spaces, new, select: n..n })
}

/// Backspace where a line begins, after a line that ends in the backslash of a
/// line break: the backslash goes with the line ending, or it would be left to
/// show, or to act on what it is joined to. `at` is the cursor.
pub fn unbreak(text: &str, p: &Parsed, at: usize) -> Option<Change> {
    let i = p.line_at(at);
    let (l, up) = (p.lines.get(i)?, p.lines.get(i.checked_sub(1)?)?);
    let rel = at - p.starts[i];
    let start = rel == l.prefix || l.kind == Kind::Blank && rel == l.len;
    if !start || l.marker.is_some() || l.quote != up.quote || !matches!(l.kind, Kind::Para | Kind::Blank) || up.kind != Kind::Para {
        return None;
    }
    let t = Text { u: text.encode_utf16().collect(), p, nl: "\n" };
    let line = t.line(i - 1);
    let slash = p.starts[i - 1] + up.len.checked_sub(1)?;
    // The paragraph so far: a span of code may run over several lines.
    let first = (0..i - 1).rev().take_while(|j| p.lines[*j].kind != Kind::Blank).last().unwrap_or(i - 1);
    let code = t.get(p.starts[first]..slash).matches('`').count() % 2 == 1;
    let odd = line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
    (odd && !code && !read_by_program(text, p, slash, true, true)).then(|| Change { range: slash..at, new: String::new(), select: slash..slash })
}

/// Whether a pipe typed in a table row is escaped, so it stays in its cell's
/// text. `kind` is the row's kind, or None on a line that is not (yet) a
/// table row; `rest` is the line after the caret. A pipe in a delimiter row,
/// on a line that is not a table, or with only spaces after it (the pipe that
/// closes a row) is a separator and goes in as it is.
pub fn escapes_pipe(kind: Option<RowKind>, rest: &str) -> bool {
    matches!(kind, Some(RowKind::Header | RowKind::Body)) && !rest.trim().is_empty()
}

/// Whether what is typed at `at` must go in as it is, because it is read by a
/// program and not as words: front matter, HTML and its comments, addresses,
/// link titles and maths. (Code is seen to by the caller.)
pub fn verbatim(text: &str, p: &Parsed, at: usize, math: bool) -> bool {
    read_by_program(text, p, at, math, false)
}

/// `verbatim`, where `ends_word` says that no more of the word follows: an
/// address that is finished there does not take in a line break.
fn read_by_program(text: &str, p: &Parsed, at: usize, math: bool, ends_word: bool) -> bool {
    let i = p.line_at(at);
    let Some(l) = p.lines.get(i) else { return false };
    if matches!(l.kind, Kind::Meta | Kind::Html) {
        return true;
    }
    let t = Text { u: text.encode_utf16().collect(), p, nl: "\n" };
    let line = t.get(p.starts[i]..at);
    // The paragraph so far, for what runs over several lines.
    let first = (0..i).rev().take_while(|j| p.lines[*j].kind != Kind::Blank).last().unwrap_or(i);
    let block = t.get(p.starts[first]..at);
    let comment = block.rfind("<!--").is_some_and(|a| !block[a + 4..].contains("-->"));
    let tag = block.rfind('<').is_some_and(|a| {
        let r = &block[a + 1..];
        !r.contains('>') && r.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
    });
    let word = line.rsplit(char::is_whitespace).next().unwrap_or_default();
    let address = !ends_word && (word.contains("://") || word.starts_with("www.") || word.contains("(www.") || word.contains("mailto:"));
    // Inside the brackets after a link's words: the address and the title.
    let link = line.rfind("](").is_some_and(|a| {
        let mut open = 1;
        !line[a + 2..].chars().any(|c| {
            open += i32::from(c == '(') - i32::from(c == ')');
            open == 0
        })
    });
    let lead = line.trim_start_matches(['>', ' ']);
    let definition = lead.starts_with('[') && !lead.starts_with("[^") && lead.contains("]:");
    comment || tag || address || link || definition || math && in_math(&block, &line)
}

/// Whether a `$` or `$$` is still open. A price such as `$5 ` opens nothing.
fn in_math(block: &str, line: &str) -> bool {
    let bare = |s: &str| s.replace("\\\\", "").replace("\\$", "");
    if bare(block).matches("$$").count() % 2 == 1 {
        return true;
    }
    let line = bare(line).replace("$$", "");
    let mut open = None;
    for (a, _) in line.match_indices('$') {
        let spaced = line[..a].ends_with(char::is_whitespace);
        open = match open {
            Some(_) if !spaced => None,
            _ => Some(a).filter(|_| line[a + 1..].chars().next().is_none_or(|c| !c.is_whitespace())),
        };
    }
    open.is_some_and(|a| {
        let r = &line[a + 1..];
        !(r.starts_with(|c: char| c.is_ascii_digit()) && r.contains(' '))
    })
}

fn wrap(t: &Text, sel: Range<usize>, a: &str, z: &str) -> Option<Change> {
    let (la, lz) = (len(a), len(z));
    let mut r = sel.clone();
    let i = t.p.line_at(sel.start);
    if r.is_empty() {
        // Inside marks of this kind already: take them away.
        let (l, s) = (&t.p.lines[i], t.p.starts[i]);
        if let Some(out) = styled(l, sel.start - s) {
            let whole = s + out.start..s + out.end;
            let text = t.get(whole.clone());
            if text.starts_with(a) && text.ends_with(z) && text.len() > a.len() + z.len() && sel.start > whole.start && sel.start < whole.end {
                let inner = &text[a.len()..text.len() - z.len()];
                let at = sel.start.saturating_sub(la).clamp(whole.start, whole.start + len(inner));
                return Some(Change { range: whole, new: inner.to_owned(), select: at..at });
            }
        }
        r = t.word(sel.start);
        if r.is_empty() {
            // Nothing between the marks yet: the same key leaves again.
            if sel.start >= la && t.get(sel.start - la..sel.start) == a && t.get(sel.start..sel.start + lz) == z {
                return Some(Change { range: sel.start - la..sel.start + lz, new: String::new(), select: sel.start - la..sel.start - la });
            }
            let at = sel.start + la;
            return Some(Change { range: sel.clone(), new: format!("{a}{z}"), select: at..at });
        }
    }
    let space = |i: usize| matches!(t.u[i], 32 | 9 | 10 | 13);
    while r.start < r.end && space(r.start) {
        r.start += 1;
    }
    while r.end > r.start && space(r.end - 1) {
        r.end -= 1;
    }
    if r.is_empty() {
        return None;
    }
    let ls = t.lines(&r);
    if ls.len() > 1 {
        // Marks do not reach over lines of a list or a table, so each gets its own.
        let on = |s: &str| s.len() > a.len() + z.len() && s.starts_with(a) && s.ends_with(z);
        let parts: Vec<(Range<usize>, String)> = ls
            .clone()
            .filter(|i| t.p.lines[*i].len > t.p.lines[*i].prefix && !matches!(t.p.lines[*i].kind, Kind::Row(_)))
            .map(|i| {
                let from = (t.p.starts[i] + t.p.lines[i].prefix).max(r.start);
                let to = (t.p.starts[i] + t.p.lines[i].len).min(r.end);
                (from..to, t.get(from..to))
            })
            .filter(|x| !x.1.trim().is_empty())
            .collect();
        let off = !parts.is_empty() && parts.iter().all(|x| on(&x.1));
        let mut new = String::new();
        let mut at = r.start;
        for (p, s) in parts {
            new.push_str(&t.get(at..p.start));
            new.push_str(&if off { s[a.len()..s.len() - z.len()].to_owned() } else { format!("{a}{s}{z}") });
            at = p.end;
        }
        new.push_str(&t.get(at..r.end));
        let end = r.start + len(&new);
        return Some(Change { select: r.start..end, range: r, new });
    }
    let s = t.get(r.clone());
    // `*` is also half of `**`: count the marks before deciding.
    let run = |c: u16, mut i: isize, by: isize| {
        let mut n = 0;
        while i >= 0 && t.u.get(i as usize) == Some(&c) {
            n += 1;
            i += by;
        }
        n
    };
    let first = a.encode_utf16().next()?;
    let around = r.start >= la && t.get(r.start - la..r.start) == a && t.get(r.end..r.end + lz) == z && {
        let (x, y) = (run(first, r.start as isize - 1, -1), run(first, r.end as isize, 1));
        a != "*" || (x % 2 == 1 && y % 2 == 1)
    };
    let within = s.len() > a.len() + z.len() && s.starts_with(a) && s.ends_with(z) && (a != "*" || !s.starts_with("**") || s.starts_with("***"));
    if around {
        return Some(Change { range: r.start - la..r.end + lz, new: s, select: r.start - la..r.end - la });
    }
    if within {
        let inner = s[a.len()..s.len() - z.len()].to_owned();
        return Some(Change { select: r.start..r.start + len(&inner), range: r, new: inner });
    }
    // The cursor stays where it was in the word.
    let select = if sel.is_empty() { sel.start + la..sel.start + la } else { r.start + la..r.end + la };
    Some(Change { new: format!("{a}{s}{z}"), select, range: r })
}

fn clear(t: &Text, sel: Range<usize>) -> Option<Change> {
    let ls = t.lines(&sel);
    let range = t.span(&ls);
    let mut new = String::new();
    let mut at = range.start;
    let (mut a, mut z) = (sel.start, sel.end);
    for i in ls {
        let (l, s) = (&t.p.lines[i], t.p.starts[i]);
        for r in l.runs.iter().filter(|r| r.flags & MARK != 0 && r.flags != MARK) {
            let hit = styled(l, r.range.start).is_some_and(|x| s + x.start <= sel.end && s + x.end >= sel.start) || r.flags & !MARK == 0;
            if !hit {
                continue;
            }
            let m = s + r.range.start..s + r.range.end;
            new.push_str(&t.get(at..m.start));
            for d in [(sel.start, &mut a), (sel.end, &mut z)] {
                *d.1 -= d.0.clamp(m.start, m.end) - m.start;
            }
            at = m.end;
        }
    }
    new.push_str(&t.get(at..range.end));
    Some(Change { range, new, select: a..z }).filter(|c| c.new != t.get(c.range.clone()))
}

fn heading(t: &Text, sel: Range<usize>, cmd: Cmd) -> Option<Change> {
    let mut ls = t.lines(&sel);
    // A heading underlined with `===` becomes one with `#`.
    if t.p.lines.get(ls.end).is_some_and(|l| l.kind == Kind::Underline) {
        ls.end += 1;
    }
    let under = ls.clone().any(|i| t.p.lines[i].kind == Kind::Underline);
    let level = |i: usize, n: usize| match t.p.lines[i].kind {
        Kind::Heading(k) if n == 0 => k as usize,
        _ => n,
    };
    let same = |k: u8| ls.clone().all(|i| matches!(t.p.lines[i].kind, Kind::Heading(n) if n == k) || matches!(t.p.lines[i].kind, Kind::Blank | Kind::Underline));
    let plain = matches!(cmd, Cmd::Heading(k) if same(k));
    let mut c = t.each(&sel, ls.clone(), |i, s| {
        if matches!(t.p.lines[i].kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Row(_) | Kind::Meta) || (s.trim().is_empty() && ls.len() > 1) {
            return s;
        }
        if t.p.lines[i].kind == Kind::Underline {
            return "\0".into();
        }
        let quote = s.len() - s.trim_start_matches(['>', ' ']).len();
        let quote = if t.p.lines[i].quote > 0 { quote } else { 0 };
        let (q, rest) = s.split_at(quote);
        let (n, mut body) = bare_heading(rest);
        let now = level(i, n);
        let want = match cmd {
            Cmd::Heading(k) => {
                if plain {
                    0
                } else {
                    k as usize
                }
            }
            Cmd::Raise => {
                if now == 0 {
                    6
                } else {
                    (now - 1).max(1)
                }
            }
            _ => {
                if now == 0 {
                    0
                } else if now == 6 {
                    0
                } else {
                    now + 1
                }
            }
        };
        if want > 0 && n == 0 {
            let m = mark(&body);
            body = body[m..].to_owned();
        }
        if want == 0 { format!("{q}{body}") } else { format!("{q}{} {body}", "#".repeat(want)) }
    });
    if under {
        c.new = c.new.replace("\r\n\0", "").replace("\n\0", "").replace('\0', "");
        let end = c.range.start + len(&c.new);
        c.select = c.select.start.min(end)..c.select.end.min(end);
    }
    Some(c)
}

fn list(t: &Text, sel: Range<usize>, kind: List) -> Option<Change> {
    let mut ls = t.lines(&sel);
    let chosen = ls.clone();
    let listed = |i: usize| matches!(t.p.lines[i].marker, Some(Marker::Bullet | Marker::Number(_) | Marker::Task { .. }));
    // A line of an item that goes on under its words.
    let under = |i: usize| t.p.lines[i].marker.is_none() && t.p.lines[i].depth > 0;
    let is = |i: usize| match (&t.p.lines[i].marker, kind) {
        (Some(Marker::Bullet), List::Bullet) | (Some(Marker::Number(_)), List::Number) | (Some(Marker::Task { .. }), List::Task) => true,
        _ => chosen.len() > 1 && (t.p.lines[i].kind == Kind::Blank || under(i) && chosen.clone().any(listed)),
    };
    let off = chosen.clone().all(is);
    // Where the `>`s end, how long the indent is, and how far it reaches.
    let parts = |i: usize| {
        let s = t.line(i);
        let q = past_quote(&s, t.p.lines[i].quote);
        let bytes = s.len() - q - s[q..].trim_start_matches([' ', '\t']).len();
        (q, bytes, width(&s[q..q + bytes]))
    };
    // Where the words of an item would start.
    let column = |i: usize| {
        let (q, bytes, indent) = parts(i);
        let s = t.line(i);
        let m = mark(&s[q..]);
        // A box is not part of the mark that items nest under.
        indent + s[q + bytes..q + m.max(bytes)].find(' ').map_or(2, |k| k + 1)
    };
    // What belongs to a chosen item comes along, so that it stays under it.
    if let Some(top) = chosen.clone().filter(|i| listed(*i)).map(column).min().filter(|_| !off) {
        let quote = t.p.lines[ls.start].quote;
        let mut i = ls.end;
        while i < t.p.lines.len() && t.p.lines[i].quote == quote && (t.p.lines[i].kind == Kind::Blank || parts(i).2 >= top) {
            if t.p.lines[i].kind != Kind::Blank {
                ls.end = i + 1;
            }
            i += 1;
        }
    }
    // A code block that moves goes whole.
    if let Some(b) = block(t.p, ls.end - 1).filter(|b| b.start >= ls.start) {
        ls.end = ls.end.max(b.end);
    }
    // The items the line at hand is inside: indent and words before and after,
    // and the number.
    let mut open: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
    let mut quote = 0;
    Some(t.each(&sel, ls, |i, s| {
        let l = &t.p.lines[i];
        if s.trim().is_empty() && (chosen.len() > 1 || !chosen.contains(&i)) {
            return s;
        }
        if l.quote != quote {
            open.clear();
            quote = l.quote;
        }
        let (q, bytes, indent) = parts(i);
        let (q, rest) = s.split_at(q);
        let fixed = matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Row(_) | Kind::Blank) && l.marker.is_none() && s.trim() != "";
        let item = listed(i);
        // Lines that are not made into items move as far as the item they are in.
        if !chosen.contains(&i) && !item || fixed || under(i) && !open.is_empty() || matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Row(_)) {
            // A code block goes where its opening fence goes, and stays where it
            // is if that fence is not in an item.
            let anchor = match block(t.p, i) {
                Some(b) if b.start < i && (b.start < chosen.start || t.p.lines[b.start].depth == 0) => return s,
                Some(b) => parts(b.start).2,
                None => indent,
            };
            return match open.iter().rev().find(|o| anchor >= o.1) {
                Some(o) if !off && o.1 != o.3 => format!("{q}{}", reindent(rest, o.1, o.3)),
                _ => s,
            };
        }
        let m = mark(rest).max(bytes);
        let body = bare_heading(&rest[m..]).1;
        if off {
            return format!("{q}{}{body}", &rest[..bytes]);
        }
        let mut before = None;
        while open.last().is_some_and(|o| indent < o.1) {
            before = open.pop();
        }
        let beside = before.filter(|b| indent >= b.0);
        let new_indent = beside.map(|b| b.2).or_else(|| open.last().map(|o| o.3)).unwrap_or(indent);
        let spaces = if new_indent == indent { rest[..bytes].to_owned() } else { " ".repeat(new_indent) };
        if !chosen.contains(&i) {
            let width = column(i) - indent;
            open.push((indent, column(i), new_indent, new_indent + width, beside.map_or(1, |b| b.4 + 1)));
            return format!("{q}{spaces}{}", &rest[bytes..]);
        }
        let n = beside.map_or(1, |b| b.4 + 1);
        let mark = match kind {
            List::Bullet => "- ".to_owned(),
            List::Number => format!("{n}. "),
            List::Task => "- [ ] ".to_owned(),
        };
        let width = if kind == List::Task { 2 } else { mark.len() };
        open.push((indent, if item { column(i) } else { indent + width }, new_indent, new_indent + width, n));
        format!("{q}{spaces}{mark}{body}")
    }))
}

/// How far an indent reaches, with a tab stop every four columns.
fn width(indent: &str) -> usize {
    indent.bytes().fold(0, |w, b| w + if b == b'\t' { 4 - w % 4 } else { 1 })
}

/// The line with the first `from` columns of its indent made into `to` spaces.
/// What is indented further than that stays as it was written.
fn reindent(s: &str, from: usize, to: usize) -> String {
    let (mut n, mut w) = (0, 0);
    while w < from && s[n..].starts_with([' ', '\t']) {
        w = width(&s[..n + 1]);
        n += 1;
    }
    format!("{}{}", " ".repeat((w + to).saturating_sub(from)), &s[n..])
}

struct Row {
    cells: Vec<String>,
    /// The row as it stands in the file and where its cells start, until changed.
    was: Option<(String, Vec<usize>)>,
}

/// What stands before the first pipe of a table's row.
fn lead(t: &Text, i: usize) -> String {
    let (l, s) = (&t.p.lines[i], t.p.starts[i]);
    t.get(s..s + l.prefix.min(l.len)).trim_end_matches('|').to_owned()
}

fn table(t: &Text, sel: Range<usize>, cmd: Cmd) -> Option<Change> {
    let i = t.p.line_at(sel.start);
    let tb = t.p.tables.iter().find(|b| b.lines.contains(&i))?;
    let l = &t.p.lines[i];
    let rel = sel.start - t.p.starts[i];
    let nl = t.nl;
    let mut col = l.cells.partition_point(|c| c.outer.end < rel).min(tb.aligns.len().saturating_sub(1));
    let mut row = i - tb.lines.start;
    // What stands before each row: the marks of a quote, or a list's mark at the
    // first and spaces at the rest. It belongs to the place, not to the row.
    let mut leads: Vec<String> = tb.lines.clone().map(|i| lead(t, i)).collect();
    // Every row, with at least as many cells as there are columns, and as it is
    // written. Rows that a command doesn't change keep their spaces.
    let mut rows: Vec<Row> = tb
        .lines
        .clone()
        .zip(&leads)
        .map(|(i, lead)| {
            let (l, s) = (&t.p.lines[i], t.p.starts[i]);
            let mut cells: Vec<String> = l.cells.iter().map(|c| t.get(s + c.inner.start..s + c.inner.end)).collect();
            cells.resize(cells.len().max(tb.aligns.len()), String::new());
            let n = len(lead);
            Row { cells, was: Some((t.get(s + n..s + l.len), l.cells.iter().map(|c| c.inner.start.saturating_sub(n)).collect())) }
        })
        .collect();
    let range = t.span(&tb.lines);
    match cmd {
        Cmd::DeleteTable => {
            let end = t.p.starts.get(tb.lines.end).copied().unwrap_or(range.end);
            return Some(Change { select: range.start..range.start, range: range.start..end, new: String::new() });
        }
        Cmd::Row { below } => {
            // Above the first row there is only its heading.
            let at = if row < 2 { 2 } else { row + usize::from(below) };
            let at = at.min(rows.len());
            rows.insert(at, Row { cells: vec![String::new(); tb.aligns.len()], was: None });
            leads.insert(at, leads[1].clone());
            (row, col) = (at, 0);
        }
        Cmd::DeleteRow => {
            if row < 2 {
                return None;
            }
            rows.remove(row);
            leads.remove(row);
            row = if row < rows.len() { row } else { row - 1 };
            if row == 1 {
                row = 0;
            }
        }
        Cmd::MoveRow(up) => {
            // The heading row trades places with the first one below it.
            let to = match (row, up) {
                (0, true) | (1, _) => return None,
                (0, false) => 2,
                (2, true) => 0,
                (r, true) => r - 1,
                (r, false) => r + 1,
            };
            if to >= rows.len() {
                return None;
            }
            rows.swap(row, to);
            row = to;
        }
        Cmd::Column { right } => {
            let at = col + usize::from(right);
            for (n, r) in rows.iter_mut().enumerate() {
                r.was = None;
                r.cells.insert(at, if n == 1 { "---".into() } else { String::new() });
            }
            col = at;
        }
        Cmd::DeleteColumn => {
            if tb.aligns.len() < 2 {
                return run_delete(t, tb);
            }
            rows.iter_mut().for_each(|r| {
                r.was = None;
                r.cells.remove(col);
            });
            col = col.min(tb.aligns.len() - 2);
        }
        Cmd::MoveColumn(left) => {
            let to = if left { col.checked_sub(1)? } else { Some(col + 1).filter(|c| *c < tb.aligns.len())? };
            rows.iter_mut().for_each(|r| {
                r.was = None;
                r.cells.swap(col, to);
            });
            col = to;
        }
        Cmd::Resize { rows: body, columns } => {
            let columns = columns.max(1);
            if (body, columns) == (rows.len() - 2, tb.aligns.len()) {
                return None;
            }
            if columns != tb.aligns.len() {
                for (n, r) in rows.iter_mut().enumerate() {
                    r.was = None;
                    r.cells.resize(columns, if n == 1 { "---".into() } else { String::new() });
                }
            }
            let lead = leads[leads.len() - 1].clone();
            rows.resize_with(body + 2, || Row { cells: vec![String::new(); columns], was: None });
            leads.resize(body + 2, lead);
            if row >= rows.len() {
                row = rows.len() - 1;
            }
            if row == 1 {
                row = 0;
            }
            col = col.min(columns - 1);
        }
        Cmd::Sort(down) => {
            let body = rows.split_off(2);
            let mut order: Vec<usize> = (0..body.len()).collect();
            order.sort_by(|&a, &b| by_cell(&body[a].cells[col], &body[b].cells[col], down));
            if order.iter().enumerate().all(|(n, k)| n == *k) {
                return None;
            }
            // The cursor goes with its row.
            if row >= 2 {
                row = 2 + order.iter().position(|k| *k == row - 2).unwrap_or(0);
            }
            let mut body: Vec<Option<Row>> = body.into_iter().map(Some).collect();
            rows.extend(order.iter().filter_map(|k| body[*k].take()));
        }
        Cmd::Align(a) => {
            rows[1].was = None;
            rows[1].cells[col] = match a {
                None => "---",
                Some(Align::Left) => ":---",
                Some(Align::Center) => ":---:",
                Some(Align::Right) => "---:",
            }
            .into();
        }
        _ => return None,
    }
    let mut new = String::new();
    let mut at = range.start;
    for (n, r) in rows.iter().enumerate() {
        if n > 0 {
            new.push_str(nl);
        }
        new.push_str(&leads[n]);
        if let Some((was, starts)) = &r.was {
            if n == row {
                at = range.start + len(&new) + starts.get(col).copied().unwrap_or(len(was));
            }
            new.push_str(was);
            continue;
        }
        new.push('|');
        for (k, c) in r.cells.iter().enumerate() {
            if (n, k) == (row, col) {
                at = range.start + len(&new) + 1;
            }
            new.push_str(&if c.is_empty() { "  |".into() } else { format!(" {c} |") });
        }
    }
    Some(Change { range, new, select: at..at })
}

/// The rows under the heading and the columns of the table at `line`.
pub fn table_size(p: &Parsed, line: usize) -> Option<(usize, usize)> {
    let tb = p.tables.iter().find(|b| b.lines.contains(&line))?;
    Some((tb.lines.len() - 2, tb.aligns.len()))
}

/// Whether making the table at `line` `rows` under its heading by `columns`
/// would take away a cell with something in it.
pub fn resize_drops(text: &str, p: &Parsed, line: usize, rows: usize, columns: usize) -> bool {
    let Some(tb) = p.tables.iter().find(|b| b.lines.contains(&line)) else { return false };
    let u: Vec<u16> = text.encode_utf16().collect();
    let columns = columns.max(1);
    tb.lines.clone().enumerate().filter(|(n, _)| *n != 1).any(|(n, i)| {
        let (l, s) = (&p.lines[i], p.starts[i]);
        let gone = |k: usize| n >= rows + 2 || (columns != tb.aligns.len() && k >= columns);
        l.cells.iter().enumerate().any(|(k, c)| gone(k) && !String::from_utf16_lossy(&u[s + c.inner.start..s + c.inner.end]).trim().is_empty())
    })
}

fn run_delete(t: &Text, tb: &Table) -> Option<Change> {
    let r = t.span(&tb.lines);
    Some(Change { select: r.start..r.start, range: r, new: String::new() })
}

/// What a cell is sorted by: a number if it reads as one (`1,200`, `$5`,
/// `40%`, `-3.5`), or else its words in small letters, without the marks of
/// style around them.
#[derive(Debug, PartialEq, PartialOrd)]
pub enum SortKey {
    Number(f64),
    Words(String),
}

pub fn sort_key(cell: &str) -> Option<SortKey> {
    let s = cell.trim().trim_matches(|c| matches!(c, '*' | '_' | '~' | '`')).trim();
    if s.is_empty() {
        return None;
    }
    let n: String = s.trim_start_matches(['$', '£', '€', '¥']).trim_end_matches('%').chars().filter(|c| *c != ',' && *c != '_').collect();
    match n.parse::<f64>() {
        Ok(x) if x.is_finite() && n.chars().any(|c| c.is_ascii_digit()) => Some(SortKey::Number(x)),
        _ => Some(SortKey::Words(s.replace("\\|", "|").to_lowercase())),
    }
}

/// Two cells in sorting order: numbers before words, and empty cells last
/// whichever way the column is sorted.
pub fn by_cell(a: &str, b: &str, down: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (sort_key(a), sort_key(b)) {
        (None, None) => Equal,
        (None, _) => Greater,
        (_, None) => Less,
        (Some(x), Some(y)) => {
            let o = match (&x, &y) {
                (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
                (SortKey::Number(_), SortKey::Words(_)) => Less,
                (SortKey::Words(_), SortKey::Number(_)) => Greater,
                (SortKey::Words(x), SortKey::Words(y)) => x.cmp(y),
            };
            if down { o.reverse() } else { o }
        }
    }
}

/// One field of CSV: in quotes when it holds a comma, a quote or a line break.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() }
}

/// The table at `at` as CSV, a line to each row and none for the line under
/// the headings, each cell as `shown` gives its words. Rows short of cells
/// are filled out with empty fields.
pub fn table_csv(p: &Parsed, at: usize, shown: impl Fn(Range<usize>) -> String) -> Option<String> {
    table_csv_as(p, at, shown, None)
}

/// As [`table_csv`], with the body rows in `order` when the view is sorted.
/// `order[k]` is the file index of the body row shown at place `k`.
pub fn table_csv_as(p: &Parsed, at: usize, shown: impl Fn(Range<usize>) -> String, order: Option<&[usize]>) -> Option<String> {
    let i = p.line_at(at);
    let tb = p.tables.iter().find(|b| b.lines.contains(&i))?;
    let mut out = String::new();
    let row = |i: usize, out: &mut String| {
        let (l, s) = (&p.lines[i], p.starts[i]);
        let mut fields: Vec<String> = l.cells.iter().take(tb.aligns.len()).map(|c| csv_field(&shown(s + c.inner.start..s + c.inner.end).replace("\\|", "|"))).collect();
        fields.resize(tb.aligns.len(), String::new());
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    };
    row(tb.lines.start, &mut out);
    let body: Vec<usize> = tb.lines.clone().skip(2).collect();
    match order {
        Some(order) if order.len() == body.len() => {
            for &k in order {
                if let Some(&i) = body.get(k) {
                    row(i, &mut out);
                }
            }
        }
        _ => {
            for i in body {
                row(i, &mut out);
            }
        }
    }
    Some(out)
}

/// The body rows of a table in the order a sort of `col` would show them:
/// file indices of those rows, from 0. Empty cells go last; equal cells keep
/// the order they had.
pub fn view_order(cells: &[Vec<String>], col: usize, down: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|&a, &b| by_cell(cells[a].get(col).map(String::as_str).unwrap_or(""), cells[b].get(col).map(String::as_str).unwrap_or(""), down));
    order
}

/// A click on a heading: another column, or the first click, sorts from first
/// to last; the same column again turns the order around.
pub fn next_sort(was: Option<(usize, bool)>, col: usize) -> (usize, bool) {
    match was {
        Some((c, down)) if c == col => (col, !down),
        _ => (col, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the cursor, or `<` and `>` the ends of the selection.
    fn go(src: &str, cmd: Cmd) -> String {
        let (a, z, text) = match src.split_once('^') {
            Some((x, y)) if !y.contains('^') => (len(x), len(x), format!("{x}{y}")),
            _ => {
                let p: Vec<&str> = src.split('^').collect();
                (len(p[0]), len(p[0]) + len(p[1]), p.concat())
            }
        };
        let p = parse(&text);
        let Some(c) = run(&text, &p, a..z, cmd) else { return "none".into() };
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.splice(c.range, c.new.encode_utf16());
        let cut = |r: Range<usize>| String::from_utf16(&u[r]).unwrap();
        if c.select.is_empty() {
            format!("{}^{}", cut(0..c.select.start), cut(c.select.start..u.len()))
        } else {
            format!("{}^{}^{}", cut(0..c.select.start), cut(c.select.clone()), cut(c.select.end..u.len()))
        }
    }

    /// Types `keys` one at a time at the end of `text`, a pipe escaped when
    /// `escapes_pipe` says so, as the editor does.
    fn type_keys(text: &str, keys: &str) -> String {
        let mut text = text.to_owned();
        for k in keys.chars() {
            let p = parse(&text);
            let at = len(&text);
            let i = p.line_at(at);
            let kind = match p.lines[i].kind {
                Kind::Row(k) => Some(k),
                _ => None,
            };
            let rest = &text[at..p.starts[i] + p.lines[i].len];
            if k == '|' && escapes_pipe(kind, rest) {
                text.push_str("\\|");
            } else {
                text.push(k);
            }
        }
        text
    }

    fn row_kinds(text: &str) -> Vec<Kind> {
        parse(text).lines.iter().map(|l| l.kind).collect()
    }

    #[test]
    fn typed_table_forms() {
        // #79: the delimiter row's closing pipe is not escaped.
        for delim in ["|-|-|", "|---|---|", "| :--- | ---: |"] {
            let t = type_keys("|a|b|\n", delim);
            assert_eq!(t, format!("|a|b|\n{delim}"));
            assert_eq!(row_kinds(&t), [Kind::Row(RowKind::Header), Kind::Row(RowKind::Delimiter)]);
        }
        // A header typed before any delimiter row is not a table yet.
        assert_eq!(type_keys("", "| x | y |"), "| x | y |");
    }

    #[test]
    fn closing_pipe_of_a_row_is_a_separator() {
        let t = type_keys("| x | y |\n|---|---|\n", "| 1 | 2 |");
        assert_eq!(t, "| x | y |\n|---|---|\n| 1 | 2 |");
        assert_eq!(parse(&t).lines[2].cells.len(), 2);
        assert!(!escapes_pipe(Some(RowKind::Body), ""));
        assert!(!escapes_pipe(Some(RowKind::Body), "  "));
    }

    #[test]
    fn pipe_inside_cell_text_is_escaped() {
        assert!(escapes_pipe(Some(RowKind::Body), "b |"));
        assert!(escapes_pipe(Some(RowKind::Header), " |"));
        assert!(!escapes_pipe(Some(RowKind::Delimiter), "--- |"));
        assert!(!escapes_pipe(None, "b |"));
    }

    /// Command-Delete at `^`, where the line on screen starts at `from` (or the line's start).
    fn cut_line(src: &str, from: Option<usize>, source: bool) -> String {
        let at = len(src.split('^').next().unwrap());
        let text = src.replace('^', "");
        let p = parse(&text);
        let from = from.unwrap_or(p.starts[p.line_at(at)]);
        let Some(r) = to_line_start(&p, at, from, source) else { return "none".into() };
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.splice(r.clone(), []);
        let u2 = String::from_utf16(&u).unwrap();
        let k = String::from_utf16(&u[..r.start]).unwrap().len();
        format!("{}^{}", &u2[..k], &u2[k..])
    }

    #[test]
    fn command_delete_keeps_to_its_line() {
        let long = "first line with **bold** and `code` and [a link](http://example.com/long/path) text\n";
        assert_eq!(cut_line(&format!("{long}sec^ond line"), None, false), format!("{long}^ond line"));
        // At the start of a line only the line break goes.
        assert_eq!(cut_line(&format!("{long}^second"), None, false), format!("{}^second", long.trim_end()));
        assert_eq!(cut_line("a **b**\r\n^c", None, false), "a **b**^c");
        assert_eq!(cut_line("^a", None, false), "none");
        // Never into the line before, wherever the Mac thinks the line starts.
        assert_eq!(cut_line("a **b**\nc^d", Some(2), false), "a **b**\n^d");
        // A wrapped line: back to where it starts on screen.
        assert_eq!(cut_line("one two three", Some(4), false), "one ^");
        assert_eq!(cut_line("one two three^", Some(4), false), "one ^");
        // A list mark stays, and at the start of an item nothing goes.
        assert_eq!(cut_line("- a\n- it^em", None, false), "- a\n- ^em");
        assert_eq!(cut_line("- a\n- ^item", None, false), "none");
        assert_eq!(cut_line("> - [ ] do ^it", None, false), "> - [ ] ^it");
        // In a table, the cell before stays.
        assert_eq!(cut_line("| a | b^c |\n|---|---|", None, false), "| a | ^c |\n|---|---|");
        assert_eq!(cut_line("| a | ^bc |\n|---|---|", None, false), "none");
        // Source: every character shows.
        assert_eq!(cut_line("x\n- it^em", None, true), "x\n^em");
        assert_eq!(cut_line("x\n^- item", None, true), "x^- item");
    }

    const BOLD: Cmd = Cmd::Wrap("**", "**");
    const ITALIC: Cmd = Cmd::Wrap("*", "*");

    #[test]
    fn marks_go_on_and_off() {
        assert_eq!(go("a wo^rd b", BOLD), "a **wo^rd** b");
        assert_eq!(go("a **wo^rd** b", BOLD), "a wo^rd b");
        assert_eq!(go("a **^word^** b", BOLD), "a ^word^ b");
        assert_eq!(go("a ^**word**^ b", BOLD), "a ^word^ b");
        assert_eq!(go("a **^word^** b", ITALIC), "a ***^word^*** b");
        assert_eq!(go("a ***^word^*** b", ITALIC), "a **^word^** b");
        assert_eq!(go("a ^ b", BOLD), "a **^** b");
        assert_eq!(go("a **^** b", BOLD), "a ^ b");
        assert_eq!(go("a^ word ^b", BOLD), "a **^word^** b");
        assert_eq!(go("- ^one\n- two^", BOLD), "- ^**one**\n- **two**^");
        assert_eq!(go("- ^**one**\n- **two**^", BOLD), "- ^one\n- two^");
        assert_eq!(go("नम^स्ते", BOLD), "**नम^स्ते**");
        assert_eq!(go("a **b** `c^` d", Cmd::Clear), "a **b** c^ d");
        assert_eq!(go("^a **b** [c](d)^ e", Cmd::Clear), "^a b c^ e");
        assert_eq!(go("wo^rd", Cmd::Wrap("<u>", "</u>")), "<u>wo^rd</u>");
        assert_eq!(go("<u>wo^rd</u>", Cmd::Wrap("<u>", "</u>")), "wo^rd");
    }

    #[test]
    fn headings_and_lists() {
        assert_eq!(go("o^ne", Cmd::Heading(2)), "## o^ne");
        assert_eq!(go("## o^ne", Cmd::Heading(2)), "o^ne");
        assert_eq!(go("## o^ne ##", Cmd::Heading(3)), "### ^one");
        assert_eq!(go("- o^ne", Cmd::Heading(1)), "# o^ne");
        assert_eq!(go("o^ne\n===\nx", Cmd::Heading(2)), "## o^ne\nx");
        assert_eq!(go("## o^ne", Cmd::Raise), "# o^ne");
        assert_eq!(go("###### o^ne", Cmd::Lower), "o^ne");
        assert_eq!(go("> o^ne", Cmd::Heading(1)), "> # o^ne");
        assert_eq!(go("^one\n\ntwo^", Cmd::List(List::Number)), "1. ^one\n\n2. two^");
        assert_eq!(go("- o^ne", Cmd::List(List::Task)), "- [ ] o^ne");
        assert_eq!(go("- [x] o^ne", Cmd::List(List::Task)), "o^ne");
        assert_eq!(go("  1. o^ne", Cmd::List(List::Bullet)), "  - o^ne");
        assert_eq!(go("^", Cmd::List(List::Bullet)), "- ^");
        assert_eq!(go("^a\nb^", Cmd::Quote), "> ^a\n> b^");
        assert_eq!(go("> ^a\n> b^", Cmd::Quote), "^a\nb^");
        assert_eq!(go("a^", Cmd::Alert(0)), "> [!NOTE]\n> a^");
        assert_eq!(go("> [!NOTE^]\n> a", Cmd::Alert(3)), "> [!WARNING^]\n> a");
        assert_eq!(go("^", Cmd::Fence("```")), "```^\n\n```");
        assert_eq!(go("^a\nb^", Cmd::Fence("```")), "```\n^a\nb^\n```");
        assert_eq!(go("a^b\n", Cmd::Footnote), "a[^1]b\n\n[^1]: ^\n".replacen("[^1]b", "[@1]b", 1).replace("[^1]:", "[@1]:").replace("[@", "[^"));
    }

    fn made(src: &str, f: impl Fn(&str, &Parsed, usize) -> Option<Change>) -> String {
        let at = len(src.split('^').next().unwrap());
        let text = src.replace('^', "");
        let p = parse(&text);
        let Some(c) = f(&text, &p, at) else { return "none".into() };
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.splice(c.range, c.new.encode_utf16());
        u.insert(c.select.start, u16::from(b'^'));
        String::from_utf16(&u).unwrap()
    }

    #[test]
    fn a_line_break_takes_the_spaces_after_it() {
        let go = |s| made(s, |t, p, at| line_break(t, p, at..at));
        assert_eq!(go("one^ two"), "one\\\n^two");
        assert_eq!(go("- one^ \t two"), "- one\\\n  ^two");
        assert_eq!(go("> one^  two\r\n"), "> one\\\r\n> ^two\r\n");
        assert_eq!(go("`a^  b`"), "`a\n^  b`");
    }

    #[test]
    fn a_line_break_puts_no_backslash_into_what_a_program_reads() {
        let go = |s| made(s, |t, p, at| line_break(t, p, at..at));
        assert_eq!(go("see http://a.b/^cd"), "see http://a.b/\n^cd");
        assert_eq!(go("see <http://a.b/^cd>"), "see <http://a.b/\n^cd>");
        assert_eq!(go("[x](http://a.b^)"), "[x](http://a.b\n^)");
        assert_eq!(go("$a +^ b$"), "$a +\n^ b$");
        assert_eq!(go("$$x^ y$$"), "$$x\n^ y$$");
        // Where the address is finished, the break is a break.
        assert_eq!(go("see http://a.b^"), "see http://a.b\\\n^");
        assert_eq!(go("[x](http://a.b)^"), "[x](http://a.b)\\\n^");
    }

    #[test]
    fn backspace_takes_a_line_break_whole() {
        let go = |s| made(s, unbreak);
        assert_eq!(go("one\\\n^two"), "one^two");
        assert_eq!(go("one\\\r\n^*two*"), "one^*two*");
        assert_eq!(go("one\\\n^"), "one^");
        assert_eq!(go("- one\\\n  ^two"), "- one^two");
        assert_eq!(go("- one\\\n  ^"), "- one^");
        assert_eq!(go("> one\\\n> ^two"), "> one^two");
        assert_eq!(go("see http://a.b\\\n^two"), "see http://a.b^two");
        assert_eq!(go("a\\\\\\\n^b"), "a\\\\^b");
        for kept in ["a\\\\\n^b", "one\n^two", "one\\\nt^wo", "```\na\\\n^b\n```", "    a\\\n    ^b", "`a\\\n^b`", "$$\na \\\n^b\n$$", "a\\\n- ^b"] {
            assert_eq!(go(kept), "none", "{kept:?}");
        }
    }

    #[test]
    fn a_selection_that_ends_where_an_item_starts_does_not_touch_it() {
        let p = parse("text\n- a\n");
        assert_eq!(nest_width(&p, &(0..5)), None);
        assert_eq!(nest_width(&p, &(0..6)), Some(2));
    }

    #[test]
    fn tab_nests_every_chosen_item() {
        const IN: Cmd = Cmd::Nest(false);
        const OUT: Cmd = Cmd::Nest(true);
        assert_eq!(go("- a\n- ^b\n- c^\n", IN), "- a\n  - ^b\n  - c^\n");
        assert_eq!(go("- a\r\n- ^b\r\n- c^\r\n", IN), "- a\r\n  - ^b\r\n  - c^\r\n");
        assert_eq!(go("- a\n  - ^b\n  - c^\n", OUT), "- a\n- ^b\n- c^\n");
        assert_eq!(go("> - a\n> - ^b\n> - c^", IN), "> - a\n>   - ^b\n>   - c^");
        assert_eq!(go("> > - a\n> >   - ^b^", OUT), "> > - a\n> > - ^b^");
        assert_eq!(go("- a\n- ^b\n  more\n\ntext^", IN), "- a\n  - ^b\n    more\n\ntext^");
        assert_eq!(go("1. a\n2. ^b^", IN), "1. a\n   2. ^b^");
        assert_eq!(go("^plain\ntext^", IN), "none");
        assert_eq!(go("```\n- ^a^\n```", IN), "none");
        // What is under an item that cannot go out stays under it.
        assert_eq!(go("- ^a\n\n  para^\n", OUT), "- ^a\n\n  para^\n");
        assert_eq!(go("- ^a\n  - b\n    more\n\n  para^\n", OUT), "- ^a\n- b\n  more\n\n  para^\n");
        assert_eq!(go("> - ^a\n>\n>   para^", OUT), "> - ^a\n>\n>   para^");
    }

    fn ended(src: &str) -> String {
        let at = len(src.split('^').next().unwrap());
        let text = src.replace('^', "");
        let p = parse(&text);
        let c = end_item(&text, &p, p.line_at(at));
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.splice(c.range, c.new.encode_utf16());
        u.insert(c.select.start, u16::from(b'^'));
        String::from_utf16(&u).unwrap()
    }

    #[test]
    fn an_empty_item_ends_apart_from_the_list() {
        assert_eq!(ended("- a\n- ^"), "- a\n\n^");
        assert_eq!(ended("- a\r\n- ^"), "- a\r\n\r\n^");
        assert_eq!(ended("1) a\n2) ^\n"), "1) a\n\n^\n");
        assert_eq!(ended("- [x] a\n- [ ] ^"), "- [x] a\n\n^");
        assert_eq!(ended("> - a\n> - ^"), "> - a\n>\n> ^");
        assert_eq!(ended("- a\n- ^\n- c"), "- a\n\n^\n\n- c");
        assert_eq!(ended("- a\n\n- ^"), "- a\n\n^");
        assert_eq!(ended("- ^"), "^");
        // Nested: one level out.
        assert_eq!(ended("- a\n  - b\n  - ^"), "- a\n  - b\n- ^");
        assert_eq!(ended("1. a\n   - b\n   - ^"), "1. a\n   - b\n2. ^");
        assert_eq!(ended("> - a\n>   - b\n>   - ^"), "> - a\n>   - b\n> - ^");
    }

    #[test]
    fn an_empty_line_at_the_end_of_a_quote_leaves_it() {
        let quit = |src: &str| {
            let at = len(src.split('^').next().unwrap());
            let text = src.replace('^', "");
            let p = parse(&text);
            let Some(c) = end_quote(&text, &p, p.line_at(at)) else { return "none".to_owned() };
            let mut u: Vec<u16> = text.encode_utf16().collect();
            u.splice(c.range, c.new.encode_utf16());
            u.insert(c.select.start, u16::from(b'^'));
            String::from_utf16(&u).unwrap()
        };
        assert_eq!(quit("> a\n> ^"), "> a\n\n^");
        assert_eq!(quit("> a\r\n> ^"), "> a\r\n\r\n^");
        assert_eq!(quit("> > a\n> > ^"), "> > a\n>\n> ^");
        assert_eq!(quit("> a\n> ^\ntext"), "> a\n\n^\n\ntext");
        assert_eq!(quit("> ^"), "^");
        assert_eq!(quit("> a\n> ^\n> b"), "none");
        assert_eq!(quit("> a^"), "none");
        assert_eq!(quit("> ```\n> ^\n> ```"), "none");
    }

    #[test]
    fn backspace_takes_a_heading_mark_away() {
        let back = |src: &str| {
            let at = len(src.split('^').next().unwrap());
            let text = src.replace('^', "");
            let p = parse(&text);
            let Some(c) = unhead(&text, &p, at) else { return "none".to_owned() };
            let mut u: Vec<u16> = text.encode_utf16().collect();
            u.splice(c.range, c.new.encode_utf16());
            u.insert(c.select.start, u16::from(b'^'));
            String::from_utf16(&u).unwrap()
        };
        assert_eq!(back("## ^a\n"), "^a\n");
        assert_eq!(back("x\r\n\r\n# ^é b #\r\ny"), "x\r\n\r\n^é b\r\ny");
        assert_eq!(back("> > ### ^a"), "> > ^a");
        assert_eq!(back("- # ^a"), "- ^a");
        assert_eq!(back("## ^"), "^");
        assert_eq!(back("#^# a\n"), "^a\n");
        assert_eq!(back("##^ a\n"), "^a\n");
        assert_eq!(back("^## a\n"), "none");
        assert_eq!(back("## a^"), "none");
        assert_eq!(back("a\n^===\n"), "none");
        assert_eq!(back("```\n## ^a\n```"), "none");
    }

    #[test]
    fn a_line_break_is_one_markdown_reads() {
        let brk = |src: &str| {
            let at = len(src.split('^').next().unwrap());
            let text = src.replace('^', "");
            let p = parse(&text);
            let Some(c) = line_break(&text, &p, at..at) else { return "none".to_owned() };
            let mut u: Vec<u16> = text.encode_utf16().collect();
            u.splice(c.range, c.new.encode_utf16());
            u.insert(c.select.start, u16::from(b'^'));
            String::from_utf16(&u).unwrap()
        };
        assert_eq!(brk("a^b"), "a\\\n^b");
        assert_eq!(brk("a^\r\nc"), "a\\\r\n^\r\nc");
        assert_eq!(brk("| a^ |\n| - |\n| b |\n"), "| a<br>^ |\n| - |\n| b |\n");
        assert_eq!(brk("| a |\n| -^ |"), "none");
        assert_eq!(brk("## a^"), "## a<br>^");
        assert_eq!(brk("## ^a"), "none");
        assert_eq!(brk("- a^"), "- a\\\n  ^");
        assert_eq!(brk("- [ ] a^"), "- [ ] a\\\n  ^");
        assert_eq!(brk("10. a^"), "10. a\\\n    ^");
        assert_eq!(brk("> > a^"), "> > a\\\n> > ^");
        assert_eq!(brk("> - a^"), "> - a\\\n>   ^");
        assert_eq!(brk("```\na^\n```"), "```\na\n^\n```");
        assert_eq!(brk("`a^b`"), "`a\n^b`");
        assert_eq!(brk("a\\^"), "a\\\n^");
        assert_eq!(brk("^"), "\n^");
    }

    #[test]
    fn what_programs_read_is_typed_as_it_is() {
        let raw = |src: &str| {
            let at = len(src.split('^').next().unwrap());
            let text = src.replace('^', "");
            verbatim(&text, &parse(&text), at, true)
        };
        for s in [
            "<!-^",
            "<!-- a -^",
            "<!-- a\nb -^",
            "<a href=^",
            "x <a\nhref=^",
            "http://a.com/a-^",
            "see www.a.com/.^",
            "$a-^",
            "$$\na-^\n$$",
            "$2^{n}-^",
            "[a](u ^",
            "[a](u(1) \"t^",
            "[a]: u ^",
            "---\nt: ^\n---\n",
            "---\r\nt: a-^\r\n---\r\n",
            "<div>\nsay ^",
        ] {
            assert!(raw(s), "{s:?}");
        }
        for s in ["say ^", "a < b -^", "<b>bold</b> ^", "x <!-- a --> and -^", "[a](u) -^", "$a$ and -^", "\\$a -^", "it costs $5 -^", "$5 and $6 -^", "http://a.com and -^", "> say ^", "[^1]: a -^"] {
            assert!(!raw(s), "{s:?}");
        }
    }

    #[test]
    fn lines_move() {
        assert_eq!(go("a\nb^b\nc", Cmd::MoveLines(true)), "b^b\na\nc");
        assert_eq!(go("a\r\nb^b\r\nc", Cmd::MoveLines(false)), "a\r\nc\r\nb^b");
        assert_eq!(go("a^\n", Cmd::MoveLines(false)), "none");
        assert_eq!(go("a^a\nb", Cmd::CopyLines), "aa\na^a\nb");
        assert_eq!(go("a\nb^b\nc", Cmd::DeleteLines), "a\n^c");
        assert_eq!(go("a\nb^b", Cmd::DeleteLines), "a^");
        assert_eq!(go("1. ^a\n2. b^", Cmd::Indent(false)), "   1. ^a\n   2. b^");
        assert_eq!(go("   1. ^a\n   2. b^", Cmd::Indent(true)), "1. ^a\n2. b^");
    }

    const T: &str = "x\n\n| a | b |\n| --- | :-: |\n| 1 | 2^ |\n| 3 | `4\\|` |\n";

    #[test]
    fn tables_change_shape() {
        assert_eq!(go(T, Cmd::Row { below: true }), "x\n\n| a | b |\n| --- | :-: |\n| 1 | 2 |\n| ^ |  |\n| 3 | `4\\|` |\n");
        assert_eq!(go(T, Cmd::Column { right: false }), "x\n\n| a |  | b |\n| --- | --- | :-: |\n| 1 | ^ | 2 |\n| 3 |  | `4\\|` |\n");
        assert_eq!(go(T, Cmd::DeleteColumn), "x\n\n| a |\n| --- |\n| ^1 |\n| 3 |\n");
        assert_eq!(go(T, Cmd::DeleteRow), "x\n\n| a | b |\n| --- | :-: |\n| 3 | ^`4\\|` |\n");
        assert_eq!(go(T, Cmd::MoveRow(true)), "x\n\n| 1 | ^2 |\n| --- | :-: |\n| a | b |\n| 3 | `4\\|` |\n");
        assert_eq!(go(T, Cmd::MoveLines(false)), "x\n\n| a | b |\n| --- | :-: |\n| 3 | `4\\|` |\n| 1 | ^2 |\n");
        assert_eq!(go(T, Cmd::MoveColumn(true)), "x\n\n| b | a |\n| :-: | --- |\n| ^2 | 1 |\n| `4\\|` | 3 |\n");
        assert_eq!(go(T, Cmd::Align(Some(Align::Right))), "x\n\n| a | b |\n| --- | ---: |\n| 1 | ^2 |\n| 3 | `4\\|` |\n");
        assert_eq!(go(T, Cmd::DeleteTable), "x\n\n^");
        assert_eq!(go("> | a |\n> | - |\n> | ^b |", Cmd::Column { right: true }), "> | a |  |\n> | - | --- |\n> | b | ^ |");
        assert_eq!(go("a^", Cmd::NewTable(2, 2)), "a\n\n| ^ |  |\n| --- | --- |\n|  |  |");
        assert_eq!(go("a | b\n-|-\n1^", Cmd::Row { below: true }), "a | b\n-|-\n1\n| ^ |  |");
    }

    #[test]
    fn tables_sort_by_the_column_with_the_cursor() {
        const S: &str = "| n | w |\n| ---: | --- |\n| 10 | pear |\n|  | Apple |\n| 9 |  zoo  |\n| 1,200 | **fig** |\n";
        // Numbers as numbers, empty cells last; each row kept as it is written.
        assert_eq!(go(&S.replace("| 9 |", "| 9^ |"), Cmd::Sort(false)), "| n | w |\n| ---: | --- |\n| ^9 |  zoo  |\n| 10 | pear |\n| 1,200 | **fig** |\n|  | Apple |\n");
        assert_eq!(go(&S.replace("| 9 |", "| 9^ |"), Cmd::Sort(true)), "| n | w |\n| ---: | --- |\n| 1,200 | **fig** |\n| 10 | pear |\n| ^9 |  zoo  |\n|  | Apple |\n");
        // The cursor goes to the start of its cell. Words without regard to capitals or marks of style.
        assert_eq!(go(&S.replace("pear", "pe^ar"), Cmd::Sort(false)), "| n | w |\n| ---: | --- |\n|  | Apple |\n| 1,200 | **fig** |\n| 10 | ^pear |\n| 9 |  zoo  |\n");
        // From the heading the cursor stays there; an order already right is no change.
        assert_eq!(go("| ^a |\n| - |\n| 2 |\n| 1 |", Cmd::Sort(false)), "| ^a |\n| - |\n| 1 |\n| 2 |");
        assert_eq!(go("| ^a |\n| - |\n| 1 |\n| 2 |", Cmd::Sort(false)), "none");
        // A table in a quote keeps its marks where they were.
        assert_eq!(go("> | a |\n> | - |\n> | b^ |\n> | a |", Cmd::Sort(false)), "> | a |\n> | - |\n> | a |\n> | ^b |");
    }

    #[test]
    fn sort_keys() {
        assert_eq!(sort_key(" $5 "), Some(SortKey::Number(5.0)));
        assert_eq!(sort_key("40%"), Some(SortKey::Number(40.0)));
        assert_eq!(sort_key("-3.5"), Some(SortKey::Number(-3.5)));
        assert_eq!(sort_key("`1_000`"), Some(SortKey::Number(1000.0)));
        assert_eq!(sort_key("inf"), Some(SortKey::Words("inf".into())));
        assert_eq!(sort_key("2024-01-05"), Some(SortKey::Words("2024-01-05".into())));
        assert_eq!(sort_key("a \\| B"), Some(SortKey::Words("a | b".into())));
        assert_eq!(sort_key(" ** "), None);
        assert_eq!(by_cell("2", "b", true), std::cmp::Ordering::Greater);
        assert_eq!(by_cell("", "b", true), std::cmp::Ordering::Greater);
    }

    #[test]
    fn tables_as_csv() {
        let src = "x\n\n| a | b, c |\n| --- | --- |\n| \"q\" | `4\\|` |\n| one |\n";
        let p = parse(src);
        let u: Vec<u16> = src.encode_utf16().collect();
        let raw = |r: Range<usize>| String::from_utf16_lossy(&u[r]);
        assert_eq!(table_csv(&p, len("x\n\n| a"), raw).as_deref(), Some("a,\"b, c\"\r\n\"\"\"q\"\"\",`4|`\r\none,\r\n"));
        assert_eq!(table_csv(&p, 0, raw), None);
        assert_eq!(csv_field("a\nb"), "\"a\nb\"");
        // The view's order, not the file's: heading first, then the rows as shown.
        assert_eq!(table_csv_as(&p, len("x\n\n| a"), raw, Some(&[1, 0])).as_deref(), Some("a,\"b, c\"\r\none,\r\n\"\"\"q\"\"\",`4|`\r\n"));
    }

    #[test]
    fn a_view_sort_orders_the_body_rows_and_leaves_the_file() {
        let cells = vec![vec!["10".into(), "pear".into()], vec!["".into(), "Apple".into()], vec!["9".into(), "zoo".into()], vec!["1,200".into(), "fig".into()]];
        assert_eq!(view_order(&cells, 0, false), [2, 0, 3, 1]);
        assert_eq!(view_order(&cells, 0, true), [3, 0, 2, 1]);
        assert_eq!(view_order(&cells, 1, false), [1, 3, 0, 2]);
        assert_eq!(next_sort(None, 1), (1, false));
        assert_eq!(next_sort(Some((1, false)), 1), (1, true));
        assert_eq!(next_sort(Some((1, true)), 1), (1, false));
        assert_eq!(next_sort(Some((1, true)), 0), (0, false));
    }

    #[test]
    fn a_table_takes_a_new_size_at_its_end_and_right() {
        let grow = |src: &str, rows, columns| go(src, Cmd::Resize { rows, columns });
        assert_eq!(grow(T, 3, 3), "x\n\n| a | b |  |\n| --- | :-: | --- |\n| 1 | ^2 |  |\n| 3 | `4\\|` |  |\n|  |  |  |\n");
        assert_eq!(grow(T, 1, 1), "x\n\n| a |\n| --- |\n| ^1 |\n");
        // Rows only: the others keep their spaces.
        assert_eq!(grow("|a|b|\n|--|--|\n| ^1 |  2 |", 2, 2), "|a|b|\n|--|--|\n| ^1 |  2 |\n|  |  |");
        // The cursor in a row that goes moves to the last one left.
        assert_eq!(grow("| a |\n| - |\n| 1 |\n| ^2 |", 1, 1), "| a |\n| - |\n| ^1 |");
        assert_eq!(grow("| a |\n| - |\n| ^1 |", 0, 1), "| ^a |\n| - |");
        // Each new row is written behind the marks of its quote.
        assert_eq!(grow("> | ^a |\n> | - |", 1, 1), "> | ^a |\n> | - |\n> |  |");
        assert_eq!(grow(T, 2, 2), "none");
        assert_eq!(grow(T, 2, 0), "x\n\n| a |\n| --- |\n| ^1 |\n| 3 |\n");
    }

    /// A new size that takes away a cell with something in it is always one
    /// that `resize_drops` reports, so the editor asks first.
    #[test]
    fn no_filled_cell_goes_without_asking() {
        let cells = |t: &str| -> Vec<String> {
            let p = parse(t);
            let u: Vec<u16> = t.encode_utf16().collect();
            let mut v: Vec<String> = p
                .tables
                .iter()
                .flat_map(|tb| tb.lines.clone())
                .filter(|i| !matches!(p.lines[*i].kind, Kind::Row(RowKind::Delimiter)))
                .flat_map(|i| {
                    let (l, s) = (&p.lines[i], p.starts[i]);
                    l.cells.iter().map(|c| String::from_utf16_lossy(&u[s + c.inner.start..s + c.inner.end]).trim().to_owned()).collect::<Vec<_>>()
                })
                .filter(|c| !c.is_empty())
                .collect();
            v.sort();
            v
        };
        for t in [
            "| a | b |\n| --- | --- |\n| 1 |   |\n|  | `x\\|y` |",
            "| a | ![p](p.png) |\n| - | - |\n| 1 | 2 | 3 |",
            "| a | b |\n| --- | --- |",
            "> | a | b |\n> | - | - |\n> | 1 | \\| |",
            "- | a | b |\n  | - | - |\n  |  | 2 |",
        ] {
            let p = parse(t);
            let line = p.tables[0].lines.start;
            for rows in 0..4 {
                for columns in 1..4 {
                    let Some(c) = run(t, &p, p.starts[line]..p.starts[line], Cmd::Resize { rows, columns }) else { continue };
                    let mut u: Vec<u16> = t.encode_utf16().collect();
                    u.splice(c.range, c.new.encode_utf16());
                    let after = String::from_utf16(&u).unwrap();
                    let (was, now) = (cells(t), cells(&after));
                    let kept = was.iter().all(|w| now.iter().filter(|n| *n == w).count() >= was.iter().filter(|x| *x == w).count());
                    assert!(kept || resize_drops(t, &p, line, rows, columns), "{t:?} to {rows} by {columns} gave {after:?} without asking");
                }
            }
        }
    }

    #[test]
    fn a_smaller_table_knows_what_it_would_lose() {
        let p = parse(T);
        assert_eq!(table_size(&p, 4), Some((2, 2)));
        assert_eq!(table_size(&p, 0), None);
        assert!(!resize_drops(T, &p, 2, 2, 2));
        assert!(!resize_drops(T, &p, 2, 5, 9));
        assert!(resize_drops(T, &p, 2, 1, 2));
        assert!(resize_drops(T, &p, 2, 2, 1));
        let e = "| a |  |\n| - | - |\n| 1 |   |\n|  |  |";
        let p = parse(e);
        assert!(!resize_drops(e, &p, 0, 1, 1));
        assert!(resize_drops(e, &p, 0, 0, 1));
    }

    /// Every command on every place of a hard text gives a valid change.
    #[test]
    fn tables_keep_what_a_command_does_not_change() {
        // Spaces and cells past the last column stay.
        assert_eq!(go("|  a  | b |\n|--|--|\n| ^1 | 2 | 3 |\n|x|y|", Cmd::MoveRow(false)), "|  a  | b |\n|--|--|\n|x|y|\n| ^1 | 2 | 3 |");
        assert_eq!(go("|a|b|\n|--|--|\n| ^1 | 2 | 3 |", Cmd::Row { below: true }), "|a|b|\n|--|--|\n| 1 | 2 | 3 |\n| ^ |  |");
        assert_eq!(go("|a|b|\n|--|--|\n| ^1 | 2 | 3 |", Cmd::DeleteColumn), "| b |\n| -- |\n| ^2 | 3 |");
        // The mark of a list stays at the first row, whichever has the cursor.
        assert_eq!(go("- | a |\n  | - |\n  | 1 |\n  | ^2 |", Cmd::MoveRow(true)), "- | a |\n  | - |\n  | ^2 |\n  | 1 |");
        assert_eq!(go("- | ^a |\n  | - |\n  | 1 |", Cmd::MoveRow(false)), "- | 1 |\n  | - |\n  | ^a |");
        // The line under the heading row stays where it is.
        for c in [Cmd::MoveRow(true), Cmd::MoveRow(false), Cmd::MoveLines(true), Cmd::MoveLines(false), Cmd::CopyLines] {
            let s = "| a |\n| - |\n| 1 |";
            assert!(run(s, &parse(s), 8..8, c).is_none());
        }
        let s = "| a |\n| - |\n| 1 |";
        assert!(run(s, &parse(s), 2..2, Cmd::CopyLines).is_none());
        assert_eq!(run(s, &parse(s), 0..len(s), Cmd::CopyLines).unwrap().new, format!("\n\n{s}"));
    }

    #[test]
    fn code_and_maths_blocks_go_on_and_off() {
        let (code, math) = (Cmd::Fence("```"), Cmd::Fence("$$"));
        assert_eq!(go("^aa\nbb^\n", code), "```\n^aa\nbb^\n```\n");
        assert_eq!(go("```\n^aa\nbb^\n```\n", code), "^aa\nbb^\n");
        assert_eq!(go("```rust\na^a\n```\n", code), "a^a\n");
        assert_eq!(go("``^`\naa\n```", code), "^aa");
        assert_eq!(go("~~~\naa\n~~~^\n", code), "aa^\n");
        assert_eq!(go("x\r\n\r\n```\r\n😀^\r\n\r\nb\r\n```\r\ny\r\n", code), "x\r\n\r\n😀^\r\n\r\nb\r\ny\r\n");
        assert_eq!(go("```\na^a\n", code), "a^a\n");
        assert_eq!(go("> ```\n> a^\n> ```\n", code), "> a^\n");
        assert_eq!(go("- ```\n  a^\n  ```\n- b\n", code), "- a^\n- b\n");
        assert_eq!(go("1. x\n\n   ```\n   a^\n   ```\n", code), "1. x\n\n   a^\n");
        assert_eq!(go("x\n\n    a^a\n    b\n", code), "x\n\na^a\nb\n");
        assert_eq!(go("^", code), "```^\n\n```");
        assert_eq!(go("```\n^\n```", code), "^");
        assert_eq!(go("$$\n^aa\nbb^\n$$\n", math), "^aa\nbb^\n");
        assert_eq!(go("$$ a\nb^ $$\n", math), "a\nb^\n");
        assert_eq!(go("$$a^$$\n", math), "a^\n");
        assert_eq!(go("```math\na^\n```\n", math), "a^\n");
        assert_eq!(go("$$\n^\n$$", math), "^");
        assert_eq!(go("$$\n^a\n\nb^\n$$\n", math), "^a\n\nb^\n");
        // The other kind of fence would only be shown as text.
        assert_eq!(go("```\na^\n```\n", math), "none");
        assert_eq!(go("$$\na^\n$$\n", code), "none");
        // A block that is partly chosen is taken whole, inside a longer fence.
        assert_eq!(go("^x\n```\na^\n```\n", code), "````\n^x\n```\na\n```^\n````\n");
    }

    #[test]
    fn a_maths_block_never_merges_its_neighbours() {
        let math = Cmd::Fence("$$");
        let joined = |s: &str| go(s, math).replace('^', "");
        // Between two blocks a new one is made, and theirs keep their marks.
        assert_eq!(joined("$$\nx\n$$\n^\n$$\ny\n$$\n"), "$$\nx\n$$\n$$\n\n$$\n$$\ny\n$$\n");
        assert_eq!(joined("$$\nx\n$$\n\nte^xt\n\n$$\ny\n$$\n"), "$$\nx\n$$\n\n$$\ntext\n$$\n\n$$\ny\n$$\n");
        assert_eq!(go("$$\nx\n^$$\n\n$$^\ny\n$$\n", math), "none");
        // The same between blocks that have blank lines in them.
        let two = "$$\na\n\nb\n$$\n\nte^xt\n\n$$\nc\n\nd\n$$\n";
        assert_eq!(joined(two), "$$\na\n\nb\n$$\n\n$$\ntext\n$$\n\n$$\nc\n\nd\n$$\n");
    }

    #[test]
    fn a_line_of_two_formulas_keeps_its_marks() {
        assert_eq!(go("$$a$$ and $$b^$$\n", Cmd::Fence("$$")), "none");
    }

    #[test]
    fn a_change_of_list_keeps_tab_nesting() {
        let bullet = |s: &str| go(s, Cmd::List(List::Bullet)).replace('^', "");
        assert_eq!(bullet("^1. a\n\t1. b\n2. c^\n"), "- a\n  - b\n- c\n");
        assert_eq!(bullet("^1. a\n\t1. b\n\t\t1. 😀\n\tmore\n2. c^"), "- a\n  - b\n    - 😀\n   more\n- c");
        assert_eq!(bullet("> ^1. a\n> \t1. b^"), "> - a\n>   - b");
        // Tabs in code, past what the item takes, are part of the code.
        assert_eq!(bullet("^1. a\n\n   ```\n   \tx\n   ```^\n"), "- a\n\n  ```\n  \tx\n  ```\n");
    }

    #[test]
    fn a_change_of_list_moves_code_only_with_its_fences() {
        let number = |s: &str| go(s, Cmd::List(List::Number)).replace('^', "");
        // Not in the list, so none of it moves.
        assert_eq!(number("^- a\n\n```\n  x\n```\n- b^\n"), "1. a\n\n```\n  x\n```\n2. b\n");
        assert_eq!(number("^- a\n\n ```\n   x\n ```\n- b^\n"), "1. a\n\n ```\n   x\n ```\n2. b\n");
        // In the item, so all of it does, however the selection ends.
        assert_eq!(number("^- a\n\n  ```\n    x\n^  ```\n"), "1. a\n\n   ```\n     x\n   ```\n");
        assert_eq!(number("- a\n\n  ```\n  ^x\n  ```\n- b^\n"), "- a\n\n  ```\n  x\n  ```\n1. b\n");
    }

    #[test]
    fn a_link_is_never_put_inside_a_link() {
        // `^` the cursor or the ends of the selection; the answer marked the same way.
        let at = |src: &str| {
            let parts: Vec<&str> = src.split('^').collect();
            let a = len(parts[0]);
            let z = if parts.len() == 3 { a + len(parts[1]) } else { a };
            let text = parts.concat();
            match link_at(&text, &parse(&text), a..z) {
                None => "free".to_owned(),
                Some(Err(())) => "no".to_owned(),
                Some(Ok(r)) => {
                    let u: Vec<u16> = text.encode_utf16().collect();
                    let cut = |r: Range<usize>| String::from_utf16(&u[r]).unwrap();
                    format!("{}^{}^{}", cut(0..r.start), cut(r.clone()), cut(r.end..u.len()))
                }
            }
        };
        assert_eq!(at("[^a](u) x\n"), "[a](^u^) x\n");
        assert_eq!(at("[a^](u)"), "[a](^u^)");
        assert_eq!(at("[a](u^)"), "[a](^u^)");
        assert_eq!(at("^[a](u) x^"), "[a](^u^) x");
        assert_eq!(at("x [a^ b](u) y"), "x [a b](^u^) y");
        assert_eq!(at("x ^y [a^](u)"), "x y [a](^u^)");
        assert_eq!(at("😀\r\n\r\n- > [**é^**](h(1) \"t\")\r\n"), "😀\r\n\r\n- > [**é**](^h(1)^ \"t\")\r\n");
        assert_eq!(at("| [a^](<u v>) |\n|---|"), "| [a](<^u v^>) |\n|---|");
        assert_eq!(at("[a^]()"), "[a](^^)");
        assert_eq!(at("[^](u)"), "[](^u^)");
        assert_eq!(at("![a^](p.png)"), "![a](^p.png^)");
        assert_eq!(at("[![a^](p.png)](u)"), "[![a](p.png)](^u^)");
        assert_eq!(at("<https://a.^b>"), "<^https://a.b^>");
        assert_eq!(at("see https://a.^b now"), "see ^https://a.b^ now");
        assert_eq!(at("[a^][r]\n\n[r]: u\n"), "no");
        assert_eq!(at("x[^^1]\n\n[^1]: n\n"), "no");
        for free in ["^[a](u)", "[a](u)^", "[a](u) ^x", "^![a](p.png)^", "see ^https://a.b^", "^see https://a.b^", "`[a^](u)`", "```\n[a^](u)\n```", "^", "a^"] {
            assert_eq!(at(free), "free", "{free}");
        }
    }

    #[test]
    fn a_quote_takes_a_code_block_whole() {
        assert_eq!(go("```\nx^\n```\n", Cmd::Quote), "> ```\n> x^\n> ```\n");
        assert_eq!(go("> ```\n> x^\n> ```\n", Cmd::Quote), "```\nx^\n```\n");
        assert_eq!(go("```\r\n> 😀^\r\n\r\n```\r\n", Cmd::Quote), "> ```\r\n> > 😀^\r\n>\r\n> ```\r\n");
        assert_eq!(go("a\n\n    x^\n    y\n", Cmd::Quote), "a\n\n>     x^\n>     y\n");
        assert_eq!(go("$$\nx^\n$$", Cmd::Quote), "> $$\n> x^\n> $$");
        assert_eq!(go("```\nx^\n```\n", Cmd::Alert(0)), "> [!NOTE]\n> ```\n> x^\n> ```\n");
    }

    #[test]
    fn delete_word_leaves_no_empty_marks() {
        let cut = |s: &str| go(s, Cmd::DeleteWord);
        assert_eq!(cut("**bo^ld** x\n"), "^ x\n");
        for marked in [
            "*it^*",
            "_it^_",
            "__it^__",
            "~~it^~~",
            "==it^==",
            "`it^`",
            "***it^***",
            "**_it^_**",
            "<u>it^</u>",
            "<kbd>it^</kbd>",
            "[it^](u)",
            "[**it^**](u)",
            "![it^](p.png)",
            "**don’t^**",
            "**é😀^**",
        ] {
            assert_eq!(cut(&format!("a {marked} b\r\n")), "a ^ b\r\n", "{marked}");
        }
        assert_eq!(cut("**a^ b**"), " **^b**");
        assert_eq!(cut("**a b^**"), "**a**^ ");
        assert_eq!(cut("x ***a^ b***\n"), "x  ***^b***\n");
        assert_eq!(cut("- > **a^**"), "- > ^");
        assert_eq!(cut("| **a^** | b |\n|---|---|"), "| ^ | b |\n|---|---|");
        // Marks of the neighbours are theirs.
        assert_eq!(cut("**a**bo^ld**c**"), "**a**^**c**");
        assert_eq!(cut("**a-b^**"), "**a-^**");
        assert_eq!(cut("## wo^rd"), "## ^");
        assert_eq!(cut("```\n**a^**\n```"), "```\n**^**\n```");
        assert_eq!(cut("a ^"), "none");
        assert_eq!(cut("^"), "none");
        assert_eq!(cut("end wo^rd"), "end ^");
    }

    #[test]
    fn a_change_of_list_keeps_the_nesting() {
        let number = |s: &str| go(s, Cmd::List(List::Number)).replace('^', "");
        let bullet = |s: &str| go(s, Cmd::List(List::Bullet)).replace('^', "");
        assert_eq!(number("^- a\n  - b\n- c^\n"), "1. a\n   1. b\n2. c\n");
        assert_eq!(bullet("^1. a\n   1. b\n2. c^\n"), "- a\n  - b\n- c\n");
        assert_eq!(number("^- a\r\n  - b\r\n    - 😀\r\n  - d\r\n\r\n- c^"), "1. a\r\n   1. b\r\n      1. 😀\r\n   2. d\r\n\r\n2. c");
        assert_eq!(number("> ^- a\n>   - b\n> - c^\n"), "> 1. a\n>    1. b\n> 2. c\n");
        // What is under a chosen item comes along, as it was.
        assert_eq!(number("- ^a\n  more\n  - b\n\n  ```\n   x\n  ```\n- c\n"), "1. a\n   more\n   - b\n\n   ```\n    x\n   ```\n- c\n");
        assert_eq!(number("^- [x] a\n  - [ ] b^"), "1. a\n   1. b");
        assert_eq!(go("- a\n  - ^b", Cmd::List(List::Number)), "- a\n  1. ^b");
        assert_eq!(number("^a\nb^\n"), "1. a\n2. b\n");
        assert_eq!(number("^1. a\n   b\n2. c^"), "a\n   b\nc");
        assert_eq!(number("^"), "1. ");
    }

    #[test]
    fn a_table_copies_as_rows_and_tabs() {
        // As the view shows it: the first pipe hidden, the others tabs.
        let copy = |text: &str, sel: Range<usize>| {
            let u: Vec<u16> = text.encode_utf16().collect();
            plain_words(&parse(text), sel, |r| {
                let at = r.start;
                let s = String::from_utf16(&u[r]).unwrap();
                let first = at == 0 || u[at - 1] == 10;
                s.strip_prefix('|').filter(|_| first).unwrap_or(&s).replace('|', "\t").replace(' ', "")
            })
        };
        let t = "| a | b |\n| - | - |\n| 1 | 2 |\n";
        assert_eq!(copy(t, 0..len(t)), "a\tb\n1\t2\n");
        let t = "| 😀 | |\r\n|---|---|\r\n| | |\r\n\r\nx\r\n";
        assert_eq!(copy(t, 0..len(t)), "😀\t\r\n\t\r\n\r\nx\r\n");
        assert_eq!(copy("a | b\n--|--\n1 | 2", 0..17), "a\tb\n1\t2");
        assert_eq!(copy("| a | b |\n|---|---|", 2..3), "a");
        assert_eq!(copy("| a |\n|---|", 6..11), "");
    }

    #[test]
    fn commands_hold_anywhere() {
        let text = "# é **a** ==b==\n\n> [!TIP]\n> - [ ] 👩🏽‍💻 `c`\n\n1. x[^1]\n   - नमस्ते\n\n| a | b |\n|---|---|\n| [ ] | *c* <br> |\n\nT\n===\n```rust\nfn a()\n```\n[^1]: n\n\n---\n";
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            let p = parse(&text);
            let u: Vec<u16> = text.encode_utf16().collect();
            let cmds = [
                BOLD,
                ITALIC,
                Cmd::Clear,
                Cmd::Heading(0),
                Cmd::Heading(3),
                Cmd::Raise,
                Cmd::Lower,
                Cmd::Quote,
                Cmd::List(List::Bullet),
                Cmd::List(List::Number),
                Cmd::List(List::Task),
                Cmd::Fence("```"),
                Cmd::Fence("$$"),
                Cmd::Insert("---"),
                Cmd::Alert(1),
                Cmd::Footnote,
                Cmd::MoveLines(true),
                Cmd::MoveLines(false),
                Cmd::CopyLines,
                Cmd::DeleteLines,
                Cmd::DeleteWord,
                Cmd::DeleteStyled,
                Cmd::Indent(true),
                Cmd::Indent(false),
                Cmd::Nest(false),
                Cmd::Nest(true),
                Cmd::NewTable(3, 3),
                Cmd::Row { below: false },
                Cmd::Column { right: true },
                Cmd::DeleteRow,
                Cmd::DeleteColumn,
                Cmd::MoveRow(false),
                Cmd::MoveRow(true),
                Cmd::Row { below: true },
                Cmd::MoveColumn(true),
                Cmd::Align(Some(Align::Center)),
                Cmd::MoveColumn(false),
                Cmd::Align(None),
                Cmd::Resize { rows: 1, columns: 4 },
                Cmd::Resize { rows: 0, columns: 1 },
                Cmd::Sort(false),
                Cmd::Sort(true),
            ];
            for a in 0..=u.len() {
                for z in [a, (a + 7).min(u.len()), u.len()] {
                    for c in cmds {
                        let Some(d) = run(&text, &p, a..z, c) else { continue };
                        assert!(d.range.start <= d.range.end && d.range.end <= u.len(), "{c:?} {a}");
                        let total = u.len() - d.range.len() + len(&d.new);
                        assert!(d.select.start <= d.select.end && d.select.end <= total, "{c:?} {a} {z} {d:?} {total}");
                        assert!(!d.new.contains('\0') && (!text.contains('\r') || !d.new.replace("\r\n", "").contains(['\r', '\n'])), "{c:?}");
                    }
                }
            }
        }
    }
}
