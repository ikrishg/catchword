//! Themes: a few lines of `name = value`. See docs/themes.md.

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub name: String,
    /// Light and dark: colour and strength.
    pub paper: [(u32, f64); 2],
    pub ink: [(u32, f64); 2],
    pub soft: [(u32, f64); 2],
    pub line: [(u32, f64); 2],
    pub wash: [(u32, f64); 2],
    pub accent: [(u32, f64); 2],
    pub select: [(u32, f64); 2],
    pub mark: [(u32, f64); 2],
    pub leaf: [(u32, f64); 2],
    /// Empty for the ones that come with the Mac.
    pub font: String,
    pub code_font: String,
    /// Width of the text, in text sizes.
    pub width: f64,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            name: "Catchword".into(),
            paper: [(0xFCFCFC, 1.0), (0x1B1B1D, 1.0)],
            ink: [(0x232326, 1.0), (0xDCDBD8, 1.0)],
            soft: [(0x6C6C73, 1.0), (0x9A9AA1, 1.0)],
            line: [(0x232326, 0.13), (0xDCDBD8, 0.16)],
            wash: [(0x232326, 0.05), (0xDCDBD8, 0.075)],
            accent: [(0xBE3A24, 1.0), (0xF07A61, 1.0)],
            select: [(0xF7DAD3, 1.0), (0x57302A, 1.0)],
            mark: [(0xFBE9A6, 1.0), (0x5B4C1C, 1.0)],
            leaf: [(0x41694F, 1.0), (0x9FC2A8, 1.0)],
            font: String::new(),
            code_font: String::new(),
            width: 39.0,
        }
    }
}

/// The looks that come with the app, in the same words as a file.
pub const BUILT_IN: [&str; 4] = [
    "name = Catchword",
    "name = Almanac
paper = #F5EEDF, #211D17
ink = #33291D, #DDD3C0
soft = #74644D, #A39680
accent = #2F6B62, #7FBFB3
select = #DCE3D3, #2E4640
mark = #F0D58C, #5E4B1D
leaf = #7A5A1E, #D0B27A",
    "name = Plain
font = system
soft = #63636A, #A0A0A7
accent = #1F62C9, #7FB0FF
select = #CFE0FA, #2A4672
leaf = #2F7046, #9FC2A8",
    "name = Contrast
paper = #FFFFFF, #000000
ink = #000000, #FFFFFF
soft = #3D3D3D, #C8C8C8
line = #00000080, #FFFFFF80
accent = #A3200D, #FFA08A
leaf = #0F5A2C, #A8E6BA",
];

fn colour(s: &str) -> Option<(u32, f64)> {
    let h = s.trim().strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        3 => Some(((v >> 8 & 15) * 0x110000 + (v >> 4 & 15) * 0x1100 + (v & 15) * 0x11, 1.0)),
        6 => Some((v, 1.0)),
        8 => Some((v >> 8, f64::from(v & 255) / 255.0)),
        _ => None,
    }
}

/// Reads a theme. What it does not say stays as in the first theme; lines it
/// gets wrong are named.
pub fn read(text: &str, file: &str) -> (Look, Vec<String>) {
    let mut l = Look { name: file.to_owned(), ..Look::default() };
    let mut wrong = Vec::new();
    let mut lines = [false; 2];
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let mut good = false;
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().trim_matches('"'));
            let pair = {
                let mut c = v.split(',').map(colour);
                match (c.next().flatten(), c.next()) {
                    (Some(a), None) => Some([a, a]),
                    (Some(a), Some(Some(b))) => Some([a, b]),
                    _ => None,
                }
            };
            let place = match &*k {
                "paper" => Some(&mut l.paper),
                "ink" => Some(&mut l.ink),
                "soft" => Some(&mut l.soft),
                "line" => Some(&mut l.line),
                "wash" => Some(&mut l.wash),
                "accent" => Some(&mut l.accent),
                "select" => Some(&mut l.select),
                "mark" => Some(&mut l.mark),
                "leaf" => Some(&mut l.leaf),
                _ => None,
            };
            match (place, pair) {
                (Some(p), Some(c)) => {
                    *p = c;
                    good = true;
                    lines[0] |= k == "line";
                    lines[1] |= k == "wash";
                }
                (None, _) => {
                    good = !v.is_empty();
                    match &*k {
                        "name" => l.name = v.to_owned(),
                        "font" => l.font = v.to_owned(),
                        "code-font" => l.code_font = v.to_owned(),
                        "width" => match v.parse::<f64>() {
                            Ok(w) if (20.0..=80.0).contains(&w) => l.width = w,
                            _ => good = false,
                        },
                        _ => good = false,
                    }
                }
                _ => {}
            }
        }
        if !good {
            wrong.push(format!("line {}: {line}", n + 1));
        }
    }
    // Lines and grounds follow the ink unless they are named.
    if !lines[0] {
        l.line = [(l.ink[0].0, 0.13), (l.ink[1].0, 0.16)];
    }
    if !lines[1] {
        l.wash = [(l.ink[0].0, 0.05), (l.ink[1].0, 0.075)];
    }
    (l, wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_read() {
        for t in BUILT_IN {
            assert_eq!(read(t, "x").1, Vec::<String>::new());
        }
        assert_eq!(read(BUILT_IN[0], "x").0, Look::default());
        let (l, wrong) = read("# mine\npaper = #fff, #000\nink=#12345680\nwidth = 45\nwidth = 900\nfont = \"Iowan Old Style\"\nhm\ncolour = red\n", "Mine");
        assert_eq!((l.name.as_str(), l.paper, l.ink[1].0, l.width, l.font.as_str()), ("Mine", [(0xFFFFFF, 1.0), (0, 1.0)], 0x123456, 45.0, "Iowan Old Style"));
        assert_eq!(wrong, ["line 5: width = 900", "line 7: hm", "line 8: colour = red"]);
    }

    /// Text must stand out enough from its ground in every theme.
    #[test]
    fn themes_can_be_read_by_people() {
        let lum = |c: u32| {
            let f = |s: u32| {
                let v = f64::from(c >> s & 255) / 255.0;
                if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
        };
        let ratio = |a: u32, b: u32| {
            let (a, b) = (lum(a), lum(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for t in BUILT_IN {
            let l = read(t, "").0;
            for i in 0..2 {
                let p = l.paper[i].0;
                for (what, c, least) in [("ink", l.ink, 7.0), ("soft", l.soft, 4.5), ("accent", l.accent, 4.5), ("leaf", l.leaf, 4.5)] {
                    assert!(ratio(c[i].0, p) >= least, "{} {what} {i}: {:.2}", l.name, ratio(c[i].0, p));
                }
                assert!(ratio(l.ink[i].0, l.select[i].0) >= 4.5 && ratio(l.ink[i].0, l.mark[i].0) >= 4.5, "{} {i}", l.name);
            }
        }
    }
}
