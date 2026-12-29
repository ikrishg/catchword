//! Text snippets: a short word, typed and then expanded into text kept in a
//! plain file of the person's own. Offsets are UTF-16 units, as in `Parsed`.
//!
//! The file is lines of text. A line that starts with `::` starts a snippet,
//! and the word after it is what is typed; the lines under it, up to the next
//! such line, are its text, without the blank lines at its end. Lines before
//! the first snippet are notes. In the text, `{date}`, `{time}`,
//! `{date:FORMAT}`, `{clipboard}` and `{cursor}` are filled in when it is
//! expanded, and `{{` is a `{` written as it is.

use std::ops::Range;

/// What starts a snippet in the file.
pub const MARK: &str = "::";

/// What a new snippets file says, so the person knows how to write one.
pub const FIRST: &str = "\
Snippets for Catchword. Type a snippet's word, then choose Edit > Snippets >
Expand Snippet (Control-Option-Command-S) to put its text in its place.

A line that starts with :: starts a snippet, and the word after it is what you
type. The lines under it, up to the next :: line, are its text; blank lines at
its end are left out. Lines before the first :: line, like these, are notes.

In a snippet's text:
  {date}         today, as 2026-12-29
  {date:d MMMM y}  today, written as you like (Unicode date patterns)
  {time}         the time now, as 14:05
  {clipboard}    the text on the clipboard
  {cursor}       where the cursor goes afterwards
  {{             a { as it is

:: sig
Best wishes,
{cursor}

:: today
{date}

:: link
[{cursor}]({clipboard})
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub word: String,
    pub text: String,
}

/// The snippets in a file, in its order. When two have the same word, the
/// first is kept.
pub fn read(file: &str) -> Vec<Snippet> {
    let mut all: Vec<Snippet> = Vec::new();
    let mut here: Option<(String, Vec<&str>)> = None;
    let end = |here: Option<(String, Vec<&str>)>, all: &mut Vec<Snippet>| {
        if let Some((word, mut lines)) = here {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if !word.is_empty() && !all.iter().any(|s| s.word == word) {
                all.push(Snippet { word, text: lines.join("\n") });
            }
        }
    };
    for line in file.lines() {
        if let Some(rest) = line.strip_prefix(MARK) {
            end(here.take(), &mut all);
            let word = rest.split_whitespace().next().unwrap_or_default().to_string();
            here = Some((word, Vec::new()));
        } else if let Some((_, lines)) = &mut here {
            lines.push(line);
        }
    }
    end(here, &mut all);
    all
}

/// The snippet whose word ends at `caret` in `text`, and the units it takes.
/// The word must not be the end of a longer word: `xsig` is not `sig`. When
/// more than one fits, the longest wins.
pub fn at<'a>(text: &str, caret: usize, all: &'a [Snippet]) -> Option<(Range<usize>, &'a Snippet)> {
    let units: Vec<u16> = text.encode_utf16().take(caret).collect();
    if units.len() < caret {
        return None;
    }
    let before = String::from_utf16(&units).ok()?;
    all.iter()
        .filter(|s| before.ends_with(s.word.as_str()))
        .filter(|s| before[..before.len() - s.word.len()].chars().next_back().is_none_or(|c| !c.is_alphanumeric() && c != '_'))
        .max_by_key(|s| s.word.len())
        .map(|s| (caret - s.word.encode_utf16().count()..caret, s))
}

/// The snippet with exactly this word, for a selection.
pub fn named<'a>(word: &str, all: &'a [Snippet]) -> Option<&'a Snippet> {
    all.iter().find(|s| s.word == word)
}

/// A snippet's text with its places filled in, and where the cursor goes, in
/// units from its start: at `{cursor}`, or at the end. `fill` gives the value
/// of a place by its name (`date`, `date:FORMAT`, `time`, `clipboard`), or
/// `None` to leave it as it is written. What `fill` gives is put in as it is,
/// so a `{cursor}` on the clipboard stays text.
pub fn expand(text: &str, fill: impl Fn(&str) -> Option<String>) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut cursor = None;
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("{{") {
            out.push('{');
            rest = r;
            continue;
        }
        let close = rest.find('}').filter(|&j| !rest[1..j].contains(['{', '\n']));
        let Some(j) = close else {
            out.push('{');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..j];
        if name == "cursor" {
            cursor.get_or_insert(out.encode_utf16().count());
        } else if let Some(v) = fill(name) {
            out.push_str(&v);
        } else {
            out.push_str(&rest[..=j]);
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    let end = out.encode_utf16().count();
    (out, cursor.unwrap_or(end))
}

/// What expanding the snippet before the caret does: the units replaced, the
/// new text and where the cursor goes, in units of the whole text. With a
/// selection, the selection must be a snippet's word.
pub fn expansion(text: &str, sel: Range<usize>, all: &[Snippet], fill: impl Fn(&str) -> Option<String>) -> Option<(Range<usize>, String, usize)> {
    let (range, s) = if sel.is_empty() {
        at(text, sel.start, all)?
    } else {
        let units: Vec<u16> = text.encode_utf16().skip(sel.start).take(sel.len()).collect();
        (sel, named(&String::from_utf16(&units).ok()?, all)?)
    };
    let (new, cursor) = expand(&s.text, fill);
    Some((range.clone(), new, range.start + cursor))
}

/// The word before the caret, to say which one has no snippet.
pub fn word_before(text: &str, caret: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(caret).collect();
    let before = String::from_utf16_lossy(&units);
    before.rsplit(char::is_whitespace).next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(name: &str) -> Option<String> {
        match name {
            "date" => Some("2026-12-29".into()),
            "date:d MMMM y" => Some("29 December 2026".into()),
            "time" => Some("14:05".into()),
            "clipboard" => Some("https://a.b/{cursor}".into()),
            _ => None,
        }
    }

    #[test]
    fn reads_the_file() {
        let all = read("notes\n\n:: sig\nBest,\nKrish\n\n\n::today  more words\n{date}\n::\nlost\n:: sig\nsecond\n");
        assert_eq!(all, vec![Snippet { word: "sig".into(), text: "Best,\nKrish".into() }, Snippet { word: "today".into(), text: "{date}".into() }]);
    }

    #[test]
    fn the_first_file_has_its_examples() {
        let all = read(FIRST);
        assert_eq!(all.iter().map(|s| s.word.as_str()).collect::<Vec<_>>(), ["sig", "today", "link"]);
        assert_eq!(all[0].text, "Best wishes,\n{cursor}");
    }

    #[test]
    fn keeps_blank_lines_inside_and_windows_ends() {
        let all = read(":: a\r\none\r\n\r\ntwo\r\n");
        assert_eq!(all[0].text, "one\n\ntwo");
    }

    #[test]
    fn finds_the_word_before_the_caret() {
        let all = read(":: sig\nS\n:: ;sig\nT\n:: g\nG\n");
        let at = |t: &str, c| at(t, c, &all).map(|(r, s)| (r, s.text.clone()));
        assert_eq!(at("Hello sig", 9), Some((6..9, "S".into())));
        assert_eq!(at("sig", 3), Some((0..3, "S".into())));
        assert_eq!(at("x;sig", 5), Some((2..5, "S".into())), "a word after a mark");
        assert_eq!(at("a ;sig", 6), Some((2..6, "T".into())), "the longest wins");
        assert_eq!(at("(sig", 4), Some((1..4, "S".into())));
        assert_eq!(at("xsig", 4), None);
        assert_eq!(at("sig more", 3), Some((0..3, "S".into())), "only what is before the caret");
        assert_eq!(at("sig ", 4), None);
        assert_eq!(at("🎉 sig", 6), Some((3..6, "S".into())), "units, not bytes");
        assert_eq!(at("sig", 9), None);
    }

    #[test]
    fn fills_in_the_places() {
        assert_eq!(expand("on {date}, at {time}", fill), ("on 2026-12-29, at 14:05".into(), 23));
        assert_eq!(expand("{date:d MMMM y}", fill).0, "29 December 2026");
        assert_eq!(expand("[{cursor}]({clipboard})", fill), ("[](https://a.b/{cursor})".into(), 1), "the clipboard is not read for places");
        assert_eq!(expand("{nope} {{date} { x", fill).0, "{nope} {date} { x");
        assert_eq!(expand("a{cursor}b{cursor}c", fill), ("abc".into(), 1), "the first cursor only");
        assert_eq!(expand("🎉{cursor}", fill), ("🎉".into(), 2));
        assert_eq!(expand("{dat\ne}", fill).0, "{dat\ne}");
    }

    #[test]
    fn expands_at_the_caret_or_the_selection() {
        let all = read(":: sig\nBest,\n{cursor}\n:: d\n{date}\n");
        assert_eq!(expansion("Hi sig", 6..6, &all, fill), Some((3..6, "Best,\n".into(), 9)));
        assert_eq!(expansion("Hi d", 4..4, &all, fill), Some((3..4, "2026-12-29".into(), 13)));
        assert_eq!(expansion("sig here", 0..3, &all, fill), Some((0..3, "Best,\n".into(), 6)));
        assert_eq!(expansion("sig here", 0..4, &all, fill), None);
        assert_eq!(expansion("nothing", 7..7, &all, fill), None);
    }

    #[test]
    fn says_which_word() {
        assert_eq!(word_before("Hello wrld", 10), "wrld");
        assert_eq!(word_before("a\nb", 3), "b");
        assert_eq!(word_before("x ", 2), "");
    }
}
