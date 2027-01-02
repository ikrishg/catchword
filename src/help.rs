//! The page Help opens: one example of every kind of Markdown the app reads.
//!
//! The page is `packaging/Markdown Sample.md`. It is carried inside the program,
//! so it is there from `cargo run` and the dev build as well as in the app, and
//! `scripts/build.sh` puts a plain copy in the app's Resources too. The window
//! shows a copy in the app's own folder, never the file itself.

/// The page, as it was when the program was built.
pub const SAMPLE: &str = include_str!("../packaging/Markdown Sample.md");

/// The name of the page, as the bundle and the window's copy call it.
pub const NAME: &str = "Markdown Sample.md";

/// A section of the page: a `##` heading outside any code fence.
#[derive(Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    /// Counting from 0.
    pub line: usize,
}

/// The sections of `text`, in order.
pub fn sections(text: &str) -> Vec<Section> {
    let mut fence: Option<&str> = None;
    let mut out = Vec::new();
    for (line, l) in text.lines().enumerate() {
        let t = l.trim_start();
        match fence {
            Some(f) if t.starts_with(f) => fence = None,
            Some(_) => {}
            None if t.starts_with("```") || t.starts_with("~~~") => fence = Some(&t[..3]),
            None => {
                if let Some(title) = l.strip_prefix("## ") {
                    out.push(Section { title: title.trim().to_owned(), line });
                }
            }
        }
    }
    out
}

/// The line of the section called `title`.
pub fn line_of(text: &str, title: &str) -> Option<usize> {
    sections(text).into_iter().find(|s| s.title == title).map(|s| s.line)
}

/// The sections Help lists first, each with the name its menu item has: what a
/// person looks for most. The rest are under “All Kinds of Markdown”.
pub const FIRST: &[(&str, &str)] = &[("Links", "Links"), ("Footnotes", "Footnotes"), ("Emoji", "Emoji"), ("Markdown view", "Markdown View")];

/// Which section shows each row of `docs/features.md` that is a kind of
/// Markdown, or something written in it. Add a line here when the feature
/// list gets a row for a new kind, and a `##` section to the page; the Help
/// menu lists the sections by itself.
pub const KINDS: &[(&str, &str)] = &[
    ("Live preview, marks show at the cursor", "Markdown view"),
    ("Plain Markdown view", "Markdown view"),
    ("Headings, `#` and underlined", "Text and styles"),
    ("Paragraphs and line breaks", "Text and styles"),
    ("Quotes, nested", "Text and styles"),
    ("Bullet and numbered lists, nested", "Lists and tasks"),
    ("Task lists, ticked by a click", "Lists and tasks"),
    ("Code blocks", "Code blocks"),
    ("Code blocks: colours by language", "Code blocks"),
    ("Code blocks: line numbers", "Code blocks"),
    ("Code blocks: copy the contents", "Code blocks"),
    ("Code blocks: a copy button on the block under the pointer", "Code blocks"),
    ("Code blocks: long lines scroll instead of wrapping", "Code blocks"),
    ("Tables, with alignment", "Tables"),
    ("Table: add, delete and move rows and columns", "Tables"),
    ("Table: choose its size when it is made", "Tables"),
    ("Table: set the alignment", "Tables"),
    ("Table: drag to change its size", "Tables"),
    ("Table: wide ones scroll sideways in their own frame", "Tables"),
    ("Table: sort the rows by a column", "Tables"),
    ("Table: heading row stays in view while a long table scrolls", "Tables"),
    ("Table: copy as CSV", "Tables"),
    ("Footnotes", "Footnotes"),
    ("Horizontal rules", "Text and styles"),
    ("YAML front matter", "Front matter"),
    ("`[toc]`", "Contents"),
    ("Callouts (GitHub alerts)", "Callouts"),
    ("Callouts that fold", "Callouts that fold"),
    ("Definition lists", "Definition lists"),
    ("Abbreviations", "Abbreviations"),
    ("Notes in the line", "Notes in the line"),
    ("Comments", "Comments"),
    ("Links, reference links, bare addresses", "Links"),
    ("Links to headings and other Markdown files", "Links"),
    ("Links to other local files", "Links"),
    ("See where a link goes", "Links"),
    ("Copy Link to a heading", "Links"),
    ("List broken links", "Links"),
    ("Wiki links: a note by its name", "Wiki links"),
    ("Wiki links: completion of names and headings", "Wiki links"),
    ("What links here", "Wiki links"),
    ("Emphasis, strong, code, strikethrough", "Text and styles"),
    ("Highlight, superscript, subscript", "Highlight"),
    ("Highlight, superscript, subscript", "Superscript and subscript"),
    ("Underline, `<kbd>` and other inline HTML", "Inline HTML"),
    ("HTML blocks, video and embeds", "HTML blocks"),
    ("Emoji names, with completion", "Emoji"),
    ("Local pictures", "Pictures"),
    ("Pictures from the web", "Pictures"),
    ("`<img>` with a size", "Pictures"),
    ("A folder for pictures, set in the front matter", "Front matter"),
    ("Drop or paste a picture, choose where it goes", "Pictures"),
    ("Look closely at a picture", "Pictures"),
    ("Rename, move or delete a picture's file", "Pictures"),
    ("Upload pictures", "Pictures"),
    ("LaTeX maths, inline and in blocks", "Maths"),
    ("Mermaid diagrams", "Diagrams"),
    ("`sequence` and `flow` diagrams", "Diagrams"),
    ("Page width, line spacing and the font for reading", "Page, spacing and fonts"),
    ("Straight edges and hyphenation", "Page, spacing and fonts"),
    ("Text size by pinch, in each window", "Page, spacing and fonts"),
    ("Increase Contrast and Reduce Motion", "Page, spacing and fonts"),
];

/// The areas of `docs/features.md` whose rows are kinds of Markdown, and so
/// must each be in `KINDS`.
pub const KIND_AREAS: &[&str] = &["Reading and writing", "Pictures", "Maths and diagrams"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{Extras, What, parse_with};

    /// The rows of the feature list: area, feature, and whether it works.
    fn features() -> Vec<(String, String, String)> {
        let list = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/features.md")).unwrap();
        let mut area = String::new();
        let mut out = Vec::new();
        for l in list.lines().filter(|l| l.starts_with('|')) {
            let cells: Vec<&str> = l.trim_matches('|').split(" | ").map(str::trim).collect();
            if cells.len() < 3 {
                continue;
            }
            if cells[0].starts_with("**") {
                area = cells[0].trim_matches('*').to_owned();
            } else if !cells[1].is_empty() && ["yes", "partly", "not yet"].contains(&cells[2]) {
                out.push((area.clone(), cells[1].to_owned(), cells[2].to_owned()));
            }
        }
        out
    }

    #[test]
    fn every_kind_the_feature_list_has_is_in_the_page() {
        let rows = features();
        assert!(rows.len() > 100, "the feature list was not read");
        let titles: Vec<String> = sections(SAMPLE).into_iter().map(|s| s.title).collect();
        for (area, row, state) in &rows {
            if KIND_AREAS.contains(&area.as_str()) && state != "not yet" {
                let shown: Vec<&str> = KINDS.iter().filter(|k| k.0 == row).map(|k| k.1).collect();
                assert!(!shown.is_empty(), "“{row}” is in the feature list as {state}, and no section of the Markdown Sample shows it: add one, and a line to KINDS in src/help.rs");
            }
        }
        for (row, title) in KINDS {
            assert!(rows.iter().any(|r| r.1 == *row), "KINDS names “{row}”, which is not a row of the feature list");
            assert!(titles.contains(&(*title).to_owned()), "KINDS names the section “{title}”, which the Markdown Sample does not have");
        }
    }

    #[test]
    fn every_section_has_something_in_it_and_a_name_of_its_own() {
        let s = sections(SAMPLE);
        assert!(s.len() >= 20);
        let mut names: Vec<&str> = s.iter().map(|s| s.title.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), s.len(), "two sections have one name");
        let lines: Vec<&str> = SAMPLE.lines().collect();
        for (i, sec) in s.iter().enumerate() {
            let end = s.get(i + 1).map_or(lines.len(), |n| n.line);
            let body = lines[sec.line + 1..end].iter().filter(|l| !l.trim().is_empty()).count();
            assert!(body >= 1, "“{}” is empty", sec.title);
            assert_eq!(line_of(SAMPLE, &sec.title), Some(sec.line));
        }
    }

    #[test]
    fn the_first_help_items_are_sections_of_the_page() {
        for (title, _) in FIRST {
            assert!(line_of(SAMPLE, title).is_some(), "{title}");
        }
    }

    #[test]
    fn a_heading_inside_a_fence_is_not_a_section() {
        let t = "## One\n\n```md\n## Not\n```\n\n## Two\n";
        assert_eq!(sections(t), [Section { title: "One".into(), line: 0 }, Section { title: "Two".into(), line: 6 }]);
        assert_eq!(line_of(t, "Two"), Some(6));
        assert_eq!(line_of(t, "Not"), None);
    }

    /// The page must be read without complaint: each diagram drawn, each
    /// formula laid out, each link leading somewhere, each note found.
    #[test]
    fn the_page_reads_without_errors() {
        let p = parse_with(SAMPLE, Extras::default());
        let (mut diagrams, mut maths, mut pictures) = (0, 0, 0);
        let labels = crate::formulas::of(&p, false).1.labels;
        for o in p.lines.iter().flat_map(|l| &l.objects) {
            match &o.what {
                What::Diagram(lang, src) => {
                    diagrams += 1;
                    crate::diagram::svg(lang, src, &crate::look::Look::default(), false).unwrap_or_else(|e| panic!("the {lang} diagram: {e}"));
                }
                What::Math(t, _) => {
                    maths += 1;
                    let src = crate::formulas::prepare(t, None, &labels);
                    crate::formulas::references(t).iter().for_each(|r| assert!(labels.contains_key(*r), "no formula is labelled {r}"));
                    ratex_parser::parse(&src).unwrap_or_else(|e| panic!("the formula {t}: {e}"));
                }
                What::Picture(_) => pictures += 1,
                _ => {}
            }
        }
        // Three kinds of diagram, inline and block maths, chemistry, a picture.
        assert!(diagrams >= 3 && maths >= 4 && pictures >= 1, "{diagrams} {maths} {pictures}");
        let dir = std::path::Path::new("/nowhere");
        // The page's own name is a note of its folder, which the wiki links on it lead to.
        let me = dir.join(NAME);
        let scope = crate::wiki::Scope { root: dir.to_owned(), notes: vec![me.clone()] };
        let read = |p: &std::path::Path| (p == me).then(|| SAMPLE.to_owned());
        let look = |p: &std::path::Path| (p == me).then(|| crate::link::Seen { real: me.clone(), folder: false, runs: false, package: false });
        let broken = crate::link::broken_in(SAMPLE, dir, dir, &look, &read, Some(&scope));
        assert!(broken.is_empty(), "{:?}", broken.iter().map(|b| (&b.words, &b.why)).collect::<Vec<_>>());
        assert!(p.headings.len() > 20 && p.abbrs.len() == 1);
    }

    /// Each switch in Settings that turns a kind of Markdown off must change how
    /// the page reads, or the page does not show the kind.
    #[test]
    fn every_switch_changes_the_page() {
        let on = Extras { scripts: true, ..Extras::default() };
        let read = |e: Extras| format!("{:?}", parse_with(SAMPLE, e));
        let base = read(on);
        let cases = [
            ("highlight", Extras { highlight: false, ..on }),
            ("scripts", Extras { scripts: false, ..on }),
            ("emoji", Extras { emoji: false, ..on }),
            ("math", Extras { math: false, ..on }),
            ("definitions", Extras { definitions: false, ..on }),
            ("abbreviations", Extras { abbreviations: false, ..on }),
            ("notes", Extras { notes: false, ..on }),
            ("comments", Extras { comments: false, ..on }),
            ("callouts", Extras { callouts: false, ..on }),
            ("wiki", Extras { wiki: false, ..on }),
        ];
        for (name, e) in cases {
            assert_ne!(read(e), base, "turning {name} off or on changes nothing on the page");
        }
        // Numbers are only drawn, so the reading is the same; the formulas are not.
        let p = parse_with(SAMPLE, on);
        assert_ne!(crate::formulas::of(&p, true).1.shown, crate::formulas::of(&p, false).1.shown, "numbering every block changes nothing on the page");
    }

    #[test]
    fn the_page_is_plain_text_that_needs_nothing_from_outside() {
        assert!(SAMPLE.ends_with('\n') && !SAMPLE.contains('\r') && !SAMPLE.contains('\t'));
        // Nothing on the page is fetched: the only pictures are in the file, and
        // the web addresses are links, which are followed only by a click.
        assert!(!SAMPLE.contains("![") || SAMPLE.matches("![").count() == SAMPLE.matches("](data:").count());
        assert!(!SAMPLE.contains("<script") && !SAMPLE.contains("<iframe"));
    }
}
