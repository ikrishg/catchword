//! What was typed here, so that it can be taken back, as far as when the file
//! was opened. Kept apart from the Mac's own undo for one reason: when another
//! program changes the file, the steps move along with the text instead of
//! being lost.
//!
//! There is no limit on how many steps are kept. Only the newest step is kept
//! as a list of its own, while typing may still be added to it; the ones
//! before it are packed close together (see [`Stack`]), so a long day of
//! edits costs little more than the text it changed.

use std::mem::size_of;
use std::ops::Range;
use std::time::{Duration, Instant};

/// One change: at a place, in UTF-16 units, `old` became `new`.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub at: usize,
    pub old: Vec<u16>,
    pub new: Vec<u16>,
}

/// What one command changed, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub name: String,
    pub edits: Vec<Edit>,
    /// The selection before the first change.
    pub sel: Range<usize>,
}

/// The newest step, while typing may still join it.
#[derive(Debug)]
struct Top {
    step: Step,
    when: Instant,
    /// An input method was at work.
    composing: bool,
}

#[derive(Default, Debug)]
pub struct Log {
    /// Every step done before the newest, oldest first.
    done: Stack,
    top: Option<Top>,
    undone: Stack,
    /// Changes now belong to the last step: the same command made them.
    open: bool,
}

/// How long a pause may be inside one step of typing.
const PAUSE: Duration = Duration::from_secs(4);

impl Log {
    pub fn record(&mut self, e: Edit, sel: Range<usize>, composing: bool, now: Instant) {
        self.undone.clear();
        if let Some(t) = &mut self.top {
            let quick = now.saturating_duration_since(t.when) < PAUSE;
            if self.open {
                t.step.edits.push(e);
                t.when = now;
                return;
            }
            if let ([last], true) = (&mut t.step.edits[..], quick && t.step.name.is_empty())
                && join(last, &e, composing || t.composing)
            {
                t.when = now;
                t.composing = composing;
                self.open = true;
                return;
            }
        }
        self.settle();
        self.top = Some(Top { step: Step { name: String::new(), edits: vec![e], sel }, when: now, composing });
        self.open = true;
    }

    /// The newest step will not grow again: it is packed with the others.
    fn settle(&mut self) {
        if let Some(t) = self.top.take() {
            self.done.push(t.step);
        }
    }

    /// The command that made the last changes is over.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// A command of its own comes next: typing before it is not joined by it.
    pub fn split(&mut self) {
        self.open = false;
        self.settle();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn name(&mut self, name: &str) {
        if let (true, Some(t)) = (self.open, &mut self.top) {
            t.step.name = name.to_owned();
        }
    }

    pub fn clear(&mut self) {
        *self = Log::default();
    }

    /// The name of the step that undo or redo would do next.
    pub fn next(&self, redo: bool) -> Option<&str> {
        if redo { self.undone.last_name() } else { self.top.as_ref().map(|t| &*t.step.name).or_else(|| self.done.last_name()) }
    }

    /// How many steps undo can take back.
    pub fn len(&self) -> usize {
        self.done.len() + usize::from(self.top.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// About how many bytes the steps take, done and undone.
    pub fn bytes(&self) -> usize {
        let top =
            self.top.as_ref().map_or(0, |t| size_of::<Top>() + t.step.name.capacity() + t.step.edits.iter().map(|e| size_of::<Edit>() + 2 * (e.old.capacity() + e.new.capacity())).sum::<usize>());
        self.done.bytes() + self.undone.bytes() + top
    }

    /// Takes a step back, or forward again: what to replace, in order, with
    /// what, and the selection that goes with it.
    pub fn go(&mut self, redo: bool) -> Option<(Vec<(Range<usize>, Vec<u16>)>, Range<usize>)> {
        self.open = false;
        self.settle();
        let (from, to) = if redo { (&mut self.undone, &mut self.done) } else { (&mut self.done, &mut self.undone) };
        let s = from.pop()?;
        let edits: Vec<_> =
            if redo { s.edits.iter().map(|e| (e.at..e.at + e.old.len(), e.new.clone())).collect() } else { s.edits.iter().rev().map(|e| (e.at..e.at + e.new.len(), e.old.clone())).collect() };
        let sel = match s.edits.last() {
            Some(e) if redo => e.at + e.new.len()..e.at + e.new.len(),
            _ => s.sel.clone(),
        };
        // Typing after this is a step of its own: it is not the newest step.
        to.push(s);
        Some((edits, sel))
    }

    /// The text was changed by someone else: each part replaced, in order, and
    /// the length of what is there now. Steps that change other places stay.
    pub fn outside(&mut self, changes: &[(Range<usize>, usize)]) {
        self.open = false;
        self.settle();
        self.done.rebase(changes, false);
        self.undone.rebase(changes, true);
    }
}

/// Steps packed close together: the words of every change in one buffer,
/// every change's place and lengths in one list, and one short head a step.
/// A step of one typed word costs about 70 bytes and its words.
#[derive(Default, Debug)]
struct Stack {
    /// Each change's old words, then its new ones, in order.
    text: Vec<u16>,
    edits: Vec<Packed>,
    steps: Vec<Head>,
    /// Each name once; most steps have the empty one.
    names: Vec<Box<str>>,
}

#[derive(Clone, Copy, Debug)]
struct Packed {
    at: usize,
    old: usize,
    new: usize,
}

#[derive(Clone, Debug)]
struct Head {
    sel: Range<usize>,
    /// Where this step's changes and words end.
    edits: usize,
    text: usize,
    name: usize,
}

impl Stack {
    fn len(&self) -> usize {
        self.steps.len()
    }

    fn clear(&mut self) {
        // Let the room go too: it may have held every step of the file.
        *self = Stack::default();
    }

    /// Where step `i`'s changes and words start.
    fn starts(&self, i: usize) -> (usize, usize) {
        i.checked_sub(1).map_or((0, 0), |p| (self.steps[p].edits, self.steps[p].text))
    }

    fn push(&mut self, s: Step) {
        let name = match self.names.iter().position(|n| **n == *s.name) {
            Some(i) => i,
            None => {
                self.names.push(s.name.into());
                self.names.len() - 1
            }
        };
        for e in s.edits {
            self.text.extend_from_slice(&e.old);
            self.text.extend_from_slice(&e.new);
            self.edits.push(Packed { at: e.at, old: e.old.len(), new: e.new.len() });
        }
        self.steps.push(Head { sel: s.sel, edits: self.edits.len(), text: self.text.len(), name });
    }

    fn pop(&mut self) -> Option<Step> {
        let h = self.steps.pop()?;
        let (e0, t0) = self.starts(self.steps.len());
        let mut at = t0;
        let mut edits = Vec::with_capacity(h.edits - e0);
        for p in self.edits.drain(e0..) {
            let old = self.text[at..at + p.old].to_vec();
            let new = self.text[at + p.old..at + p.old + p.new].to_vec();
            at += p.old + p.new;
            edits.push(Edit { at: p.at, old, new });
        }
        self.text.truncate(t0);
        Some(Step { name: self.names[h.name].to_string(), edits, sel: h.sel })
    }

    fn last_name(&self) -> Option<&str> {
        self.steps.last().map(|h| &*self.names[h.name])
    }

    fn bytes(&self) -> usize {
        2 * self.text.capacity() + size_of::<Packed>() * self.edits.capacity() + size_of::<Head>() * self.steps.capacity() + self.names.iter().map(|n| size_of::<Box<str>>() + n.len()).sum::<usize>()
    }

    /// Moves every step over changes made by someone else, newest first. The
    /// first one that meets them goes, and every step before it.
    fn rebase(&mut self, changes: &[(Range<usize>, usize)], forward: bool) {
        let mut theirs = changes.to_vec();
        let mut keep = 0;
        'steps: for i in (0..self.steps.len()).rev() {
            let (e0, _) = self.starts(i);
            let e1 = self.steps[i].edits;
            for k in 0..e1 - e0 {
                let e = &mut self.edits[if forward { e0 + k } else { e1 - 1 - k }];
                // What this step would replace, and by how much.
                let (del, ins) = if forward { (e.old, e.new) } else { (e.new, e.old) };
                for (r, len) in &mut theirs {
                    if r.end <= e.at {
                        e.at = e.at - r.len() + *len;
                    } else if r.start >= e.at + del {
                        *r = r.start - del + ins..r.end - del + ins;
                    } else {
                        // Both changed the same words. This step and those
                        // before it no longer fit.
                        break 'steps;
                    }
                }
            }
            let s = &mut self.steps[i].sel;
            for (r, len) in &theirs {
                *s = moved(s.start, r, *len)..moved(s.end, r, *len);
            }
            keep += 1;
        }
        let gone = self.steps.len() - keep;
        if gone > 0 {
            let (e0, t0) = self.starts(gone);
            self.steps.drain(..gone);
            self.edits.drain(..e0);
            self.text.drain(..t0);
            for h in &mut self.steps {
                h.edits -= e0;
                h.text -= t0;
            }
        }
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
        assert_eq!(l.len(), 2);
        assert_eq!(l.next(false), Some("Replace All"));
        l.go(false);
        assert_eq!(l.next(false), Some(""));
        assert_eq!(l.next(true), Some("Replace All"));
    }

    #[test]
    fn a_packed_step_comes_back_as_it_went_in() {
        let mut s = Stack::default();
        let steps = [
            Step { name: "Replace All".into(), edits: vec![put(9, "foo", "barbaz"), put(0, "", "x"), put(4, "yy", "")], sel: 2..5 },
            Step { name: String::new(), edits: vec![put(1, "", "")], sel: 1..1 },
            Step { name: "Replace All".into(), edits: vec![put(3, "नि", "q")], sel: 0..0 },
        ];
        for st in steps.clone() {
            s.push(st);
        }
        assert_eq!(s.names.len(), 2);
        for want in steps.iter().rev() {
            assert_eq!(s.pop().as_ref(), Some(want));
        }
        assert_eq!(s.pop(), None);
        assert!(s.text.is_empty() && s.edits.is_empty());
    }

    #[test]
    fn undo_goes_back_to_the_start_of_100_000_steps_in_little_room() {
        let (mut l, now) = at_once();
        let mut t: Vec<u16> = Vec::new();
        // A Replace All of 10,000 changes, far back.
        for n in 0..10_000 {
            let e = change(&mut t, n..n, "a");
            l.record(e, n..n, false, now);
        }
        l.name("Replace All");
        l.split();
        for n in 10_000..110_000 {
            let e = change(&mut t, n..n, "b");
            l.record(e, n..n, false, now);
            l.split();
        }
        assert_eq!(l.len(), 100_001);
        // About 70 bytes a step, and room for it to grow.
        assert!(l.bytes() < 150 * 100_001, "{} bytes", l.bytes());
        let mut n = 0;
        while go(&mut l, &mut t, false) {
            n += 1;
            if n == 100_000 {
                assert_eq!(l.next(false), Some("Replace All"));
            }
        }
        assert_eq!((n, t.len()), (100_001, 0));
        while go(&mut l, &mut t, true) {}
        assert_eq!(t.len(), 110_000);
        assert_eq!(l.next(false), Some(""));
    }

    #[test]
    fn a_command_after_composing_is_a_step_of_its_own() {
        let (mut l, now) = at_once();
        l.record(put(3, "", "k"), 3..3, true, now);
        l.split();
        l.record(put(0, "foo", ""), 0..3, true, now);
        assert_eq!(l.len(), 2);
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
