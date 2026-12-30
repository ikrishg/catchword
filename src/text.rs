//! The whole text of a file, in pieces. A change copies only the piece it is
//! in, and a copy of the whole costs next to nothing, so saving and reading
//! ahead can work on one while the person goes on typing.
//!
//! Offsets are bytes, UTF-16 units (as the Mac's text system counts) or lines.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

/// Most bytes in one piece.
const PIECE: usize = 64 << 10;

#[derive(Clone, Debug)]
struct Piece {
    src: Arc<Vec<u8>>,
    at: usize,
    len: usize,
    units: usize,
    /// How many `\n` it holds.
    lines: usize,
}

impl Piece {
    fn new(src: &Arc<Vec<u8>>, r: Range<usize>) -> Piece {
        let (units, lines) = count(&src[r.clone()]);
        Piece { src: src.clone(), at: r.start, len: r.len(), units, lines }
    }

    fn bytes(&self) -> &[u8] {
        &self.src[self.at..self.at + self.len]
    }

    fn part(&self, r: Range<usize>) -> Piece {
        if r == (0..self.len) { self.clone() } else { Piece::new(&self.src, self.at + r.start..self.at + r.end) }
    }

    fn plain(&self) -> bool {
        self.units == self.len
    }
}

/// UTF-16 units and line feeds.
fn count(b: &[u8]) -> (usize, usize) {
    let (mut units, mut lines) = (0usize, 0usize);
    // Small enough steps for the counts to fit in a byte, which is fast.
    for c in b.chunks(127) {
        let (mut u, mut l) = (0u8, 0u8);
        for x in c {
            // One for the first byte of a character, two for those of four bytes.
            u += u8::from((*x as i8) >= -64) + u8::from(*x >= 0xF0);
            l += u8::from(*x == b'\n');
        }
        units += usize::from(u);
        lines += usize::from(l);
    }
    (units, lines)
}

/// The start of the character that a place is in.
fn edge(b: &[u8], mut at: usize) -> usize {
    while at > 0 && at < b.len() && b[at] & 0xC0 == 0x80 {
        at -= 1;
    }
    at
}

#[derive(Clone, Debug)]
pub struct Text {
    pieces: Arc<Vec<Piece>>,
    len: usize,
    units: usize,
    lines: usize,
}

impl Default for Text {
    fn default() -> Text {
        Text::of(Vec::new())
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        Text::from_bytes(s.as_bytes().to_vec())
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        Text::from_bytes(s.into_bytes())
    }
}

impl From<&String> for Text {
    fn from(s: &String) -> Text {
        Text::from(s.as_str())
    }
}

impl From<&Text> for Text {
    fn from(t: &Text) -> Text {
        t.clone()
    }
}

impl PartialEq for Text {
    fn eq(&self, o: &Text) -> bool {
        self.len == o.len && self.same_start(o) == self.len
    }
}

impl PartialEq<[u8]> for Text {
    fn eq(&self, o: &[u8]) -> bool {
        let mut at = 0;
        self.len == o.len()
            && self.pieces().all(|p| {
                at += p.len();
                o[at - p.len()..at] == *p
            })
    }
}

impl Text {
    fn of(pieces: Vec<Piece>) -> Text {
        let (len, units, lines) = pieces.iter().fold((0, 0, 0), |s, p| (s.0 + p.len, s.1 + p.units, s.2 + p.lines));
        Text { pieces: Arc::new(pieces), len, units, lines }
    }

    /// Bytes that are not UTF-8 are kept, but only comparing makes sense then.
    pub fn from_bytes(b: Vec<u8>) -> Text {
        let n = b.len();
        Text::from_shared(Arc::new(b), 0..n)
    }

    /// A stretch of bytes that something else also holds. A copy of either is cheap.
    pub fn from_shared(src: Arc<Vec<u8>>, r: Range<usize>) -> Text {
        Text::of(cut(&src, r.start..r.end.min(src.len())))
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn units(&self) -> usize {
        self.units
    }

    /// How many line feeds there are.
    pub fn lines(&self) -> usize {
        self.lines
    }

    /// The bytes, piece by piece.
    pub fn pieces(&self) -> impl Iterator<Item = &[u8]> {
        self.pieces.iter().map(Piece::bytes)
    }

    /// The piece where `size` adds up to more than `at`, and what is before it.
    /// The end belongs to the last piece.
    fn find(&self, at: usize, size: impl Fn(&Piece) -> usize) -> Option<(usize, usize)> {
        let mut sum = 0;
        let last = self.pieces.len().checked_sub(1)?;
        for (i, p) in self.pieces.iter().enumerate() {
            let n = size(p);
            if sum + n > at || i == last {
                return Some((i, sum));
            }
            sum += n;
        }
        None
    }

    fn start(&self, piece: usize) -> usize {
        self.pieces[..piece].iter().map(|p| p.len).sum()
    }

    /// The byte at which the character with a UTF-16 unit starts.
    pub fn byte_of(&self, unit: usize) -> usize {
        let Some((i, before)) = self.find(unit, |p| p.units) else { return 0 };
        let p = &self.pieces[i];
        let want = unit - before;
        let rel = if p.plain() {
            want.min(p.len)
        } else {
            let (b, mut u, mut k) = (p.bytes(), 0, 0);
            while k < b.len() {
                let n = match b[k] {
                    0xF0.. => (2, 4),
                    0xE0.. => (1, 3),
                    0xC0.. => (1, 2),
                    _ => (1, 1),
                };
                if u + n.0 > want {
                    break;
                }
                (u, k) = (u + n.0, k + n.1);
            }
            k.min(b.len())
        };
        self.start(i) + rel
    }

    pub fn unit_of(&self, byte: usize) -> usize {
        let Some((i, before)) = self.find(byte, |p| p.len) else { return 0 };
        let p = &self.pieces[i];
        let rel = (byte - before).min(p.len);
        self.pieces[..i].iter().map(|p| p.units).sum::<usize>() + if p.plain() { rel } else { count(&p.bytes()[..rel]).0 }
    }

    /// Line feeds before a byte.
    pub fn line_of(&self, byte: usize) -> usize {
        let Some((i, before)) = self.find(byte, |p| p.len) else { return 0 };
        let p = &self.pieces[i];
        self.pieces[..i].iter().map(|p| p.lines).sum::<usize>() + count(&p.bytes()[..(byte - before).min(p.len)]).1
    }

    /// Where a line starts, or nothing if there are fewer.
    pub fn line_start(&self, line: usize) -> Option<usize> {
        if line == 0 {
            return Some(0);
        }
        if line > self.lines {
            return None;
        }
        // The line starts after the line feed with this number.
        let (i, before) = self.find(line - 1, |p| p.lines)?;
        let k = self.pieces[i].bytes().iter().enumerate().filter(|x| *x.1 == b'\n').nth(line - 1 - before)?.0;
        Some(self.start(i) + k + 1)
    }

    /// The bytes of a stretch, without a copy where it lies in one place.
    pub fn bytes(&self, r: Range<usize>) -> Cow<'_, [u8]> {
        let r = r.start.min(self.len)..r.end.min(self.len);
        if r.is_empty() {
            return Cow::Borrowed(&[]);
        }
        let near = self.near(r.start);
        if near.len() >= r.len() {
            return Cow::Borrowed(&near[..r.len()]);
        }
        let mut out = Vec::with_capacity(r.len());
        while out.len() < r.len() {
            let n = self.near(r.start + out.len());
            out.extend_from_slice(&n[..n.len().min(r.len() - out.len())]);
        }
        Cow::Owned(out)
    }

    /// As much as lies in one place from a byte on. Empty only at the end.
    pub fn near(&self, at: usize) -> &[u8] {
        let Some((i, before)) = self.find(at, |p| p.len).filter(|_| at < self.len) else { return &[] };
        let p = &self.pieces[i];
        let mut end = p.at + p.len;
        for q in &self.pieces[i + 1..] {
            if !Arc::ptr_eq(&q.src, &p.src) || q.at != end {
                break;
            }
            end += q.len;
        }
        &p.src[p.at + at - before..end]
    }

    pub fn string(&self, r: Range<usize>) -> String {
        match self.bytes(r) {
            Cow::Borrowed(b) => String::from_utf8_lossy(b).into_owned(),
            Cow::Owned(v) => String::from_utf8(v).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        }
    }

    pub fn whole(&self) -> String {
        self.string(0..self.len)
    }

    /// The piece a unit is in, and which units those are.
    pub fn piece_at(&self, unit: usize) -> (Cow<'_, str>, Range<usize>) {
        let Some((i, from)) = self.find(unit, |p| p.units) else { return (Cow::Borrowed(""), 0..0) };
        let p = &self.pieces[i];
        (String::from_utf8_lossy(p.bytes()), from..from + p.units)
    }

    /// A stretch given in UTF-16 units, as those.
    pub fn slice(&self, r: Range<usize>) -> Vec<u16> {
        let r = r.start.min(self.units)..r.end.min(self.units);
        if r.is_empty() {
            return Vec::new();
        }
        // From the start of a pair, in case the stretch begins inside one.
        let a = self.byte_of(r.start);
        let skip = r.start - self.unit_of(a);
        let z = (self.byte_of(r.end) + 4).min(self.len);
        // Up to four bytes too many, which may end inside a character.
        self.string(a..z).encode_utf16().skip(skip).take(r.len()).collect()
    }

    /// A stretch as a text of its own. It shares the bytes.
    pub fn part(&self, r: Range<usize>) -> Text {
        let mut out = Vec::new();
        let mut at = 0;
        for p in self.pieces.iter() {
            let (a, z) = (r.start.max(at), r.end.min(at + p.len));
            if a < z {
                out.push(p.part(a - at..z - at));
            }
            at += p.len;
            if at >= r.end {
                break;
            }
        }
        Text::of(out)
    }

    /// This text with another one after it.
    pub fn with(&self, o: &Text) -> Text {
        Text::of(self.pieces.iter().chain(o.pieces.iter()).cloned().collect())
    }

    /// Puts something else in the place of a stretch.
    pub fn replace(&mut self, r: Range<usize>, new: &[u8]) {
        if r.is_empty() && new.is_empty() {
            return;
        }
        let (i, before) = self.find(r.start, |p| p.len).unwrap_or((0, 0));
        // The pieces the stretch touches: i up to and with j, which starts at `after`.
        let (mut j, mut after) = (i, before);
        while j + 1 < self.pieces.len() && after + self.pieces[j].len < r.end {
            after += self.pieces[j].len;
            j += 1;
        }
        let head = self.pieces.get(i).map(|p| p.part(0..r.start - before));
        let tail = self.pieces.get(j).map(|p| p.part((r.end - after).min(p.len)..p.len));
        let old = i..(j + 1).min(self.pieces.len());
        let size = |p: &Option<Piece>| p.as_ref().map_or(0, |p| p.len);
        let all = size(&head) + new.len() + size(&tail);
        let mut put = Vec::new();
        if all <= 2 * PIECE {
            // One new piece, so that typing does not leave crumbs.
            let mut v = Vec::with_capacity(all);
            for p in [&head, &tail].into_iter().enumerate() {
                if p.0 == 1 {
                    v.extend_from_slice(new);
                }
                v.extend_from_slice(p.1.as_ref().map_or(&[], |p| p.bytes()));
            }
            put = cut(&Arc::new(v), 0..all);
        } else {
            put.extend(head);
            put.extend(cut(&Arc::new(new.to_vec()), 0..new.len()));
            put.extend(tail);
        }
        put.retain(|p| p.len > 0);
        for p in &self.pieces[old.clone()] {
            (self.len, self.units, self.lines) = (self.len - p.len, self.units - p.units, self.lines - p.lines);
        }
        for p in &put {
            (self.len, self.units, self.lines) = (self.len + p.len, self.units + p.units, self.lines + p.lines);
        }
        Arc::make_mut(&mut self.pieces).splice(old, put);
    }

    /// How many bytes at the start are the same in both. What the two share is
    /// not read.
    pub fn same_start(&self, o: &Text) -> usize {
        let (mut a, mut b) = (self.pieces.iter(), o.pieces.iter());
        let (mut x, mut y): (Option<(&Piece, usize)>, Option<(&Piece, usize)>) = (None, None);
        let mut same = 0;
        loop {
            if x.is_none_or(|x| x.1 == x.0.len) {
                x = a.next().map(|p| (p, 0));
            }
            if y.is_none_or(|y| y.1 == y.0.len) {
                y = b.next().map(|p| (p, 0));
            }
            let (Some((p, i)), Some((q, j))) = (x, y) else { return same };
            let n = (p.len - i).min(q.len - j);
            if !(Arc::ptr_eq(&p.src, &q.src) && p.at + i == q.at + j) {
                let (s, t) = (&p.bytes()[i..i + n], &q.bytes()[j..j + n]);
                if s != t {
                    return same + s.iter().zip(t).take_while(|(s, t)| s == t).count();
                }
            }
            same += n;
            (x, y) = (Some((p, i + n)), Some((q, j + n)));
        }
    }

    /// The same from the end back.
    pub fn same_end(&self, o: &Text) -> usize {
        let (mut a, mut b) = (self.pieces.iter().rev(), o.pieces.iter().rev());
        let (mut x, mut y): (Option<(&Piece, usize)>, Option<(&Piece, usize)>) = (None, None);
        let mut same = 0;
        loop {
            if x.is_none_or(|x| x.1 == 0) {
                x = a.next().map(|p| (p, p.len));
            }
            if y.is_none_or(|y| y.1 == 0) {
                y = b.next().map(|p| (p, p.len));
            }
            let (Some((p, i)), Some((q, j))) = (x, y) else { return same };
            let n = i.min(j);
            if !(Arc::ptr_eq(&p.src, &q.src) && p.at + i == q.at + j) {
                let (s, t) = (&p.bytes()[i - n..i], &q.bytes()[j - n..j]);
                if s != t {
                    return same + s.iter().rev().zip(t.iter().rev()).take_while(|(s, t)| s == t).count();
                }
            }
            same += n;
            (x, y) = (Some((p, i - n)), Some((q, j - n)));
        }
    }
}

/// Pieces of a stretch of bytes, none too long and no character in two.
fn cut(src: &Arc<Vec<u8>>, r: Range<usize>) -> Vec<Piece> {
    let mut out = Vec::with_capacity(r.len() / PIECE + 1);
    let mut at = r.start;
    while at < r.end {
        let mut z = edge(&src[..r.end], (at + PIECE).min(r.end));
        if z <= at {
            z = (at + PIECE).min(r.end);
        }
        out.push(Piece::new(src, at..z));
        at = z;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(mut s: u64) -> impl FnMut(usize) -> usize {
        move |n| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n.max(1) as u64) as usize
        }
    }

    fn agrees(t: &Text, s: &str) {
        assert_eq!(t.whole(), s);
        assert_eq!((t.len(), t.units(), t.lines()), (s.len(), s.encode_utf16().count(), s.matches('\n').count()));
        assert!(*t == *s.as_bytes());
    }

    #[test]
    fn it_is_the_same_as_a_string_after_any_change() {
        let mut rnd = rng(3);
        let parts = ["a", "é", "👍", "\n", "\r\n", "नमस्ते", "", "a longer stretch of words\n"];
        for round in 0..30 {
            // Some rounds with pieces that are full.
            let big = if round % 3 == 0 { PIECE / 6 } else { 20 };
            let mut s: String = (0..big).map(|_| parts[rnd(parts.len())]).collect();
            let mut t = Text::from(&*s);
            agrees(&t, &s);
            for _ in 0..60 {
                let near = |s: &str, mut i: usize| {
                    i = i.min(s.len());
                    while !s.is_char_boundary(i) {
                        i -= 1;
                    }
                    i
                };
                let a = near(&s, rnd(s.len() + 1));
                let z = if rnd(3) > 0 { a + rnd(9) } else { a + rnd(s.len() - a + 1) };
                let z = near(&s, z).max(a);
                let new = if rnd(9) == 0 { parts[rnd(parts.len())].repeat(PIECE / 9) } else { parts[rnd(parts.len())].to_owned() };
                let (old, before) = (t.clone(), s.clone());
                t.replace(a..z, new.as_bytes());
                s.replace_range(a..z, &new);
                agrees(&t, &s);
                assert!(old == *before.as_bytes(), "a copy stays as it was");
                assert_eq!(old == t, before == s);
                assert_eq!(old.same_start(&t), before.bytes().zip(s.bytes()).take_while(|(a, b)| a == b).count());
                assert_eq!(old.same_end(&t), before.bytes().rev().zip(s.bytes().rev()).take_while(|(a, b)| a == b).count());
                let b = near(&s, rnd(s.len() + 1));
                let u = s[..b].encode_utf16().count();
                assert_eq!((t.unit_of(b), t.byte_of(u), t.line_of(b)), (u, b, s[..b].matches('\n').count()));
                assert_eq!(t.line_start(t.line_of(b)), Some(s[..b].rfind('\n').map_or(0, |i| i + 1)));
                assert_eq!(t.line_start(t.lines() + 1), None);
                assert_eq!(t.part(b..s.len()).whole(), s[b..]);
                assert_eq!(t.part(0..b).with(&t.part(b..s.len())), t);
                let (x, y) = (rnd(t.units() + 1), rnd(t.units() + 1));
                let all: Vec<u16> = s.encode_utf16().collect();
                assert_eq!(t.slice(x.min(y)..x.max(y)), all[x.min(y)..x.max(y)]);
            }
        }
    }
}
