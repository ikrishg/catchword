//! Bookmarks for a PDF that Core Graphics wrote.
//!
//! `CGPDFContextSetOutline` and PDFKit both leave them out on macOS 27.2, so
//! they are added here the way the PDF format means changes to be made: new
//! objects and a new table at the end of the file, with nothing before them
//! touched. A file that is not as expected is left alone.

use std::fmt::Write;

pub struct Mark {
    pub level: u8,
    pub text: String,
    /// Counted from 0.
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

fn after<'a>(s: &'a [u8], key: &str) -> Option<&'a [u8]> {
    find(s, key.as_bytes()).map(|i| &s[i + key.len()..])
}

fn find(s: &[u8], what: &[u8]) -> Option<usize> {
    s.windows(what.len()).position(|w| w == what)
}

fn number(s: &[u8]) -> Option<(usize, &[u8])> {
    let s = s.trim_ascii_start();
    let n = s.iter().take_while(|b| b.is_ascii_digit()).count();
    Some((std::str::from_utf8(&s[..n]).ok()?.parse().ok()?, &s[n..]))
}

struct File<'a> {
    all: &'a [u8],
    /// Where each object starts.
    at: Vec<Option<usize>>,
    root: usize,
    info: Option<usize>,
    id: Option<&'a [u8]>,
    table: usize,
}

impl<'a> File<'a> {
    fn read(all: &'a [u8]) -> Option<File<'a>> {
        let tail = all.len().saturating_sub(1024);
        let i = tail + all[tail..].windows(9).rposition(|w| w == b"startxref")?;
        let table = number(&all[i + 9..])?.0;
        let mut s = all.get(table..)?.strip_prefix(b"xref")?;
        let mut at = Vec::new();
        while let Some((first, r)) = number(s) {
            let (count, r) = number(r)?;
            s = r.trim_ascii_start();
            if first != at.len() || count > all.len() / 20 {
                return None;
            }
            for _ in 0..count {
                let e = s.get(..20)?;
                at.push(if e[17] == b'n' { Some(number(e)?.0) } else { None });
                s = &s[20..];
            }
        }
        let t = s.trim_ascii_start().strip_prefix(b"trailer")?;
        if after(t, "/Prev").is_some() {
            return None;
        }
        let id = find(t, b"/ID").and_then(|i| find(&t[i..], b"]").map(|z| &t[i..=i + z]));
        Some(File { all, at, root: number(after(t, "/Root")?)?.0, info: after(t, "/Info").and_then(number).map(|n| n.0), id, table })
    }

    /// The dictionary of an object, brackets included.
    fn dict(&self, n: usize) -> Option<&'a [u8]> {
        let s = self.all.get((*self.at.get(n)?)?..)?;
        let (m, r) = number(s)?;
        let r = number(r)?.1.trim_ascii_start().strip_prefix(b"obj")?.trim_ascii_start();
        if m != n || !r.starts_with(b"<<") {
            return None;
        }
        let (mut deep, mut i) = (0, 0);
        while i + 1 < r.len() {
            match &r[i..i + 2] {
                b"<<" => deep += 1,
                b">>" => deep -= 1,
                _ => {
                    i += 1;
                    continue;
                }
            }
            i += 2;
            if deep == 0 {
                return Some(&r[..i]);
            }
        }
        None
    }

    fn pages(&self, n: usize, out: &mut Vec<usize>, deep: usize) -> Option<()> {
        let d = self.dict(n)?;
        let Some(kids) = after(d, "/Kids") else {
            out.push(n);
            return Some(());
        };
        let mut s = kids.trim_ascii_start().strip_prefix(b"[")?;
        while !s.trim_ascii_start().starts_with(b"]") {
            let (k, r) = number(s)?;
            s = number(r)?.1.trim_ascii_start().strip_prefix(b"R")?;
            if deep > 20 {
                return None;
            }
            self.pages(k, out, deep + 1)?;
        }
        Some(())
    }
}

/// Less than this much of a line on a page, in points, is not something to read.
const LEAST: f64 = 3.0;

/// How many pages to keep: all but the empty ones at the end, and always one.
///
/// `sheets` are the top and height of each page, and `ink` the top and bottom
/// of each line, picture or rule; all counted down from the top of the text.
pub fn pages_with_ink(sheets: &[(f64, f64)], ink: &[(f64, f64)]) -> usize {
    let shows = |(top, high): &(f64, f64)| ink.iter().any(|(a, z)| z.min(top + high) - a.max(*top) > LEAST);
    sheets.iter().rposition(shows).map_or(sheets.len().min(1), |i| i + 1)
}

pub fn with_bookmarks(file: &[u8], marks: &[Mark]) -> Option<Vec<u8>> {
    if marks.is_empty() {
        return None;
    }
    let f = File::read(file)?;
    let root = f.dict(f.root)?;
    if after(root, "/Outlines").is_some() {
        return None;
    }
    let mut pages = Vec::new();
    f.pages(number(after(root, "/Pages")?)?.0, &mut pages, 0)?;

    // The first new object is the top; mark i is object `new + 1 + i`.
    let new = f.at.len();
    let name = |i: Option<usize>| i.map_or(new, |i| new + 1 + i);
    let mut up: Vec<Option<usize>> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (i, m) in marks.iter().enumerate() {
        while open.last().is_some_and(|o| marks[*o].level >= m.level) {
            open.pop();
        }
        up.push(open.last().copied());
        open.push(i);
    }
    // What is under the top, then under each mark.
    let mut lists: Vec<Vec<usize>> = vec![Vec::new(); marks.len() + 1];
    for (i, u) in up.iter().enumerate() {
        lists[u.map_or(0, |u| u + 1)].push(i);
    }
    let mut below = vec![0usize; marks.len()];
    for i in (0..marks.len()).rev() {
        if let Some(u) = up[i] {
            below[u] += below[i] + 1;
        }
    }

    let mut out = file.to_vec();
    if out.last() != Some(&b'\n') {
        out.push(b'\n');
    }
    let mut table: Vec<(usize, usize)> = Vec::new();
    let mut put = |n: usize, body: &[u8]| {
        table.push((n, out.len()));
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    let mut cat = root[..root.len() - 2].to_vec();
    cat.extend_from_slice(format!("/Outlines {new} 0 R /PageMode /UseOutlines >>").as_bytes());
    put(f.root, &cat);
    let ends = |l: &[usize]| l.first().zip(l.last()).map_or(String::new(), |(a, z)| format!(" /First {} 0 R /Last {} 0 R", name(Some(*a)), name(Some(*z))));
    put(new, format!("<< /Type /Outlines{} /Count {} >>", ends(&lists[0]), marks.len()).as_bytes());
    for (i, m) in marks.iter().enumerate() {
        let mut s = String::from("<< /Title <FEFF");
        for u in m.text.encode_utf16() {
            let _ = write!(s, "{u:04X}");
        }
        let _ = write!(s, "> /Parent {} 0 R", name(up[i]));
        let row = &lists[up[i].map_or(0, |u| u + 1)];
        let k = row.iter().position(|x| *x == i)?;
        if k > 0 {
            let _ = write!(s, " /Prev {} 0 R", name(Some(row[k - 1])));
        }
        if let Some(n) = row.get(k + 1) {
            let _ = write!(s, " /Next {} 0 R", name(Some(*n)));
        }
        s.push_str(&ends(&lists[i + 1]));
        if below[i] > 0 {
            let _ = write!(s, " /Count {}", below[i]);
        }
        let _ = write!(s, " /Dest [ {} 0 R /XYZ {:.1} {:.1} 0 ] >>", pages.get(m.page)?, m.x, m.y);
        put(new + 1 + i, s.as_bytes());
    }
    let start = out.len();
    let mut s = String::from("xref\n");
    let _ = write!(s, "{} 1\n{:010} 00000 n \n{} {}\n", table[0].0, table[0].1, new, table.len() - 1);
    for (_, at) in &table[1..] {
        let _ = write!(s, "{at:010} 00000 n \n");
    }
    let _ = write!(s, "trailer\n<< /Size {} /Root {} 0 R /Prev {}", new + 1 + marks.len(), f.root, f.table);
    if let Some(i) = f.info {
        let _ = write!(s, " /Info {i} 0 R");
    }
    out.extend_from_slice(s.as_bytes());
    if let Some(id) = f.id {
        out.push(b' ');
        out.extend_from_slice(id);
    }
    out.extend_from_slice(format!(" >>\nstartxref\n{start}\n%%EOF\n").as_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Vec<u8> {
        let mut o = b"%PDF-1.3\n".to_vec();
        let mut at = Vec::new();
        for s in ["<< /Type /Page /Parent 2 0 R >>", "<< /Type /Pages /Kids [ 1 0 R 4 0 R ] /Count 2 >>", "<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Page /Parent 2 0 R /A << /B 1 >> >>"] {
            at.push(o.len());
            o.extend(format!("{} 0 obj\n{s}\nendobj\n", at.len()).bytes());
        }
        let x = o.len();
        o.extend(b"xref\n0 5\n0000000000 65535 f \n");
        for a in at {
            o.extend(format!("{a:010} 00000 n \n").bytes());
        }
        o.extend(format!("trailer\n<< /Size 5 /Root 3 0 R /ID [ <aa> <bb> ] >>\nstartxref\n{x}\n%%EOF\n").bytes());
        o
    }

    // Pages of 700 points; AppKit has moved a line that would not fit to the
    // next page, so the second starts at 690.
    const SHEETS: [(f64, f64); 3] = [(0.0, 690.0), (690.0, 700.0), (1390.0, 700.0)];

    #[test]
    fn content_ending_at_the_foot_of_a_page_leaves_off_the_next() {
        let ink = [(0.0, 20.0), (20.0, 690.0), (690.0, 1390.0)];
        assert_eq!(pages_with_ink(&SHEETS, &ink), 2);
        // Spacing below the last line is not ink.
        assert_eq!(pages_with_ink(&SHEETS[..2], &[(0.0, 690.0)]), 1);
    }

    #[test]
    fn one_line_on_a_new_page_keeps_it() {
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (690.0, 1380.0), (1390.0, 1408.0)]), 3);
        // Only a sliver over the edge, as the foot of a code block's ground.
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (690.0, 1380.0), (1388.0, 1392.0)]), 2);
    }

    #[test]
    fn one_empty_page_at_the_end_goes() {
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (690.0, 1200.0)]), 2);
        // An empty page between two that are not stays where it is.
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (1390.0, 1410.0)]), 3);
        // A file with nothing in it still makes one page.
        assert_eq!(pages_with_ink(&SHEETS, &[]), 1);
        assert_eq!(pages_with_ink(&[], &[(0.0, 10.0)]), 0);
    }

    #[test]
    fn a_picture_or_rule_alone_on_the_last_page_keeps_it() {
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (690.0, 1390.0), (1390.0, 1510.0)]), 3);
        assert_eq!(pages_with_ink(&SHEETS, &[(0.0, 690.0), (690.0, 1390.0), (1390.0, 1400.0)]), 3);
    }

    #[test]
    fn adds_bookmarks_and_touches_nothing_else() {
        let f = small();
        let m = |level, text: &str, page| Mark { level, text: text.into(), page, x: 1.0, y: 2.0 };
        let marks = [m(1, "A", 0), m(3, "é", 0), m(2, "B", 1), m(1, "C", 1)];
        let out = with_bookmarks(&f, &marks).unwrap();
        assert!(out.starts_with(&f));
        let s = String::from_utf8_lossy(&out[f.len()..]).into_owned();
        assert!(s.starts_with("3 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R"), "{s}");
        assert!(s.contains("5 0 obj\n<< /Type /Outlines /First 6 0 R /Last 9 0 R /Count 4 >>"), "{s}");
        assert!(s.contains("6 0 obj\n<< /Title <FEFF0041> /Parent 5 0 R /Next 9 0 R /First 7 0 R /Last 8 0 R /Count 2 /Dest [ 1 0 R /XYZ 1.0 2.0 0 ] >>"), "{s}");
        assert!(s.contains("8 0 obj\n<< /Title <FEFF0042> /Parent 6 0 R /Prev 7 0 R /Dest [ 4 0 R"), "{s}");
        // Every place in the new table is where its object starts.
        let x = number(after(&out[f.len()..], "startxref").unwrap()).unwrap().0;
        for l in String::from_utf8_lossy(&out[x..]).lines().filter(|l| l.ends_with("n ")) {
            let at: usize = l[..10].parse().unwrap();
            assert!(out[at..at + 10].windows(6).any(|w| w == b" 0 obj"));
        }
        assert!(with_bookmarks(&f, &[m(1, "A", 9)]).is_none());
        assert!(with_bookmarks(&out, &marks).is_none());
        for i in 0..f.len() {
            let _ = with_bookmarks(&f[..i], &marks);
        }
    }
}
