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
}

/// What is at a path on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Nothing,
    Folder,
    /// A file, and whether it is marked as a program.
    File {
        runs: bool,
    },
}

/// What is at `p` on disk, links followed.
pub fn look(p: &Path) -> Found {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(p) {
        Err(_) => Found::Nothing,
        Ok(m) if m.is_dir() => Found::Folder,
        Ok(m) => Found::File { runs: m.permissions().mode() & 0o111 != 0 },
    }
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
];

/// What a file that runs is, in words, or `None` for a document.
pub fn program(p: &Path, runs: bool) -> Option<&'static str> {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if let Some(what) = ext.as_deref().and_then(|e| PROGRAMS.iter().find(|(x, _)| *x == e)) {
        return Some(what.1);
    }
    // A file marked as a program runs in Terminal when it is opened.
    (runs && !is_markdown(p)).then_some("a program")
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
pub fn target(link: &str, dir: &Path, home: &Path, look: impl Fn(&Path) -> Found) -> Target {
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
    let mut found = look(&path);
    // `[notes](notes)` means notes.md, as on GitHub's wikis.
    if found == Found::Nothing && path.extension().is_none() && !folder {
        path.set_extension("md");
        found = look(&path);
    }
    let name = percent_decode(name);
    // An app is a folder to the disk, so programs are found first.
    if found != Found::Nothing {
        if let Some(what) = program(&path, found == Found::File { runs: true }) {
            return Target::Program(path, what);
        }
    }
    match found {
        Found::Folder => Target::Folder(path),
        Found::File { .. } if is_markdown(&path) => Target::Markdown(path, name),
        Found::File { .. } => Target::File(path),
        Found::Nothing if is_markdown(&path) && !folder => Target::NewMarkdown(path),
        Found::Nothing => Target::Missing(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(p: &Path) -> Found {
        let s = p.to_str().unwrap();
        if s.contains("gone") {
            Found::Nothing
        } else if s.ends_with("/docs") || s.ends_with("/docs/") || s.ends_with(".app") || s.ends_with("Tools") {
            Found::Folder
        } else if s.ends_with("/run") || s.ends_with("/marked.md") {
            Found::File { runs: true }
        } else if s.ends_with("/notes") {
            Found::Nothing
        } else {
            Found::File { runs: false }
        }
    }

    fn t(link: &str) -> Target {
        target(link, Path::new("/w/d"), Path::new("/Users/me"), disk)
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn web_mail_and_headings() {
        assert_eq!(t("https://example.com/a"), Target::Web("https://example.com/a".into()));
        assert_eq!(t("HTTP://example.com"), Target::Web("HTTP://example.com".into()));
        assert_eq!(t("mailto:a@b.c"), Target::Web("mailto:a@b.c".into()));
        assert_eq!(t("#two%20words"), Target::Heading("two words".into()));
    }

    #[test]
    fn other_schemes_are_refused() {
        assert_eq!(t("javascript:alert(1)"), Target::Refused);
        assert_eq!(t("JavaScript:alert(1)"), Target::Refused);
        assert_eq!(t("vnc://host"), Target::Refused);
        assert_eq!(t("file://server/share/a.pdf"), Target::Refused);
        assert_eq!(t("http:no-slashes"), Target::Refused);
        assert_eq!(t(""), Target::Refused);
        assert_eq!(t("?x"), Target::Refused);
    }

    #[test]
    fn markdown_opens_here_relative_to_the_file() {
        assert_eq!(t("other.md#a%20b"), Target::Markdown(p("/w/d/other.md"), "a b".into()));
        assert_eq!(t("../up/Notes.MARKDOWN"), Target::Markdown(p("/w/d/../up/Notes.MARKDOWN"), String::new()));
        assert_eq!(t("notes"), Target::Markdown(p("/w/d/notes.md"), String::new()));
        // Marked as a program, but a Markdown file is only read.
        assert_eq!(t("marked.md"), Target::Markdown(p("/w/d/marked.md"), String::new()));
        assert_eq!(t("gone.md"), Target::NewMarkdown(p("/w/d/gone.md")));
        assert_eq!(t("gone"), Target::NewMarkdown(p("/w/d/gone.md")));
    }

    #[test]
    fn other_files_open_in_their_own_app() {
        assert_eq!(t("paper%20one.pdf"), Target::File(p("/w/d/paper one.pdf")));
        assert_eq!(t("pics/cat.jpg?raw=1"), Target::File(p("/w/d/pics/cat.jpg")));
        assert_eq!(t("/etc/hosts"), Target::File(p("/etc/hosts")));
        assert_eq!(t("~/Desktop/a.png"), Target::File(p("/Users/me/Desktop/a.png")));
        assert_eq!(t("file:///tmp/a%20b.txt"), Target::File(p("/tmp/a b.txt")));
        assert_eq!(t("file://localhost/tmp/x.csv"), Target::File(p("/tmp/x.csv")));
        assert_eq!(t("<x.txt>".trim_matches(['<', '>'])), Target::File(p("/w/d/x.txt")));
    }

    #[test]
    fn folders_and_missing_files() {
        assert_eq!(t("docs"), Target::Folder(p("/w/d/docs")));
        assert_eq!(t("docs/"), Target::Folder(p("/w/d/docs/")));
        assert_eq!(t("~/Tools"), Target::Folder(p("/Users/me/Tools")));
        assert_eq!(t("gone.pdf"), Target::Missing(p("/w/d/gone.pdf")));
        assert_eq!(t("gone/"), Target::Missing(p("/w/d/gone/")));
    }

    #[test]
    fn programs_and_scripts_say_what_they_are() {
        assert_eq!(t("Some.app"), Target::Program(p("/w/d/Some.app"), "an app"));
        assert_eq!(t("go.command"), Target::Program(p("/w/d/go.command"), "a shell script"));
        assert_eq!(t("x.SH"), Target::Program(p("/w/d/x.SH"), "a shell script"));
        assert_eq!(t("a.scpt"), Target::Program(p("/w/d/a.scpt"), "an AppleScript"));
        assert_eq!(t("setup.pkg"), Target::Program(p("/w/d/setup.pkg"), "an installer"));
        assert_eq!(t("run"), Target::Program(p("/w/d/run"), "a program"));
        assert_eq!(t("file:///w/d/go.command"), Target::Program(p("/w/d/go.command"), "a shell script"));
        // Missing ones say they are missing, not what they would be.
        assert_eq!(t("gone.app"), Target::Missing(p("/w/d/gone.app")));
    }

    #[test]
    fn what_runs() {
        assert_eq!(program(Path::new("a.pdf"), false), None);
        assert_eq!(program(Path::new("a.pdf"), true), Some("a program"));
        assert_eq!(program(Path::new("a.md"), true), None);
        assert_eq!(program(Path::new("tool"), true), Some("a program"));
        assert_eq!(program(Path::new("x.py"), false), Some("a Python script"));
    }

    #[test]
    fn decodes_percents() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
        assert_eq!(percent_decode("%C3%A9"), "é");
    }
}
