//! Find and replace by pattern: plain words or a regular expression, with
//! case and whole words as switches. No Mac window code in it.
//!
//! The expressions are those of the `regex` crate, which takes time in step
//! with the length of the text whatever the expression, so no pattern can
//! freeze the app; one too big to build is refused with an error instead.

use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// The switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// Capitals count.
    pub case: bool,
    /// Only whole words match.
    pub words: bool,
    /// The query is a regular expression, and the replacement may name its groups.
    pub regex: bool,
}

/// The query made ready to match, or what is wrong with it in words.
pub fn compile(query: &str, how: How) -> Result<Regex, String> {
    if query.is_empty() {
        return Err("There is nothing to find.".into());
    }
    let mut p = if how.regex { query.to_owned() } else { regex::escape(query) };
    if how.words {
        p = format!(r"\b(?:{p})\b");
    }
    RegexBuilder::new(&p)
        .case_insensitive(!how.case)
        // `^` and `$` are the start and end of each line, a line ending in CRLF too.
        .multi_line(true)
        .crlf(true)
        .size_limit(1 << 24)
        .dfa_size_limit(1 << 24)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => "The pattern is too big to search with. Try a shorter one.".into(),
            regex::Error::Syntax(s) => format!("The pattern is not a valid regular expression.\n\n{}", s.trim()),
            _ => "The pattern is not a valid regular expression.".into(),
        })
}

/// Every match, as byte ranges. An empty match (such as `^`) counts, so a
/// replacement can be put at the start of every line.
pub fn all(text: &str, re: &Regex) -> Vec<Range<usize>> {
    re.find_iter(text).map(|m| m.range()).collect()
}

/// The next match after `from` (or the last before it, going back), going
/// round past the end. An empty match where the cursor already is would be
/// found again and again, so it is passed over.
pub fn next(text: &str, re: &Regex, from: Range<usize>, back: bool) -> Option<Range<usize>> {
    let all = all(text, re);
    let fresh = |m: &&Range<usize>| **m != from;
    if back {
        all.iter().rev().filter(fresh).find(|m| m.end <= from.start).or_else(|| all.iter().rev().find(fresh)).cloned()
    } else {
        all.iter().filter(fresh).find(|m| m.start >= from.end).or_else(|| all.iter().find(fresh)).cloned()
    }
}

/// What one match becomes. With a regular expression `$1`, `${name}` and `$0`
/// are its groups (`$$` is a dollar sign), and `\n`, `\t` and `\\` are a line
/// break, a tab and a backslash; plain words are put in as they are.
fn become_(text: &str, re: &Regex, m: Range<usize>, with: &str, how: How) -> String {
    if !how.regex {
        return with.to_owned();
    }
    let caps = re.captures_at(text, m.start).filter(|c| c.get(0).map(|g| g.range()) == Some(m.clone()));
    let mut out = String::new();
    match caps {
        Some(c) => c.expand(&unescape(with), &mut out),
        None => out.push_str(&unescape(with)),
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// What one match becomes, for Replace.
pub fn one(text: &str, re: &Regex, m: Range<usize>, with: &str, how: How) -> String {
    become_(text, re, m, with, how)
}

/// Replace All as one change: the bytes from the first match to the end of the
/// last, what they become, and how many matches there were. Nothing if none.
pub fn replace_all(text: &str, re: &Regex, with: &str, how: How) -> Option<(Range<usize>, String, usize)> {
    let all = all(text, re);
    let (a, z) = (all.first()?.start, all.last()?.end);
    let mut out = String::with_capacity(z - a);
    let mut at = a;
    for m in &all {
        out.push_str(&text[at..m.start]);
        out.push_str(&become_(text, re, m.clone(), with, how));
        at = m.end;
    }
    out.push_str(&text[at..z]);
    Some((a..z, out, all.len()))
}

/// UTF-16 units before a byte of the text, as the view counts.
pub fn units(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

/// The byte at a number of UTF-16 units into the text, or the end.
pub fn byte_at(text: &str, unit: usize) -> usize {
    let mut n = 0;
    for (b, c) in text.char_indices() {
        if n >= unit {
            return b;
        }
        n += c.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RE: How = How { case: false, words: false, regex: true };

    fn swap(text: &str, q: &str, with: &str, how: How) -> String {
        let re = compile(q, how).unwrap();
        match replace_all(text, &re, with, how) {
            Some((r, s, _)) => format!("{}{s}{}", &text[..r.start], &text[r.end..]),
            None => text.to_owned(),
        }
    }

    #[test]
    fn a_valid_pattern_finds() {
        let re = compile(r"\d+", RE).unwrap();
        assert_eq!(all("a 12 b 3", &re), [2..4, 7..8]);
        assert_eq!(next("a 12 b 3", &re, 0..0, false), Some(2..4));
        assert_eq!(next("a 12 b 3", &re, 2..4, false), Some(7..8));
        assert_eq!(next("a 12 b 3", &re, 7..8, false), Some(2..4), "goes round");
        assert_eq!(next("a 12 b 3", &re, 2..4, true), Some(7..8), "goes round back");
    }

    #[test]
    fn a_broken_pattern_is_told_in_words() {
        let e = compile("(a", RE).unwrap_err();
        assert!(e.starts_with("The pattern is not a valid regular expression."), "{e}");
        assert!(compile("[z-a]", RE).is_err());
        assert!(compile("", RE).is_err());
        // The same as plain words is fine.
        assert!(compile("(a", How::default()).is_ok());
        // Too big to build is refused, not left to run.
        let e = compile(r"\w{1000}{1000}", RE).unwrap_err();
        assert!(e.contains("too big"), "{e}");
    }

    #[test]
    fn plain_words_are_not_a_pattern() {
        assert_eq!(swap("a.b axb", "a.b", "X", How::default()), "X axb");
        assert_eq!(swap("cost $5", "$5", "$1", How::default()), "cost $1", "no groups in plain words");
    }

    #[test]
    fn empty_matches() {
        assert_eq!(swap("one\ntwo\r\nthree", "^", "> ", RE), "> one\n> two\r\n> three");
        assert_eq!(swap("ab", "x*", "-", RE), "-a-b-");
        let re = compile("^", RE).unwrap();
        // The cursor at an empty match moves on to the next line's.
        assert_eq!(next("a\nb", &re, 0..0, false), Some(2..2));
        assert!(replace_all("abc", &compile("z", RE).unwrap(), "y", RE).is_none());
    }

    #[test]
    fn across_line_breaks() {
        assert_eq!(swap("one\ntwo", r"one\ntwo", "both", RE), "both");
        assert_eq!(swap("end.\r\nx", r"\.$", "!", RE), "end!\r\nx", "$ before CRLF");
        assert_eq!(swap("a\nb", "a.b", "X", RE), "a\nb", "a dot is not a line break");
        assert_eq!(swap("a\nb", "(?s)a.b", "X", RE), "X");
        assert_eq!(swap("a b", "a b", r"a\nb", RE), "a\nb");
    }

    #[test]
    fn case_and_whole_words() {
        assert_eq!(swap("Cat cat CAT", "cat", "x", RE), "x x x");
        assert_eq!(swap("Cat cat CAT", "cat", "x", How { case: true, ..RE }), "Cat x CAT");
        assert_eq!(swap("cat catch", "cat", "x", How { words: true, ..How::default() }), "x catch");
        assert_eq!(swap("ab abc", "ab|abc", "x", How { words: true, ..RE }), "x x");
        assert_eq!(swap("Éclair éclair", "éclair", "x", How::default()), "x x");
    }

    #[test]
    fn groups_in_the_replacement() {
        assert_eq!(swap("Gupta, Krish", r"(\w+), (\w+)", "$2 $1", RE), "Krish Gupta");
        assert_eq!(swap("2026-12-29", r"(?P<y>\d+)-(\d+)-(\d+)", "$3/$2/${y}", RE), "29/12/2026");
        assert_eq!(swap("a1", r"\d", "[$0]", RE), "a[1]");
        assert_eq!(swap("5", r"\d", "$$$0", RE), "$5");
        assert_eq!(swap("ab", "(a)(b)", "${1}x$2", RE), "axb");
        assert_eq!(swap("a", "a", r"\\", RE), "\\");
    }

    #[test]
    fn one_change_and_units() {
        let text = "😀 x y x";
        let re = compile("x", RE).unwrap();
        let (r, s, n) = replace_all(text, &re, "zz", RE).unwrap();
        assert_eq!((r.clone(), s.as_str(), n), (5..10, "zz y zz", 2));
        assert_eq!((units(text, r.start), units(text, r.end)), (3, 8));
        assert_eq!(byte_at(text, 3), 5);
        assert_eq!(byte_at(text, 99), text.len());
        assert_eq!(one(text, &re, 5..6, "q", RE), "q");
    }

    #[test]
    fn a_long_text_is_quick() {
        // An expression that would take years to backtrack takes no time here.
        let text = "a".repeat(100_000);
        let re = compile("(a*)*b", RE).unwrap();
        let t = std::time::Instant::now();
        assert!(all(&text, &re).is_empty());
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
    }
}
