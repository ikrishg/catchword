//! A file as slides: one section to a page, split at headings or rules.
//! Notes are HTML comments, kept off the slide.

use crate::markdown::{Kind, parse};

/// One slide: the Markdown the audience sees, and the speaker's notes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slide {
    pub body: String,
    pub notes: String,
}

/// Splits a file into slides at headings and thematic breaks.
pub fn deck(text: &str) -> Vec<Slide> {
    let parsed = parse(text);
    let units: Vec<u16> = text.encode_utf16().collect();
    let line = |i: usize| {
        let a = parsed.starts[i];
        let z = parsed.starts.get(i + 1).copied().unwrap_or(units.len());
        String::from_utf16_lossy(&units[a..z])
    };

    let mut slides = Vec::new();
    let mut body = String::new();
    let mut notes = String::new();
    let mut comment = String::new();
    let mut in_comment = false;

    let flush = |slides: &mut Vec<Slide>, body: &mut String, notes: &mut String| {
        let shown = trim_slide(body);
        let said = notes.trim().to_owned();
        body.clear();
        notes.clear();
        if shown.is_empty() && said.is_empty() {
            return;
        }
        slides.push(Slide { body: shown, notes: said });
    };

    for (i, l) in parsed.lines.iter().enumerate() {
        if l.kind == Kind::Meta {
            continue;
        }
        let src = line(i);
        let top = l.quote == 0 && l.depth == 0;
        if top && matches!(l.kind, Kind::Heading(_)) {
            flush(&mut slides, &mut body, &mut notes);
            body.push_str(&src);
            continue;
        }
        if top && l.kind == Kind::Rule {
            flush(&mut slides, &mut body, &mut notes);
            continue;
        }
        if l.kind == Kind::Html && (in_comment || src.trim_start().starts_with("<!--")) {
            comment.push_str(&src);
            in_comment = !comment.contains("-->");
            if !in_comment {
                let note = comment_text(&comment);
                if !note.is_empty() {
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(&note);
                }
                comment.clear();
            }
            continue;
        }
        body.push_str(&src);
    }
    if in_comment {
        let note = comment_text(&comment);
        if !note.is_empty() {
            if !notes.is_empty() {
                notes.push('\n');
            }
            notes.push_str(&note);
        }
    }
    flush(&mut slides, &mut body, &mut notes);
    if slides.is_empty() {
        slides.push(Slide { body: String::new(), notes: String::new() });
    }
    slides
}

fn trim_slide(s: &str) -> String {
    s.trim_matches(['\n', '\r']).to_owned()
}

/// The words inside `<!--` and `-->`.
fn comment_text(s: &str) -> String {
    let t = s.trim();
    let inner = t.strip_prefix("<!--").unwrap_or(t);
    let inner = inner.strip_suffix("-->").unwrap_or(inner);
    inner.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bodies(text: &str) -> Vec<String> {
        deck(text).into_iter().map(|s| s.body).collect()
    }

    fn notes(text: &str) -> Vec<String> {
        deck(text).into_iter().map(|s| s.notes).collect()
    }

    #[test]
    fn headings_each_start_a_slide() {
        assert_eq!(bodies("# One\n\nfirst\n\n# Two\n\nsecond\n"), ["# One\n\nfirst", "# Two\n\nsecond"]);
    }

    #[test]
    fn a_rule_starts_a_slide() {
        assert_eq!(bodies("before\n\n---\n\nafter\n"), ["before", "after"]);
    }

    #[test]
    fn words_before_the_first_heading_are_a_slide() {
        assert_eq!(bodies("hello\n\n# Title\n\nmore\n"), ["hello", "# Title\n\nmore"]);
    }

    #[test]
    fn a_setext_underline_is_not_a_rule() {
        assert_eq!(bodies("Title\n---\n\nwords\n"), ["Title\n---\n\nwords"]);
    }

    #[test]
    fn front_matter_is_not_a_slide() {
        assert_eq!(bodies("---\ntitle: Talk\n---\n\n# One\n\nhi\n"), ["# One\n\nhi"]);
    }

    #[test]
    fn a_rule_inside_code_does_not_split() {
        assert_eq!(bodies("# Code\n\n```\n---\n# not a heading\n```\n"), ["# Code\n\n```\n---\n# not a heading\n```"]);
    }

    #[test]
    fn a_rule_in_a_quote_does_not_split() {
        assert_eq!(bodies("# Quoted\n\n> ---\n\nstill here\n"), ["# Quoted\n\n> ---\n\nstill here"]);
    }

    #[test]
    fn a_comment_is_a_note_and_stays_off_the_slide() {
        let d = deck("# One\n\nshown\n\n<!-- say this -->\n\n# Two\n");
        assert_eq!(d[0].body, "# One\n\nshown");
        assert_eq!(d[0].notes, "say this");
        assert_eq!(d[1].body, "# Two");
        assert_eq!(d[1].notes, "");
    }

    #[test]
    fn a_comment_across_lines_is_one_note() {
        assert_eq!(notes("# One\n\n<!--\nfirst\nsecond\n-->\n"), ["first\nsecond"]);
    }

    #[test]
    fn a_comment_in_code_is_not_a_note() {
        let d = deck("# Code\n\n```\n<!-- not a note -->\n```\n");
        assert_eq!(d[0].notes, "");
        assert!(d[0].body.contains("<!-- not a note -->"));
    }

    #[test]
    fn an_empty_file_is_one_blank_slide() {
        assert_eq!(deck(""), [Slide { body: String::new(), notes: String::new() }]);
    }

    #[test]
    fn two_rules_in_a_row_do_not_make_an_empty_slide() {
        assert_eq!(bodies("a\n\n---\n\n---\n\nb\n"), ["a", "b"]);
    }
}
