//! Other formats, through Pandoc if it is on this Mac. Nothing is installed or
//! downloaded from here.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What the menu says, the file's ending and Pandoc's name for the format.
pub const OUT: [(&str, &str, &str); 9] = [
    ("Word", "docx", "docx"),
    ("OpenDocument", "odt", "odt"),
    ("EPUB", "epub", "epub3"),
    ("LaTeX", "tex", "latex"),
    ("Rich Text", "rtf", "rtf"),
    ("reStructuredText", "rst", "rst"),
    ("MediaWiki", "wiki", "mediawiki"),
    ("Textile", "textile", "textile"),
    ("OPML", "opml", "opml"),
];

/// Endings that can be read, with Pandoc's names for them.
pub const IN: [(&str, &str); 14] = [
    ("docx", "docx"),
    ("odt", "odt"),
    ("epub", "epub"),
    ("html", "html"),
    ("htm", "html"),
    ("tex", "latex"),
    ("latex", "latex"),
    ("rtf", "rtf"),
    ("rst", "rst"),
    ("org", "org"),
    ("wiki", "mediawiki"),
    ("textile", "textile"),
    ("opml", "opml"),
    ("ipynb", "ipynb"),
];

/// What a text names is read by Pandoc and goes into what it makes. So only
/// pictures are let through, and those from the web only where they are allowed.
const ONLY_PICTURES: &str = r#"
local kinds = " png jpg jpeg gif webp heic heif tif tiff bmp svg avif ico "
local function fine(s)
  s = s:gsub("^%s+", ""):gsub("%s+$", "")
  local low = s:lower()
  if low:match("^data:") then return true end
  if low:match("^https?://") or low:match("^//") then return WEB end
  if low:match("^%a[%w+.-]+:") and not low:match("^file:") then return false end
  local bare = low:gsub("[?#].*$", "")
  local kind = bare:match("%.(%w+)$")
  return kind ~= nil and kinds:find(" " .. kind .. " ", 1, true) ~= nil
end
function Image(i)
  if fine(i.src) then return nil end
  if i.src:lower():match("^https?://") or i.src:match("^//") then
    return pandoc.Link(#i.caption > 0 and i.caption or i.src, i.src)
  end
  return pandoc.Span(i.caption)
end
local function raw(r)
  local t = r.text:lower()
  if t:match("poster%s*=") or t:match("srcset%s*=") then return {} end
  for v in t:gmatch("src%s*=%s*([^>]*)") do
    local s = v:match('^"([^"]*)"') or v:match("^'([^']*)'") or v:match("^[^%s]*")
    if s:find("&", 1, true) or not fine(s) then return {} end
  end
end
RawInline = raw
RawBlock = raw
function Meta(m)
  for _, k in ipairs({ "cover-image", "epub-cover-image" }) do
    if m[k] and not fine(pandoc.utils.stringify(m[k])) then m[k] = nil end
  end
  for _, k in ipairs({ "css", "stylesheet", "epub-stylesheet", "epub-fonts", "epub-metadata", "bibliography", "csl" }) do m[k] = nil end
  return m
end
"#;

pub fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CATCHWORD_PANDOC").filter(|_| cfg!(any(test, feature = "dev"))) {
        return Some(p.into());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    [
        PathBuf::from("/opt/homebrew/bin/pandoc"),
        PathBuf::from("/usr/local/bin/pandoc"),
        home.join(".local/bin/pandoc"),
        home.join(".cabal/bin/pandoc"),
        PathBuf::from("/opt/local/bin/pandoc"),
        PathBuf::from("/run/current-system/sw/bin/pandoc"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Scratch> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("catchword-pandoc-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d)?;
        Ok(Scratch(d))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(mut c: Command, input: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pipe = child.stdin.take();
    let out = std::thread::scope(|s| {
        // Written from the side, so that neither waits for the other.
        s.spawn(move || pipe.map(|mut p| p.write_all(input)));
        child.wait_with_output()
    })?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let say = String::from_utf8_lossy(&out.stderr);
    let line: String = say.lines().find(|l| !l.trim().is_empty()).unwrap_or("Pandoc stopped").chars().take(300).collect();
    Err(io::Error::other(line))
}

/// The bytes of the text in another format.
pub fn export(pandoc: &Path, text: &str, title: &str, dir: &Path, format: &str, web: bool) -> io::Result<Vec<u8>> {
    let tmp = Scratch::new()?;
    let out = tmp.0.join("out");
    let mut c = Command::new(pandoc);
    c.current_dir(dir)
        .arg("--from=gfm+tex_math_dollars+footnotes+yaml_metadata_block+emoji+alerts")
        .arg(format!("--to={format}"))
        .arg("--standalone")
        .arg("--output")
        .arg(&out)
        // An empty data folder: no templates or filters of the person's own get in.
        .arg("--data-dir")
        .arg(&tmp.0);
    // Pandoc has a table of contents of its own, at the start.
    let toc = |l: &&str| l.trim().eq_ignore_ascii_case("[toc]");
    let cut: String;
    let text = if text.lines().any(|l| toc(&l)) {
        c.arg("--toc");
        cut = text.lines().filter(|l| !toc(l)).collect::<Vec<_>>().join("\n");
        &cut
    } else {
        text
    };
    if format == "epub3" {
        // Only a name for the book, not a heading in it.
        c.arg("--metadata").arg(format!("title={title}"));
    }
    let f = tmp.0.join("only-pictures.lua");
    std::fs::write(&f, format!("local WEB = {web}\n{ONLY_PICTURES}"))?;
    c.arg("--lua-filter").arg(f);
    run(c, text.as_bytes())?;
    std::fs::read(out)
}

/// Writes another format as Markdown to `to`, over what was there, which is kept.
/// Pictures inside it go to a folder named like it.
pub fn import(pandoc: &Path, file: &Path, to: &Path, kept: &Path) -> io::Result<()> {
    let ending = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let from = IN.iter().find(|i| i.0 == ending).ok_or_else(|| io::Error::other("Pandoc can’t read that kind of file"))?.1;
    let tmp = Scratch::new()?;
    let dir = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let media = format!("{}-pictures", to.file_stem().unwrap_or_default().to_string_lossy());
    let mut c = Command::new(pandoc);
    c.current_dir(&tmp.0).arg(format!("--from={from}")).arg("--to=gfm-raw_html").arg("--wrap=none").arg("--data-dir").arg(&tmp.0);
    if matches!(from, "docx" | "odt" | "epub") {
        // Taken out here first, then moved beside the new file in one step.
        c.arg("--extract-media").arg(&media);
    } else {
        // Nothing these name is read or fetched.
        c.arg("--sandbox");
    }
    c.arg(std::path::absolute(file)?);
    let text = String::from_utf8(run(c, b"")?).map_err(io::Error::other)?;
    let made = tmp.0.join(&media);
    let place = made.is_dir().then(|| dir.join(&media));
    if let Some(p) = &place {
        if p.exists() {
            return Err(io::Error::other(format!("“{media}” is already there")));
        }
        copy_all(&made, p)?;
    }
    let done = crate::doc::write_over(to, text.as_bytes(), kept);
    if let (Err(_), Some(p)) = (&done, place) {
        // Made just above, by this.
        let _ = std::fs::remove_dir_all(p);
    }
    done
}

fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_dir() {
            copy_all(&e.path(), &to.join(e.file_name()))?;
        } else if t.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only where Pandoc is: set CATCHWORD_PANDOC to its path.
    #[test]
    fn goes_there_and_back() {
        let Some(p) = find() else { return };
        let d = std::env::temp_dir().join(format!("cw-pandoc-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("dot.png"),
            [
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
                1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
            ],
        )
        .unwrap();
        let text =
            "# Trains\n\nA **night** train and $x^2$.\n\n![dot](dot.png) ![far](http://127.0.0.1:9/a.png) <img src=\"http://127.0.0.1:9/b.png\">\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n- [ ] item\n";
        for (_, end, f) in OUT {
            let b = export(&p, text, "Trains", &d, f, false).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert!(b.len() > 80, "{f}");
            std::fs::write(d.join(format!("out.{end}")), b).unwrap();
        }
        import(&p, &d.join("out.docx"), &d.join("back.md"), &d.join("kept")).unwrap();
        let back = std::fs::read_to_string(d.join("back.md")).unwrap();
        assert!(back.starts_with("# Trains\n\nA **night** train") && back.contains("back-pictures/") && back.contains("http://127.0.0.1:9/a.png") && !back.contains("b.png"), "{back}");
        assert!(d.join("back-pictures").is_dir());
        assert!(import(&p, &d.join("dot.png"), &d.join("x.md"), &d.join("kept")).is_err());
        // Over a file that is there: what it held is kept.
        std::fs::write(d.join("old.md"), "mine").unwrap();
        import(&p, &d.join("out.docx"), &d.join("old.md"), &d.join("kept")).unwrap();
        let kept = std::fs::read_dir(d.join("kept")).unwrap().next().unwrap().unwrap().path();
        assert!(std::fs::read(kept).unwrap() == b"mine" && std::fs::read_to_string(d.join("old.md")).unwrap().contains("Trains"));
        // Nothing but pictures gets into what is made.
        std::fs::write(d.join("key.txt"), "-----SECRET-----").unwrap();
        let sly = "---\ncss: key.txt\ncover-image: key.txt\n---\n\n# A\n\n![in](dot.png) ![a](key.txt) ![b](key.txt?x.png) <img src=\"key.txt\"> <img src=key.txt> <img src=\"key.txt&#63;.png\">\n\n<video poster=\"key.txt\"></video>\n";
        for web in [false, true] {
            let b = export(&p, sly, "A", &d, "epub3", web).unwrap();
            std::fs::write(d.join("sly.epub"), b).unwrap();
            let all = Command::new("/usr/bin/unzip").arg("-p").arg(d.join("sly.epub")).output().unwrap().stdout;
            let has = |w: &[u8]| all.windows(w.len()).any(|x| x == w);
            assert!(!has(b"-----SECRET-----") && has(b"IHDR"), "web {web}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
