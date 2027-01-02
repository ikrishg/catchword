//! A file as slides: one section to a page, split at headings or rules.
//! A section taller than the screen or the page is cut again so each piece fits.
//! Notes are HTML comments, kept off the slide.

use crate::markdown::{Kind, Parsed, RowKind, parse};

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
        // A page break is for print: it is neither a note nor a slide's words.
        if !in_comment && matches!(l.kind, Kind::Html | Kind::Para) && crate::sheet::is_page_break(&src) {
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

/// Exclusive end of the first piece whose lines fit in `room`.
///
/// `feet[i]` is the foot of line i. A cut prefers a blank line, keeps a
/// heading with its underline and with the first piece of the block under it,
/// and does not leave a fence open or a table without a body row. At least
/// one line is taken, so a split always moves.
pub fn piece_end(kinds: &[Kind], feet: &[f64], room: f64) -> usize {
    let n = kinds.len().min(feet.len());
    if n == 0 {
        return 0;
    }
    if feet[n - 1] <= room + 0.5 {
        return n;
    }
    let mut end = (0..n).rfind(|&i| feet[i] <= room + 0.5).map(|i| i + 1).unwrap_or(1).max(1).min(n);
    if end < n
        && kinds[end - 1] != Kind::Blank
        && let Some(b) = (1..end).rev().find(|&e| kinds[e - 1] == Kind::Blank)
        && kinds[..b].iter().any(|k| *k != Kind::Blank)
        && !heading_only(&kinds[..b])
    {
        end = b;
    }
    if end > 1 && end < n && kinds[end] == Kind::Underline {
        end -= 1;
    }
    if end > 1 && matches!(kinds[end - 1], Kind::Fence { open: true }) {
        if heading_only(&kinds[..end - 1]) {
            if end < n {
                end += 1;
            }
        } else {
            while end > 1 && matches!(kinds[end - 1], Kind::Fence { open: true }) {
                end -= 1;
            }
        }
    }
    if end > 1 && matches!(kinds[end - 1], Kind::Row(RowKind::Header | RowKind::Delimiter)) {
        if table_starts_after_heading(kinds, end) {
            while end < n && !matches!(kinds[end - 1], Kind::Row(RowKind::Body)) {
                end += 1;
            }
        } else {
            while end > 1 && matches!(kinds[end - 1], Kind::Row(RowKind::Header | RowKind::Delimiter)) {
                end -= 1;
            }
        }
    }
    end.max(1).min(n)
}

fn heading_only(kinds: &[Kind]) -> bool {
    kinds.iter().all(|k| matches!(k, Kind::Blank | Kind::Heading(_) | Kind::Underline))
}

fn table_starts_after_heading(kinds: &[Kind], end: usize) -> bool {
    let mut i = end;
    while i > 0 && matches!(kinds[i - 1], Kind::Row(RowKind::Header | RowKind::Delimiter) | Kind::Blank) {
        i -= 1;
    }
    heading_only(&kinds[..i])
}

/// Lines `from..to` of `body`, with a fence or a table heading put back when
/// the cut falls inside one. A cut that starts on a closing fence skips that
/// fence, because the piece before it already closed the block.
pub fn slice_body(body: &str, from: usize, to: usize) -> String {
    let p = parse(body);
    let to = to.min(p.lines.len());
    let mut from = from.min(to);
    if from > 0 && from < p.lines.len() && matches!(p.lines[from].kind, Kind::Fence { open: false }) {
        from += 1;
    }
    let from = from.min(to);
    let mut s = String::new();
    if from > 0
        && from < p.lines.len()
        && let Some(open) = fence_open(&p, from)
    {
        s.push_str(&line_src(body, &p, open));
        if !s.ends_with('\n') {
            s.push('\n');
        }
    }
    if from > 0
        && let Some(t) = p.tables.iter().find(|t| from > t.lines.start + 1 && from < t.lines.end)
    {
        for i in t.lines.start..(t.lines.start + 2).min(t.lines.end) {
            s.push_str(&line_src(body, &p, i));
        }
    }
    for i in from..to {
        s.push_str(&line_src(body, &p, i));
    }
    if to > from && to < p.lines.len() && inside_fence(&p, to - 1) {
        if !s.ends_with('\n') {
            s.push('\n');
        }
        s.push_str("```\n");
    }
    trim_slide(&s)
}

fn line_src(body: &str, p: &Parsed, i: usize) -> String {
    let units: Vec<u16> = body.encode_utf16().collect();
    let a = p.starts[i];
    let z = p.starts.get(i + 1).copied().unwrap_or(units.len());
    String::from_utf16_lossy(&units[a..z])
}

fn fence_open(p: &Parsed, i: usize) -> Option<usize> {
    let open = (0..i).rev().find(|&j| matches!(p.lines[j].kind, Kind::Fence { open: true }))?;
    (!(open + 1..=i).any(|k| matches!(p.lines[k].kind, Kind::Fence { open: false }))).then_some(open)
}

fn inside_fence(p: &Parsed, i: usize) -> bool {
    matches!(p.lines[i].kind, Kind::Fence { open: true }) || matches!(p.lines[i].kind, Kind::Code { .. }) && fence_open(p, i).is_some()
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
    fn a_page_break_is_neither_a_note_nor_on_the_slide() {
        let d = deck("# One\n\nshown\n\n<!-- pagebreak -->\n\n\\newpage\n\nmore\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].notes, "");
        assert!(!d[0].body.contains("pagebreak") && !d[0].body.contains("newpage"), "{:?}", d[0].body);
        assert!(d[0].body.contains("shown") && d[0].body.contains("more"));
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

    fn kinds(text: &str) -> Vec<Kind> {
        parse(text).lines.into_iter().map(|l| l.kind).collect()
    }

    #[test]
    fn a_piece_keeps_every_line_that_fits() {
        let k = kinds("# One\n\nhi\n");
        let feet: Vec<f64> = (1..=k.len()).map(|i| i as f64 * 20.0).collect();
        assert_eq!(piece_end(&k, &feet, 1_000.0), k.len());
    }

    #[test]
    fn a_piece_cuts_at_a_blank_when_the_rest_does_not_fit() {
        let text = "# One\n\nfirst\n\nsecond\n";
        let k = kinds(text);
        let feet: Vec<f64> = (1..=k.len()).map(|i| i as f64 * 20.0).collect();
        let second = (0..k.len()).find(|&i| slice_body(text, i, i + 1).contains("second")).expect("second paragraph");
        let room = feet[second] - 1.0;
        let end = piece_end(&k, &feet, room);
        assert!(end < k.len(), "cut {end} of {}", k.len());
        assert_eq!(k[end - 1], Kind::Blank);
        let head = slice_body(text, 0, end);
        let tail = slice_body(text, end, k.len());
        assert!(head.contains("first"), "{head}");
        assert!(!head.contains("second"), "{head}");
        assert!(tail.contains("second"), "{tail}");
    }

    #[test]
    fn a_piece_takes_one_line_when_even_that_is_tall() {
        let k = kinds("only\n");
        assert_eq!(piece_end(&k, &[400.0], 80.0), 1);
    }

    #[test]
    fn a_cut_inside_a_fence_closes_and_opens_it() {
        let text = "```\none\ntwo\nthree\n```\n";
        let k = kinds(text);
        let mid = k.iter().position(|kind| matches!(kind, Kind::Code { first: false, last: false })).unwrap_or(2);
        let head = slice_body(text, 0, mid + 1);
        let tail = slice_body(text, mid + 1, k.len());
        assert!(head.trim_end().ends_with("```"), "{head}");
        assert!(tail.trim_start().starts_with("```"), "{tail}");
        assert!(head.contains("one"), "{head}");
        assert!(tail.contains("three"), "{tail}");
    }

    #[test]
    fn a_cut_inside_a_table_repeats_the_heading() {
        let text = "| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n";
        let k = kinds(text);
        let row = k.iter().position(|kind| matches!(kind, Kind::Row(RowKind::Body))).unwrap();
        let tail = slice_body(text, row + 1, k.len());
        assert!(tail.contains("| a | b |"), "{tail}");
        assert!(tail.contains("| 3 | 4 |"), "{tail}");
        assert!(!tail.contains("| 1 | 2 |"), "{tail}");
    }

    /// Split like `fit_one`, with a made-up line height, so the cut can be
    /// checked without a window.
    fn split_all(text: &str, room: f64) -> Vec<String> {
        let mut body = text.trim_matches(['\n', '\r']).to_owned();
        let mut pieces = Vec::new();
        for _ in 0..50 {
            let k = kinds(&body);
            let feet: Vec<f64> = (1..=k.len()).map(|i| i as f64 * 20.0).collect();
            if k.is_empty() || feet.last().copied().unwrap_or(0.0) <= room + 0.5 {
                pieces.push(body);
                return pieces;
            }
            let end = piece_end(&k, &feet, room).max(1).min(k.len());
            if end >= k.len() {
                pieces.push(body);
                return pieces;
            }
            let head = slice_body(&body, 0, end);
            let tail = slice_body(&body, end, k.len());
            if head.is_empty() || tail.is_empty() || tail == body {
                pieces.push(body);
                return pieces;
            }
            pieces.push(head);
            body = tail;
        }
        pieces.push(body);
        pieces
    }

    fn fence_slide(lines: usize) -> String {
        let mut text = String::from("# Code slide\n\n```\n");
        for i in 1..=lines {
            text.push_str(&format!("code line {i:02}\n"));
        }
        text.push_str("```\n\nAFTER-FENCE\n");
        text
    }

    #[test]
    fn a_heading_stays_with_the_first_piece_of_a_long_fence() {
        let pieces = split_all(&fence_slide(6), 120.0);
        assert!(pieces.len() > 1, "{pieces:?}");
        assert!(pieces[0].contains("Code slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("code line 01"), "{:?}", pieces[0]);
    }

    fn table_slide(rows: usize) -> String {
        let mut text = String::from("# Table slide\n\n| n | words |\n| --- | --- |\n");
        for i in 1..=rows {
            text.push_str(&format!("| {i:02} | row {i:02} |\n"));
        }
        text.push_str("\nAFTER-TABLE\n");
        text
    }

    #[test]
    fn a_heading_stays_with_the_first_piece_of_a_long_table() {
        let pieces = split_all(&table_slide(6), 120.0);
        assert!(pieces.len() > 1, "{pieces:?}");
        assert!(pieces[0].contains("Table slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("row 01"), "{:?}", pieces[0]);
    }

    fn fenced_piece(body: &str) -> bool {
        let k = kinds(body);
        let open = k.iter().position(|kind| matches!(kind, Kind::Fence { open: true }));
        let close = k.iter().rposition(|kind| matches!(kind, Kind::Fence { open: false }));
        matches!((open, close), (Some(a), Some(b)) if a < b) && k.iter().any(|kind| matches!(kind, Kind::Code { .. }))
    }

    #[test]
    fn each_piece_of_a_split_fence_is_still_a_code_block() {
        let pieces = split_all(&fence_slide(6), 120.0);
        let code: Vec<_> = pieces.iter().filter(|p| p.contains("code line")).collect();
        assert!(code.len() > 1, "{pieces:?}");
        for p in code {
            assert!(fenced_piece(p), "{p}");
            assert!(!p.starts_with("```\n```"), "{p}");
        }
    }

    #[test]
    fn a_slice_that_starts_on_an_opening_fence_does_not_write_it_twice() {
        let text = fence_slide(6);
        let k = kinds(&text);
        let open = k.iter().position(|kind| matches!(kind, Kind::Fence { open: true })).unwrap();
        let piece = slice_body(&text, open, open + 4);
        assert!(piece.starts_with("```\ncode line 01"), "{piece}");
        assert!(!piece.starts_with("```\n```"), "{piece}");
        assert!(fenced_piece(&piece), "{piece}");
    }

    #[test]
    fn a_fence_after_a_paragraph_keeps_its_fences_when_split() {
        let mut text = String::from("intro paragraph\n\n```\n");
        for i in 1..=6 {
            text.push_str(&format!("code line {i:02}\n"));
        }
        text.push_str("```\n\nAFTER-FENCE\n");
        let pieces = split_all(&text, 80.0);
        let code: Vec<_> = pieces.iter().filter(|p| p.contains("code line")).collect();
        assert!(code.len() > 1, "{pieces:?}");
        for p in &code {
            assert!(fenced_piece(p), "{p}");
            assert!(!p.starts_with("```\n```"), "{p}");
        }
        let after = pieces.iter().find(|p| p.contains("AFTER-FENCE")).expect("after");
        assert!(!after.contains("```"), "{after}");
        assert!(kinds(after).iter().all(|k| !matches!(k, Kind::Code { .. } | Kind::Fence { .. })), "{after}");
    }

    #[test]
    fn the_line_after_a_split_fence_is_ordinary_text() {
        let pieces = split_all(&fence_slide(6), 120.0);
        let after = pieces.iter().find(|p| p.contains("AFTER-FENCE")).expect("after");
        assert_eq!(after.trim(), "AFTER-FENCE");
        assert!(kinds(after).iter().any(|k| matches!(k, Kind::Para)));
        assert!(kinds(after).iter().all(|k| !matches!(k, Kind::Code { .. } | Kind::Fence { .. })), "{after}");
    }

    #[test]
    fn a_long_paragraph_slide_still_continues() {
        let mut text = String::from("# Long slide\n\n");
        for i in 1..=8 {
            text.push_str(&format!("Paragraph {i:02} of the long section.\n\n"));
        }
        let pieces = split_all(&text, 120.0);
        assert!(pieces.len() > 1, "{pieces:?}");
        assert!(pieces[0].contains("Long slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("Paragraph 01"), "{:?}", pieces[0]);
        assert!(pieces.iter().any(|p| p.contains("Paragraph 08")), "{pieces:?}");
    }

    #[test]
    fn a_short_slide_stays_one_piece() {
        let text = "# Short slide\n\nThis short slide should fit.\n";
        let pieces = split_all(text, 1_000.0);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!(pieces[0].contains("Short slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("This short slide should fit."), "{:?}", pieces[0]);
    }

    #[test]
    fn a_heading_is_not_left_alone_when_only_the_opening_fence_fits() {
        let pieces = split_all(&fence_slide(6), 60.0);
        assert!(pieces.len() > 1, "{pieces:?}");
        assert!(pieces[0].contains("Code slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("code line 01"), "{:?}", pieces[0]);
        assert!(fenced_piece(&pieces[0]), "{:?}", pieces[0]);
    }

    #[test]
    fn a_heading_is_not_left_alone_when_only_the_table_heading_fits() {
        let pieces = split_all(&table_slide(6), 80.0);
        assert!(pieces.len() > 1, "{pieces:?}");
        assert!(pieces[0].contains("Table slide"), "{:?}", pieces[0]);
        assert!(pieces[0].contains("row 01"), "{:?}", pieces[0]);
    }
}
