//! The printed page: where one ends and the next begins, the margins, and what
//! the header and the foot say. No Mac code is in here.

use crate::markdown::{Kind, RowKind};

/// A line of the file that asks for a new page: the comment `<!-- pagebreak -->`
/// (also `page-break` and `newpage`, in any case), or `\newpage`, `\pagebreak`
/// or `\clearpage` alone on the line.
pub fn is_page_break(line: &str) -> bool {
    let t = line.trim();
    if let Some(c) = t.strip_prefix('\\') {
        return ["newpage", "pagebreak", "clearpage"].iter().any(|w| c.eq_ignore_ascii_case(w));
    }
    let Some(inner) = t.strip_prefix("<!--").and_then(|t| t.strip_suffix("-->")) else { return false };
    let words: String = inner.chars().filter(|c| !matches!(c, ' ' | '\t' | '-' | '_')).collect::<String>().to_ascii_lowercase();
    words == "pagebreak" || words == "newpage"
}

/// One line of the file as laid out: what it is, the top and foot of each row
/// of type it takes, and whether it starts a new page.
pub struct Line<'a> {
    pub kind: Kind,
    pub rows: &'a [(f64, f64)],
    pub breaks: bool,
}

#[derive(Clone, Copy)]
struct Atom {
    top: f64,
    foot: f64,
    line: usize,
    /// Which row of its line this is, and how many the line has.
    part: usize,
    of: usize,
    kind: Kind,
}

/// Something under this fraction of a page is not cut when it can be moved.
const SMALL: f64 = 0.4;
/// A page is not ended before this fraction of it is used, unless nothing else fits.
const FULL: f64 = 0.25;
/// Room kept above the first line of a page, for what is drawn above a line.
const ABOVE: f64 = 6.0;

/// The part of the view on each page, as its top and foot, for pages `room`
/// high in a view `total` high.
///
/// A page ends between two rows of type, and never through one. Where it can,
/// it does not leave a heading at its foot, cut a table or a block of code
/// with fewer than two rows on either side, cut a short table or block of code
/// at all, or leave one line of a paragraph alone. A line that asks for a new
/// page (`breaks`) ends the page it is on, and is not drawn. Such a rule is
/// given up one at a time when nothing else would fit.
pub fn pages(lines: &[Line], total: f64, room: f64) -> Vec<(f64, f64)> {
    let room = room.max(20.0);
    let mut atoms: Vec<Atom> = Vec::new();
    // A new page is asked for after this atom.
    let mut forced: Vec<bool> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.breaks {
            if let Some(f) = forced.last_mut() {
                *f = true;
            }
            continue;
        }
        let (Some(a), Some(z)) = (l.rows.first(), l.rows.last()) else { continue };
        if matches!(l.kind, Kind::Row(_)) {
            atoms.push(Atom { top: a.0, foot: z.1, line: i, part: 0, of: 1, kind: l.kind });
            forced.push(false);
        } else {
            for (j, r) in l.rows.iter().enumerate() {
                atoms.push(Atom { top: r.0, foot: r.1, line: i, part: j, of: l.rows.len(), kind: l.kind });
                forced.push(false);
            }
        }
    }
    // Blank lines at the end are not a page.
    while atoms.len() > 1 && atoms.last().is_some_and(|a| a.kind == Kind::Blank) {
        atoms.pop();
        forced.pop();
    }
    let n = atoms.len();
    if n == 0 {
        return vec![(0.0, total.min(room))];
    }
    let blocks = Blocks::of(&atoms, room);
    let mut out = Vec::new();
    // The atom a page starts with, and where it starts.
    let (mut i, mut s) = (0, 0.0);
    loop {
        let all = atoms[n - 1].foot;
        // The first atom after `i` that a new page is asked for after.
        let asked = (i..n - 1).find(|&k| forced[k]);
        if all - s <= room + 0.5 && asked.is_none() {
            out.push((s, (s + room).min(total).max(all)));
            return out;
        }
        // Where a page ends if it ends before atom `c`: in the gap, or just under a row that asks for a new page.
        let cut_y = |c: usize| if forced[c - 1] { atoms[c - 1].foot } else { (atoms[c - 1].foot + atoms[c].top) / 2.0 };
        let fits = |c: usize| (if forced[c - 1] { atoms[c - 1].foot } else { cut_y(c) }) - s <= room + 0.5;
        let limit = asked.map_or(n, |k| k + 1);
        let cut = match asked {
            Some(k) if fits(k + 1) => Some(k + 1),
            _ => (0..4).find_map(|level| {
                let least = if level < 3 { FULL * room } else { 0.0 };
                (i + 1..limit.min(n)).rev().find(|&c| fits(c) && cut_y(c) - s >= least && blocks.allows(&atoms, c, level))
            }),
        };
        match cut {
            Some(c) => {
                let e = cut_y(c).min(s + room).max(atoms[c - 1].foot);
                out.push((s, e));
                i = c;
                // Blank lines do not start a page.
                while i < n - 1 && atoms[i].kind == Kind::Blank && !forced[i] {
                    i += 1;
                }
                s = (atoms[i].top - ABOVE).max(e);
            }
            None => {
                // A row of type taller than a page: the page ends where the room does.
                let e = s + room;
                out.push((s, e));
                s = e;
                match (i..n).find(|&k| atoms[k].foot > e) {
                    Some(k) => i = k,
                    None => return out,
                }
            }
        }
    }
}

/// Blocks that stay together, found once for a run.
struct Blocks {
    /// For each atom, the first and the end of the code or the table it is in.
    of: Vec<Option<(usize, usize)>>,
    /// Whether that block is short enough to move whole.
    small: Vec<bool>,
}

impl Blocks {
    fn of(atoms: &[Atom], room: f64) -> Blocks {
        let n = atoms.len();
        let class = |k: Kind| match k {
            Kind::Code { .. } | Kind::Fence { .. } => 1,
            Kind::Row(_) => 2,
            _ => 0,
        };
        let mut of = vec![None; n];
        let mut small = vec![false; n];
        let mut a = 0;
        while a < n {
            let c = class(atoms[a].kind);
            let mut z = a + 1;
            // A table or code block of its own: the next atom is another block when a new header or fence opens.
            while z < n && c != 0 && class(atoms[z].kind) == c && !starts_block(atoms[z].kind) {
                z += 1;
            }
            if c != 0 {
                let short = atoms[z - 1].foot - atoms[a].top <= SMALL * room;
                for k in a..z {
                    of[k] = Some((a, z));
                    small[k] = short;
                }
            }
            a = z;
        }
        Blocks { of, small }
    }

    /// Whether a page may end before atom `c`, when up to `level` rules are given up.
    fn allows(&self, atoms: &[Atom], c: usize, level: u8) -> bool {
        if level >= 3 {
            return true;
        }
        let (p, q) = (atoms[c - 1], atoms[c]);
        // A heading stays with what is under it, across blank lines too.
        let before = (0..c).rev().find(|&k| atoms[k].kind != Kind::Blank).map(|k| atoms[k].kind);
        if matches!(before, Some(Kind::Heading(_) | Kind::Underline)) {
            return false;
        }
        if p.line == q.line {
            // Rows of one paragraph.
            if matches!(p.kind, Kind::Heading(_)) {
                return false;
            }
            return level > 0 || (p.of >= 4 && q.part >= 2 && q.part + 2 <= p.of);
        }
        let (Some(bp), Some(bq)) = (self.of[c - 1], self.of[c]) else { return true };
        if bp != bq {
            return true;
        }
        if self.small[c] && level < 2 {
            return false;
        }
        match q.kind {
            Kind::Row(_) => {
                if matches!(p.kind, Kind::Row(RowKind::Header | RowKind::Delimiter)) {
                    return false;
                }
                let body = |r: std::ops::Range<usize>| atoms[r].iter().filter(|a| a.kind == Kind::Row(RowKind::Body)).count();
                let (before, after) = (body(bp.0..c), body(c..bp.1));
                level > 0 || (before >= 2 && after >= 2)
            }
            _ => {
                if matches!(p.kind, Kind::Fence { open: true }) || matches!(q.kind, Kind::Fence { open: false }) {
                    return false;
                }
                let code = |r: std::ops::Range<usize>| atoms[r].iter().filter(|a| matches!(a.kind, Kind::Code { .. })).count();
                level > 0 || (code(bp.0..c) >= 2 && code(c..bp.1) >= 2)
            }
        }
    }
}

/// Whether a line begins a new table or a new block of code, within a run of the same kind.
fn starts_block(k: Kind) -> bool {
    matches!(k, Kind::Row(RowKind::Header) | Kind::Fence { open: true })
}

/// What can stand in a header or a foot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Item {
    #[default]
    Nothing,
    /// “2”
    Number,
    /// “Page 2 of 5”
    NumberOf,
    /// The first heading, or the name of the file without its ending.
    Title,
    /// The day of printing.
    Date,
    /// The name of the file, with its ending.
    Name,
}

pub const ITEMS: [Item; 6] = [Item::Nothing, Item::Number, Item::NumberOf, Item::Title, Item::Date, Item::Name];

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Nothing => "Nothing",
            Item::Number => "Page number",
            Item::NumberOf => "Page 2 of 5",
            Item::Title => "Title",
            Item::Date => "Date",
            Item::Name => "File name",
        }
    }

    pub fn from_index(i: usize) -> Item {
        ITEMS.get(i).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        ITEMS.iter().position(|i| *i == self).unwrap_or(0)
    }
}

/// What a job says about the file it prints.
pub struct Facts<'a> {
    pub title: &'a str,
    pub name: &'a str,
    pub date: &'a str,
}

/// The words for an item on page `page` of `pages`.
pub fn words(item: Item, page: usize, pages: usize, f: &Facts) -> String {
    match item {
        Item::Nothing => String::new(),
        Item::Number => page.to_string(),
        Item::NumberOf => format!("Page {page} of {pages}"),
        Item::Title => f.title.to_owned(),
        Item::Date => f.date.to_owned(),
        Item::Name => f.name.to_owned(),
    }
}

/// The left, the middle and the right of a header or a foot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Band(pub [Item; 3]);

impl Band {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|i| *i == Item::Nothing)
    }
}

/// The paper's margins in points, and the header and the foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    /// Top, right, bottom, left.
    pub margins: [f64; 4],
    pub head: Band,
    pub foot: Band,
}

/// The margins printing has always had, and no header or foot.
pub const STANDARD: Setup = Setup { margins: [60.0, 64.0, 60.0, 64.0], head: Band([Item::Nothing; 3]), foot: Band([Item::Nothing; 3]) };

/// The least a margin is where a header or a foot stands in it.
pub const BAND_MARGIN: f64 = 40.0;
/// No margin is wider than this, or narrower than nothing.
pub const WIDEST: f64 = 216.0;

impl Setup {
    /// Margins kept sensible, and wide enough for the header and the foot.
    pub fn margins(&self) -> [f64; 4] {
        let mut m = self.margins.map(|v| if v.is_finite() { v.clamp(0.0, WIDEST) } else { 0.0 });
        if !self.head.is_empty() {
            m[0] = m[0].max(BAND_MARGIN);
        }
        if !self.foot.is_empty() {
            m[2] = m[2].max(BAND_MARGIN);
        }
        m
    }
}

impl Default for Setup {
    fn default() -> Setup {
        STANDARD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Kind = Kind::Para;

    /// A line's kind, its rows and whether it asks for a new page.
    type Laid = (Kind, Vec<(f64, f64)>, bool);

    fn line(kind: Kind, top: f64, rows: usize, h: f64) -> (Kind, Vec<(f64, f64)>) {
        (kind, (0..rows).map(|r| (top + r as f64 * h, top + (r + 1) as f64 * h)).collect())
    }

    /// Lines stacked down a page with a gap of `gap` between them.
    fn stack(spec: &[(Kind, usize, bool)], h: f64, gap: f64) -> (Vec<Laid>, f64) {
        let mut y = 0.0;
        let mut v = Vec::new();
        for (k, rows, br) in spec {
            let (k, r) = line(*k, y, *rows, h);
            y += *rows as f64 * h + gap;
            v.push((k, r, *br));
        }
        (v, y)
    }

    fn run(spec: &[(Kind, usize, bool)], h: f64, room: f64) -> Vec<(f64, f64)> {
        let (v, total) = stack(spec, h, 0.0);
        let lines: Vec<_> = v.iter().map(|(k, r, b)| Line { kind: *k, rows: r, breaks: *b }).collect();
        pages(&lines, total, room)
    }

    fn row(b: RowKind) -> Kind {
        Kind::Row(b)
    }

    /// The number of the line at the top of each page, as lines of height 10.
    fn tops(p: &[(f64, f64)]) -> Vec<usize> {
        p.iter().map(|p| (p.1 / 10.0).round() as usize).collect()
    }

    #[test]
    fn page_breaks_are_written_in_a_few_ways() {
        for s in ["<!-- pagebreak -->", "<!--page-break-->", "  <!-- New Page -->  ", "<!-- PAGE_BREAK -->", "\\newpage", "\\pagebreak", "\\clearpage"] {
            assert!(is_page_break(s), "{s}");
        }
        for s in ["<!-- page -->", "<!-- a pagebreak follows -->", "pagebreak", "\\newpages", "<!-- pagebreak", "text <!-- pagebreak -->", ""] {
            assert!(!is_page_break(s), "{s}");
        }
    }

    #[test]
    fn a_text_that_fits_is_one_page() {
        let p = run(&[(P, 3, false), (Kind::Blank, 1, false), (P, 2, false)], 10.0, 100.0);
        assert_eq!(p.len(), 1);
        assert!(p[0].1 - p[0].0 <= 100.5);
    }

    #[test]
    fn no_row_of_type_is_cut_and_no_page_is_taller_than_the_room() {
        let p = run(&[(P, 25, false)], 10.0, 100.0);
        assert_eq!(p.len(), 3);
        for (a, z) in &p {
            assert!(z - a <= 100.5);
            assert!((a % 10.0).abs() < 1e-6 && (z % 10.0).abs() < 1e-6 || *z == 250.0, "{a} {z}");
        }
    }

    #[test]
    fn a_paragraph_is_not_left_with_one_line_on_either_page() {
        // Room for 11 rows; the paragraph after the blank line has 4, and only one would fit.
        let p = run(&[(P, 9, false), (Kind::Blank, 1, false), (P, 4, false)], 10.0, 110.0);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!((p[0].1 - 100.0).abs() < 0.01, "the paragraph moves whole: {p:?}");
        // One that is long enough is cut, with two rows each side at least.
        let p = run(&[(P, 9, false), (Kind::Blank, 1, false), (P, 8, false)], 10.0, 110.0);
        assert!(p[0].1 >= 100.0 + 20.0 - 0.01 || p[0].1 <= 100.0, "{p:?}");
        assert!(p.len() == 2 && p[0].1 <= 110.5, "{p:?}");
    }

    #[test]
    fn a_heading_is_not_left_at_the_foot() {
        // Room for 10 rows: 9 of text, the heading as the 10th, then a paragraph.
        let spec = [(P, 9, false), (Kind::Heading(2), 1, false), (P, 6, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2);
        assert_eq!(tops(&p)[0], 9, "the heading moves to the next page: {p:?}");
    }

    #[test]
    fn a_heading_with_blank_lines_after_it_is_not_left_at_the_foot() {
        let spec = [(P, 8, false), (Kind::Heading(1), 1, false), (Kind::Blank, 1, false), (P, 6, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(tops(&p)[0], 8, "{p:?}");
    }

    #[test]
    fn a_heading_is_given_up_when_it_is_all_there_is_room_for() {
        // Nothing but headings: a cut must still happen and must fit.
        let spec: Vec<_> = (0..30).map(|_| (Kind::Heading(1), 1, false)).collect();
        let p = run(&spec, 10.0, 100.0);
        assert!(p.len() >= 3);
        assert!(p.iter().all(|(a, z)| z - a <= 100.5));
    }

    #[test]
    fn a_table_is_cut_between_rows_and_keeps_its_header() {
        let mut spec = vec![(P, 7, false), (Kind::Blank, 1, false), (row(RowKind::Header), 1, false), (row(RowKind::Delimiter), 1, false)];
        spec.extend((0..40).map(|_| (row(RowKind::Body), 1, false)));
        let p = run(&spec, 10.0, 100.0);
        // Header and delimiter end on row 10; a cut there would leave them alone at the foot.
        assert_ne!(tops(&p)[0], 10, "{p:?}");
        assert_ne!(tops(&p)[0], 9, "{p:?}");
        assert!(p.iter().all(|(a, z)| z - a <= 100.5));
    }

    #[test]
    fn a_short_table_is_moved_whole() {
        let mut spec = vec![(P, 7, false), (Kind::Blank, 1, false), (row(RowKind::Header), 1, false), (row(RowKind::Delimiter), 1, false)];
        spec.extend((0..1).map(|_| (row(RowKind::Body), 1, false)));
        spec.push((P, 3, false));
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2);
        assert_eq!(tops(&p)[0], 8, "the table starts the second page: {p:?}");
    }

    #[test]
    fn a_long_block_of_code_leaves_two_lines_on_each_side() {
        // 5 rows of text, the fence, 7 lines of code and the closing fence.
        let mut spec = vec![(P, 5, false), (Kind::Fence { open: true }, 1, false)];
        spec.extend((0..7).map(|_| (Kind::Code { first: false, last: false }, 1, false)));
        spec.push((Kind::Fence { open: false }, 1, false));
        // Room for 10 rows: the cut goes after 4 lines of code.
        assert_eq!(tops(&run(&spec, 10.0, 100.0))[0], 10);
        // Room for 12 rows would leave 1 line of code for the next page, so one line less is kept.
        assert_eq!(tops(&run(&spec, 10.0, 120.0))[0], 11);
        // Room for 6 rows would end on the fence, and room for 7 after one line of code.
        assert_eq!(tops(&run(&spec, 10.0, 60.0))[0], 5);
        assert_eq!(tops(&run(&spec, 10.0, 70.0))[0], 5);
    }

    #[test]
    fn a_short_block_of_code_is_moved_whole() {
        let mut spec = vec![(P, 8, false), (Kind::Fence { open: true }, 1, false)];
        spec.extend((0..5).map(|_| (Kind::Code { first: false, last: false }, 1, false)));
        spec.push((Kind::Fence { open: false }, 1, false));
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2);
        assert_eq!(tops(&p)[0], 8, "{p:?}");
    }

    #[test]
    fn a_picture_is_not_cut() {
        // A picture is one tall row that does not fit in what is left.
        let (v, total) = stack(&[(P, 5, false)], 10.0, 0.0);
        let mut lines: Vec<_> = v.iter().map(|(k, r, b)| Line { kind: *k, rows: r, breaks: *b }).collect();
        let pic = [(50.0, 130.0)];
        lines.push(Line { kind: P, rows: &pic, breaks: false });
        let p = pages(&lines, total.max(130.0), 100.0);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].1 <= 100.5 && p[0].1 >= 50.0 && p[0].1 <= 90.0, "{p:?}");
        assert!(p[1].0 <= 50.0 + 0.5 + 6.0 && p[1].0 >= 50.0 - 6.5, "the second page starts at the picture: {p:?}");
    }

    #[test]
    fn a_picture_taller_than_a_page_is_cut_and_the_pages_still_end() {
        let pic = [(0.0, 250.0)];
        let lines = [Line { kind: P, rows: &pic, breaks: false }];
        let p = pages(&lines, 250.0, 100.0);
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p.iter().all(|(a, z)| z - a <= 100.5));
    }

    #[test]
    fn a_page_break_ends_the_page_and_is_not_drawn() {
        let spec = [(P, 2, false), (Kind::Html, 1, true), (P, 2, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2);
        // The first page ends just under its last row, the second starts at the next text.
        assert!((p[0].1 - 20.0).abs() < 0.01, "{p:?}");
        assert!(p[1].0 >= 30.0 - ABOVE - 0.5, "{p:?}");
    }

    #[test]
    fn a_page_break_at_the_foot_does_not_make_a_blank_page() {
        // The break after exactly a page of text.
        let spec = [(P, 10, false), (Kind::Html, 1, true), (P, 2, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn two_page_breaks_in_a_row_make_one_page_end() {
        let spec = [(P, 2, false), (Kind::Html, 1, true), (Kind::Html, 1, true), (P, 2, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn a_page_break_at_the_end_or_the_start_adds_no_page() {
        let p = run(&[(P, 2, false), (Kind::Html, 1, true)], 10.0, 100.0);
        assert_eq!(p.len(), 1, "{p:?}");
        let p = run(&[(Kind::Html, 1, true), (P, 2, false)], 10.0, 100.0);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn blank_lines_at_the_end_are_not_a_page() {
        let spec = [(P, 10, false), (Kind::Blank, 3, false)];
        let p = run(&spec, 10.0, 100.0);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn a_text_of_nothing_is_one_page() {
        assert_eq!(pages(&[], 0.0, 100.0).len(), 1);
    }

    #[test]
    fn pages_do_not_overlap_and_hold_every_row_of_type() {
        let spec: Vec<_> = (0..40).map(|i| (if i % 5 == 4 { Kind::Blank } else { P }, 3, false)).collect();
        let (v, total) = stack(&spec, 10.0, 6.0);
        let lines: Vec<_> = v.iter().map(|(k, r, b)| Line { kind: *k, rows: r, breaks: *b }).collect();
        let p = pages(&lines, total, 300.0);
        for w in p.windows(2) {
            assert!(w[1].0 >= w[0].1 - 0.01, "pages overlap: {p:?}");
        }
        assert!(p.iter().all(|(a, z)| z - a <= 300.5));
        // Every row of type is on a page.
        for (k, rows, _) in &v {
            for r in rows.iter().filter(|_| *k != Kind::Blank) {
                assert!(p.iter().any(|(a, z)| *a <= r.0 + 0.01 && r.1 <= *z + 0.01), "{r:?} is on no page: {p:?}");
            }
        }
    }

    #[test]
    fn words_for_a_header() {
        let f = Facts { title: "A title", name: "a.md", date: "1 Jan" };
        assert_eq!(words(Item::Number, 2, 5, &f), "2");
        assert_eq!(words(Item::NumberOf, 2, 5, &f), "Page 2 of 5");
        assert_eq!(words(Item::Title, 2, 5, &f), "A title");
        assert_eq!(words(Item::Name, 2, 5, &f), "a.md");
        assert_eq!(words(Item::Date, 2, 5, &f), "1 Jan");
        assert_eq!(words(Item::Nothing, 2, 5, &f), "");
    }

    #[test]
    fn items_are_found_again_by_their_place() {
        for (i, it) in ITEMS.iter().enumerate() {
            assert_eq!(Item::from_index(i), *it);
            assert_eq!(it.index(), i);
        }
        assert_eq!(Item::from_index(99), Item::Nothing);
    }

    #[test]
    fn a_header_or_foot_widens_its_margin_and_a_bad_margin_is_mended() {
        let mut s = Setup { margins: [10.0, 20.0, 5.0, f64::NAN], ..STANDARD };
        assert_eq!(s.margins(), [10.0, 20.0, 5.0, 0.0]);
        s.head = Band([Item::Title, Item::Nothing, Item::Nothing]);
        s.foot = Band([Item::Nothing, Item::Number, Item::Nothing]);
        assert_eq!(s.margins(), [BAND_MARGIN, 20.0, BAND_MARGIN, 0.0]);
        s.margins = [1e9, -5.0, 0.0, 0.0];
        assert_eq!(s.margins()[0], WIDEST);
        assert_eq!(s.margins()[1], 0.0);
    }

    #[test]
    fn the_standard_is_what_printing_always_had() {
        assert_eq!(STANDARD.margins(), [60.0, 64.0, 60.0, 64.0]);
        assert!(STANDARD.head.is_empty() && STANDARD.foot.is_empty());
    }
}
