//! What was typed here, so that it can be taken back. Kept apart from the Mac's
//! own undo for one reason: when another program changes the file, the steps
//! move along with the text instead of being lost.

use std::ops::Range;
use std::time::{Duration, Instant};

/// One change: at a place, in UTF-16 units, `old` became `new`.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub at: usize,
    pub old: Vec<u16>,
    pub new: Vec<u16>,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub name: String,
    pub edits: Vec<Edit>,
    /// The selection before the first change.
    pub sel: Range<usize>,
    when: Instant,
    /// An input method was at work.
    composing: bool,
}

#[derive(Default, Debug)]
pub struct Log {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// Changes now belong to the last step: the same command made them.
    open: bool,
}

/// How long a pause may be inside one step of typing.
const PAUSE: Duration = Duration::from_secs(4);
const MOST: usize = 20_000;

impl Log {
    pub fn record(&mut self, e: Edit, sel: Range<usize>, composing: bool, now: Instant) {
        self.undone.clear();
        if let Some(s) = self.done.last_mut() {
            let quick = now.saturating_duration_since(s.when) < PAUSE;
            if self.open {
                s.edits.push(e);
                s.when = now;
                return;
            }
            if let ([last], true) = (&mut s.edits[..], quick && s.name.is_empty())
                && join(last, &e, composing || s.composing)
            {
                s.when = now;
                s.composing = composing;
                self.open = true;
                return;
            }
        }
        self.done.push(Step { name: String::new(), edits: vec![e], sel, when: now, composing });
        self.open = true;
        if self.done.len() > MOST {
            self.done.drain(..MOST / 10);
        }
    }

    /// The command that made the last changes is over.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// A command of its own comes next: typing before it is not joined by it.
    pub fn split(&mut self) {
        self.open = false;
        if let Some(s) = self.done.last_mut() {
            s.when = s.when.checked_sub(PAUSE).unwrap_or(s.when);
            s.composing = false;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn name(&mut self, name: &str) {
        if let (true, Some(s)) = (self.open, self.done.last_mut()) {
            s.name = name.to_owned();
        }
    }

    pub fn clear(&mut self) {
        *self = Log::default();
    }

    /// The name of the step that undo or redo would do next.
    pub fn next(&self, redo: bool) -> Option<&str> {
        if redo { &self.undone } else { &self.done }.last().map(|s| &*s.name)
    }

    /// Takes a step back, or forward again: what to replace, in order, with
    /// what, and the selection that goes with it.
    pub fn go(&mut self, redo: bool) -> Option<(Vec<(Range<usize>, Vec<u16>)>, Range<usize>)> {
        self.open = false;
        let (from, to) = if redo { (&mut self.undone, &mut self.done) } else { (&mut self.done, &mut self.undone) };
        let s = from.pop()?;
        let edits: Vec<_> =
            if redo { s.edits.iter().map(|e| (e.at..e.at + e.old.len(), e.new.clone())).collect() } else { s.edits.iter().rev().map(|e| (e.at..e.at + e.new.len(), e.old.clone())).collect() };
        let sel = match s.edits.last() {
            Some(e) if redo => e.at + e.new.len()..e.at + e.new.len(),
            _ => s.sel.clone(),
        };
        // Typing after this is a step of its own.
        to.push(Step { when: s.when.checked_sub(PAUSE).unwrap_or(s.when), ..s });
        Some((edits, sel))
    }

    /// The text was changed by someone else: each part replaced, in order, and
    /// the length of what is there now. Steps that change other places stay.
    pub fn outside(&mut self, changes: &[(Range<usize>, usize)]) {
        self.open = false;
        rebase(&mut self.done, changes, false);
        rebase(&mut self.undone, changes, true);
    }
}

/// Adds a change to one just before it, when both are one piece of typing.
fn join(a: &mut Edit, e: &Edit, composing: bool) -> bool {
    let end = a.at + a.new.len();
    let line = |v: &[u16]| v.iter().any(|c| *c == 10 || *c == 13);
    if composing && e.at >= a.at && e.at + e.old.len() <= end {
        // What is being composed is replaced as it grows.
        let k = e.at - a.at;
        a.new.splice(k..k + e.old.len(), e.new.iter().copied());
        return true;
    }
    if e.old.is_empty() && e.at == end && !a.new.is_empty() && !line(&a.new) && !line(&e.new) && e.new.len() < 9 {
        a.new.extend_from_slice(&e.new);
        return true;
    }
    if e.new.is_empty() && a.new.is_empty() && e.old.len() < 9 && !line(&e.old) && !line(&a.old) {
        if e.at + e.old.len() == a.at {
            a.old.splice(0..0, e.old.iter().copied());
            a.at = e.at;
            return true;
        }
        if e.at == a.at {
            a.old.extend_from_slice(&e.old);
            return true;
        }
    }
    false
}

fn rebase(steps: &mut Vec<Step>, changes: &[(Range<usize>, usize)], forward: bool) {
    let mut theirs = changes.to_vec();
    let mut keep = 0;
    'steps: for s in steps.iter_mut().rev() {
        let n = s.edits.len();
        for k in 0..n {
            let e = &mut s.edits[if forward { k } else { n - 1 - k }];
            // What this step would replace, and by how much.
            let (del, ins) = if forward { (e.old.len(), e.new.len()) } else { (e.new.len(), e.old.len()) };
            for (r, len) in &mut theirs {
                if r.end <= e.at {
                    e.at = e.at - r.len() + *len;
                } else if r.start >= e.at + del {
                    *r = r.start - del + ins..r.end - del + ins;
                } else {
                    // Both changed the same words. This step and those before
                    // it no longer fit.
                    break 'steps;
                }
            }
        }
        for (r, len) in &theirs {
            s.sel = moved(s.sel.start, r, *len)..moved(s.sel.end, r, *len);
        }
        keep += 1;
    }
    steps.drain(..steps.len() - keep);
}

/// Where a place in the text is once `r` is replaced by `len` units. One in
/// what was replaced goes no further than what took its place.
pub fn moved(at: usize, r: &Range<usize>, len: usize) -> usize {
    if at >= r.end { at - r.len() + len } else { at.min(r.start + len) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_once() -> (Log, Instant) {
        (Log::default(), Instant::now() + PAUSE)
    }

    fn put(at: usize, old: &str, new: &str) -> Edit {
        Edit { at, old: old.encode_utf16().collect(), new: new.encode_utf16().collect() }
    }

    #[test]
    fn a_command_after_a_delete_is_a_step_of_its_own() {
        let (mut l, now) = at_once();
        l.record(put(3, " ", ""), 3..3, false, now);
        l.split();
        l.record(put(0, "foo", ""), 0..3, false, now);
        l.name("Replace All");
        assert_eq!(l.done.len(), 2);
        assert_eq!(l.next(false), Some("Replace All"));
        assert_eq!(l.done[0].name, "");
    }

    #[test]
    fn a_command_after_composing_is_a_step_of_its_own() {
        let (mut l, now) = at_once();
        l.record(put(3, "", "k"), 3..3, true, now);
        l.split();
        l.record(put(0, "foo", ""), 0..3, true, now);
        assert_eq!(l.done.len(), 2);
    }

    #[test]
    fn a_place_in_a_change_stays_in_it() {
        // "abcdefg", with "bcde" replaced by "X".
        let r = 1..5;
        assert_eq!([0, 1, 2, 4, 5, 7].map(|at| moved(at, &r, 1)), [0, 1, 2, 2, 2, 4]);
        // Something put in moves what is at its place.
        assert_eq!([2, 3, 4].map(|at| moved(at, &(3..3), 2)), [2, 5, 6]);
    }

    fn rng(mut s: u64) -> impl FnMut(usize) -> usize {
        move |n| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n.max(1) as u64) as usize
        }
    }

    fn change(t: &mut Vec<u16>, r: Range<usize>, new: &str) -> Edit {
        let new: Vec<u16> = new.encode_utf16().collect();
        Edit { at: r.start, old: t.splice(r, new.iter().copied()).collect(), new }
    }

    fn go(l: &mut Log, t: &mut Vec<u16>, redo: bool) -> bool {
        let Some((edits, _)) = l.go(redo) else { return false };
        for (r, new) in edits {
            t.splice(r, new);
        }
        true
    }

    fn outside(l: &mut Log, t: &mut Vec<u16>, new: &str) {
        let old = String::from_utf16_lossy(t);
        let edits = crate::merge::edits(&old, new);
        l.outside(&edits.iter().map(|(r, s)| (r.clone(), s.encode_utf16().count())).collect::<Vec<_>>());
        *t = new.encode_utf16().collect();
    }

    #[test]
    fn typing_is_one_step_and_lines_are_not() {
        let (mut l, mut t, now) = (Log::default(), Vec::new(), Instant::now());
        for (n, c) in "ab c\nde".chars().enumerate() {
            let e = change(&mut t, n..n, &c.to_string());
            l.record(e, n..n, false, now);
            l.close();
        }
        let mut seen = Vec::new();
        while go(&mut l, &mut t, false) {
            seen.push(String::from_utf16_lossy(&t));
        }
        assert_eq!(seen, ["ab c\n", "ab c", ""]);
        while go(&mut l, &mut t, true) {}
        assert_eq!(String::from_utf16_lossy(&t), "ab c\nde");
        // Backspaces, and an input method that rewrites what it made.
        for n in (4..7).rev() {
            let e = change(&mut t, n..n + 1, "");
            l.record(e, n..n, false, now + PAUSE * 9);
            l.close();
        }
        for (r, s) in [(4..4, "k"), (4..5, "क"), (4..5, "क्ष")] {
            let e = change(&mut t, r, s);
            l.record(e, 4..4, true, now + PAUSE * 20);
            l.close();
        }
        assert_eq!(String::from_utf16_lossy(&t), "ab cक्ष");
        go(&mut l, &mut t, false);
        assert_eq!(String::from_utf16_lossy(&t), "ab c");
    }

    #[test]
    fn what_i_typed_can_be_undone_after_someone_else_wrote() {
        let mut rnd = rng(11);
        for _ in 0..3000 {
            let base: Vec<String> = (0..8).map(|i| format!("line {i} नि\n")).collect();
            let mut mine = base.clone();
            let (mut l, now) = (Log::default(), Instant::now());
            let mut t: Vec<u16> = base.concat().encode_utf16().collect();
            let theirs = rnd(8);
            for k in 0..6 {
                // Mine and theirs never meet: they also do not touch.
                let i = rnd(8);
                if i.abs_diff(theirs) < 2 {
                    continue;
                }
                let start: usize = mine[..i].iter().map(|s| s.encode_utf16().count()).sum();
                let e = change(&mut t, start..start + 2, "xyz");
                mine[i].replace_range(..2, "xyz");
                l.record(e, start..start, false, now + PAUSE * 2 * k);
                if rnd(3) > 0 {
                    l.close();
                }
            }
            let after = t.clone();
            let mut new = mine.clone();
            new[theirs] = ["", "one\ntwo\n", "z\n"][rnd(3)].to_owned();
            outside(&mut l, &mut t, &new.concat());
            let whole = t.clone();
            while go(&mut l, &mut t, false) {}
            let mut want = base.clone();
            want[theirs] = new[theirs].clone();
            assert_eq!(String::from_utf16_lossy(&t), want.concat(), "{after:?}");
            while go(&mut l, &mut t, true) {}
            assert_eq!(t, whole);
        }
    }

    #[test]
    fn steps_never_point_outside_the_text() {
        let mut rnd = rng(77);
        for _ in 0..4000 {
            let (mut l, now) = (Log::default(), Instant::now());
            let mut t: Vec<u16> = "a\nb\nc\n".encode_utf16().collect();
            for k in 0..30 {
                match rnd(6) {
                    0..=2 => {
                        let a = rnd(t.len() + 1);
                        let z = a + rnd((t.len() - a).min(4) + 1);
                        let e = change(&mut t, a..z, ["", "x", "\n", "yy\nz"][rnd(4)]);
                        l.record(e, a..z, rnd(4) == 0, now + Duration::from_millis(900 * k));
                        if rnd(3) > 0 {
                            l.close();
                        }
                    }
                    3 => {
                        go(&mut l, &mut t, false);
                    }
                    4 => {
                        go(&mut l, &mut t, true);
                    }
                    _ => {
                        let new: String = (0..rnd(6)).map(|_| ["a\n", "b\n", "q", "\n"][rnd(4)]).collect();
                        outside(&mut l, &mut t, &new);
                    }
                }
            }
            let end = t.clone();
            let mut n = 0;
            while go(&mut l, &mut t, false) {
                n += 1;
            }
            for _ in 0..n {
                go(&mut l, &mut t, true);
            }
            assert_eq!(t, end);
        }
    }
}
