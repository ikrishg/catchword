//! Markdown files in a folder: listing, searching and matching names.

use crate::pattern::{self, How};
use regex::Regex;
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Folders that hold other people's files, or none worth reading.
const SKIP: [&str; 6] = ["node_modules", "target", "vendor", "dist", "build", "Pods"];

/// The extensions that count as Markdown: what the Open panel allows, what a folder lists and what a link may open.
pub const MARKDOWN: [&str; 5] = ["md", "markdown", "mdown", "mkd", "mdx"];

pub fn is_markdown(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| MARKDOWN.contains(&&*e.to_ascii_lowercase()))
}

/// What a folder shows: folders first, then Markdown files, by name.
pub fn list(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut out: Vec<(PathBuf, bool)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let p = e.path();
            // A link to a folder could lead round in a circle.
            let dir = e.file_type().ok()?.is_dir();
            (if dir { !SKIP.contains(&&*e.file_name().to_string_lossy()) } else { is_markdown(&p) }).then_some((p, dir))
        })
        .collect();
    let key = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| key(&a.0).cmp(&key(&b.0))));
    out
}

/// Every Markdown file under a folder, newest first. `stop` ends it early.
pub fn walk(root: &Path, stop: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let mut found: Vec<(PathBuf, SystemTime)> = Vec::new();
    let mut todo = vec![(root.to_owned(), 0)];
    while let Some((d, deep)) = todo.pop() {
        if stop() {
            break;
        }
        for (p, dir) in list(&d) {
            if dir {
                if deep < 24 {
                    todo.push((p, deep + 1));
                }
            } else {
                let t = fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((p, t));
            }
        }
    }
    found.sort_by_key(|x| std::cmp::Reverse(x.1));
    found.into_iter().map(|x| x.0).collect()
}

/// Lines that hold the words: the number of each and what to show of it.
/// Capitals do not count, and the words are taken as they are.
pub fn search(text: &str, query: &str) -> Vec<(usize, String)> {
    search_how(text, query, How::default()).unwrap_or_default()
}

/// The same, with case, whole words and a regular expression as switches.
/// A pattern that is not valid is told in words.
pub fn search_how(text: &str, query: &str, how: How) -> Result<Vec<(usize, String)>, String> {
    search_in(text.as_bytes(), query, how, &|| false)
}

/// The same for text read a line at a time, so a file of any size is read
/// without holding all of it. Every line that holds the words is given;
/// `stop` ends it early.
pub fn search_in(r: impl BufRead, query: &str, how: How, stop: &dyn Fn() -> bool) -> Result<Vec<(usize, String)>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let re = pattern::compile(query, how)?;
    Ok(search_re(r, &re, stop))
}

/// Lines that match a pattern already made ready.
pub fn search_re(mut r: impl BufRead, re: &Regex, stop: &dyn Fn() -> bool) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut buf = Vec::new();
    for n in 0.. {
        if n % 4096 == 0 && stop() {
            break;
        }
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let raw = buf.strip_suffix(b"\n").unwrap_or(&buf);
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        let line = String::from_utf8_lossy(raw);
        if let Some(m) = re.find(&line) {
            out.push((n, snippet(&line, m.start())));
        }
    }
    out
}

/// What to show of a line found at `at`: from a little before the words when
/// they are far along.
fn snippet(line: &str, at: usize) -> String {
    let mut from = if at > 40 { at - 24 } else { 0 };
    while from > 0 && !line.is_char_boundary(from) {
        from -= 1;
    }
    let from = from.min(line.len());
    let mut s: String = line[from..].trim().chars().take(160).collect();
    if from > 0 {
        s.insert(0, '…');
    }
    s
}

/// Whether results found so far go to the list before the next file is read:
/// some are waiting, and the last ones went long enough ago or the next file
/// is big enough to take a while. The list grows as results come without
/// being redrawn for every file.
pub fn due(waiting: usize, since: Duration, next: u64) -> bool {
    waiting > 0 && (since >= Duration::from_millis(100) || next >= 1 << 20)
}

/// How well a name fits what was typed, or nothing if a letter is missing.
/// Letters together, at the start of words and in the name itself count more.
pub fn fits(query: &str, name: &str) -> Option<i32> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let own: Vec<char> = name.chars().collect();
    let n: Vec<char> = own.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let file = n.iter().rposition(|c| *c == '/').map_or(0, |i| i + 1);
    let edge = |i: usize| i == 0 || !n[i - 1].is_alphanumeric() || (own[i].is_uppercase() && own[i - 1].is_lowercase());
    // The best of starting at each place the first letter is found.
    let mut best: Option<i32> = None;
    for s in (0..n.len()).filter(|i| n[*i] == q[0]) {
        let (mut at, mut score, mut last) = (s, 0, None);
        for c in &q {
            let Some(i) = (at..n.len()).find(|i| n[*i] == *c) else {
                score = i32::MIN;
                break;
            };
            score += if last == Some(i.wrapping_sub(1)) { 8 } else { 1 } + if edge(i) { 6 } else { 0 } + if i >= file { 3 } else { 0 };
            last = Some(i);
            at = i + 1;
        }
        if score > i32::MIN {
            let score = score - (n.len() as i32) / 12;
            best = Some(best.map_or(score, |b| b.max(score)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_lines_are_found() {
        assert!(fits("rdm", "docs/README.md").is_some());
        assert!(fits("xyz", "README.md").is_none());
        assert!(fits("read", "README.md") > fits("read", "old/reader/data.md"));
        assert!(fits("note", "a/note.md") > fits("note", "note/abc.md"));
        assert!(fits("नम", "नमस्ते.md").is_some());
        assert_eq!(search("One\ntwo ONE\n\nx", "one"), [(0, "One".into()), (1, "two ONE".into())]);
        assert_eq!(search("One\ntwo ONE", "One"), [(0, "One".into()), (1, "two ONE".into())]);
        assert_eq!(search_how("One\ntwo ONE", "One", How { case: true, ..How::default() }).unwrap(), [(0, "One".into())]);
        let long = format!("{}needle", "é ".repeat(60));
        assert!(search(&long, "needle")[0].1.starts_with('…'));
        assert!(search("İstanbul x", "x").len() == 1);
        assert_eq!(search("a one\r\nb\r\none", "one"), [(0, "a one".into()), (2, "one".into())]);
    }

    #[test]
    fn folder_search_takes_case_words_and_regex() {
        use crate::pattern::How;
        let re = How { regex: true, ..How::default() };
        assert_eq!(search_how("a 12\nb\nc 3", r"\d+", re).unwrap(), [(0, "a 12".into()), (2, "c 3".into())]);
        assert_eq!(search_how("Cat\ncat\ncatch", "cat", How { case: true, ..How::default() }).unwrap(), [(1, "cat".into()), (2, "catch".into())]);
        assert_eq!(search_how("cat\ncatch\nCat", "cat", How { words: true, ..How::default() }).unwrap(), [(0, "cat".into()), (2, "Cat".into())]);
        assert_eq!(search_how("a.b\naxb", "a.b", How::default()).unwrap(), [(0, "a.b".into())]);
        assert_eq!(search_how("a.b\naxb", "a.b", re).unwrap(), [(0, "a.b".into()), (1, "axb".into())]);
    }

    #[test]
    fn a_broken_folder_pattern_is_told_in_words() {
        use crate::pattern::How;
        let e = search_how("abc", "(a", How { regex: true, ..How::default() }).unwrap_err();
        assert!(e.starts_with("The pattern is not a valid regular expression."), "{e}");
        // The same as plain words is fine.
        assert!(search_how("a(b", "(a", How::default()).is_ok());
    }

    #[test]
    fn a_slow_looking_folder_pattern_is_quick() {
        use crate::pattern::How;
        let text = format!("{}\n", "a".repeat(100_000));
        let t = std::time::Instant::now();
        assert!(search_how(&text, "(a*)*b", How { regex: true, ..How::default() }).unwrap().is_empty());
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn every_line_is_found() {
        let many = "hit\n".repeat(100_000);
        assert_eq!(search(&many, "hit").len(), 100_000);
        // A line that is not UTF-8 is still read, and so are the ones after it.
        let mut bytes = b"x \xff hit\n".to_vec();
        bytes.extend_from_slice(b"hit");
        assert_eq!(search_in(&bytes[..], "hit", How::default(), &|| false).unwrap().len(), 2);
        assert!(search_in(many.as_bytes(), "hit", How::default(), &|| true).unwrap().is_empty());
    }

    #[test]
    fn results_go_in_batches() {
        assert!(!due(0, Duration::from_secs(5), 1 << 30));
        assert!(!due(3, Duration::from_millis(20), 4096));
        assert!(due(1, Duration::from_millis(100), 0));
        assert!(due(1, Duration::ZERO, 2 << 20));
    }

    #[test]
    fn only_markdown_counts() {
        for f in ["a.md", "A.MD", "a.markdown", "a.mdown", "a.mkd", "a.mdx"] {
            assert!(is_markdown(Path::new(f)), "{f}");
        }
        for f in ["a.txt", "a.png", "a.html", "a", ".md.bak"] {
            assert!(!is_markdown(Path::new(f)), "{f}");
        }
        assert!(!MARKDOWN.contains(&"txt"));
    }

    #[test]
    fn folders_are_listed() {
        let d = std::env::temp_dir().join(format!("cw-find-{}", std::process::id()));
        fs::create_dir_all(d.join("b/node_modules")).unwrap();
        for f in ["Z.md", "a.markdown", "c.png", ".h.md", "b/d.md", "b/node_modules/e.md"] {
            fs::write(d.join(f), "x").unwrap();
        }
        let l: Vec<_> = list(&d).into_iter().map(|p| p.0.strip_prefix(&d).unwrap().display().to_string()).collect();
        assert_eq!(l, ["b", "a.markdown", "Z.md"]);
        assert_eq!(walk(&d, &|| false).len(), 3);
        fs::remove_dir_all(d).unwrap();
    }
}
