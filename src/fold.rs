//! Folding: which lines a heading, a list item or a code block hides when it
//! is closed. Nothing here changes the text; a fold only says which lines are
//! not drawn. Line numbers are those of `Parsed`.

use crate::markdown::{Kind, Marker, Parsed, code_span};
use std::ops::Range;

/// What can be closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Heading(u8),
    Item,
    Code,
    /// A callout that folds, `> [!NOTE]-`.
    Callout,
    /// The summary of a `<details>`.
    Details,
}

/// What line `i` is, if it can be closed.
pub fn what(p: &Parsed, i: usize) -> Option<What> {
    let l = p.lines.get(i)?;
    if l.part != crate::markdown::Part::None {
        // A drawing already stands for its source.
        return None;
    }
    match l.kind {
        Kind::Heading(n) => Some(What::Heading(n)),
        Kind::Code { .. } if code_span(p, i).is_some_and(|s| s.start == i) => Some(What::Code),
        Kind::Alert(_) if l.callout.is_some() => Some(What::Callout),
        Kind::Html if l.callout.is_some() => Some(What::Details),
        _ if matches!(l.marker, Some(Marker::Bullet | Marker::Number(_) | Marker::Task { .. })) => Some(What::Item),
        _ => None,
    }
}

/// The lines closing line `i` hides. None when it has nothing under it.
///
/// A heading hides what is under it up to the next heading as high as it, a
/// list item the lines that belong to it, a callout the lines under its title,
/// and a code block all but its first line of code. Blank lines at the end stay, so the space before what follows does
/// not change.
pub fn reach(p: &Parsed, i: usize) -> Option<Range<usize>> {
    let n = p.lines.len();
    let blank = |j: usize| p.lines[j].kind == Kind::Blank;
    let mut r = match what(p, i)? {
        What::Heading(level) => {
            let from = if p.lines.get(i + 1).is_some_and(|l| l.kind == Kind::Underline) { i + 2 } else { i + 1 };
            let to = (from..n).find(|&j| matches!(p.lines[j].kind, Kind::Heading(m) if m <= level)).unwrap_or(n);
            from.min(to)..to
        }
        What::Item => {
            let d = p.lines[i].depth;
            let to = (i + 1..n).find(|&j| !(blank(j) || p.lines[j].depth > d || p.lines[j].depth == d && p.lines[j].marker.is_none() && d > 0)).unwrap_or(n);
            i + 1..to
        }
        // The lines of the quote, up to where another callout begins.
        What::Callout => i + 1..(i + 1..n).find(|&j| p.lines[j].alert == 0 || matches!(p.lines[j].kind, Kind::Alert(_))).unwrap_or(n),
        // Up to and with the line that ends it.
        What::Details => i + 1..(i + 1 + p.lines[i].holds).min(n),
        // The closing fence stays: it gives the band its foot.
        What::Code => i + 1..code_span(p, i)?.end,
    };
    while r.end > r.start && blank(r.end - 1) {
        r.end -= 1;
    }
    (!r.is_empty()).then_some(r)
}

/// The closest line at or above `i` that can be closed and hides `i`, or is `i`.
pub fn holder(p: &Parsed, i: usize) -> Option<usize> {
    // The fence above a code block stands for it.
    if p.lines.get(i).is_some_and(|l| l.kind == Kind::Fence { open: true }) && reach(p, i + 1).is_some() {
        return Some(i + 1);
    }
    (0..=i.min(p.lines.len().saturating_sub(1))).rev().find(|&h| reach(p, h).is_some_and(|r| h == i || r.contains(&i)))
}

/// Lines hidden by the closed lines `heads`, in order and joined.
pub fn hidden(p: &Parsed, heads: &[usize]) -> Vec<Range<usize>> {
    let mut all: Vec<Range<usize>> = heads.iter().filter_map(|&h| reach(p, h)).collect();
    join(&mut all);
    all
}

/// Sorts stretches and joins those that touch or overlap.
pub fn join(all: &mut Vec<Range<usize>>) {
    all.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(all.len());
    for r in all.drain(..) {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    *all = out;
}

/// Moves places after a change: `at..at + old` became `new` units long. A
/// place in what was taken out goes with it, so a fold never moves on to the
/// line after a closed one that was cut. True if one went.
pub fn shift(places: &mut Vec<usize>, at: usize, old: usize, new: usize) -> bool {
    let n = places.len();
    places.retain(|p| old == 0 || !(at..at + old).contains(p));
    for p in places.iter_mut() {
        // Typing at the place itself moves it on with its line.
        if *p >= at + old {
            *p = *p + new - old;
        }
    }
    places.sort_unstable();
    places.dedup();
    places.len() != n
}

/// Whether a change of the characters `edit` reaches what a fold hides.
/// `span` runs from the line break that ends the closed line to the end of
/// the last hidden line, with its line break; `head` is where the closed line
/// starts. A change that takes the closed line from its start as well takes
/// the whole, and needs nothing opened; typing at the end of the closed line
/// does not reach in.
pub fn edit_reaches(head: usize, span: Range<usize>, edit: Range<usize>) -> bool {
    let reaches = if edit.is_empty() { span.start < edit.start && edit.start < span.end } else { edit.start < span.end && edit.end > span.start };
    reaches && !(edit.start <= head && edit.end >= span.end)
}

/// For headings of these levels in order: the index of the next one as high
/// or higher, which ends its section, or the count when none does.
pub fn section_ends(levels: &[u8]) -> Vec<usize> {
    let mut ends = vec![levels.len(); levels.len()];
    let mut open: Vec<usize> = Vec::new();
    for (k, &l) in levels.iter().enumerate() {
        while open.last().is_some_and(|&o| levels[o] >= l) {
            ends[open.pop().expect("not empty")] = k;
        }
        open.push(k);
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    const T: &str = "# A\n\nintro\n\n## B\n\n- one\n  more\n  - two\n    - three\n- four\n\n  para in four\n\nafter\n\n```rust\nfn a()\nfn b()\n```\n\n## C\n\nTitle\n=====\n\nx\n";

    fn line(p: &Parsed, t: &str, s: &str) -> usize {
        let at = t[..t.find(s).unwrap()].encode_utf16().count();
        p.line_at(at)
    }

    #[test]
    fn a_heading_hides_up_to_the_next_as_high() {
        let p = parse(T);
        let (a, b, c) = (line(&p, T, "# A"), line(&p, T, "## B"), line(&p, T, "## C"));
        // The underlined Title is as high as A, and the blank line before it stays.
        assert_eq!(reach(&p, a), Some(a + 1..line(&p, T, "Title") - 1));
        // B ends at C, and the blank line before C stays.
        assert_eq!(reach(&p, b), Some(b + 1..c - 1));
        // Under a setext heading the underline stays.
        let title = line(&p, T, "Title");
        assert_eq!(reach(&p, title), Some(title + 2..line(&p, T, "x") + 1));
    }

    #[test]
    fn an_item_hides_what_belongs_to_it() {
        let p = parse(T);
        let one = line(&p, T, "- one");
        assert_eq!(what(&p, one), Some(What::Item));
        assert_eq!(reach(&p, one), Some(one + 1..line(&p, T, "- four")));
        let two = line(&p, T, "- two");
        assert_eq!(reach(&p, two), Some(two + 1..two + 2));
        // The last item keeps its own paragraph, and stops at the words after the list.
        let four = line(&p, T, "- four");
        assert_eq!(reach(&p, four), Some(four + 1..line(&p, T, "para in four") + 1));
        let three = line(&p, T, "- three");
        assert_eq!(reach(&p, three), None);
    }

    #[test]
    fn code_keeps_its_first_line() {
        let p = parse(T);
        let first = line(&p, T, "fn a()");
        assert_eq!(what(&p, first), Some(What::Code));
        assert_eq!(reach(&p, first), Some(first + 1..first + 2));
        assert_eq!(what(&p, first + 1), None);
        assert_eq!(holder(&p, first + 1), Some(first));
        assert_eq!(holder(&p, first - 1), Some(first));
        // One line of code has nothing to hide.
        let one = parse("```\nonly\n```\n");
        assert_eq!(reach(&one, 1), None);
    }

    #[test]
    fn the_holder_is_the_closest() {
        let p = parse(T);
        let (b, two) = (line(&p, T, "## B"), line(&p, T, "- two"));
        assert_eq!(holder(&p, line(&p, T, "- three")), Some(two));
        assert_eq!(holder(&p, line(&p, T, "after")), Some(b));
        assert_eq!(holder(&p, 0), Some(0));
    }

    #[test]
    fn hidden_lines_join() {
        let p = parse(T);
        let (a, b) = (line(&p, T, "# A"), line(&p, T, "## B"));
        assert_eq!(hidden(&p, &[b, a]), vec![reach(&p, a).unwrap()]);
        let mut v = vec![5..7, 1..3, 2..4, 7..9];
        join(&mut v);
        assert_eq!(v, vec![1..4, 5..9]);
    }

    #[test]
    fn places_follow_changes() {
        let mut v = vec![0, 10, 20, 30];
        // 20 was in what was cut, and goes with it.
        assert!(shift(&mut v, 12, 10, 2));
        assert_eq!(v, vec![0, 10, 22]);
        assert!(!shift(&mut v, 0, 0, 5));
        assert_eq!(v, vec![5, 15, 27]);
        // Typing at the place itself moves it on with its line.
        assert!(!shift(&mut v, 15, 0, 1));
        assert_eq!(v, vec![5, 16, 28]);
    }

    #[test]
    fn cutting_a_closed_section_leaves_the_next_heading_open() {
        // "## B\nb1\nb2\n## C\n": B at 0, C at 11. Cut of 0..11 with B closed.
        let mut v = vec![0];
        assert!(shift(&mut v, 0, 11, 0));
        assert!(v.is_empty());
    }

    #[test]
    fn edits_that_reach_hidden_text() {
        // "## B\nb1\nb2\n## C": B closed; its line break at 4, hidden up to 11.
        let (head, span) = (0, 4..11);
        // Typing at the end of the closed line, or after the hidden lines.
        assert!(!edit_reaches(head, span.clone(), 4..4));
        assert!(!edit_reaches(head, span.clone(), 11..11));
        assert!(!edit_reaches(head, span.clone(), 2..3));
        // Forward delete at the end of the heading, a backspace after the fold,
        // typing in a hidden line, a selection from outside into it.
        assert!(edit_reaches(head, span.clone(), 4..5));
        assert!(edit_reaches(head, span.clone(), 10..11));
        assert!(edit_reaches(head, span.clone(), 6..6));
        assert!(edit_reaches(head, span.clone(), 2..6));
        assert!(edit_reaches(head, span.clone(), 7..13));
        // The whole closed section, from the start of its heading.
        assert!(!edit_reaches(head, span.clone(), 0..11));
        assert!(!edit_reaches(head, span, 0..14));
    }

    #[test]
    fn sections_end_at_the_next_heading_as_high() {
        // # a, ## b, ### c, ## d, # e
        assert_eq!(section_ends(&[1, 2, 3, 2, 1]), vec![4, 3, 3, 4, 5]);
        assert_eq!(section_ends(&[]), Vec::<usize>::new());
    }

    #[test]
    fn a_callout_that_folds_hides_the_lines_under_its_title() {
        let t = "> [!NOTE]-\n> one\n>\n> two\n\n> [!TIP]\n> plain\n\n> [!TIP]+\n> a\n\n> [!NOTE]-\n> b\n";
        let p = parse(t);
        assert_eq!((what(&p, 0), reach(&p, 0)), (Some(What::Callout), Some(1..4)));
        // One that does not fold is a quote, and closes nothing.
        assert_eq!(what(&p, 5), None);
        assert_eq!((what(&p, 8), reach(&p, 8)), (Some(What::Callout), Some(9..10)));
        assert_eq!(holder(&p, 3), Some(0));
    }
}
