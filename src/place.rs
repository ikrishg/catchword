//! Coming back to where you were: the place kept for each file, and the
//! places to go back and forward to after following links. A place is a few
//! words and what stands around them, as a mark is, so it is found again
//! after another program has edited the file. The Markdown is never changed.

use crate::marks::{self, Kept, Kind, Mark};
use std::fs;
use std::path::{Path, PathBuf};

/// How many files keep a place. The oldest are forgotten first.
pub const KEPT: usize = 200;

/// How many places back can be gone to.
const DEEP: usize = 100;

/// The longest stretch of words a place is known by.
const WORDS: usize = 40;

/// A place in a file, as words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub path: PathBuf,
    pub mark: Mark,
}

/// The place at `at` (UTF-16 units) of `text`: the words that start there, or
/// the next words if it is on blank space. `None` for a text with no words
/// from there on.
pub fn anchor(text: &str, at: usize) -> Option<Mark> {
    let u: Vec<u16> = text.encode_utf16().collect();
    let from = at.min(u.len());
    let start = from + u[from..].iter().position(|c| !is_space(*c))?;
    let len = u[start..].iter().take(WORDS).take_while(|c| **c != b'\n' as u16).count().max(1);
    let mut m = Mark::span(Kind::Bookmark, text, start, len, "");
    m.kind = Kind::Bookmark;
    Some(m)
}

fn is_space(c: u16) -> bool {
    char::from_u32(c as u32).is_some_and(char::is_whitespace)
}

/// Where a place is now in `text`, or `None` when its words are gone or cannot
/// be told from another copy.
pub fn find(mark: &Mark, text: &str) -> Option<usize> {
    let mut m = mark.clone();
    marks::relocate(std::slice::from_mut(&mut m), text);
    (!m.lost).then_some(m.start)
}

/// Keeps the place `at` of the file `path`, whose words are `text`. Nothing
/// is kept for a file that cannot be told (it has no place on the disk).
pub fn keep(dir: &Path, path: &Path, text: &str, at: usize) -> std::io::Result<()> {
    let Some((dev, ino)) = marks::id_of(path) else { return Ok(()) };
    let Some(m) = anchor(text, at) else { return Ok(()) };
    marks::save(dir, &Kept { dev, ino, path: path.to_string_lossy().into_owned(), marks: vec![m] })?;
    forget_old(dir, KEPT);
    Ok(())
}

/// The kept place of a file, found again in `text`.
pub fn kept(dir: &Path, path: &Path, text: &str) -> Option<usize> {
    let k = marks::load(dir, path);
    find(k.marks.first()?, text)
}

/// Lets the oldest places go, so that no more than `keep` files are left.
pub fn forget_old(dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut all: Vec<_> = rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if all.len() <= keep {
        return;
    }
    all.sort();
    for (_, p) in all.iter().take(all.len() - keep) {
        let _ = fs::remove_file(p);
    }
}

/// The places left by following links: what Back and Forward go to.
#[derive(Default)]
pub struct History {
    back: Vec<Spot>,
    forward: Vec<Spot>,
}

impl History {
    /// A link is followed from `from`. What could be gone forward to is gone.
    pub fn leave(&mut self, from: Spot) {
        if self.back.last() != Some(&from) {
            self.back.push(from);
        }
        if self.back.len() > DEEP {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Back from `here`: the place to go to, with `here` kept for Forward.
    pub fn back(&mut self, here: Spot) -> Option<Spot> {
        let to = self.back.pop()?;
        self.forward.push(here);
        Some(to)
    }

    /// Forward from `here`: the place to go to, with `here` kept for Back.
    pub fn forward(&mut self, here: Spot) -> Option<Spot> {
        let to = self.forward.pop()?;
        self.back.push(here);
        Some(to)
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(name: &str, text: &str, at: usize) -> Spot {
        Spot { path: PathBuf::from(name), mark: anchor(text, at).unwrap() }
    }

    #[test]
    fn a_place_is_the_words_that_start_there() {
        let m = anchor("# Title\n\nFirst words here.\n", 9).unwrap();
        assert_eq!(m.quote, "First words here.");
        assert_eq!(m.start, 9);
        // Blank space goes on to the next words.
        assert_eq!(anchor("one\n\n\n  two\n", 4).unwrap().quote, "two");
        // A long line is known by its first words.
        let long = "word ".repeat(30);
        assert_eq!(anchor(&long, 0).unwrap().quote.chars().count(), WORDS);
        assert!(anchor("one\n  \n", 4).is_none());
        assert!(anchor("", 0).is_none());
    }

    #[test]
    fn a_place_follows_its_words_when_another_program_edits_the_file() {
        let old = "# T\n\nAlpha line.\n\nBeta line here.\n\nGamma line.\n";
        let at = old.encode_utf16().count() - "Gamma line.\n".len();
        let m = anchor(old, at).unwrap();
        assert_eq!(find(&m, old), Some(at));
        let new = "New first paragraph added above.\n\n# T\n\nAlpha line.\n\nBeta line here.\n\nGamma line.\n";
        let now = find(&m, new).unwrap();
        assert!(new.encode_utf16().skip(now).take(11).map(|c| c as u8 as char).collect::<String>() == "Gamma line.");
        // The words are gone: no place, not a wrong one.
        assert_eq!(find(&m, "# T\n\nAlpha line.\n"), None);
    }

    #[test]
    fn a_kept_place_comes_back_by_the_file_and_is_forgotten_with_the_oldest() {
        let dir = std::env::temp_dir().join(format!("cw-place-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("a.md");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "x").unwrap();
        let store = dir.join("Places");
        let text = "# A\n\nOne.\n\nTwo words.\n";
        keep(&store, &file, text, 5).unwrap();
        assert_eq!(kept(&store, &file, text), Some(5));
        assert_eq!(kept(&store, &file, "Something else.\n"), None);
        assert_eq!(kept(&store, &dir.join("b.md"), text), None);
        for i in 0..5 {
            let f = dir.join(format!("f{i}.md"));
            fs::write(&f, "x").unwrap();
            keep(&store, &f, text, 5).unwrap();
        }
        forget_old(&store, 3);
        assert_eq!(fs::read_dir(&store).unwrap().count(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn back_and_forward_go_as_in_a_browser() {
        let mut h = History::default();
        assert!(!h.can_back() && !h.can_forward());
        assert!(h.back(spot("c", "c text", 0)).is_none());
        h.leave(spot("a", "a text", 0));
        h.leave(spot("b", "b text", 0));
        assert!(h.can_back() && !h.can_forward());
        // From c, back goes to b, then a; forward comes back the same way.
        assert_eq!(h.back(spot("c", "c text", 0)).unwrap().path, PathBuf::from("b"));
        assert_eq!(h.back(spot("b", "b text", 0)).unwrap().path, PathBuf::from("a"));
        assert!(!h.can_back());
        assert!(h.back(spot("a", "a text", 0)).is_none());
        assert_eq!(h.forward(spot("a", "a text", 0)).unwrap().path, PathBuf::from("b"));
        assert_eq!(h.forward(spot("b", "b text", 0)).unwrap().path, PathBuf::from("c"));
        assert!(h.forward(spot("c", "c text", 0)).is_none());
    }

    #[test]
    fn following_a_link_after_going_back_drops_what_was_ahead() {
        let mut h = History::default();
        h.leave(spot("a", "a text", 0));
        h.back(spot("b", "b text", 0)).unwrap();
        assert!(h.can_forward());
        assert_eq!(h.forward(spot("a", "a text", 0)).unwrap().path, PathBuf::from("b"));
        h.back(spot("b", "b text", 0)).unwrap();
        h.leave(spot("a", "a text", 0));
        assert!(!h.can_forward());
    }
}
