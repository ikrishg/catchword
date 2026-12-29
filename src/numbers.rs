//! Numbered lists stay in order. After a change, each item of a list the
//! change touched takes the number after the item above it, counting from the
//! list's start. Offsets are UTF-16 units, as in `Parsed`.

use crate::markdown::{Kind, Marker, Parsed};
use crate::undo::moved;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub line: usize,
    /// The index of the first item of its list.
    pub list: usize,
    pub number: u64,
    /// Where its digits are in the text.
    pub digits: Range<usize>,
    /// From the start of its line to past the `.` or `)`.
    pub mark: Range<usize>,
}

/// The digits and the `.` or `)` after them, past any quote marks and spaces.
fn read(u: &[u16]) -> Option<(Range<usize>, u16)> {
    let a = u.iter().position(|c| !matches!(*c, 0x20 | 0x09 | 0x3e))?;
    let n = u[a..].iter().take_while(|c| (0x30..=0x39).contains(*c)).count();
    let d = *u.get(a + n)?;
    ((1..=9).contains(&n) && matches!(d, 0x2e | 0x29)).then_some((a..a + n, d))
}

/// Every numbered item, with the list it is in. Lists are told apart as
/// CommonMark does: a list ends at a line less deep than its items, and at an
/// item of another kind or with the other of `.` and `)`.
pub fn items(u: &[u16], p: &Parsed) -> Vec<Item> {
    // Lists open at this line: depth, quote, `.` or `)` (0 for any other
    // kind), and the index of the first item.
    let mut open: Vec<(u8, u8, u16, usize)> = Vec::new();
    let mut out = Vec::new();
    for (i, l) in p.lines.iter().enumerate() {
        if l.kind == Kind::Blank {
            continue;
        }
        open.retain(|o| o.0 <= l.depth && o.1 <= l.quote);
        let Some(m) = &l.marker else { continue };
        let at = p.starts[i];
        let found = match m {
            Marker::Number(_) | Marker::Task { .. } => u.get(at..at + l.len).and_then(read),
            _ => None,
        };
        let delim = found.as_ref().map_or(0, |f| f.1);
        let same = open.iter().position(|o| o.0 == l.depth);
        let list = match same.map(|s| open[s]) {
            Some((_, q, d, first)) if q == l.quote && d == delim && d != 0 => first,
            _ => {
                open.retain(|o| o.0 < l.depth);
                open.push((l.depth, l.quote, delim, out.len()));
                out.len()
            }
        };
        let Some((r, _)) = found else { continue };
        let number = String::from_utf16_lossy(&u[at + r.start..at + r.end]).parse().unwrap_or(0);
        out.push(Item { line: i, list, number, digits: at + r.start..at + r.end, mark: at..at + r.end + 1 });
    }
    out
}

/// The numbers the items of a list should have, given what is written and the
/// number it starts at. A list whose first two items have the same number was
/// written that way on purpose: every item has the start.
pub fn numbers(written: &[u64], start: u64) -> Vec<u64> {
    let same = written.len() > 1 && written[0] == written[1];
    (0..written.len() as u64).map(|k| if same { start } else { start.saturating_add(k) }).collect()
}

/// The part of `was` and `now` that really changed: the Mac may say more
/// than that, such as a whole line.
pub fn narrow(old: &[u16], new: &[u16], was: Range<usize>, now: Range<usize>) -> (Range<usize>, Range<usize>) {
    let (Some(a), Some(b)) = (old.get(was.clone()), new.get(now.clone())) else { return (was, now) };
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    (was.start + head..was.end - tail, now.start + head..now.end - tail)
}

/// Whether a line the change touched is code, or the edge of a code block.
fn in_code(p: &Parsed, r: &Range<usize>) -> bool {
    let lines = p.line_at(r.start)..p.line_at(r.end) + 1;
    p.lines.get(lines).is_some_and(|ls| ls.iter().any(|l| matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Html | Kind::Meta)))
}

/// Whether the words put in or taken out could open or close a code block.
fn fences(u: &[u16]) -> bool {
    u.iter().any(|c| matches!(*c, 0x60 | 0x7e))
}

/// The fixes as one change: from the first to the last, with what lies
/// between them as it is.
pub fn batch(u: &[u16], fixes: &[(Range<usize>, String)]) -> Option<(Range<usize>, String)> {
    let (first, last) = (fixes.first()?, fixes.last()?);
    let mut new = String::new();
    let mut at = first.0.start;
    for (r, n) in fixes {
        new.push_str(&String::from_utf16_lossy(&u[at..r.start]));
        new.push_str(n);
        at = r.end;
    }
    Some((first.0.start..last.0.end, new))
}

/// What puts the numbers in order after `was` in the old text became `now` in
/// the new one, earliest first. Only lists with an item on a line the change
/// touched, or on the line after, are put in order. A list keeps the start it
/// had, unless the change was to the first item's own number.
pub fn after(old: (&[u16], &Parsed), new: (&[u16], &Parsed), was: Range<usize>, now: Range<usize>) -> Vec<(Range<usize>, String)> {
    let (u, p) = new;
    if !p.lines.iter().any(|l| l.marker.is_some()) {
        return Vec::new();
    }
    let its = items(u, p);
    let (was, now) = narrow(old.0, u, was, now);
    if in_code(old.1, &was) || in_code(p, &now) || fences(&old.0[was.clone()]) || fences(&u[now.clone()]) {
        return Vec::new();
    }
    let lines = p.line_at(now.start)..p.line_at(now.end) + 2;
    let mut lists: Vec<usize> = its.iter().filter(|t| lines.contains(&t.line)).map(|t| t.list).collect();
    lists.sort_unstable();
    lists.dedup();
    if lists.is_empty() {
        return Vec::new();
    }
    let before = items(old.0, old.1);
    let mut out = Vec::new();
    for first in lists {
        let f = &its[first];
        let start = p.starts[f.line];
        let kept = before.iter().enumerate().find(|(k, o)| o.list == *k && moved(o.mark.start, &was, now.len()) == start).map(|(_, o)| o);
        let typed = |o: &Item| was.start >= o.mark.start && was.end <= o.mark.end && now.start >= f.mark.start && now.end <= f.mark.end;
        let start = match kept {
            Some(o) if !typed(o) => o.number,
            _ => f.number,
        };
        let list: Vec<&Item> = its.iter().filter(|t| t.list == first).collect();
        let written: Vec<u64> = list.iter().map(|t| t.number).collect();
        for (t, n) in list.iter().zip(numbers(&written, start)) {
            // Past nine digits it would no longer be a number: it is left as written.
            if t.number != n && n < 1_000_000_000 {
                out.push((t.digits.clone(), n.to_string()));
            }
        }
    }
    out.sort_by_key(|e| e.0.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse;

    /// Puts `new` in place of `cut` in `text`, then puts the numbers in order.
    fn change(text: &str, cut: Range<usize>, new: &str) -> String {
        let old: Vec<u16> = text.encode_utf16().collect();
        let mut s = text.to_owned();
        s.replace_range(cut.clone(), new);
        let u: Vec<u16> = s.encode_utf16().collect();
        let (op, np) = (parse(text), parse(&s));
        let now = cut.start..cut.start + new.len();
        let mut out = s.clone();
        for (r, n) in after((&old, &op), (&u, &np), cut, now).into_iter().rev() {
            out.replace_range(r, &n);
        }
        out
    }

    fn written(text: &str) -> Vec<(usize, u64)> {
        let u: Vec<u16> = text.encode_utf16().collect();
        items(&u, &parse(text)).iter().map(|t| (t.list, t.number)).collect()
    }

    #[test]
    fn a_list_counts_on_from_its_start() {
        assert_eq!(numbers(&[1, 2, 2, 7], 1), [1, 2, 3, 4]);
        assert_eq!(numbers(&[3, 3], 3), [3, 3]);
        assert_eq!(numbers(&[1, 1, 1, 2], 1), [1, 1, 1, 1]);
        assert_eq!(numbers(&[4, 9, 2], 4), [4, 5, 6]);
        assert_eq!(numbers(&[], 1), Vec::<u64>::new());
    }

    #[test]
    fn lists_are_told_apart() {
        assert_eq!(written("1. a\n2. b\n\npara\n\n1. c\n"), [(0, 1), (0, 2), (2, 1)]);
        assert_eq!(written("1. a\n   1. x\n   2. y\n2. b\n"), [(0, 1), (1, 1), (1, 2), (0, 2)]);
        assert_eq!(written("1. a\n2) b\n"), [(0, 1), (1, 2)]);
        assert_eq!(written("1. a\n- b\n3. c\n"), [(0, 1), (1, 3)]);
        assert_eq!(written("> 1. a\n> 2. b\n\n3. c\n"), [(0, 1), (0, 2), (2, 3)]);
        assert_eq!(written("1. a\n\n2. b\n"), [(0, 1), (0, 2)]);
        assert_eq!(written("1. [ ] a\n2. [x] b\n"), [(0, 1), (0, 2)]);
    }

    #[test]
    fn a_new_item_moves_the_ones_below_on() {
        // Return at the end of "2. b".
        assert_eq!(change("1. a\n2. b\n3. c\n", 9..9, "\n3. "), "1. a\n2. b\n3. \n4. c\n");
        // Return at the end of the first item of a nested list.
        assert_eq!(change("1. a\n   1. x\n   2. y\n2. b\n", 12..12, "\n   2. "), "1. a\n   1. x\n   2. \n   3. y\n2. b\n");
        // In a quote.
        assert_eq!(change("> 1. a\n> 2. b\n", 6..6, "\n> 2. "), "> 1. a\n> 2. \n> 3. b\n");
    }

    #[test]
    fn a_removed_item_moves_the_ones_below_back() {
        assert_eq!(change("1. a\n2. b\n3. c\n", 5..10, ""), "1. a\n2. c\n");
        assert_eq!(change("1. a\n2. b\n3. c\n", 4..9, ""), "1. a\n2. c\n");
        // The first item: the list keeps its start.
        assert_eq!(change("1. a\n2. b\n3. c\n", 0..5, ""), "1. b\n2. c\n");
        assert_eq!(change("4. a\n5. b\n6. c\n", 0..5, ""), "4. b\n5. c\n");
    }

    #[test]
    fn moved_items_keep_the_numbers_in_place() {
        assert_eq!(change("1. a\n2. b\n3. c\n", 0..9, "2. b\n1. a"), "1. b\n2. a\n3. c\n");
        assert_eq!(change("7. a\n8. b\n", 0..9, "8. b\n7. a"), "7. b\n8. a\n");
    }

    #[test]
    fn a_list_keeps_a_start_that_is_not_one() {
        assert_eq!(change("3. a\n4. b\n", 9..9, "\n5. "), "3. a\n4. b\n5. \n");
        // After a paragraph.
        assert_eq!(change("Steps:\n\n5. a\n6. b\n", 12..12, "\n6. "), "Steps:\n\n5. a\n6. \n7. b\n");
    }

    #[test]
    fn a_new_start_is_taken_when_it_is_typed() {
        assert_eq!(change("1. a\n2. b\n", 0..1, "3"), "3. a\n4. b\n");
        assert_eq!(change("12. a\n13. b\n", 0..1, ""), "2. a\n3. b\n");
    }

    #[test]
    fn what_changed_is_found_in_what_the_mac_says() {
        let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(narrow(&u("1. Z\n"), &u("3. Z\n"), 0..5, 0..5), (0..1, 0..1));
        assert_eq!(narrow(&u("1. a\n2. b\n3. c\n"), &u("1. a\n3. c\n"), 0..15, 0..10), (5..10, 5..5));
        assert_eq!(narrow(&u("1. a\n2. b\n"), &u("2. b\n"), 0..10, 0..5), (0..5, 0..0));
        assert_eq!(narrow(&u("ab"), &u("ab"), 0..2, 0..2), (2..2, 2..2));
    }

    #[test]
    fn a_new_start_is_taken_when_it_is_typed_over_a_whole_line() {
        let (a, b) = ("1. Z\n2. b\n", "3. Z\n2. b\n");
        let (ou, nu): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
        assert_eq!(after((&ou, &parse(a)), (&nu, &parse(b)), 0..5, 0..5), [(5..6, "4".to_owned())]);
    }

    #[test]
    fn code_is_never_numbered() {
        // One backtick taken from the opening fence.
        let text = "```\n1. x\n5. y\n```\n1. a\n2. b\n";
        assert_eq!(change(text, 2..3, ""), "``\n1. x\n5. y\n```\n1. a\n2. b\n");
        // A line inside a fence.
        assert_eq!(change("```\n1. x\n5. y\n```\n", 8..8, "z"), "```\n1. xz\n5. y\n```\n");
    }

    #[test]
    fn each_list_is_put_in_order_once() {
        assert_eq!(change("9. a\n   1. x\n5. b\n", 0..12, "9. A\n   1. X"), "9. A\n   1. X\n10. b\n");
    }

    #[test]
    fn a_number_never_grows_past_nine_digits() {
        assert_eq!(change("999999998. a\n1. b\n", 12..12, "\n999999999. "), "999999998. a\n999999999. \n1. b\n");
    }

    #[test]
    fn the_fixes_are_one_change() {
        let mut text = String::new();
        for k in 1..=10_000 {
            text.push_str(&format!("{k}. a\n"));
        }
        let old: Vec<u16> = text.encode_utf16().collect();
        let mut s = text.clone();
        s.insert_str(4, "\n2. ");
        let u: Vec<u16> = s.encode_utf16().collect();
        let t = std::time::Instant::now();
        let fixes = after((&old, &parse(&text)), (&u, &parse(&s)), 4..4, 4..9);
        assert_eq!(fixes.len(), 9_999);
        let (r, new) = batch(&u, &fixes).unwrap();
        assert!(t.elapsed().as_secs() < 2, "{:?}", t.elapsed());
        let mut out = u.clone();
        out.splice(r, new.encode_utf16());
        assert!(String::from_utf16(&out).unwrap().ends_with("\n10001. a\n"));
        assert_eq!(batch(&u, &[]), None);
    }

    #[test]
    fn a_list_of_the_same_number_stays_so() {
        assert_eq!(change("1. a\n1. b\n", 9..9, "\n2. "), "1. a\n1. b\n1. \n");
        assert_eq!(change("1. a\n1. b\n1. c\n", 5..10, ""), "1. a\n1. c\n");
    }

    #[test]
    fn lists_the_change_did_not_touch_are_left() {
        assert_eq!(change("1. a\n5. b\n\npara\n\n1. c\n", 21..21, "x"), "1. a\n5. b\n\npara\n\n1. cx\n");
        assert_eq!(change("1. a\n5. b\n\npara\n", 13..13, "x"), "1. a\n5. b\n\npaxra\n");
    }
}
