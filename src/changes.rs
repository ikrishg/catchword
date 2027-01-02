//! What differs between the page and an earlier copy of it, word by word.
//! Only reads two texts; nothing here can change either.

use crate::merge::{hunks, lines};
use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::ops::Range;
use std::time::{Duration, Instant};

/// One place where the page differs from the earlier copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The words now on the page, in UTF-16 units. Empty when words were only taken away.
    pub now: Range<usize>,
    /// What the earlier copy had there.
    pub was: String,
}

/// Words, the space between them, and every other letter by itself.
fn tokens(s: &str) -> Vec<&str> {
    let kind = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            1
        } else if c.is_whitespace() && c != '\n' {
            2
        } else {
            0
        }
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut last = None;
    for (i, c) in s.char_indices() {
        let k = kind(c);
        if last.is_some_and(|l| l != k || k == 0) {
            out.push(&s[start..i]);
            start = i;
        }
        last = Some(k);
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The old words as they are drawn where they were: on one line, and short.
/// A space before them stays, or they would run into the letter before.
pub fn shown(was: &str) -> String {
    let one = was.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = if one.chars().count() <= 40 { one } else { one.chars().take(39).collect::<String>() + "…" };
    if was.starts_with(char::is_whitespace) && !one.is_empty() { format!(" {one}") } else { one }
}

/// `shown`, and the thin space that parts it from the words after it. Its width
/// is the room made for it, and it is what is drawn.
pub fn ghost(was: &str) -> String {
    format!("{}\u{2009}", shown(was))
}

/// What Git printed, as text. Git hands over the bytes as committed, in whatever
/// encoding they were; only UTF-8 is compared, and anything else is said so.
pub fn committed_text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|_| "The committed file is not UTF-8 text, so it can’t be compared.".into())
}

/// The changes from `was` to `now`, in order. A change runs to the end of the
/// words it touches, so neighbours that differ by a space are one change.
pub fn between(was: &str, now: &str) -> Vec<Change> {
    if was == now {
        return Vec::new();
    }
    let (a, b) = (lines(was), lines(now));
    let mut at = Vec::with_capacity(b.len() + 1);
    let mut n = 0;
    for l in &b {
        at.push(n);
        n += units(l);
    }
    at.push(n);
    let mut out: Vec<Change> = Vec::new();
    // Words are compared only inside the lines that differ.
    let enough = Instant::now() + Duration::from_millis(400);
    for h in hunks(&a, &b) {
        let (old, new) = (a[h.base.clone()].concat(), b[h.new.clone()].concat());
        let (x, y) = (tokens(&old), tokens(&new));
        // Where each new word starts, from the start of the page.
        let mut from = vec![at[h.new.start]];
        for t in &y {
            from.push(from[from.len() - 1] + units(t));
        }
        let (mut i, mut j) = (0, 0);
        let mut gap = |i: usize, x2: usize, j: usize, y2: usize| {
            if i < x2 || j < y2 {
                out.push(Change { now: from[j]..from[y2], was: x[i..x2].concat() });
            }
        };
        // Only the equal parts of the diff are used, and checked first: the
        // crate's positions for the rest can be off.
        for op in capture_diff_slices_deadline(Algorithm::Myers, &x, &y, Some(enough)) {
            let (tag, r, s) = op.as_tag_tuple();
            if tag != DiffTag::Equal || r.start < i || s.start < j || x.get(r.clone()) != y.get(s.clone()) {
                continue;
            }
            gap(i, r.start, j, s.start);
            (i, j) = (r.end, s.end);
        }
        gap(i, x.len(), j, y.len());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Puts each change's old words back in place of the new ones.
    fn undo(was: &str, now: &str) -> String {
        let mut u: Vec<u16> = now.encode_utf16().collect();
        for c in between(was, now).into_iter().rev() {
            u.splice(c.now, c.was.encode_utf16());
        }
        String::from_utf16_lossy(&u)
    }

    #[test]
    fn a_word_changed() {
        let c = between("The quick fox\n", "The slow fox\n");
        assert_eq!(c, [Change { now: 4..8, was: "quick".into() }]);
    }

    #[test]
    fn words_added_and_taken_away() {
        assert_eq!(between("a b\n", "a b c\n"), [Change { now: 3..5, was: String::new() }]);
        assert_eq!(between("a b c\n", "a c\n"), [Change { now: 2..2, was: "b ".into() }]);
        assert_eq!(between("a\n", ""), [Change { now: 0..0, was: "a\n".into() }]);
        assert_eq!(between("", "a\n"), [Change { now: 0..2, was: String::new() }]);
        assert!(between("same\n", "same\n").is_empty());
    }

    #[test]
    fn old_words_are_drawn_on_one_line_and_keep_a_space_before_them() {
        assert_eq!(shown("quick\n fox"), "quick fox");
        assert_eq!(shown(" quiet"), " quiet");
        assert_eq!(shown("quiet "), "quiet");
        assert_eq!(shown("   "), "");
        assert_eq!(ghost(" quiet "), " quiet\u{2009}");
        let long = "word ".repeat(30);
        assert_eq!(shown(&long).chars().count(), 40);
        assert!(shown(&long).ends_with('…'));
    }

    #[test]
    fn git_output_that_is_not_utf8_is_refused_with_a_reason() {
        assert_eq!(committed_text("é\n".as_bytes().to_vec()).as_deref(), Ok("é\n"));
        // Latin-1 “é” and the start of a UTF-16 file are not UTF-8.
        for bytes in [vec![0x63, 0x61, 0x66, 0xE9], vec![0xFF, 0xFE, 0x61, 0x00]] {
            let why = committed_text(bytes).unwrap_err();
            assert!(why.contains("not UTF-8"), "{why}");
        }
    }

    #[test]
    fn a_letter_is_a_letter() {
        // Units are UTF-16, as the text view counts them.
        let c = between("é👍 old\n", "é👍 new\n");
        assert_eq!(c, [Change { now: 4..7, was: "old".into() }]);
    }

    #[test]
    fn taking_every_change_back_gives_the_earlier_copy() {
        let mut seed = 7u64;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let words = ["one", "two", " ", "\n", "é", "👍", ",", "**", "  ", "\r\n", "x_1"];
        for _ in 0..5000 {
            let mut make = || (0..rnd(14)).map(|_| words[rnd(words.len())]).collect::<String>();
            let (a, b) = (make(), make());
            assert_eq!(undo(&a, &b), a, "{a:?} {b:?}");
            let all = between(&a, &b);
            assert!(all.windows(2).all(|w| w[0].now.end <= w[1].now.start), "{a:?} {b:?} {all:?}");
        }
    }
}

#[cfg(test)]
mod big {
    use super::*;

    /// About 1 MB with a few hundred words changed, the usual case.
    #[test]
    fn a_large_file_with_few_changes_is_quick() {
        let base: String = (0..20_000).map(|i| format!("Line {i} has some ordinary words in it, and a few more.\n")).collect();
        assert!(base.len() > 1_000_000);
        let mut now = base.clone();
        for k in (0..20_000).step_by(100) {
            now = now.replacen(&format!("Line {k} has some"), &format!("Line {k} had other"), 1);
        }
        let t = Instant::now();
        let c = between(&base, &now);
        let took = t.elapsed();
        println!("{} changes in {took:?}", c.len());
        assert_eq!(c.len(), 400);
        assert!(took < Duration::from_millis(1500), "{took:?}");
    }

    /// About 1 MB of which every line differs: the worst case. It gives up its
    /// search for small changes after a moment and still returns changes that put
    /// the earlier copy back.
    #[test]
    fn a_large_file_that_is_all_different_still_stops_in_time() {
        let base: String = (0..20_000).map(|i| format!("Line {i} has some ordinary words in it, and a few more.\n")).collect();
        let now: String = (0..20_000).map(|i| format!("Paragraph {} says other things entirely about item {i}; nothing alike!\n", i * 7 % 20_011)).collect();
        assert!(base.len() > 1_000_000 && now.len() > 1_000_000);
        let t = Instant::now();
        let c = between(&base, &now);
        let took = t.elapsed();
        println!("all different: {} changes in {took:?}", c.len());
        assert!(took < Duration::from_millis(2500), "{took:?}");
        let mut u: Vec<u16> = now.encode_utf16().collect();
        for ch in c.into_iter().rev() {
            u.splice(ch.now, ch.was.encode_utf16());
        }
        assert_eq!(String::from_utf16_lossy(&u), base);
    }
}
