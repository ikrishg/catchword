//! What is shown beside the text without being part of it: the words of a
//! footnote, and a formula as it is being written. The Markdown is not changed.

use crate::link::Target;
use crate::markdown::{Kind, Object, What};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

/// The most lines of words a preview holds.
pub const LINES: usize = 6;

/// The name of the footnote a link such as `#fn-name` goes to.
pub fn note_name(link: &str) -> Option<&str> {
    link.strip_prefix("#fn-").filter(|n| !n.is_empty())
}

/// The words of footnote `name` in a Markdown text, on one line, or `None`
/// when it has no text. Lines that follow its first, up to a blank line, and
/// paragraphs indented under it are its text too.
pub fn note_words(src: &str, name: &str) -> Option<String> {
    let head = format!("[^{name}]:");
    let lines: Vec<&str> = src.lines().collect();
    let first = lines.iter().position(|l| {
        let t = l.trim_start_matches(' ');
        l.len() - t.len() < 4 && t.starts_with(&head)
    })?;
    let mut out: Vec<&str> = vec![lines[first].trim_start().get(head.len()..).unwrap_or_default().trim()];
    let mut blank = false;
    for l in &lines[first + 1..] {
        let indented = l.starts_with("    ") || l.starts_with('\t');
        if l.trim().is_empty() {
            blank = true;
            continue;
        }
        let new_note = l.trim_start().starts_with("[^") && l.contains("]:") && !indented;
        if new_note || (blank && !indented) {
            break;
        }
        blank = false;
        out.push(l.trim());
    }
    let words = out.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

/// The formula that the cursor at `rel` is in or just after, among the
/// drawings of a line: its source and whether it stands on its own.
pub fn maths_at(objects: &[Object], rel: usize) -> Option<(Rc<str>, bool, Range<usize>)> {
    objects.iter().find_map(|o| match &o.what {
        What::Math(t, display) if o.range.start <= rel && rel <= o.range.end => Some((t.clone(), *display, o.range.clone())),
        _ => None,
    })
}

/// What a formula with a mistake says, from what the layout found wrong.
pub fn mistake(e: &str) -> String {
    let e = e.trim().trim_end_matches('.');
    if e.is_empty() { "This formula has a mistake.".into() } else { format!("This formula has a mistake: {e}.") }
}

/// The host of a web address, in lower case and without `www.`, as the address
/// really leads to it: what is before an `@` is a name to log in with, not the host.
pub fn host_of(address: &str) -> Option<String> {
    let (scheme, rest) = address.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let auth = rest.split(['/', '?', '#']).next()?;
    let host = auth.rsplit('@').next()?;
    let host = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next()? } else { host.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(host, |h| h.0) };
    let host = host.trim_end_matches('.').to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    (!host.is_empty()).then_some(host)
}

/// Whether the words of a link name a site, as an address or as `example.com`,
/// and the address leads to another one. `docs.example.com` is the site `example.com`.
pub fn names_other_site(words: &str, address: &str) -> bool {
    let said = words.trim();
    let said = said.split_once("://").map_or(said, |s| s.1);
    let said = said.split(['/', '?', '#']).next().unwrap_or_default().to_lowercase();
    let said = said.strip_prefix("www.").unwrap_or(&said);
    let labels: Vec<&str> = said.split('.').collect();
    let site = labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && labels.last().is_some_and(|t| t.len() >= 2 && t.chars().all(char::is_alphabetic));
    let Some(host) = host_of(address) else { return false };
    site && host != said && !host.ends_with(&format!(".{said}"))
}

/// The heading a position in a file is under: the last that starts at or before it.
pub fn section_of(starts: &[usize], at: usize) -> Option<usize> {
    starts.partition_point(|s| *s <= at).checked_sub(1)
}

/// The start of a section of a Markdown text, on one line: its heading and
/// its first words. `None` names the whole text, which starts at its first
/// words. `None` comes back when no heading has the name.
pub fn section_start(text: &str, name: Option<&str>) -> Option<String> {
    let p = crate::markdown::parse(text);
    let u: Vec<u16> = text.encode_utf16().collect();
    let words = |i: usize| {
        let (a, z) = (p.starts[i].min(u.len()), (p.starts[i] + p.lines[i].len).min(u.len()));
        String::from_utf16_lossy(&u[a..z])
    };
    let (from, mut title) = match name {
        Some(n) => {
            let k = crate::html::slugs(&p.headings).iter().position(|s| *s == n.to_lowercase())?;
            (p.headings[k].line + 1, Some(p.headings[k].text.clone()))
        }
        None => (0, None),
    };
    // The first paragraph, or the first few words of the text when that is short.
    let mut body: Vec<String> = Vec::new();
    for i in from..p.lines.len() {
        let l = &p.lines[i];
        match l.kind {
            Kind::Heading(_) if name.is_some() => break,
            Kind::Heading(_) if title.is_none() => title = p.headings.iter().find(|h| h.line == i).map(|h| h.text.clone()),
            Kind::Heading(_) => break,
            Kind::Meta => {}
            Kind::Blank | Kind::Rule | Kind::Underline if body.is_empty() => {}
            Kind::Fence { .. } if body.is_empty() => {}
            Kind::Blank | Kind::Rule | Kind::Underline | Kind::Fence { .. } => break,
            _ => {
                let w = words(i);
                let w = w.trim().trim_start_matches(['>', '-', '*', '+', ' ']).trim();
                // A footnote's words are not the section's.
                if w.starts_with("[^") && w.contains("]:") {
                    break;
                }
                if !w.is_empty() {
                    body.push(w.to_owned());
                }
            }
        }
        if body.iter().map(String::len).sum::<usize>() > 200 {
            break;
        }
    }
    let body = body.join(" ");
    let body = if body.chars().count() > 200 { format!("{}…", body.chars().take(200).collect::<String>().trim_end()) } else { body };
    Some(match (title, body.is_empty()) {
        (Some(t), false) => format!("{t} — {body}"),
        (Some(t), true) => t,
        (None, _) => body,
    })
    .filter(|s| !s.is_empty())
}

/// What pointing at a link shows, and whether it is a warning: where it leads.
/// A web address is shown as it is, and a link whose words name another site
/// says so. A place in a file is shown by its first words. Nothing is
/// fetched: what is read is on this Mac.
pub fn link_words(to: &Target, said: &str, this: &str, read: &dyn Fn(&Path) -> Option<String>, tilde: &dyn Fn(&Path) -> String) -> (String, bool) {
    match to {
        Target::Web(a) if a.to_ascii_lowercase().starts_with("mailto:") => (format!("Mail to {}", &a[7..]), false),
        Target::Web(a) if names_other_site(said, a) => (format!("Goes to another site than its words say: {a}"), true),
        Target::Web(a) => (a.clone(), false),
        Target::Heading(n) if n.is_empty() => ("The top of this file.".into(), false),
        Target::Heading(n) if n.starts_with("eq-") => ("A formula in this file.".into(), false),
        Target::Heading(n) => match section_start(this, Some(n)) {
            Some(w) => (w, false),
            None => ("No heading has that name.".into(), true),
        },
        Target::Markdown(path, name) => {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let text = read(path).unwrap_or_default();
            match section_start(&text, (!name.is_empty()).then_some(name.as_str())) {
                Some(w) => (format!("{file}: {w}"), false),
                None if name.is_empty() => (format!("{file}: nothing in it yet."), false),
                None => (format!("{file} has no heading of that name."), true),
            }
        }
        Target::NewMarkdown(path) => (format!("Not there yet: {}", tilde(path)), true),
        Target::Missing(path) => (format!("Not there: {}", tilde(path)), true),
        Target::Folder(path) | Target::File(path) => (tilde(path), false),
        Target::Program(path, what) => (format!("{}, {what}. It asks before it opens.", tilde(path)), false),
        Target::Refused => ("A link of this kind is never followed.".into(), true),
        Target::NoFolder => ("A name in double brackets leads to a note in this file’s folder. Save the file in a folder first.".into(), true),
    }
}

/// The top of a preview `h` high beside the line from `top` to `bottom`, with
/// y down and `seen` the part of the view in sight. It goes above the line
/// when it fits there, else below, and never over the line.
pub fn place(top: f64, bottom: f64, h: f64, seen: (f64, f64), gap: f64) -> f64 {
    let above = top - gap - h;
    let below = bottom + gap;
    if above >= seen.0 || below + h > seen.1 && top - seen.0 > seen.1 - bottom { above } else { below }
}

/// Words broken into lines no wider than `width`, at most `LINES` of them;
/// a line that had to be cut ends in an ellipsis.
pub fn wrap(words: &str, width: f64, measure: impl Fn(&str) -> f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut cut = false;
    // An address or a path is one word; one too wide for a line is cut where the line ends.
    let pieces = words.split_whitespace().flat_map(|w| {
        let mut out: Vec<String> = Vec::new();
        let mut piece = String::new();
        for c in w.chars().take(2000) {
            piece.push(c);
            if measure(&piece) > width && piece.chars().count() > 1 {
                piece.pop();
                out.push(std::mem::take(&mut piece));
                piece.push(c);
            }
        }
        out.push(piece);
        out
    });
    for w in pieces {
        let w = w.as_str();
        let tried = if line.is_empty() { w.to_owned() } else { format!("{line} {w}") };
        if line.is_empty() || measure(&tried) <= width {
            line = tried;
            continue;
        }
        out.push(std::mem::take(&mut line));
        line = w.to_owned();
        if out.len() == LINES {
            cut = true;
            break;
        }
    }
    if !cut && !line.is_empty() {
        out.push(line);
    }
    if cut && let Some(last) = out.last_mut() {
        while !last.is_empty() && measure(&format!("{last}…")) > width {
            last.pop();
        }
        last.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_its_note() {
        assert_eq!(note_name("#fn-1"), Some("1"));
        assert_eq!(note_name("#fn-"), None);
        assert_eq!(note_name("#heading"), None);
    }

    #[test]
    fn a_note_is_its_lines_up_to_a_blank_one() {
        let src = "Text[^a] and[^b].\n\n[^a]: The first\nline goes on.\n\n[^b]: Second.\n    Indented.\n\n    More of it.\n\nNot the note.\n";
        assert_eq!(note_words(src, "a").as_deref(), Some("The first line goes on."));
        assert_eq!(note_words(src, "b").as_deref(), Some("Second. Indented. More of it."));
        assert_eq!(note_words(src, "c"), None);
        assert_eq!(note_words("[^e]:\n", "e"), None);
        assert_eq!(note_words("[^a]: One.\n[^b]: Two.\n", "a").as_deref(), Some("One."));
        // Indented as code it is not a note.
        assert_eq!(note_words("    [^a]: Code.\n", "a"), None);
    }

    #[test]
    fn the_cursor_finds_the_formula_it_is_in() {
        let m = |s: &str, d, r: Range<usize>| Object { range: r, what: What::Math(s.into(), d) };
        let objects = [m("x", false, 2..5), m("y", false, 8..11)];
        assert_eq!(maths_at(&objects, 3).map(|x| x.0), Some("x".into()));
        assert_eq!(maths_at(&objects, 5).map(|x| x.0), Some("x".into()));
        assert_eq!(maths_at(&objects, 6), None);
        assert_eq!(maths_at(&objects, 8).map(|x| x.0), Some("y".into()));
        assert_eq!(maths_at(&[Object { range: 0..3, what: What::Break }], 1), None);
    }

    #[test]
    fn a_mistake_is_said_in_a_sentence() {
        assert_eq!(mistake("Undefined control sequence \\foo."), "This formula has a mistake: Undefined control sequence \\foo.");
        assert_eq!(mistake(" "), "This formula has a mistake.");
    }

    #[test]
    fn a_preview_never_covers_its_line() {
        // Room above: it goes there.
        assert_eq!(place(100.0, 120.0, 40.0, (0.0, 500.0), 4.0), 56.0);
        // At the top of what is seen: below.
        assert_eq!(place(10.0, 30.0, 40.0, (0.0, 500.0), 4.0), 34.0);
        // No room either way: the side with more of it.
        assert_eq!(place(30.0, 50.0, 100.0, (0.0, 120.0), 4.0), 54.0);
        assert_eq!(place(70.0, 90.0, 100.0, (0.0, 120.0), 4.0), -34.0);
        for (top, h) in [(0.0, 10.0), (50.0, 300.0), (400.0, 20.0)] {
            let y = place(top, top + 20.0, h, (0.0, 450.0), 4.0);
            assert!(y + h <= top || y >= top + 20.0);
        }
    }

    #[test]
    fn words_wrap_and_are_cut_with_an_ellipsis() {
        let n = |s: &str| s.chars().count() as f64;
        assert_eq!(wrap("one two three", 7.0, n), ["one two", "three"]);
        assert_eq!(wrap("", 7.0, n), Vec::<String>::new());
        // A word wider than a line, such as an address, is cut where the line ends.
        assert_eq!(wrap("unbreakable", 4.0, n), ["unbr", "eaka", "ble"]);
        let many = wrap(&"ab ".repeat(40), 5.0, n);
        assert_eq!(many.len(), LINES);
        assert_eq!(many.last().map(String::as_str), Some("ab a…"));
    }

    #[test]
    fn the_host_is_where_the_address_leads() {
        assert_eq!(host_of("https://www.Example.com:8080/a?b#c").as_deref(), Some("example.com"));
        // What comes before an @ is a login, not the site.
        assert_eq!(host_of("https://example.com@evil.net/x").as_deref(), Some("evil.net"));
        assert_eq!(host_of("https://user:pw@evil.net:443").as_deref(), Some("evil.net"));
        assert_eq!(host_of("mailto:a@b.c"), None);
        assert_eq!(host_of("https://"), None);
    }

    #[test]
    fn words_that_name_another_site_are_told() {
        assert!(names_other_site("example.com", "https://evil.net/login"));
        assert!(names_other_site("https://www.example.com/docs", "https://example.com.evil.net/"));
        assert!(names_other_site("example.com", "https://example.com@evil.net/"));
        assert!(!names_other_site("example.com", "https://www.example.com/a"));
        assert!(!names_other_site("example.com", "https://docs.example.com/a"));
        assert!(!names_other_site("the docs", "https://evil.net"));
        assert!(!names_other_site("v1.2", "https://evil.net"));
        assert!(!names_other_site("example.com", "mailto:a@example.com"));
    }

    #[test]
    fn a_section_starts_with_its_heading_and_words() {
        let t = "---\ntitle: T\n---\n\n# Top\n\nIntro words.\n\n## Two words\n\nFirst line\nsecond line.\n\n- an item\n\n## Next\n\nOther.\n";
        assert_eq!(section_start(t, Some("two-words")).as_deref(), Some("Two words — First line second line."));
        assert_eq!(section_start(t, Some("TWO-WORDS")).as_deref(), Some("Two words — First line second line."));
        assert_eq!(section_start(t, Some("top")).as_deref(), Some("Top — Intro words."));
        assert_eq!(section_start(t, Some("absent")), None);
        assert_eq!(section_start(t, None).as_deref(), Some("Top — Intro words."));
        assert_eq!(section_start("## Only\n", Some("only")).as_deref(), Some("Only"));
        // A footnote's words are not the section's, and a long paragraph is cut.
        assert_eq!(section_start("## A\n\nWords[^1].\n[^1]: Note.\n", Some("a")).as_deref(), Some("A — Words[^1]."));
        let long = format!("## A\n\n{}\n", "word ".repeat(100));
        assert!(section_start(&long, Some("a")).unwrap().ends_with('…'));
    }

    #[test]
    fn the_section_of_a_place_is_the_last_heading_before_it() {
        assert_eq!(section_of(&[0, 10, 30], 0), Some(0));
        assert_eq!(section_of(&[5, 10, 30], 4), None);
        assert_eq!(section_of(&[0, 10, 30], 10), Some(1));
        assert_eq!(section_of(&[0, 10, 30], 99), Some(2));
        assert_eq!(section_of(&[], 3), None);
    }

    #[test]
    fn a_link_says_where_it_goes() {
        let read = |_: &Path| Some("# Title\n\n## Part\n\nWords of it.\n".to_owned());
        let tilde = |p: &Path| p.display().to_string();
        let say = |to: Target, said: &str| link_words(&to, said, "# Here\n\nText.\n", &read, &tilde);
        assert_eq!(say(Target::Web("https://a.b/c".into()), "words"), ("https://a.b/c".into(), false));
        assert!(say(Target::Web("https://evil.net".into()), "example.com").1);
        assert_eq!(say(Target::Heading("here".into()), "x"), ("Here — Text.".into(), false));
        assert_eq!(say(Target::Heading("nope".into()), "x"), ("No heading has that name.".into(), true));
        assert_eq!(say(Target::Markdown("/d/o.md".into(), "part".into()), "x"), ("o.md: Part — Words of it.".into(), false));
        assert_eq!(say(Target::Markdown("/d/o.md".into(), String::new()), "x").0, "o.md: Title");
        assert_eq!(say(Target::Missing("/d/x.pdf".into()), "x"), ("Not there: /d/x.pdf".into(), true));
        assert_eq!(say(Target::Refused, "x").1, true);
    }
}
