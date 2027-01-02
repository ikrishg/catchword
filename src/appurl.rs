//! The ways another program names a file for Catchword: `file.md:20` on the
//! command line, and a `catchword://open?path=…&line=20` link. Both only ever
//! say which file to show and where. Nothing here writes to a file.

use crate::find::is_markdown;
use crate::link::look;
use std::path::{Path, PathBuf};

/// The start of every link Catchword answers to.
pub const SCHEME: &str = "catchword";

/// A file to show, and the line to show it at (the first line is 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub path: PathBuf,
    pub line: Option<usize>,
}

/// Splits `name:20` or `name:20:5` into the name and the line. A name that is
/// really there, colon and all, is taken whole. The column is not used.
pub fn split_line(arg: &str, exists: impl Fn(&str) -> bool) -> (String, Option<usize>) {
    if exists(arg) {
        return (arg.to_owned(), None);
    }
    let digits = |s: &str| !s.is_empty() && s.len() < 10 && s.bytes().all(|b| b.is_ascii_digit());
    let mut name = arg;
    let mut numbers = Vec::new();
    while numbers.len() < 2 {
        match name.rsplit_once(':') {
            Some((rest, n)) if digits(n) && !rest.is_empty() => {
                numbers.push(n.parse::<usize>().unwrap_or(0));
                name = rest;
            }
            _ => break,
        }
    }
    // `name:line:column` gives column first, as it was read from the end.
    let line = numbers.last().copied().filter(|n| *n > 0);
    (name.to_owned(), line)
}

/// A piece of a link, with everything but letters, digits and `-._~/` written as `%XX`.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What `encode` made, or `None` if it is not written that way or is not text.
pub fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok().filter(|_| hex.bytes().all(|h| h.is_ascii_hexdigit()))?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The link that shows a file, at a line if one is given.
pub fn link(path: &Path, line: Option<usize>) -> String {
    let mut s = format!("{SCHEME}://open?path={}", encode(&path.to_string_lossy()));
    if let Some(n) = line.filter(|n| *n > 0) {
        s.push_str(&format!("&line={n}"));
    }
    s
}

/// Reads a `catchword://open?path=/a/b.md&line=20` link. `open` is the only
/// thing a link can ask for; any other word after the scheme is refused.
pub fn parse(url: &str) -> Result<Spot, String> {
    let (scheme, rest) = url.split_once("://").ok_or("That is not a Catchword link.")?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return Err("That is not a Catchword link.".into());
    }
    let rest = rest.split_once('#').map_or(rest, |(a, _)| a);
    let (what, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !what.trim_end_matches('/').eq_ignore_ascii_case("open") {
        return Err("A Catchword link can only open a file.".into());
    }
    let (mut path, mut line) = (None, None);
    for part in query.split('&') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k {
            "path" => path = Some(decode(v).ok_or("The link’s file name is not written properly.")?),
            "line" => line = v.parse::<usize>().ok().filter(|n| *n > 0),
            _ => {}
        }
    }
    let path = path.filter(|p| !p.is_empty()).ok_or("The link does not say which file.")?;
    if !path.starts_with('/') || path.contains('\0') {
        return Err("The link has to give the whole path of the file.".into());
    }
    Ok(Spot { path: PathBuf::from(path), line })
}

/// Whether a link may show this file, and if so the file itself with links
/// followed. A link shows Markdown and plain text files that are there, never
/// a folder, a program or anything else.
pub fn allowed(path: &Path) -> Result<PathBuf, String> {
    let seen = look(path).ok_or("There is no file there.")?;
    if seen.folder {
        return Err("A Catchword link shows a file, not a folder.".into());
    }
    if seen.runs || seen.package {
        return Err("A Catchword link does not open programs.".into());
    }
    let text = |p: &Path| is_markdown(p) || p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "txt" | "text"));
    if !(text(path) && text(&seen.real)) {
        return Err("A Catchword link shows Markdown and text files only.".into());
    }
    Ok(seen.real)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn a_line_follows_the_name() {
        assert_eq!(split_line("notes.md:20", none), ("notes.md".into(), Some(20)));
        assert_eq!(split_line("notes.md:20:7", none), ("notes.md".into(), Some(20)));
        assert_eq!(split_line("notes.md", none), ("notes.md".into(), None));
        assert_eq!(split_line("dir/a.md:1", none), ("dir/a.md".into(), Some(1)));
    }

    #[test]
    fn a_name_that_is_there_is_taken_whole() {
        assert_eq!(split_line("a:20.md", none), ("a:20.md".into(), None));
        assert_eq!(split_line("odd:20", |s| s == "odd:20"), ("odd:20".into(), None));
    }

    #[test]
    fn a_line_that_means_nothing_is_not_one() {
        assert_eq!(split_line("a.md:0", none), ("a.md".into(), None));
        assert_eq!(split_line("a.md:", none), ("a.md:".into(), None));
        assert_eq!(split_line("a.md:x", none), ("a.md:x".into(), None));
        assert_eq!(split_line(":20", none), (":20".into(), None));
        assert_eq!(split_line("a.md:99999999999", none), ("a.md:99999999999".into(), None));
    }

    #[test]
    fn a_path_survives_the_trip_into_a_link() {
        for p in ["/Users/me/a b.md", "/tmp/é ü/日本.md", "/a/b&c=d?e#f%g+h.md", "/x/\n.md"] {
            let l = link(Path::new(p), Some(20));
            assert_eq!(parse(&l), Ok(Spot { path: PathBuf::from(p), line: Some(20) }), "{l}");
        }
        assert_eq!(link(Path::new("/a b.md"), None), "catchword://open?path=/a%20b.md");
    }

    #[test]
    fn a_link_names_a_file_and_nothing_else() {
        assert_eq!(parse("catchword://open?path=/a.md&line=3"), Ok(Spot { path: "/a.md".into(), line: Some(3) }));
        assert_eq!(parse("CATCHWORD://OPEN/?path=%2Fa.md"), Ok(Spot { path: "/a.md".into(), line: None }));
        assert_eq!(parse("catchword://open?path=/a.md&line=x&text=hello&delete=1"), Ok(Spot { path: "/a.md".into(), line: None }));
        for bad in [
            "catchword://open",
            "catchword://open?path=",
            "catchword://open?path=relative.md",
            "catchword://open?path=%00/a.md",
            "catchword://open?path=%ff.md",
            "catchword://open?path=%zz",
            "catchword://new?path=/a.md",
            "catchword://save?path=/a.md&text=x",
            "catchword://delete?path=/a.md",
            "catchword:open?path=/a.md",
            "https://open?path=/a.md",
            "file:///a.md",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_link_shows_only_text_files_that_are_there() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("catchword-appurl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder.md")).unwrap();
        let file = |n: &str, mode: u32| {
            std::fs::write(dir.join(n), "x").unwrap();
            std::fs::set_permissions(dir.join(n), std::fs::Permissions::from_mode(mode)).unwrap();
            dir.join(n)
        };
        let (md, txt, sh, png, runs) = (file("a.md", 0o644), file("b.txt", 0o644), file("c.sh", 0o644), file("d.png", 0o644), file("e.md", 0o755));
        symlink(&png, dir.join("pretend.md")).unwrap();
        symlink(&md, dir.join("real.md")).unwrap();
        let real = std::fs::canonicalize(&md).unwrap();
        assert_eq!(allowed(&md), Ok(real.clone()));
        assert_eq!(allowed(&dir.join("real.md")), Ok(real));
        assert_eq!(allowed(&txt), Ok(std::fs::canonicalize(&txt).unwrap()));
        for no in [sh, png, runs, dir.join("folder.md"), dir.join("pretend.md"), dir.join("missing.md")] {
            assert!(allowed(&no).is_err(), "{}", no.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
