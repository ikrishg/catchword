//! Where a link in a file leads, decided without opening anything.

use crate::find::is_markdown;
use std::path::{Path, PathBuf};

/// What a link leads to, and so what following it does.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// A web or mail address, opened by the Mac.
    Web(String),
    /// A heading in this file, by its name.
    Heading(String),
    /// A Markdown file, opened here, and the heading to go to in it.
    Markdown(PathBuf, String),
    /// A Markdown file that isn't there, which can be made.
    NewMarkdown(PathBuf),
    /// A folder, shown in Finder.
    Folder(PathBuf),
    /// Any other file, opened in its own app.
    File(PathBuf),
    /// A file that runs when it is opened, and what it is in words.
    Program(PathBuf, &'static str),
    /// A file or folder that isn't there.
    Missing(PathBuf),
    /// A link of a kind that is never followed, such as `javascript:`.
    Refused,
    /// A name in double brackets, in a file that is in no folder to look in.
    NoFolder,
}

/// What is at a path on disk, found by following links and aliases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// Where the path really leads, with links, aliases and `..` gone.
    pub real: PathBuf,
    pub folder: bool,
    /// Marked as a program.
    pub runs: bool,
    /// An app or other package, or inside one.
    pub package: bool,
}

/// What is at `p`, or `None` when nothing is. `resolve` follows aliases, and
/// `is_package` says whether a folder is an app or other package.
pub fn look_with(p: &Path, resolve: impl Fn(&Path) -> PathBuf, is_package: impl Fn(&Path) -> bool) -> Option<Seen> {
    use std::os::unix::fs::PermissionsExt;
    let real = std::fs::canonicalize(resolve(p)).ok()?;
    let m = std::fs::metadata(&real).ok()?;
    let package = real.ancestors().any(|a| ran_by_name(a) || a.is_dir() && is_package(a));
    Some(Seen { folder: m.is_dir(), runs: !m.is_dir() && m.permissions().mode() & 0o111 != 0, package, real })
}

/// What is at `p`, with symbolic links followed; a folder is taken as a
/// package when it has the `Contents` of one.
pub fn look(p: &Path) -> Option<Seen> {
    look_with(p, Path::to_path_buf, |d| d.join("Contents/Info.plist").exists() || d.join("Contents/MacOS").is_dir())
}

/// Kinds of file that open as documents, in apps that do not run them. Any
/// other kind asks first.
const DOCUMENTS: &[&str] = &[
    "txt", "text", "rtf", "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "ico", "csv", "tsv", "json", "xml", "yaml", "yml", "toml", "log", "tex", "bib", "mp3",
    "m4a", "aac", "wav", "aiff", "flac", "mp4", "m4v", "mov", "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp", "epub", "pages", "numbers", "key",
];

fn ext(p: &Path) -> Option<String> {
    p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

fn ran_by_name(p: &Path) -> bool {
    ext(p).is_some_and(|e| PROGRAMS.iter().any(|(x, _)| *x == e))
}

/// Files that run something when they are opened, with what they are.
/// Some are folders to the disk, such as apps.
const PROGRAMS: &[(&str, &str)] = &[
    ("app", "an app"),
    ("command", "a shell script"),
    ("tool", "a shell script"),
    ("sh", "a shell script"),
    ("bash", "a shell script"),
    ("zsh", "a shell script"),
    ("csh", "a shell script"),
    ("ksh", "a shell script"),
    ("fish", "a shell script"),
    ("terminal", "a Terminal settings file, which can run commands"),
    ("term", "a Terminal file, which can run commands"),
    ("bashrc", "a shell script"),
    ("profile", "a shell script"),
    ("xpc", "a helper program"),
    ("appex", "an app extension"),
    ("framework", "a library of code"),
    ("systemextension", "a system extension"),
    ("mdimporter", "a Spotlight plug-in"),
    ("service", "a service"),
    ("wflow", "an Automator workflow"),
    ("dmg", "a disk image, which can hold programs"),
    ("scpt", "an AppleScript"),
    ("scptd", "an AppleScript"),
    ("applescript", "an AppleScript"),
    ("workflow", "an Automator workflow"),
    ("action", "an Automator action"),
    ("shortcut", "a shortcut"),
    ("py", "a Python script"),
    ("pyw", "a Python script"),
    ("rb", "a Ruby script"),
    ("pl", "a Perl script"),
    ("php", "a PHP script"),
    ("js", "a JavaScript file"),
    ("jar", "a Java program"),
    ("pkg", "an installer"),
    ("mpkg", "an installer"),
    ("prefpane", "a settings pane"),
    ("saver", "a screen saver"),
    ("qlgenerator", "a Quick Look plug-in"),
    ("kext", "a system extension"),
    ("plugin", "a plug-in"),
    ("bundle", "a plug-in"),
    ("osax", "a scripting addition"),
    ("dylib", "a library of code"),
    ("fileloc", "a link to a file, which may be a program"),
    ("inetloc", "a link, which may lead to a program"),
    ("webloc", "a link, which may lead to a program"),
    ("exe", "a Windows program"),
    ("bat", "a Windows script"),
    ("cmd", "a Windows script"),
    ("ps1", "a PowerShell script"),
    // These open in the browser, where their scripts run.
    ("html", "a web page, which runs scripts in the browser"),
    ("htm", "a web page, which runs scripts in the browser"),
    ("xhtml", "a web page, which runs scripts in the browser"),
    ("svg", "a drawing that can run scripts in the browser"),
];

/// What a file is in words when it must ask before it is opened, or `None`
/// for a document that opens in its own app without a question.
pub fn program(seen: &Seen) -> Option<&'static str> {
    let p = &seen.real;
    if let Some(what) = ext(p).and_then(|e| PROGRAMS.iter().find(|(x, _)| *x == e)) {
        return Some(what.1);
    }
    if seen.package {
        return Some("an app or a package, or inside one");
    }
    if seen.runs {
        // A file marked as a program runs in Terminal when it is opened.
        return (!is_markdown(p)).then_some("a program");
    }
    if seen.folder || is_markdown(p) || ext(p).is_some_and(|e| DOCUMENTS.contains(&&*e)) {
        return None;
    }
    Some("a kind of file Catchword doesn’t know, which may run something")
}

/// `%20` and the like as the characters they stand for.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether the link starts with a scheme such as `https:` or `javascript:`.
fn scheme(link: &str) -> Option<&str> {
    let (s, _) = link.split_once(':')?;
    let mut c = s.chars();
    (s.len() > 1 && c.next()?.is_ascii_alphabetic() && c.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))).then_some(s)
}

/// Where `link`, in a file in folder `dir`, leads. `home` stands for `~`, and
/// `look` says what is on disk.
pub fn target(link: &str, dir: &Path, home: &Path, look: impl Fn(&Path) -> Option<Seen>) -> Target {
    target_in(link, dir, home, look, None)
}

/// The same, with the notes a name in double brackets may lead to. Without
/// them, such a name leads nowhere, since there is no folder to look in.
pub fn target_in(link: &str, dir: &Path, home: &Path, look: impl Fn(&Path) -> Option<Seen>, notes: Option<&crate::wiki::Scope>) -> Target {
    if let Some(name) = crate::wiki::dest(link) {
        return crate::wiki::target(name, dir, home, notes, &look);
    }
    let link = link.trim();
    let lower = link.to_ascii_lowercase();
    if let Some(slug) = link.strip_prefix('#') {
        return Target::Heading(percent_decode(slug));
    }
    let local = match scheme(link).map(str::to_ascii_lowercase).as_deref() {
        Some("http" | "https") if lower.contains("://") => return Target::Web(link.to_owned()),
        Some("mailto") => return Target::Web(link.to_owned()),
        // A file address, `file:///…` or `file://localhost/…`.
        Some("file") => match link[5..].strip_prefix("//") {
            Some(rest) if rest.starts_with('/') => rest,
            Some(rest) if rest.to_ascii_lowercase().starts_with("localhost/") => &rest[9..],
            _ => return Target::Refused,
        },
        Some(_) => return Target::Refused,
        None => link,
    };
    let (file, name) = local.split_once('#').unwrap_or((local, ""));
    let file = file.split_once('?').map_or(file, |f| f.0);
    if file.is_empty() {
        return Target::Refused;
    }
    let file = percent_decode(file);
    let mut path = match file.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => dir.join(&file),
    };
    let folder = file.ends_with('/');
    let mut seen = look(&path);
    // `[notes](notes)` means notes.md, as on GitHub's wikis.
    if seen.is_none() && path.extension().is_none() && !folder {
        path.set_extension("md");
        seen = look(&path);
    }
    let name = percent_decode(name);
    let Some(mut seen) = seen else {
        return if is_markdown(&path) && !folder { Target::NewMarkdown(path) } else { Target::Missing(path) };
    };
    // A path written through an app, such as `Some.app/Contents/..`, asks
    // wherever it ends up.
    seen.package |= path.ancestors().any(ran_by_name);
    match program(&seen) {
        Some(what) => Target::Program(seen.real, what),
        None if seen.folder => Target::Folder(seen.real),
        None if is_markdown(&seen.real) => Target::Markdown(seen.real, name),
        None => Target::File(seen.real),
    }
}

/// A link in a file that leads nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// Where its words start, counted in UTF-16 units from the start of the text.
    pub at: usize,
    /// The line it is on, counting from 1.
    pub line: usize,
    pub words: String,
    pub link: String,
    pub why: String,
}

/// The links of a Markdown text that lead nowhere: to a heading, note or file
/// that is not there, or to a heading that is not in the file it names, or of a
/// kind that is never followed. Addresses on the web are not looked at, since
/// that would fetch them. `look` says what is on disk and `read` gives the
/// text of a Markdown file.
pub fn broken(text: &str, dir: &Path, home: &Path, look: &dyn Fn(&Path) -> Option<Seen>, read: &dyn Fn(&Path) -> Option<String>) -> Vec<Broken> {
    broken_in(text, dir, home, look, read, None)
}

/// The same, with the notes a name in double brackets may lead to.
pub fn broken_in(text: &str, dir: &Path, home: &Path, look: &dyn Fn(&Path) -> Option<Seen>, read: &dyn Fn(&Path) -> Option<String>, scope: Option<&crate::wiki::Scope>) -> Vec<Broken> {
    use crate::markdown::{Marker, parse};
    let p = parse(text);
    let u: Vec<u16> = text.encode_utf16().collect();
    let slugs = crate::html::slugs(&p.headings);
    let notes: Vec<&str> = p.lines.iter().filter_map(|l| if let Some(Marker::Note(n)) = &l.marker { Some(n.as_str()) } else { None }).collect();
    let mut others: std::collections::HashMap<PathBuf, Vec<String>> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for (i, l) in p.lines.iter().enumerate() {
        for r in &l.runs {
            // A picture is not a link to follow; the file list says pictures are not looked at.
            let Some(link) = r.link.as_deref().filter(|_| r.flags & (crate::markdown::MARK | crate::markdown::IMAGE) == 0) else { continue };
            let why = match target_in(link, dir, home, look, scope) {
                Target::Heading(n) if n.is_empty() || n.starts_with("eq-") => None,
                Target::Heading(n) => match n.strip_prefix("fn-") {
                    Some(note) => (!notes.contains(&note)).then(|| "No footnote has that name".to_owned()),
                    None => (!slugs.contains(&n.to_lowercase())).then(|| "No heading has that name".to_owned()),
                },
                Target::NewMarkdown(path) | Target::Missing(path) => Some(format!("{} isn’t there", path.file_name().unwrap_or_default().to_string_lossy())),
                Target::Markdown(path, name) if !name.is_empty() && !name.starts_with("eq-") && !name.starts_with("fn-") => {
                    let names = others.entry(path.clone()).or_insert_with(|| {
                        let t = read(&path).unwrap_or_default();
                        crate::html::slugs(&parse(&t).headings)
                    });
                    (!names.contains(&name.to_lowercase())).then(|| format!("{} has no heading of that name", path.file_name().unwrap_or_default().to_string_lossy()))
                }
                Target::Refused => Some("A link of this kind is never followed".to_owned()),
                Target::NoFolder => Some("A name in double brackets needs a file that is saved in a folder".to_owned()),
                _ => None,
            };
            if let Some(why) = why {
                let at = p.starts[i] + r.range.start;
                let words = String::from_utf16_lossy(&u[at.min(u.len())..(p.starts[i] + r.range.end).min(u.len())]);
                out.push(Broken { at, line: i + 1, words, link: link.to_owned(), why });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A folder of real files: a document, an app, scripts, links.
    fn place(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("catchword-link-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("w/docs")).unwrap();
        fs::create_dir_all(d.join("w/Some.app/Contents/MacOS")).unwrap();
        fs::write(d.join("w/Some.app/Contents/Info.plist"), "").unwrap();
        fs::create_dir_all(d.join("w/Plain.bundle")).unwrap();
        for f in ["other.md", "notes.md", "paper one.pdf", "x.term", "go.command", "a.scpt", "setup.pkg", "data.xyz", "noext", "pic.png", "page.html", "old.HTM", "art.svg"] {
            fs::write(d.join("w").join(f), "x").unwrap();
        }
        for f in ["run", "marked.md"] {
            fs::write(d.join("w").join(f), "#!/bin/sh\n").unwrap();
            fs::set_permissions(d.join("w").join(f), fs::Permissions::from_mode(0o755)).unwrap();
        }
        symlink(d.join("w/Some.app"), d.join("w/guide.txt")).unwrap();
        symlink(d.join("w/run"), d.join("w/readme.md")).unwrap();
        symlink(d.join("w/other.md"), d.join("w/alias.md")).unwrap();
        fs::canonicalize(d.join("w")).unwrap()
    }

    fn t(w: &Path, link: &str) -> Target {
        target(link, w, Path::new("/Users/me"), look)
    }

    #[test]
    fn web_mail_headings_and_refused() {
        let w = Path::new("/nowhere");
        assert_eq!(t(w, "https://example.com/a"), Target::Web("https://example.com/a".into()));
        assert_eq!(t(w, "HTTP://example.com"), Target::Web("HTTP://example.com".into()));
        assert_eq!(t(w, "mailto:a@b.c"), Target::Web("mailto:a@b.c".into()));
        assert_eq!(t(w, "#two%20words"), Target::Heading("two words".into()));
        for bad in ["javascript:alert(1)", "JavaScript:x", "vnc://host", "file://server/a.pdf", "http:no-slashes", "", "?x"] {
            assert_eq!(t(w, bad), Target::Refused, "{bad}");
        }
    }

    #[test]
    fn documents_folders_and_missing() {
        let w = place("docs");
        assert_eq!(t(&w, "other.md#a%20b"), Target::Markdown(w.join("other.md"), "a b".into()));
        assert_eq!(t(&w, "notes"), Target::Markdown(w.join("notes.md"), String::new()));
        assert_eq!(t(&w, "alias.md"), Target::Markdown(w.join("other.md"), String::new()));
        // Marked as a program, but a Markdown file is only read.
        assert_eq!(t(&w, "marked.md"), Target::Markdown(w.join("marked.md"), String::new()));
        assert_eq!(t(&w, "paper%20one.pdf"), Target::File(w.join("paper one.pdf")));
        assert_eq!(t(&w, "pic.png?raw=1"), Target::File(w.join("pic.png")));
        assert_eq!(t(&w, &format!("file://{}/pic.png", w.display())), Target::File(w.join("pic.png")));
        assert_eq!(t(&w, "docs/"), Target::Folder(w.join("docs")));
        assert_eq!(t(&w, "docs/../docs"), Target::Folder(w.join("docs")));
        assert_eq!(t(&w, "gone.md"), Target::NewMarkdown(w.join("gone.md")));
        assert_eq!(t(&w, "gone"), Target::NewMarkdown(w.join("gone.md")));
        assert_eq!(t(&w, "gone.pdf"), Target::Missing(w.join("gone.pdf")));
        assert_eq!(t(&w, "gone/"), Target::Missing(w.join("gone/")));
        assert_eq!(t(&w, "gone.app"), Target::Missing(w.join("gone.app")));
        assert_eq!(target("~/x.pdf", &w, &w, look), Target::Missing(w.join("x.pdf")));
    }

    #[test]
    fn programs_ask_and_say_what_they_are() {
        let w = place("programs");
        let asks = |link: &str| match t(&w, link) {
            Target::Program(p, what) => (p, what),
            other => panic!("{link} did not ask: {other:?}"),
        };
        assert_eq!(asks("Some.app"), (w.join("Some.app"), "an app"));
        assert_eq!(asks("go.command"), (w.join("go.command"), "a shell script"));
        assert_eq!(asks("a.scpt").1, "an AppleScript");
        assert_eq!(asks("setup.pkg").1, "an installer");
        assert_eq!(asks("x.term").1, "a Terminal file, which can run commands");
        assert_eq!(asks("run").1, "a program");
        // Through an app and back out still asks.
        assert_eq!(asks("Some.app/Contents/..").0, w.join("Some.app"));
        assert_eq!(asks("Some.app/Contents/MacOS").1, "an app or a package, or inside one");
        // Links are judged by where they lead, not by their names.
        assert_eq!(asks("guide.txt"), (w.join("Some.app"), "an app"));
        assert_eq!(asks("readme.md"), (w.join("run"), "a program"));
        // Unknown kinds ask; so does a package that only Finder knows.
        assert_eq!(asks("data.xyz").1, "a kind of file Catchword doesn’t know, which may run something");
        assert_eq!(asks("noext").1, "a kind of file Catchword doesn’t know, which may run something");
        assert_eq!(asks("Plain.bundle").1, "a plug-in");
        // Pages and drawings open in the browser and run scripts there.
        assert_eq!(asks("page.html"), (w.join("page.html"), "a web page, which runs scripts in the browser"));
        assert_eq!(asks("old.HTM#top").1, "a web page, which runs scripts in the browser");
        assert_eq!(asks("art.svg").1, "a drawing that can run scripts in the browser");
        assert!(matches!(t(&w, "pic.png"), Target::File(_)));
    }

    #[test]
    fn calculator_through_its_contents_asks() {
        let calc = Path::new("/System/Applications/Calculator.app");
        if calc.exists() {
            assert!(matches!(t(Path::new("/System/Applications"), "Calculator.app/Contents/.."), Target::Program(..)));
            assert!(matches!(t(Path::new("/"), "/System/Applications/Calculator.app/Contents/Info.plist"), Target::Program(..)));
        }
    }

    #[test]
    fn decodes_percents() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
        assert_eq!(percent_decode("%C3%A9"), "é");
    }

    #[test]
    fn links_that_lead_nowhere_are_listed() {
        let w = place("broken");
        let text = "# One\n\nGood [a](#one) and [b](other.md) and [c](https://example.com) and [d](#fn-n)[^n].\n\nBad [e](#nope), [f](gone.pdf), [g](other.md#zzz), [h](javascript:x), [i](#fn-zz).\n\n[^n]: A note.\n";
        let read = |p: &Path| fs::read_to_string(p).ok();
        let b = broken(text, &w, Path::new("/Users/me"), &look, &read);
        let words: Vec<(&str, &str)> = b.iter().map(|b| (b.words.as_str(), b.why.as_str())).collect();
        assert_eq!(
            words,
            [
                ("e", "No heading has that name"),
                ("f", "gone.pdf isn’t there"),
                ("g", "other.md has no heading of that name"),
                ("h", "A link of this kind is never followed"),
                ("i", "No footnote has that name")
            ]
        );
        assert!(b.iter().all(|b| b.line == 5));
        // Where each starts: the words, in the text.
        let u: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16_lossy(&u[b[0].at..b[0].at + 1]), "e");
    }

    #[test]
    fn a_picture_is_not_a_broken_link() {
        let w = place("pictures");
        let text = "![a](gone.png) ![b](data:image/png;base64,AA) [c](gone.pdf)\n";
        let b = broken(text, &w, Path::new("/Users/me"), &look, &|p: &Path| fs::read_to_string(p).ok());
        assert_eq!(b.iter().map(|b| b.words.as_str()).collect::<Vec<_>>(), ["c"]);
    }
}
