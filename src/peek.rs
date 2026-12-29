//! What is shown beside the text without being part of it: the words of a
//! footnote, and a formula as it is being written. The Markdown is not changed.

use crate::markdown::{Object, What};
use std::ops::Range;
use std::rc::Rc;

/// The most lines of words a preview holds.
pub const LINES: usize = 6;

/// The name of the footnote a link such as `#fn-name` goes to.
pub fn note_name(link: &str) -> Option<&str> {
    link.strip_prefix("#fn-").filter(|n| !n.is_empty())
}

/// The words of footnote `name` in a Markdown text, on one line, or `None`
/// when it has no text. Lines that follow its first, up to a blank line, and
/// paragraphs indented under it are its text too.
pub fn note_words(src: &str, name: &str) -> Option<String> {
    let head = format!("[^{name}]:");
    let lines: Vec<&str> = src.lines().collect();
    let first = lines.iter().position(|l| {
        let t = l.trim_start_matches(' ');
        l.len() - t.len() < 4 && t.starts_with(&head)
    })?;
    let mut out: Vec<&str> = vec![lines[first].trim_start().get(head.len()..).unwrap_or_default().trim()];
    let mut blank = false;
    for l in &lines[first + 1..] {
        let indented = l.starts_with("    ") || l.starts_with('\t');
        if l.trim().is_empty() {
            blank = true;
            continue;
        }
        let new_note = l.trim_start().starts_with("[^") && l.contains("]:") && !indented;
        if new_note || (blank && !indented) {
            break;
        }
        blank = false;
        out.push(l.trim());
    }
    let words = out.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

/// The formula that the cursor at `rel` is in or just after, among the
/// drawings of a line: its source and whether it stands on its own.
pub fn maths_at(objects: &[Object], rel: usize) -> Option<(Rc<str>, bool, Range<usize>)> {
    objects.iter().find_map(|o| match &o.what {
        What::Math(t, display) if o.range.start <= rel && rel <= o.range.end => Some((t.clone(), *display, o.range.clone())),
        _ => None,
    })
}

/// What a formula with a mistake says, from what the layout found wrong.
pub fn mistake(e: &str) -> String {
    let e = e.trim().trim_end_matches('.');
    if e.is_empty() { "This formula has a mistake.".into() } else { format!("This formula has a mistake: {e}.") }
}

/// The top of a preview `h` high beside the line from `top` to `bottom`, with
/// y down and `seen` the part of the view in sight. It goes above the line
/// when it fits there, else below, and never over the line.
pub fn place(top: f64, bottom: f64, h: f64, seen: (f64, f64), gap: f64) -> f64 {
    let above = top - gap - h;
    let below = bottom + gap;
    if above >= seen.0 || below + h > seen.1 && top - seen.0 > seen.1 - bottom { above } else { below }
}

/// Words broken into lines no wider than `width`, at most `LINES` of them;
/// a line that had to be cut ends in an ellipsis.
pub fn wrap(words: &str, width: f64, measure: impl Fn(&str) -> f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut cut = false;
    for w in words.split_whitespace() {
        let tried = if line.is_empty() { w.to_owned() } else { format!("{line} {w}") };
        if line.is_empty() || measure(&tried) <= width {
            line = tried;
            continue;
        }
        out.push(std::mem::take(&mut line));
        line = w.to_owned();
        if out.len() == LINES {
            cut = true;
            break;
        }
    }
    if !cut && !line.is_empty() {
        out.push(line);
    }
    if cut && let Some(last) = out.last_mut() {
        while !last.is_empty() && measure(&format!("{last}…")) > width {
            last.pop();
        }
        last.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_its_note() {
        assert_eq!(note_name("#fn-1"), Some("1"));
        assert_eq!(note_name("#fn-"), None);
        assert_eq!(note_name("#heading"), None);
    }

    #[test]
    fn a_note_is_its_lines_up_to_a_blank_one() {
        let src = "Text[^a] and[^b].\n\n[^a]: The first\nline goes on.\n\n[^b]: Second.\n    Indented.\n\n    More of it.\n\nNot the note.\n";
        assert_eq!(note_words(src, "a").as_deref(), Some("The first line goes on."));
        assert_eq!(note_words(src, "b").as_deref(), Some("Second. Indented. More of it."));
        assert_eq!(note_words(src, "c"), None);
        assert_eq!(note_words("[^e]:\n", "e"), None);
        assert_eq!(note_words("[^a]: One.\n[^b]: Two.\n", "a").as_deref(), Some("One."));
        // Indented as code it is not a note.
        assert_eq!(note_words("    [^a]: Code.\n", "a"), None);
    }

    #[test]
    fn the_cursor_finds_the_formula_it_is_in() {
        let m = |s: &str, d, r: Range<usize>| Object { range: r, what: What::Math(s.into(), d) };
        let objects = [m("x", false, 2..5), m("y", false, 8..11)];
        assert_eq!(maths_at(&objects, 3).map(|x| x.0), Some("x".into()));
        assert_eq!(maths_at(&objects, 5).map(|x| x.0), Some("x".into()));
        assert_eq!(maths_at(&objects, 6), None);
        assert_eq!(maths_at(&objects, 8).map(|x| x.0), Some("y".into()));
        assert_eq!(maths_at(&[Object { range: 0..3, what: What::Break }], 1), None);
    }

    #[test]
    fn a_mistake_is_said_in_a_sentence() {
        assert_eq!(mistake("Undefined control sequence \\foo."), "This formula has a mistake: Undefined control sequence \\foo.");
        assert_eq!(mistake(" "), "This formula has a mistake.");
    }

    #[test]
    fn a_preview_never_covers_its_line() {
        // Room above: it goes there.
        assert_eq!(place(100.0, 120.0, 40.0, (0.0, 500.0), 4.0), 56.0);
        // At the top of what is seen: below.
        assert_eq!(place(10.0, 30.0, 40.0, (0.0, 500.0), 4.0), 34.0);
        // No room either way: the side with more of it.
        assert_eq!(place(30.0, 50.0, 100.0, (0.0, 120.0), 4.0), 54.0);
        assert_eq!(place(70.0, 90.0, 100.0, (0.0, 120.0), 4.0), -34.0);
        for (top, h) in [(0.0, 10.0), (50.0, 300.0), (400.0, 20.0)] {
            let y = place(top, top + 20.0, h, (0.0, 450.0), 4.0);
            assert!(y + h <= top || y >= top + 20.0);
        }
    }

    #[test]
    fn words_wrap_and_are_cut_with_an_ellipsis() {
        let n = |s: &str| s.chars().count() as f64;
        assert_eq!(wrap("one two three", 7.0, n), ["one two", "three"]);
        assert_eq!(wrap("", 7.0, n), Vec::<String>::new());
        assert_eq!(wrap("unbreakable", 4.0, n), ["unbreakable"]);
        let many = wrap(&"ab ".repeat(40), 5.0, n);
        assert_eq!(many.len(), LINES);
        assert_eq!(many.last().map(String::as_str), Some("ab a…"));
    }
}
