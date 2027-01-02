//! Three-way merge by line. It either keeps every change from both sides or
//! says there is a conflict; it never guesses.

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::ops::Range;
use std::time::{Duration, Instant};

pub(crate) struct Hunk {
    pub(crate) base: Range<usize>,
    pub(crate) new: Range<usize>,
}

pub(crate) fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// What lies between the equal parts. Only the equal parts of the diff are used,
/// and they are checked first: the crate's insert positions can be off.
pub(crate) fn hunks(a: &[&str], b: &[&str]) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut gap = |i: usize, x: usize, j: usize, y: usize| {
        if i < x || j < y {
            out.push(Hunk { base: i..x, new: j..y });
        }
    };
    // Two long files with little in common could take minutes. Past this, larger
    // parts count as changed, which can only mean more questions.
    let enough = Instant::now() + Duration::from_millis(300);
    for op in capture_diff_slices_deadline(Algorithm::Myers, a, b, Some(enough)) {
        let (tag, x, y) = op.as_tag_tuple();
        if tag != DiffTag::Equal || x.start < i || y.start < j || a.get(x.clone()) != b.get(y.clone()) {
            continue;
        }
        gap(i, x.start, j, y.start);
        (i, j) = (x.end, y.end);
    }
    gap(i, a.len(), j, b.len());
    out
}

/// `None` when both sides changed the same place in different ways.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let (b, o, t) = (lines(base), lines(ours), lines(theirs));
    let (ho, ht) = (hunks(&b, &o), hunks(&b, &t));
    let mut out = String::with_capacity(ours.len().max(theirs.len()));
    let (mut i, mut j, mut at) = (0, 0, 0);
    while i < ho.len() || j < ht.len() {
        let (x, y) = (ho.get(i), ht.get(j));
        if let (Some(x), Some(y)) = (x, y) {
            let same_start = x.base.start == y.base.start;
            let overlap = x.base.start < y.base.end && y.base.start < x.base.end;
            if same_start || overlap {
                if x.base != y.base || o[x.new.clone()] != t[y.new.clone()] {
                    return None;
                }
                j += 1;
            }
        }
        let ours_next = match (x, y) {
            (Some(x), Some(y)) => x.base.start <= y.base.start,
            (x, _) => x.is_some(),
        };
        let (h, from) = if ours_next {
            i += 1;
            (&ho[i - 1], &o)
        } else {
            j += 1;
            (&ht[j - 1], &t)
        };
        out.extend(b[at..h.base.start].iter().copied());
        out.extend(from[h.new.clone()].iter().copied());
        at = h.base.end;
    }
    out.extend(b[at..].iter().copied());
    Some(out)
}

/// The parts of `old` to replace to get `new`, in UTF-16 units and from the
/// end back, so that earlier offsets stay right while they are applied.
pub fn edits(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let (a, b) = (lines(old), lines(new));
    let mut starts = Vec::with_capacity(a.len() + 1);
    let mut at = 0;
    for l in &a {
        starts.push(at);
        at += l.encode_utf16().count();
    }
    starts.push(at);
    let mut v: Vec<_> = hunks(&a, &b).into_iter().map(|h| (starts[h.base.start]..starts[h.base.end], b[h.new].concat())).collect();
    v.reverse();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_files_with_nothing_in_common_do_not_hang() {
        let a: String = (0..60_000).map(|i| format!("line {i}\n")).collect();
        let b: String = (0..60_000).rev().map(|i| format!("line {i}\n")).collect();
        let t = std::time::Instant::now();
        assert_eq!(merge(&a, &a, &b).as_deref(), Some(&*b));
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn simple_cases() {
        let b = "a\nb\nc\n";
        assert_eq!(merge(b, b, "a\nb\n").as_deref(), Some("a\nb\n"));
        assert_eq!(merge(b, "A\nb\nc\n", "a\nb\nC\n").as_deref(), Some("A\nb\nC\n"));
        assert_eq!(merge(b, "A\nb\nc\n", "a\nB\nc\n").as_deref(), Some("A\nB\nc\n"));
        assert_eq!(merge(b, "X\nb\nc\n", "X\nb\nc\n").as_deref(), Some("X\nb\nc\n"));
        assert_eq!(merge(b, "X\nb\nc\n", "Y\nb\nc\n"), None);
        assert_eq!(merge(b, "a\nc\n", "a\nB\nc\n"), None);
        assert_eq!(merge("a", "a\nb", "a\nc"), None);
        assert_eq!(merge("", "x", ""), Some("x".into()));
    }

    fn rng(mut seed: u64) -> impl FnMut(usize) -> usize {
        move |n| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        }
    }

    /// Each side makes several uniquely named edits. A clean merge holds all of
    /// them, and exactly the base lines that neither side removed.
    #[test]
    fn loses_and_invents_nothing() {
        let mut rnd = rng(99);
        let (mut clean, mut conflicts) = (0, 0);
        for round in 0..40_000 {
            let nl = if round % 2 == 0 { "\n" } else { "\r\n" };
            let base: Vec<String> = (0..1 + rnd(14)).map(|_| format!("- {}", rnd(3))).collect();
            let mut change = |who: &str| {
                let mut v = base.clone();
                for k in 0..1 + rnd(3) {
                    let at = rnd(v.len().max(1)).min(v.len());
                    match rnd(3) {
                        0 => v.insert(at, format!("{who}{k}")),
                        1 if at < v.len() => v[at] = format!("{who}{k}"),
                        _ if at < v.len() => drop(v.remove(at)),
                        _ => {}
                    }
                }
                v
            };
            let (a, b) = (change("ours"), change("theirs"));
            let end = if round % 3 == 0 { "" } else { nl };
            let join = |v: &[String]| if v.is_empty() { String::new() } else { v.join(nl) + end };
            let (sb, sa, st) = (join(&base), join(&a), join(&b));
            assert_eq!(merge(&sb, &sa, &sb).as_deref(), Some(&*sa));
            assert_eq!(merge(&sb, &sb, &st).as_deref(), Some(&*st));
            let Some(m) = merge(&sb, &sa, &st) else {
                conflicts += 1;
                continue;
            };
            clean += 1;
            let count = |s: &str, w: &str| s.lines().filter(|l| *l == w).count() as i64;
            let words = ["- 0", "- 1", "- 2", "ours0", "ours1", "ours2", "theirs0", "theirs1", "theirs2"];
            if sa != st {
                for w in words {
                    let sum = count(&sa, w) + count(&st, w) - count(&sb, w);
                    let got = count(&m, w);
                    // Both sides removing one of several equal lines may be read as
                    // the same removal, which keeps a line more. Never a line less.
                    let exact = !w.starts_with('-');
                    assert!(got == sum || (!exact && got > sum), "{w}: {sb:?} {sa:?} {st:?} -> {m:?}");
                }
            }
        }
        assert!(clean > 5000 && conflicts > 5000, "{clean} {conflicts}");
    }

    #[test]
    fn edits_rebuild_the_new_text() {
        let mut rnd = rng(5);
        for _ in 0..5000 {
            let mut make = || (0..rnd(9)).map(|_| ["a\n", "é👍\r\n", "b\n", "", "c"][rnd(5)]).collect::<String>();
            let (a, b) = (make(), make());
            let mut u: Vec<u16> = a.encode_utf16().collect();
            for (r, s) in edits(&a, &b) {
                u.splice(r, s.encode_utf16());
            }
            assert_eq!(String::from_utf16_lossy(&u), b, "{a:?} {:?}", edits(&a, &b));
        }
    }
}
