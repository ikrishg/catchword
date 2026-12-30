//! Marks on a file: highlights, notes and bookmarks. The Markdown is not
//! changed. Offsets are UTF-16 units, as in the text view.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// How much of the words around a passage is kept, so it can be found again.
const AROUND: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Highlight,
    Note,
    Bookmark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: Kind,
    /// The marked words, as they were.
    pub quote: String,
    pub before: String,
    pub after: String,
    pub start: usize,
    pub len: usize,
    pub note: String,
    /// The words are gone, or cannot be told from another copy.
    pub lost: bool,
}

impl Mark {
    /// A highlight or a note on `start..start+len` of `text`.
    pub fn span(kind: Kind, text: &str, start: usize, len: usize, note: &str) -> Mark {
        let (quote, before, after) = cut(text, start, len);
        Mark { kind, quote, before, after, start, len, note: note.to_owned(), lost: false }
    }

    /// A place in the file, with the words that stand there.
    pub fn bookmark(text: &str, at: usize) -> Mark {
        let units = text.encode_utf16().count();
        let at = at.min(units);
        let (start, len) = heading_words(text, at).unwrap_or((at, line_len(text, at)));
        let mut m = Mark::span(Kind::Bookmark, text, start, len, "");
        m.kind = Kind::Bookmark;
        m
    }
}

/// The heading words in the source, from the first letter that is read to the last.
/// `None` when `at` is not on a heading.
fn heading_words(text: &str, at: usize) -> Option<(usize, usize)> {
    let p = crate::markdown::parse(text);
    if p.lines.is_empty() {
        return None;
    }
    let mut i = p.line_at(at);
    if matches!(p.lines.get(i).map(|l| l.kind), Some(crate::markdown::Kind::Underline)) {
        i = i.saturating_sub(1);
    }
    let l = p.lines.get(i)?;
    if !matches!(l.kind, crate::markdown::Kind::Heading(_)) {
        return None;
    }
    let start_line = *p.starts.get(i)?;
    let mut vis = Vec::new();
    for rel in l.prefix..l.len {
        let hidden = l.runs.iter().any(|r| r.flags & crate::markdown::MARK != 0 && r.range.contains(&rel));
        if !hidden {
            vis.push(start_line + rel);
        }
    }
    let first = *vis.first()?;
    let last = *vis.last()?;
    let len = (last + 1 - first).min(40).max(1);
    Some((first, len))
}

/// The words of a mark as they are read. A heading bookmark leaves hidden marks out.
pub fn shown(text: &str, m: &Mark) -> String {
    if m.kind != Kind::Bookmark || m.lost || heading_words(text, m.start).is_none() {
        return m.quote.clone();
    }
    let seen = as_read(text, m.start, m.len);
    if seen.trim().is_empty() { m.quote.clone() } else { seen }
}

fn as_read(text: &str, start: usize, len: usize) -> String {
    let p = crate::markdown::parse(text);
    let u: Vec<u16> = text.encode_utf16().collect();
    let end = (start + len).min(u.len());
    let start = start.min(end);
    let mut kept = Vec::new();
    for i in start..end {
        if p.lines.is_empty() {
            kept.push(u[i]);
            continue;
        }
        let li = p.line_at(i);
        let Some(l) = p.lines.get(li) else {
            kept.push(u[i]);
            continue;
        };
        let rel = i.saturating_sub(p.starts[li]);
        if rel < l.prefix {
            continue;
        }
        if l.runs.iter().any(|r| r.flags & crate::markdown::MARK != 0 && r.range.contains(&rel)) {
            continue;
        }
        kept.push(u[i]);
    }
    String::from_utf16_lossy(&kept)
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn slice(u: &[u16], start: usize, len: usize) -> String {
    let end = (start + len).min(u.len());
    let start = start.min(end);
    String::from_utf16_lossy(&u[start..end])
}

fn cut(text: &str, start: usize, len: usize) -> (String, String, String) {
    let u = units(text);
    let start = start.min(u.len());
    let len = len.min(u.len().saturating_sub(start));
    let before_at = start.saturating_sub(AROUND);
    (slice(&u, start, len), slice(&u, before_at, start - before_at), slice(&u, start + len, AROUND))
}

fn line_len(text: &str, at: usize) -> usize {
    let u = units(text);
    if at >= u.len() {
        return 0;
    }
    let mut n = 0;
    for c in &u[at..] {
        if *c == b'\n' as u16 {
            break;
        }
        n += 1;
        if n >= 40 {
            break;
        }
    }
    n.max(1).min(u.len() - at)
}

/// Puts each mark back on its words, or says it lost its place.
pub fn relocate(marks: &mut [Mark], text: &str) {
    for m in marks {
        place(m, text);
    }
}

fn place(m: &mut Mark, text: &str) {
    let u = units(text);
    if !m.quote.is_empty() && m.start + m.len <= u.len() && slice(&u, m.start, m.len) == m.quote {
        m.lost = false;
        return;
    }
    if m.quote.is_empty() {
        m.lost = true;
        return;
    }
    let found = finds(&u, &m.quote);
    if found.is_empty() {
        m.lost = true;
        return;
    }
    let scored: Vec<(usize, usize)> = found.iter().map(|&at| (at, score(&u, at, m))).collect();
    let best = scored.iter().map(|s| s.1).max().unwrap_or(0);
    let tops: Vec<usize> = scored.iter().filter(|s| s.1 == best).map(|s| s.0).collect();
    // The words moved, and the neighbours still agree: follow them.
    // A lone copy whose neighbours changed is a different place.
    if best == 0 {
        m.lost = true;
        return;
    }
    let nearest = tops.iter().copied().min_by_key(|at| at.abs_diff(m.start)).unwrap();
    m.start = nearest;
    m.len = m.quote.encode_utf16().count();
    m.lost = false;
}

fn finds(u: &[u16], quote: &str) -> Vec<usize> {
    let q: Vec<u16> = quote.encode_utf16().collect();
    if q.is_empty() || q.len() > u.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..=u.len() - q.len() {
        if u[i..i + q.len()] == q {
            out.push(i);
        }
    }
    out
}

fn score(u: &[u16], at: usize, m: &Mark) -> usize {
    let len = m.quote.encode_utf16().count();
    let before_at = at.saturating_sub(AROUND);
    let before = slice(u, before_at, at - before_at);
    let after = slice(u, at + len, AROUND);
    let mut n = 0;
    if m.before.is_empty() && before.is_empty() || !m.before.is_empty() && (before.ends_with(&m.before) || m.before.ends_with(&before) || before == m.before) {
        n += 2;
    }
    if m.after.is_empty() && after.is_empty() || !m.after.is_empty() && (after.starts_with(&m.after) || m.after.starts_with(&after) || after == m.after) {
        n += 2;
    }
    n
}

/// Takes the mark at `i` off. The Markdown is not changed.
pub fn take_off(marks: &mut Vec<Mark>, i: usize) -> bool {
    if i >= marks.len() {
        return false;
    }
    marks.remove(i);
    true
}

/// The mark on this passage: an exact span if there is one, else the shortest
/// mark the caret or selection sits in.
pub fn on_passage(marks: &[Mark], start: usize, len: usize) -> Option<usize> {
    let end = start + len;
    if len > 0
        && let Some(i) = marks.iter().position(|m| !m.lost && m.start == start && m.len == len)
    {
        return Some(i);
    }
    marks
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            if m.lost || m.len == 0 {
                return false;
            }
            let m_end = m.start + m.len;
            if len == 0 { m.start <= start && start < m_end } else { m.start < end && start < m_end }
        })
        .min_by_key(|(_, m)| m.len)
        .map(|(i, _)| i)
}

/// Marks as Markdown. A mark that lost its place is named as such.
pub fn export_md(title: &str, marks: &[Mark]) -> String {
    let mut out = format!("# Marks in {title}\n");
    if marks.is_empty() {
        out.push_str("\nNo marks.\n");
        return out;
    }
    for m in marks {
        out.push('\n');
        if m.lost {
            out.push_str(&format!("Lost its place: {}\n", quote_line(&m.quote)));
            if !m.note.is_empty() {
                out.push_str(&format!("\n{}\n", m.note));
            }
            continue;
        }
        match m.kind {
            Kind::Bookmark => {
                out.push_str(&format!("Bookmark: {}\n", quote_line(&m.quote)));
            }
            Kind::Highlight | Kind::Note => {
                for line in m.quote.lines() {
                    out.push_str(&format!("> {line}\n"));
                }
                if m.quote.is_empty() {
                    out.push_str(">\n");
                }
                if !m.note.is_empty() {
                    out.push('\n');
                    out.push_str(&m.note);
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn quote_line(s: &str) -> String {
    s.lines().next().unwrap_or(s).to_owned()
}

/// Device and inode of a file: a rename or a move on the same disk keeps them.
pub fn id_of(path: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.dev(), m.ino()))
}

/// What is kept for one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub dev: u64,
    pub ino: u64,
    pub path: String,
    pub marks: Vec<Mark>,
}

fn file_name(dev: u64, ino: u64) -> String {
    format!("{dev}-{ino}.txt")
}

/// Reads the marks of this file, by inode first and then by the path it had.
pub fn load(dir: &Path, path: &Path) -> Kept {
    let path_s = path.to_string_lossy().into_owned();
    if let Some((dev, ino)) = id_of(path) {
        let f = dir.join(file_name(dev, ino));
        if let Ok(s) = fs::read_to_string(&f)
            && let Some(k) = parse(&s)
        {
            return k;
        }
        if let Some(k) = find_by_path(dir, &path_s) {
            return k;
        }
        return Kept { dev, ino, path: path_s, marks: Vec::new() };
    }
    find_by_path(dir, &path_s).unwrap_or(Kept { dev: 0, ino: 0, path: path_s, marks: Vec::new() })
}

fn find_by_path(dir: &Path, path: &str) -> Option<Kept> {
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let Ok(s) = fs::read_to_string(e.path()) else { continue };
        if let Some(k) = parse(&s)
            && k.path == path
        {
            return Some(k);
        }
    }
    None
}

/// Writes the marks. Empty lists leave no file.
pub fn save(dir: &Path, kept: &Kept) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let dest = dir.join(file_name(kept.dev, kept.ino));
    // Drop a file that still has the old inode in its name, after a copy.
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p == dest {
                continue;
            }
            if let Ok(s) = fs::read_to_string(&p)
                && let Some(k) = parse(&s)
                && (k.path == kept.path || (k.dev == kept.dev && k.ino == kept.ino))
            {
                let _ = fs::remove_file(&p);
            }
        }
    }
    if kept.marks.is_empty() {
        let _ = fs::remove_file(&dest);
        return Ok(());
    }
    fs::write(dest, render(kept))
}

/// After the window's file has a new inode (Save As), the marks follow it.
pub fn rekey(dir: &Path, old: &Path, new: &Path) -> io::Result<()> {
    let mut kept = load(dir, old);
    if kept.marks.is_empty() {
        kept = load(dir, new);
    }
    if let Some((dev, ino)) = id_of(new) {
        if kept.dev != 0 && kept.ino != 0 && (kept.dev != dev || kept.ino != ino) {
            let old_file = dir.join(file_name(kept.dev, kept.ino));
            let _ = fs::remove_file(old_file);
        }
        kept.dev = dev;
        kept.ino = ino;
    }
    kept.path = new.to_string_lossy().into_owned();
    save(dir, &kept)
}

/// After a rename or a move that keeps the inode, only the path is written again.
pub fn moved(dir: &Path, new: &Path) -> io::Result<()> {
    let mut kept = load(dir, new);
    kept.path = new.to_string_lossy().into_owned();
    if let Some((dev, ino)) = id_of(new) {
        kept.dev = dev;
        kept.ino = ino;
    }
    if kept.marks.is_empty() {
        return Ok(());
    }
    save(dir, &kept)
}

/// A save of the Markdown can give the file a new inode. The marks follow it
/// while the path is still the old one, so a later move can still find them.
pub fn retie(dir: &Path, kept: &mut Kept, path: &Path) -> io::Result<()> {
    let Some((dev, ino)) = id_of(path) else { return Ok(()) };
    let path_s = path.to_string_lossy().into_owned();
    if kept.dev == dev && kept.ino == ino && kept.path == path_s {
        return Ok(());
    }
    if kept.marks.is_empty() {
        kept.dev = dev;
        kept.ino = ino;
        kept.path = path_s;
        return Ok(());
    }
    let old = dir.join(file_name(kept.dev, kept.ino));
    kept.dev = dev;
    kept.ino = ino;
    kept.path = path_s;
    save(dir, kept)?;
    let new = dir.join(file_name(dev, ino));
    if old != new {
        let _ = fs::remove_file(old);
    }
    Ok(())
}

fn render(k: &Kept) -> String {
    let mut out = format!("dev {}\nino {}\npath {}\n", k.dev, k.ino, k.path);
    for m in &k.marks {
        let kind = match m.kind {
            Kind::Highlight => "highlight",
            Kind::Note => "note",
            Kind::Bookmark => "bookmark",
        };
        out.push_str(&format!(":: {kind}\n"));
        out.push_str(&format!("start {}\n", m.start));
        out.push_str(&format!("len {}\n", m.len));
        out.push_str(&format!("lost {}\n", if m.lost { "yes" } else { "no" }));
        out.push_str(&format!("quote {}\n", escape(&m.quote)));
        out.push_str(&format!("before {}\n", escape(&m.before)));
        out.push_str(&format!("after {}\n", escape(&m.after)));
        out.push_str(&format!("note {}\n", escape(&m.note)));
    }
    out
}

fn parse(s: &str) -> Option<Kept> {
    let mut dev = 0u64;
    let mut ino = 0u64;
    let mut path = String::new();
    let mut marks = Vec::new();
    let mut cur: Option<Mark> = None;
    let take = |cur: &mut Option<Mark>, marks: &mut Vec<Mark>| {
        if let Some(m) = cur.take() {
            marks.push(m);
        }
    };
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("dev ") {
            dev = rest.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("ino ") {
            ino = rest.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("path ") {
            path = rest.to_owned();
        } else if let Some(rest) = line.strip_prefix(":: ") {
            take(&mut cur, &mut marks);
            let kind = match rest {
                "highlight" => Kind::Highlight,
                "note" => Kind::Note,
                "bookmark" => Kind::Bookmark,
                _ => return None,
            };
            cur = Some(Mark { kind, quote: String::new(), before: String::new(), after: String::new(), start: 0, len: 0, note: String::new(), lost: false });
        } else if let Some(m) = cur.as_mut() {
            if let Some(rest) = line.strip_prefix("start ") {
                m.start = rest.parse().ok()?;
            } else if let Some(rest) = line.strip_prefix("len ") {
                m.len = rest.parse().ok()?;
            } else if let Some(rest) = line.strip_prefix("lost ") {
                m.lost = rest == "yes";
            } else if let Some(rest) = line.strip_prefix("quote ") {
                m.quote = unescape(rest);
            } else if let Some(rest) = line.strip_prefix("before ") {
                m.before = unescape(rest);
            } else if let Some(rest) = line.strip_prefix("after ") {
                m.after = unescape(rest);
            } else if let Some(rest) = line.strip_prefix("note ") {
                m.note = unescape(rest);
            }
        }
    }
    take(&mut cur, &mut marks);
    Some(Kept { dev, ino, path, marks })
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Where Catchword keeps marks. A test build has a place of its own.
pub fn folder(support: &Path) -> PathBuf {
    support.join("Marks")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_stays_on_its_words_when_text_is_added_before_it() {
        let mut m = Mark::span(Kind::Highlight, "Hello world", 6, 5, "");
        assert_eq!(m.quote, "world");
        relocate(std::slice::from_mut(&mut m), "Say Hello world");
        assert_eq!(m.start, 10);
        assert!(!m.lost);
        assert_eq!(m.quote, "world");
    }

    #[test]
    fn a_mark_whose_words_are_gone_says_it_lost_its_place() {
        let mut m = Mark::span(Kind::Highlight, "Hello world", 6, 5, "");
        relocate(std::slice::from_mut(&mut m), "Hello there");
        assert!(m.lost);
    }

    #[test]
    fn a_mark_follows_its_words_when_they_move() {
        let mut m = Mark::span(Kind::Note, "The cat sat.", 4, 3, "animal");
        relocate(std::slice::from_mut(&mut m), "Once. The cat sat.");
        assert_eq!(m.start, 10);
        assert!(!m.lost);
        assert_eq!(m.note, "animal");
    }

    #[test]
    fn two_copies_of_the_same_words_are_told_apart_by_their_neighbours() {
        let text = "alpha one omega. beta one gamma.";
        // "one" after "alpha "
        let start = text.find("one").unwrap();
        let mut m = Mark::span(Kind::Highlight, text, start, 3, "");
        let edited = "alpha one omega. beta one gamma. extra";
        relocate(std::slice::from_mut(&mut m), edited);
        assert_eq!(m.start, start);
        assert!(!m.lost);
        // Move the first "one" away; the mark should not jump to the second.
        let mut m = Mark::span(Kind::Highlight, text, start, 3, "");
        relocate(std::slice::from_mut(&mut m), "alpha XXX omega. beta one gamma.");
        assert!(m.lost);
    }

    #[test]
    fn a_bookmark_on_a_heading_keeps_the_heading_words() {
        let m = Mark::bookmark("# Harbour", 0);
        assert_eq!(m.quote, "Harbour");
        assert!(!m.quote.contains('#'));
        let md = export_md("trip.md", std::slice::from_ref(&m));
        assert_eq!(md, "# Marks in trip.md\n\nBookmark: Harbour\n");
    }

    #[test]
    fn a_bookmark_on_a_heading_shows_the_words_as_they_are_read() {
        let text = "# See **Harbour** now";
        let m = Mark::bookmark(text, 0);
        assert_eq!(shown(text, &m), "See Harbour now");
        assert!(!shown(text, &m).contains('*'));
        assert!(!shown(text, &m).contains('#'));
    }

    #[test]
    fn an_older_heading_bookmark_still_shows_the_heading_words() {
        let text = "# Harbour";
        let mut m = Mark::span(Kind::Bookmark, text, 0, 9, "");
        m.kind = Kind::Bookmark;
        assert_eq!(m.quote, "# Harbour");
        assert_eq!(shown(text, &m), "Harbour");
    }

    #[test]
    fn a_bookmark_that_is_not_on_a_heading_keeps_the_line() {
        let m = Mark::bookmark("Hello world", 0);
        assert_eq!(m.quote, "Hello world");
        assert_eq!(shown("Hello world", &m), "Hello world");
    }

    #[test]
    fn a_mark_can_be_taken_off() {
        let mut marks = vec![Mark::span(Kind::Highlight, "Hello world", 0, 5, ""), Mark::span(Kind::Note, "Hello world", 6, 5, "a greeting")];
        assert!(take_off(&mut marks, 0));
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].quote, "world");
        assert_eq!(marks[0].note, "a greeting");
        assert!(!take_off(&mut marks, 3));
        assert_eq!(marks.len(), 1);
    }

    #[test]
    fn the_mark_on_a_passage_is_the_one_under_the_caret() {
        let marks = [Mark::span(Kind::Highlight, "Hello world", 0, 5, ""), Mark::span(Kind::Note, "Hello world", 0, 11, "all")];
        assert_eq!(on_passage(&marks, 2, 0), Some(0));
        assert_eq!(on_passage(&marks, 0, 5), Some(0));
        assert_eq!(on_passage(&marks, 6, 5), Some(1));
        assert_eq!(on_passage(&marks, 11, 0), None);
    }

    #[test]
    fn taking_a_mark_off_is_kept_and_the_markdown_is_not_written() {
        let dir = std::env::temp_dir().join(format!("catchword-marks-off-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marks_dir = dir.join("Marks");
        let a = dir.join("a.md");
        fs::write(&a, "Hello world").unwrap();
        let before = fs::read(&a).unwrap();
        let (dev, ino) = id_of(&a).unwrap();
        let mut kept = Kept { dev, ino, path: a.to_string_lossy().into_owned(), marks: vec![Mark::span(Kind::Highlight, "Hello world", 0, 5, ""), Mark::bookmark("Hello world", 6)] };
        save(&marks_dir, &kept).unwrap();
        assert!(take_off(&mut kept.marks, 0));
        save(&marks_dir, &kept).unwrap();
        let found = load(&marks_dir, &a);
        assert_eq!(found.marks.len(), 1);
        assert_eq!(found.marks[0].kind, Kind::Bookmark);
        assert_eq!(fs::read(&a).unwrap(), before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_lists_passages_notes_bookmarks_and_lost_places() {
        let mut lost = Mark::span(Kind::Highlight, "Hello world", 6, 5, "");
        lost.lost = true;
        let marks = [Mark::span(Kind::Highlight, "Hello world", 0, 5, ""), Mark::span(Kind::Note, "Hello world", 6, 5, "a greeting"), Mark::bookmark("Hello world", 0), lost];
        let md = export_md("notes.md", &marks);
        assert_eq!(md, "# Marks in notes.md\n\n> Hello\n\n> world\n\na greeting\n\nBookmark: Hello world\n\nLost its place: world\n");
    }

    #[test]
    fn marks_are_found_again_after_the_file_is_renamed() {
        let dir = std::env::temp_dir().join(format!("catchword-marks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marks_dir = dir.join("Marks");
        let a = dir.join("a.md");
        fs::write(&a, "Hello world").unwrap();
        let (dev, ino) = id_of(&a).unwrap();
        let kept = Kept { dev, ino, path: a.to_string_lossy().into_owned(), marks: vec![Mark::span(Kind::Highlight, "Hello world", 6, 5, "")] };
        save(&marks_dir, &kept).unwrap();
        let b = dir.join("b.md");
        fs::rename(&a, &b).unwrap();
        let found = load(&marks_dir, &b);
        assert_eq!(found.marks.len(), 1);
        assert_eq!(found.marks[0].quote, "world");
        assert_eq!(found.ino, ino);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_file_round_trips() {
        let dir = std::env::temp_dir().join(format!("catchword-marks-rt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marks_dir = dir.join("Marks");
        let a = dir.join("a.md");
        fs::write(&a, "Hello\nworld").unwrap();
        let (dev, ino) = id_of(&a).unwrap();
        let mut note = Mark::span(Kind::Note, "Hello\nworld", 0, 5, "top\nline");
        note.quote = "Hello".into();
        let kept = Kept { dev, ino, path: a.to_string_lossy().into_owned(), marks: vec![note] };
        save(&marks_dir, &kept).unwrap();
        let found = load(&marks_dir, &a);
        assert_eq!(found.marks[0].note, "top\nline");
        assert_eq!(found.marks[0].kind, Kind::Note);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn marks_survive_a_save_that_changes_the_inode_and_then_a_move() {
        let dir = std::env::temp_dir().join(format!("catchword-marks-inode-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marks_dir = dir.join("Marks");
        let a = dir.join("a.md");
        fs::write(&a, "Hello world").unwrap();
        let (dev, ino) = id_of(&a).unwrap();
        let mut kept = Kept { dev, ino, path: a.to_string_lossy().into_owned(), marks: vec![Mark::span(Kind::Highlight, "Hello world", 6, 5, "")] };
        save(&marks_dir, &kept).unwrap();
        // An atomic save writes a new file and swaps it in, so the inode changes.
        let tmp = dir.join("a.md.tmp");
        fs::write(&tmp, "Hello world").unwrap();
        fs::rename(&tmp, &a).unwrap();
        let (dev2, ino2) = id_of(&a).unwrap();
        assert_ne!((dev, ino), (dev2, ino2), "the swap must change the inode");
        retie(&marks_dir, &mut kept, &a).unwrap();
        let b = dir.join("b.md");
        fs::rename(&a, &b).unwrap();
        let found = load(&marks_dir, &b);
        assert_eq!(found.marks.len(), 1);
        assert_eq!(found.marks[0].quote, "world");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_rewritten_in_place_is_found_by_its_path() {
        let dir = std::env::temp_dir().join(format!("catchword-marks-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marks_dir = dir.join("Marks");
        let a = dir.join("a.md");
        fs::write(&a, "Hello world").unwrap();
        let (dev, ino) = id_of(&a).unwrap();
        let kept = Kept { dev, ino, path: a.to_string_lossy().into_owned(), marks: vec![Mark::span(Kind::Highlight, "Hello world", 6, 5, "")] };
        save(&marks_dir, &kept).unwrap();
        let tmp = dir.join("a.md.tmp");
        fs::write(&tmp, "Hello world").unwrap();
        fs::rename(&tmp, &a).unwrap();
        let found = load(&marks_dir, &a);
        assert_eq!(found.marks[0].quote, "world");
        let _ = fs::remove_dir_all(&dir);
    }
}
