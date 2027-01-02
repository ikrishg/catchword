//! Wiki links: `[[Note]]`, `[[Note#Heading]]` and `[[Note|words]]` name a
//! Markdown note by its file name, without a path. Which file a name leads to,
//! which files link to one, and what renaming it would change in them.

use crate::find::{MARKDOWN, is_markdown};
use crate::link::{Seen, Target};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What starts the address of a wiki link in a run, so that it is never taken for one typed in `(…)`.
const PREFIX: char = '\u{1}';

/// The address a run holds for the name between the brackets.
pub fn link(dest: &str) -> String {
    format!("{PREFIX}{}", dest.trim())
}

/// The name between the brackets, for an address made by `link`.
pub fn dest(link: &str) -> Option<&str> {
    link.strip_prefix(PREFIX)
}

/// The note and the heading of `Note#Heading`, each without the spaces around it.
pub fn split(dest: &str) -> (&str, &str) {
    let (note, heading) = dest.split_once('#').unwrap_or((dest, ""));
    (note.trim(), heading.trim())
}

/// Whether a name can lead to a note: a name, or a path from a folder down,
/// and never out of the folder.
pub fn name_ok(note: &str) -> bool {
    !note.is_empty() && !note.starts_with(['/', '~', '\\']) && !note.contains("://") && !note.split('/').any(|c| c == ".." || c == "." || c.is_empty())
}

/// The files wiki links may lead to: the Markdown files under one folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    pub root: PathBuf,
    pub notes: Vec<PathBuf>,
}

/// The folder names are looked for in: the folder chosen with Open Folder when
/// the file is inside it, and else the file's own folder. Nothing outside is looked at.
pub fn root_for(dir: &Path, chosen: Option<&Path>) -> PathBuf {
    chosen.filter(|c| dir.starts_with(c)).unwrap_or(dir).to_owned()
}

/// Every Markdown file below the root, as far as can be listed in two seconds.
pub fn scope(root: &Path) -> Scope {
    let started = Instant::now();
    let notes = crate::find::walk(root, &|| started.elapsed() > Duration::from_secs(2));
    Scope { root: root.to_owned(), notes }
}

/// What a name is compared as: its letters in lower case, without the
/// extension of a Markdown file.
fn key(name: &str) -> String {
    let low = name.trim().to_lowercase();
    match low.rsplit_once('.') {
        Some((stem, ext)) if MARKDOWN.contains(&ext) && !stem.is_empty() => stem.to_owned(),
        _ => low,
    }
}

/// The note a name leads to: the one in the file's own folder if there is one,
/// else the one nearest the root, else the first by name.
pub fn find(note: &str, dir: &Path, scope: &Scope) -> Option<PathBuf> {
    if !name_ok(note) {
        return None;
    }
    let want = key(note);
    scope
        .notes
        .iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(&scope.root).unwrap_or(p);
            let have = rel.with_extension("").to_string_lossy().to_lowercase();
            (have == want || have.ends_with(&format!("/{want}"))).then(|| ((p.parent() != Some(dir), rel.components().count(), have), p))
        })
        .min_by(|a, b| a.0.cmp(&b.0))
        .map(|x| x.1.clone())
}

/// A path as an address, with what an address reads in it spelt out.
fn address(p: &Path) -> String {
    p.to_string_lossy().replace('%', "%25").replace('#', "%23").replace('?', "%3F")
}

/// Where a wiki link in a file in `dir` leads. Without a scope there is no
/// folder to look in, so a name leads nowhere.
pub fn target(dest: &str, dir: &Path, home: &Path, scope: Option<&Scope>, look: &dyn Fn(&Path) -> Option<Seen>) -> Target {
    let (note, heading) = split(dest);
    let slug = crate::html::slug(heading);
    if note.is_empty() {
        return Target::Heading(slug);
    }
    if !name_ok(note) {
        return Target::Refused;
    }
    let Some(scope) = scope else { return Target::NoFolder };
    match find(note, dir, scope) {
        // The ordinary rules say what the file is: a note that is really a program still asks.
        Some(p) => match crate::link::target(&address(&p), dir, home, look) {
            Target::Markdown(p, _) => Target::Markdown(p, slug),
            other => other,
        },
        None => {
            let file = if is_markdown(Path::new(note)) { note.to_owned() } else { format!("{note}.md") };
            Target::NewMarkdown(dir.join(file))
        }
    }
}

/// A file that links to a note: where, and the words of the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Back {
    pub file: PathBuf,
    /// Counting from 1.
    pub line: usize,
    /// Where the link starts in the file, in UTF-16 units.
    pub at: usize,
    pub words: String,
}

/// The files under the root that link to `me`, by a name in double brackets or
/// by an ordinary link, one for each line that holds one. `read` gives the
/// text of a file.
pub fn backlinks(me: &Path, scope: &Scope, home: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Vec<Back> {
    use crate::markdown::parse;
    let mut out: Vec<Back> = Vec::new();
    let mut files: Vec<&PathBuf> = scope.notes.iter().filter(|n| *n != me).collect();
    files.sort();
    for file in files {
        let Some(text) = read(file) else { continue };
        if !text.contains('[') {
            continue;
        }
        let dir = file.parent().unwrap_or(Path::new("/"));
        let p = parse(&text);
        let lines: Vec<&str> = text.split('\n').collect();
        let mut last = 0;
        for (i, l) in p.lines.iter().enumerate() {
            for r in l.runs.iter().filter(|r| r.flags & (crate::markdown::MARK | crate::markdown::IMAGE) == 0) {
                let Some(link) = r.link.as_deref() else { continue };
                let leads = match dest(link) {
                    Some(d) => {
                        let note = split(d).0;
                        !note.is_empty() && find(note, dir, scope).is_some_and(|f| f == me)
                    }
                    None => {
                        let plain = !link.starts_with('#') && !link.contains("://") && !link.starts_with("mailto:");
                        plain && matches!(crate::link::target(link, dir, home, crate::link::look), Target::Markdown(f, _) if f == me)
                    }
                };
                if leads && last != i + 1 {
                    last = i + 1;
                    let words = around(lines.get(i).copied().unwrap_or_default(), r.range.start);
                    out.push(Back { file: file.clone(), line: i + 1, at: p.starts[i] + r.range.start, words });
                }
            }
        }
        if out.len() > 500 {
            break;
        }
    }
    out
}

/// The words of a line near the place `at` (in UTF-16 units) where a link starts, on one line of at most 56 letters.
fn around(line: &str, at: usize) -> String {
    let (mut units, mut col) = (0usize, 0usize);
    for c in line.chars() {
        if units >= at {
            break;
        }
        units += c.len_utf16();
        col += 1;
    }
    let all: Vec<char> = line.trim_end().chars().collect();
    let from = col.saturating_sub(16).min(all.len());
    let to = (from + 56).min(all.len());
    let words: String = all[from..to].iter().collect();
    format!("{}{}{}", if from > 0 { "…" } else { "" }, words.trim(), if to < all.len() { "…" } else { "" })
}

/// One wiki link that renaming a note would correct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    /// The file it is in, as it will be named once the note is renamed.
    pub file: PathBuf,
    /// Counting from 1.
    pub line: usize,
    /// Where it stands in the file, in bytes.
    pub at: std::ops::Range<usize>,
    pub before: String,
    pub after: String,
}

/// The wiki links that lead to `old`, and what each becomes when it is named
/// `new`. Only the name in a link changes: its heading, its words and the
/// folders written before it stay. Nothing is changed by this.
pub fn fixes(old: &Path, new: &Path, scope: &Scope, extras: crate::markdown::Extras, read: &dyn Fn(&Path) -> Option<String>) -> Vec<Fix> {
    let file_name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    if key(&stem(old)) == key(&stem(new)) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for file in &scope.notes {
        let Some(text) = read(file) else { continue };
        if !text.contains("[[") {
            continue;
        }
        let dir = file.parent().unwrap_or(Path::new("/"));
        for (at, dest) in crate::markdown::wiki_links(&text, extras) {
            let (note, _) = split(&dest);
            if note.is_empty() || find(note, dir, scope).as_deref() != Some(old) {
                continue;
            }
            let Some(whole) = text.get(at.clone()) else { continue };
            let Some(inner) = whole.strip_prefix("[[").and_then(|w| w.strip_suffix("]]")) else { continue };
            // What is written before `#` and `|` is the name.
            let end = inner.find(['#', '|']).unwrap_or(inner.len());
            let written = &inner[..end];
            let name = written.trim();
            let lead = &written[..written.len() - written.trim_start().len()];
            let trail = &written[written.trim_end().len()..];
            let folders = name.rfind('/').map_or("", |i| &name[..=i]);
            let last = &name[folders.len()..];
            let renamed = if is_markdown(Path::new(last)) { file_name(new) } else { stem(new) };
            let changed = format!("[[{lead}{folders}{renamed}{trail}{}]]", &inner[end..]);
            let line = text[..at.start].matches('\n').count() + 1;
            let file = if file == old { new.to_owned() } else { file.clone() };
            out.push(Fix { file, line, at, before: whole.to_owned(), after: changed });
        }
    }
    out
}

/// A text with fixes put in, when each is still as it was. The fixes that are
/// not, because the file changed since, are not made.
pub fn mended(text: &str, fixes: &[&Fix]) -> (String, usize) {
    let mut sorted: Vec<&&Fix> = fixes.iter().collect();
    sorted.sort_by_key(|f| std::cmp::Reverse(f.at.start));
    let (mut out, mut made) = (text.to_owned(), 0);
    for f in sorted {
        if out.get(f.at.clone()) == Some(f.before.as_str()) {
            out.replace_range(f.at.clone(), &f.after);
            made += 1;
        }
    }
    (out, made)
}

/// The bytes of a file with fixes put in, in the file's own encoding, with its
/// line ends and byte order mark as they were. `Ok(None)` when no fix still
/// fits, and the reason when the file is not text that is written back the same.
pub fn mend_bytes(bytes: &[u8], fixes: &[&Fix]) -> Result<Option<Vec<u8>>, String> {
    let (form, text) = crate::encoding::detect(bytes).ok_or("it is not text")?;
    let (fixed, made) = mended(&text, fixes);
    if made == 0 {
        return Ok(None);
    }
    form.encode(&fixed).map(Some).map_err(|c| format!("its encoding can’t hold “{c}”"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::Extras;

    fn scope_of(files: &[&str]) -> Scope {
        Scope { root: PathBuf::from("/w"), notes: files.iter().map(|f| PathBuf::from("/w").join(f)).collect() }
    }

    #[test]
    fn a_name_leads_to_the_note_nearest_the_file() {
        let s = scope_of(&["Alpha.md", "sub/Beta.md", "sub/deep/Gamma.md", "other/Beta.md", "My Note.markdown"]);
        let w = Path::new("/w");
        assert_eq!(find("Alpha", w, &s), Some("/w/Alpha.md".into()));
        assert_eq!(find("alpha.md", w, &s), Some("/w/Alpha.md".into()));
        assert_eq!(find("my note", w, &s), Some("/w/My Note.markdown".into()));
        assert_eq!(find("Gamma", w, &s), Some("/w/sub/deep/Gamma.md".into()));
        assert_eq!(find("deep/gamma", w, &s), Some("/w/sub/deep/Gamma.md".into()));
        // The file's own folder first, else the one nearest the root, then by name.
        assert_eq!(find("Beta", Path::new("/w/other"), &s), Some("/w/other/Beta.md".into()));
        assert_eq!(find("Beta", w, &s), Some("/w/other/Beta.md".into()));
        assert_eq!(find("Beta", Path::new("/w/sub"), &s), Some("/w/sub/Beta.md".into()));
        assert_eq!(find("Nobody", w, &s), None);
        // Never out of the folder.
        for bad in ["../Alpha", "/etc/passwd", "~/x", "a//b", "https://x.y", ""] {
            assert_eq!(find(bad, w, &s), None, "{bad}");
        }
    }

    #[test]
    fn the_folder_is_the_chosen_one_only_when_the_file_is_in_it() {
        assert_eq!(root_for(Path::new("/w/sub"), Some(Path::new("/w"))), Path::new("/w"));
        assert_eq!(root_for(Path::new("/x/sub"), Some(Path::new("/w"))), Path::new("/x/sub"));
        assert_eq!(root_for(Path::new("/x"), None), Path::new("/x"));
    }

    #[test]
    fn a_name_is_taken_from_between_the_brackets() {
        assert_eq!(split(" Note  # Some Heading "), ("Note", "Some Heading"));
        assert_eq!(split("Note"), ("Note", ""));
        assert_eq!(split("#Only"), ("", "Only"));
        assert_eq!(dest(&link(" Note#A ")), Some("Note#A"));
        assert_eq!(dest("Note"), None);
    }

    #[test]
    fn the_reader_finds_each_kind() {
        let t = "See [[Note]], [[Note#Big Part]], [[Note|my words]], [[#Here]] and `[[in code]]`.\n\n```\n[[Fenced]]\n```\n";
        let found: Vec<(&str, String)> = crate::markdown::wiki_links(t, Extras::default()).into_iter().map(|(r, d)| (&t[r], d)).collect();
        assert_eq!(found, [("[[Note]]", "Note".to_owned()), ("[[Note#Big Part]]", "Note#Big Part".to_owned()), ("[[Note|my words]]", "Note".to_owned()), ("[[#Here]]", "#Here".to_owned())]);
        let p = crate::markdown::parse(t);
        let words: Vec<(String, Option<String>)> = p.lines[0]
            .runs
            .iter()
            .filter(|r| r.flags & crate::markdown::MARK == 0 && r.link.is_some())
            .map(|r| (String::from_utf16_lossy(&t.encode_utf16().skip(r.range.start).take(r.range.len()).collect::<Vec<_>>()), r.link.as_deref().and_then(dest).map(str::to_owned)))
            .collect();
        assert_eq!(
            words,
            [
                ("Note".to_owned(), Some("Note".to_owned())),
                ("Note#Big Part".to_owned(), Some("Note#Big Part".to_owned())),
                ("my words".to_owned(), Some("Note".to_owned())),
                ("#Here".to_owned(), Some("#Here".to_owned()))
            ]
        );
        // Off, they are plain words again.
        let off = crate::markdown::parse_with(t, Extras { wiki: false, ..Extras::default() });
        assert!(off.lines[0].runs.iter().all(|r| r.link.as_deref().and_then(dest).is_none()));
    }

    fn texts<'a>(all: &'a [(&'a str, &'a str)]) -> impl Fn(&Path) -> Option<String> + 'a {
        move |p: &Path| all.iter().find(|(f, _)| Path::new("/w").join(f) == p).map(|(_, t)| (*t).to_owned())
    }

    #[test]
    fn renaming_corrects_the_name_and_nothing_else() {
        let all = [
            ("Old.md", "Me: [[Old]] and [[ old #Part | words ]]\n"),
            ("a.md", "one [[Old]]\ntwo [[Old.md#Top]] [[sub/Old]] and [[Other]] and `[[Old]]`\n"),
            ("b.md", "[[Old|the old one]] [[Older]]\n"),
            ("c.md", "no links\n"),
            ("sub/Old.md", "not this one\n"),
        ];
        let s = scope_of(&["Old.md", "a.md", "b.md", "c.md", "sub/Old.md"]);
        let read = texts(&all);
        let f = fixes(Path::new("/w/Old.md"), Path::new("/w/New.md"), &s, Extras::default(), &read);
        let got: Vec<(String, usize, &str, &str)> = f.iter().map(|f| (f.file.strip_prefix("/w").unwrap().display().to_string(), f.line, &*f.before, &*f.after)).collect();
        assert_eq!(
            got,
            [
                ("New.md".to_owned(), 1, "[[Old]]", "[[New]]"),
                ("New.md".to_owned(), 1, "[[ old #Part | words ]]", "[[ New #Part | words ]]"),
                ("a.md".to_owned(), 1, "[[Old]]", "[[New]]"),
                ("a.md".to_owned(), 2, "[[Old.md#Top]]", "[[New.md#Top]]"),
                ("b.md".to_owned(), 1, "[[Old|the old one]]", "[[New|the old one]]"),
            ]
            .map(|x| (x.0, x.1, x.2, x.3))
        );
    }

    #[test]
    fn only_a_link_that_led_to_the_note_is_corrected() {
        // `sub/Old` is the note nearest a file in sub, so a link there leads to it, and not to the top one.
        let all = [("sub/x.md", "[[Old]]\n"), ("Old.md", "a\n"), ("sub/Old.md", "b\n")];
        let s = scope_of(&["Old.md", "sub/Old.md", "sub/x.md"]);
        let read = texts(&all);
        assert!(fixes(Path::new("/w/Old.md"), Path::new("/w/New.md"), &s, Extras::default(), &read).is_empty());
        assert_eq!(fixes(Path::new("/w/sub/Old.md"), Path::new("/w/sub/New.md"), &s, Extras::default(), &read).len(), 1);
        // A change of letters only leaves every link leading where it did.
        assert!(fixes(Path::new("/w/Old.md"), Path::new("/w/old.md"), &s, Extras::default(), &read).is_empty());
    }

    #[test]
    fn a_fix_is_made_only_while_the_text_is_as_it_was() {
        let text = "a [[Old]] b [[Old]] c\n";
        let mk = |a: usize, z: usize, before: &str| Fix { file: "/w/a.md".into(), line: 1, at: a..z, before: before.into(), after: "[[New]]".into() };
        let (a, b) = (mk(2, 9, "[[Old]]"), mk(12, 19, "[[Old]]"));
        assert_eq!(mended(text, &[&a, &b]), ("a [[New]] b [[New]] c\n".to_owned(), 2));
        // The file changed since: one link moved, so it is not touched.
        assert_eq!(mended("xx a [[Old]] b [[Old]] c\n", &[&a, &b]), ("xx a [[Old]] b [[Old]] c\n".to_owned(), 0));
        assert_eq!(mended("a [[Old]] b [[Gone]] c\n", &[&a, &b]), ("a [[New]] b [[Gone]] c\n".to_owned(), 1));
    }

    #[test]
    fn a_file_is_mended_in_its_own_bytes() {
        let fix = |text: &str| {
            let at = text.find("[[Old]]").unwrap();
            Fix { file: "/w/a.md".into(), line: 1, at: at..at + 7, before: "[[Old]]".into(), after: "[[Nové]]".into() }
        };
        // UTF-8 with a byte order mark and CR LF line ends.
        let t = "\u{feff}a\r\n[[Old]] é\r\n";
        // Offsets are those of the text as read, which leaves the mark out.
        let f = fix(t.trim_start_matches('\u{feff}'));
        let out = mend_bytes(t.as_bytes(), &[&f]).unwrap().unwrap();
        assert_eq!(out, "\u{feff}a\r\n[[Nové]] é\r\n".as_bytes());
        // UTF-16 little endian with its mark.
        let t = "a\n[[Old]] é\n";
        let f = fix(t);
        let mut raw = vec![0xFF, 0xFE];
        t.encode_utf16().for_each(|u| raw.extend_from_slice(&u.to_le_bytes()));
        let mut want = vec![0xFF, 0xFE];
        "a\n[[Nové]] é\n".encode_utf16().for_each(|u| want.extend_from_slice(&u.to_le_bytes()));
        assert_eq!(mend_bytes(&raw, &[&f]).unwrap(), Some(want));
        // Windows-1252: é is one byte, and stays one.
        let raw = b"caf\xe9 and [[Old]]\n".to_vec();
        let f = fix("caf\u{e9} and [[Old]]\n");
        assert_eq!(mend_bytes(&raw, &[&f]).unwrap(), Some(b"caf\xe9 and [[Nov\xe9]]\n".to_vec()));
        // Nothing fits any more, or it is not text: nothing is written.
        assert_eq!(mend_bytes(b"no links\n", &[&f]).unwrap(), None);
        assert!(mend_bytes(&[0, 159, 146, 0, 0, 1], &[&f]).is_err());
    }

    #[test]
    fn files_that_link_here_are_listed_by_line() {
        let all = [
            ("Me.md", "self [[Me]]\n"),
            ("a.md", "# A\n\nSee [[Me]] and [[Me#x]] here.\nAnd [other](Me.md).\n"),
            ("b.md", "[[Someone]] `[[Me]]` [web](https://example.com/Me.md)\n"),
            ("sub/c.md", "[up](../Me.md) and [[ME|me]]\n"),
        ];
        let s = scope_of(&["Me.md", "a.md", "b.md", "sub/c.md"]);
        let read = texts(&all);
        let got: Vec<(String, usize)> =
            backlinks(Path::new("/w/Me.md"), &s, Path::new("/home/x"), &read).into_iter().map(|b| (b.file.strip_prefix("/w").unwrap().display().to_string(), b.line)).collect();
        assert_eq!(got, [("a.md".to_owned(), 3), ("sub/c.md".to_owned(), 1)]);
        // The words shown are those around the link, not the start of a long line.
        let long = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do [[Me]] eiusmod tempor incididunt ut labore et dolore magna aliqua";
        let all = [("a.md", long)];
        let b = backlinks(Path::new("/w/Me.md"), &scope_of(&["Me.md", "a.md"]), Path::new("/home/x"), &texts(&all));
        assert_eq!(b[0].words, "…elit, sed do [[Me]] eiusmod tempor incididunt ut labore…");
        assert_eq!(around("short [[Me]]", 6), "short [[Me]]");
    }
}
