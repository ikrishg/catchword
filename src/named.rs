//! Where a Markdown text names a file: the address written in each link,
//! picture, link definition and `<img>`. A picture's file can then be renamed,
//! moved or taken away, and the text follow it.

use crate::markdown::{Extras, options};
use pulldown_cmark::{Event, LinkType, Parser, Tag};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The address as written, in bytes of the text, inside any `<` `>`.
    pub at: Range<usize>,
    /// Written between `<` and `>`, where spaces may stand as they are.
    pub angled: bool,
    /// What it says once its escapes are read: what the picture is looked for by.
    pub address: String,
    /// The whole of a picture that is shown, `![..](..)` or `<img ..>`, as
    /// against a plain link or a definition.
    pub picture: Option<Range<usize>>,
}

/// Every address written in the text, in no set order. One that is used by a
/// picture and named in a definition is listed for each.
pub fn named(text: &str) -> Vec<Named> {
    let mut out = Vec::new();
    let mut by_label: Vec<(Range<usize>, String)> = Vec::new();
    let mut it = Parser::new_ext(text, options(Extras::default())).into_offset_iter();
    for (e, r) in it.by_ref() {
        match e {
            Event::Start(Tag::Image { link_type, dest_url, id, .. }) => match link_type {
                LinkType::Inline => out.extend(inline(text, r.clone(), &dest_url).map(|n| Named { picture: Some(r), ..n })),
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => by_label.push((r, id.to_string())),
                _ => {}
            },
            Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url, .. }) => out.extend(inline(text, r, &dest_url)),
            Event::Html(_) | Event::InlineHtml(_) => out.extend(pictures_in_html(text, r)),
            _ => {}
        }
    }
    let defs = it.reference_definitions();
    for (_, d) in defs.iter() {
        out.extend(definition(text, d.span.clone(), &d.dest));
    }
    for (r, label) in by_label {
        // Labels are matched without regard to case or spacing, as the reader does.
        let Some(d) = defs.get(&label) else { continue };
        out.extend(definition(text, d.span.clone(), &d.dest).map(|n| Named { picture: Some(r), ..n }));
    }
    out
}

/// The address of `[..](address "title")`, if it reads as `dest` does.
fn inline(text: &str, r: Range<usize>, dest: &str) -> Option<Named> {
    let b = text.as_bytes();
    let mut i = r.start + usize::from(b.get(r.start) == Some(&b'!'));
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let mut depth = 0;
    while i < r.end {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let n = b[i..].iter().take_while(|c| **c == b'`').count();
                let fence = "`".repeat(n);
                i = text[i + n..r.end].find(&fence).map_or(i + n - 1, |k| i + n + k + n - 1);
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if b.get(i + 1) != Some(&b'(') {
        return None;
    }
    address(text, i + 2, r.end, dest)
}

/// The address of `[label]: address "title"`.
fn definition(text: &str, span: Range<usize>, dest: &str) -> Option<Named> {
    let b = text.as_bytes();
    let mut i = span.start;
    while i + 1 < span.end && !(b[i] == b']' && b[i + 1] == b':') {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    address(text, i + 2, span.end, dest)
}

/// The address that starts after spaces from `from`, up to `end`.
fn address(text: &str, from: usize, end: usize, dest: &str) -> Option<Named> {
    let b = text.as_bytes();
    let mut i = from;
    while i < end && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let (at, angled) = if b.get(i) == Some(&b'<') {
        let start = i + 1;
        let mut j = start;
        while j < end && b[j] != b'>' && b[j] != b'\n' {
            j += if b[j] == b'\\' { 2 } else { 1 };
        }
        (start..j.min(end), true)
    } else {
        let start = i;
        let mut depth = 0;
        while i < end && !b[i].is_ascii_whitespace() {
            match b[i] {
                b'\\' => i += 1,
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        (start..i.min(end), false)
    };
    let said = unescape(text.get(at.clone())?);
    // Only where the address was found for certain; an entity or an odd
    // bracket that reads otherwise is left alone.
    (!said.is_empty() && said == dest).then_some(Named { at, angled, address: said, picture: None })
}

/// A backslash before a mark is the mark itself.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some(n)) if n.is_ascii_punctuation() => out.push(chars.next().unwrap_or(c)),
            _ => out.push(c),
        }
    }
    out
}

/// The `src` of each `<img>` in a stretch of HTML.
fn pictures_in_html(text: &str, r: Range<usize>) -> Vec<Named> {
    let mut out = Vec::new();
    let s = &text[r.clone()];
    let lower = s.to_ascii_lowercase();
    let mut from = 0;
    while let Some(k) = lower[from..].find("<img") {
        let start = from + k;
        from = start + 4;
        if !s[from..].starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let end = s[from..].find('>').map_or(s.len(), |e| from + e + 1);
        if let Some(at) = src_of(&s[start..end]) {
            let at = r.start + start + at.start..r.start + start + at.end;
            let address = text[at.clone()].to_owned();
            if !address.is_empty() {
                out.push(Named { at, angled: false, address, picture: Some(r.start + start..r.start + end) });
            }
        }
        from = end;
    }
    out
}

/// Where the value of `src` is in a tag, read as `markdown::attributes` reads it.
fn src_of(tag: &str) -> Option<Range<usize>> {
    let b = tag.as_bytes();
    let mut i = 1 + tag[1..].find(|c: char| !c.is_ascii_alphanumeric())?;
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let n = tag[i..].find(|c: char| c.is_whitespace() || c == '=' || c == '>').map_or(b.len(), |n| i + n);
        if n == i {
            return None;
        }
        let name = &tag[i..n];
        i = n;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let v = match b.get(i) {
            Some(q @ (b'"' | b'\'')) => {
                let end = tag[i + 1..].find(*q as char).map_or(b.len(), |e| i + 1 + e);
                let v = i + 1..end;
                i = (end + 1).min(b.len());
                v
            }
            _ => {
                let end = tag[i..].find(|c: char| c.is_whitespace() || c == '>').map_or(b.len(), |e| i + e);
                let v = i..end;
                i = end;
                v
            }
        };
        if name.eq_ignore_ascii_case("src") {
            return Some(v);
        }
    }
}

/// A path as it is written for a link: between `<` and `>` as it is, or else
/// with the marks that would end it written as `%` and a number.
pub fn write(path: &str, angled: bool) -> String {
    let mut out = String::new();
    for c in path.chars() {
        match c {
            '<' | '>' | '\n' => out.push_str(&format!("%{:02X}", c as u32)),
            ' ' | '(' | ')' | '%' | '"' | '\\' | '#' | '?' | '*' | '`' | '[' | ']' if !angled => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// An address as written, with the file at its end given a new name, and all
/// before it as it was.
pub fn renamed(written: &str, angled: bool, name: &str) -> String {
    let keep = written.rfind('/').map_or(0, |i| i + 1);
    format!("{}{}", &written[..keep], write(name, angled))
}

/// Several changes to a text as one: the stretch from the first to the last,
/// and what it becomes. The same stretch named twice is changed once.
pub fn batch(text: &str, changes: &[(Range<usize>, String)]) -> Option<(Range<usize>, String)> {
    let mut c: Vec<&(Range<usize>, String)> = changes.iter().collect();
    c.sort_by_key(|x| (x.0.start, x.0.end));
    c.dedup_by(|a, b| a.0 == b.0);
    // Nothing overlaps: a picture inside a link that is also taken away keeps the outer change.
    let mut kept: Vec<&(Range<usize>, String)> = Vec::new();
    for x in c {
        if kept.last().is_none_or(|l| x.0.start >= l.0.end) {
            kept.push(x);
        }
    }
    let (first, last) = (kept.first()?, kept.last()?);
    let mut out = String::new();
    let mut at = first.0.start;
    for (r, n) in kept.iter().map(|x| (&x.0, &x.1)) {
        out.push_str(&text[at..r.start]);
        out.push_str(n);
        at = r.end;
    }
    Some((first.0.start..last.0.end, out))
}

/// Whether a text may name a file called `name`, as it is or written as a
/// link: looked at before the text is read through.
pub fn may_name(text: &str, name: &str) -> bool {
    text.contains(name) || text.contains(&write(name, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Vec<(String, bool, bool)> {
        let mut v: Vec<_> = named(text).into_iter().map(|n| (text[n.at].to_owned(), n.angled, n.picture.is_some())).collect();
        v.sort();
        v
    }

    #[test]
    fn every_way_a_picture_is_written_is_found() {
        let t = "![a](cat.png) and [link](cat.png \"t\")\n\n![b][c]\n\n[c]: <my cat.png> 'x'\n\n<img src=\"dog.gif\" width=9>\n\nText <img alt=x src='c d.png'> here.\n";
        assert_eq!(
            at(t),
            vec![
                ("c d.png".into(), false, true),
                ("cat.png".into(), false, false),
                ("cat.png".into(), false, true),
                ("dog.gif".into(), false, true),
                ("my cat.png".into(), true, false),
                ("my cat.png".into(), true, true),
            ]
        );
    }

    #[test]
    fn brackets_escapes_and_code_in_the_words_do_not_mislead() {
        let t = "![a [b] `]` \\]](pics/a\\_b\\(1\\).png) [x](<a (b).png>) [y](q(1).png)";
        let n = named(t);
        let said: Vec<&str> = n.iter().map(|n| n.address.as_str()).collect();
        assert!(said.contains(&"pics/a_b(1).png"), "{said:?}");
        assert!(said.contains(&"a (b).png") && said.contains(&"q(1).png"), "{said:?}");
    }

    #[test]
    fn nothing_in_code_is_a_link() {
        assert!(named("`![a](x.png)`\n\n```\n![b](y.png)\n<img src=z.png>\n```\n").is_empty());
    }

    #[test]
    fn a_rename_keeps_the_folder_and_the_way_it_was_written() {
        assert_eq!(renamed("pics/old%20one.png", false, "new one.png"), "pics/new%20one.png");
        assert_eq!(renamed("../a b/old.png", true, "new (1).png"), "../a b/new (1).png");
        assert_eq!(renamed("old.png", false, "n(1).png"), "n%281%29.png");
        assert_eq!(renamed("file:///Users/me/old.png", false, "x.png"), "file:///Users/me/x.png");
    }

    #[test]
    fn one_change_for_every_link() {
        let t = "![a](x.png) then [b](x.png)\n\n[r]: x.png\n";
        let mut c: Vec<_> = named(t).into_iter().map(|n| (n.at, "y.png".to_owned())).collect();
        c.push(c[0].clone());
        let (r, new) = batch(t, &c).unwrap();
        let mut out = t.to_owned();
        out.replace_range(r, &new);
        assert_eq!(out, "![a](y.png) then [b](y.png)\n\n[r]: y.png\n");
    }

    #[test]
    fn a_picture_taken_away_leaves_the_words_round_it() {
        let t = "Before ![a](x.png) after.\n\n<img src=\"x.png\">\n";
        let c: Vec<_> = named(t).into_iter().filter_map(|n| n.picture).map(|r| (r, String::new())).collect();
        let (r, new) = batch(t, &c).unwrap();
        let mut out = t.to_owned();
        out.replace_range(r, &new);
        assert_eq!(out, "Before  after.\n\n\n");
    }
}
