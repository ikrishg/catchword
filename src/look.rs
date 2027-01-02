//! The two looks Catchword has: Rose Pine Dawn for light, Ayu Dark for dark.

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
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
}

/// The widths of the text Settings offers, in text sizes, and what each is called.
/// The first of them that is not wide enough for the window gives way to it.
pub const WIDTHS: [(&str, f64); 5] = [("Narrow", 30.0), ("Comfortable", 39.0), ("Wide", 50.0), ("Wider", 64.0), ("As wide as the window", f64::INFINITY)];

/// Which of `WIDTHS` the text has until changed.
pub const DEFAULT_WIDTH: usize = 1;

/// The space between lines Settings offers, as a share of the usual: each line's height is this much of what it is.
pub const SPACES: [(&str, f64); 4] = [("Tight", 0.86), ("Usual", 1.0), ("Open", 1.16), ("Airy", 1.34)];

/// Which of `SPACES` the lines have until changed.
pub const DEFAULT_SPACE: usize = 1;

impl Look {
    /// The same look with more between text and ground, for Increase Contrast:
    /// text as dark on light and as light on dark as it goes, the second ink and
    /// the lines firmer, and the tints that lie under text kept clear of it.
    pub fn stronger(&self) -> Look {
        Look {
            paper: self.paper,
            ink: [(0x1A1626, 1.0), (0xFFFFFF, 1.0)],
            soft: [(0x433E5A, 1.0), (0xC9D0D8, 1.0)],
            line: [(0x8F8A88, 1.0), (0x5C6677, 1.0)],
            wash: self.wash,
            accent: [(0x0B4159, 1.0), (0xFFCF70, 1.0)],
            select: [(0xC4BCB9, 1.0), (0x3388FF, 0.42)],
            mark: [(0xEA9D34, 0.42), (0x665424, 1.0)],
            leaf: [(0x1B4F5A, 1.0), (0xC7EE6B, 1.0)],
        }
    }
}

impl Default for Look {
    /// Light: Rose Pine Dawn (github.com/rose-pine/rose-pine-palette, dist/css/rose-pine.css).
    /// Dark: Ayu Dark (github.com/ayu-theme/ayu-colors, themes/dark.yaml).
    fn default() -> Look {
        Look {
            // dawn base, ayu editor.bg
            paper: [(0xFAF4ED, 1.0), (0x10141C, 1.0)],
            // dawn text, ayu editor.fg
            ink: [(0x575279, 1.0), (0xFCF8EC, 0.74)],
            // readable variants of dawn subtle (#797593) and ayu gray (#5A6673)
            soft: [(0x67637F, 1.0), (0x7A8490, 1.0)],
            // dawn highlight med, ayu ui.line
            line: [(0xDFDAD9, 1.0), (0x1B1F29, 1.0)],
            // dawn overlay, ayu surface.base
            wash: [(0xF2E9E1, 1.0), (0x0D1017, 1.0)],
            // dawn pine, ayu common.accent.tint
            accent: [(0x286983, 1.0), (0xE6B450, 1.0)],
            // dawn highlight med, ayu editor.selection.active
            select: [(0xDFDAD9, 1.0), (0x3388FF, 0.25)],
            // dawn gold, ayu editor.findMatch.active
            mark: [(0xEA9D34, 0.3), (0x4C4126, 1.0)],
            // readable variant of dawn foam (#56949F); ayu syntax.string
            leaf: [(0x336E7A, 1.0), (0xAAD94C, 1.0)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: u32) -> f64 {
        let f = |s: u32| {
            let v = f64::from(c >> s & 255) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
    }

    /// The colour `top` shows as over `ground`.
    fn over((top, a): (u32, f64), ground: u32) -> u32 {
        let c = |s: u32| (f64::from(top >> s & 255) * a + f64::from(ground >> s & 255) * (1.0 - a)).round() as u32;
        c(16) << 16 | c(8) << 8 | c(0)
    }

    fn ratio(a: u32, b: u32) -> f64 {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn light_is_rose_pine_dawn() {
        let l = Look::default();
        assert_eq!((l.paper[0].0, l.ink[0].0, l.accent[0].0), (0xFAF4ED, 0x575279, 0x286983));
    }

    #[test]
    fn dark_is_ayu_dark() {
        let l = Look::default();
        assert_eq!((l.paper[1].0, l.ink[1].0, l.accent[1].0), (0x10141C, 0xFCF8EC, 0xE6B450));
    }

    /// Text must stand out enough from every ground it is drawn on.
    #[test]
    fn both_looks_can_be_read() {
        check(&Look::default(), [6.0, 4.5, 4.5, 4.5]);
    }

    /// With Increase Contrast every text reaches the top grade, 7 to 1, and the
    /// rule that divides is clearly there.
    #[test]
    fn stronger_looks_can_be_read_much_better() {
        let s = Look::default().stronger();
        check(&s, [12.0, 7.0, 7.0, 7.0]);
        for i in 0..2 {
            assert!(ratio(s.line[i].0, s.paper[i].0) >= 3.0, "line {i}");
        }
        let d = Look::default();
        for i in 0..2 {
            assert!(ratio(over(s.ink[i], s.paper[i].0), s.paper[i].0) > ratio(over(d.ink[i], d.paper[i].0), d.paper[i].0));
            assert!(ratio(s.soft[i].0, s.paper[i].0) > ratio(d.soft[i].0, d.paper[i].0));
            assert!(ratio(s.line[i].0, s.paper[i].0) > ratio(d.line[i].0, d.paper[i].0));
        }
        assert_eq!((s.paper, s.wash), (d.paper, d.wash));
    }

    #[test]
    fn the_choices_for_width_and_spacing_start_at_the_old_look() {
        assert_eq!(WIDTHS[DEFAULT_WIDTH].1, 39.0);
        assert_eq!(SPACES[DEFAULT_SPACE].1, 1.0);
        assert!(WIDTHS.windows(2).all(|w| w[0].1 < w[1].1) && SPACES.windows(2).all(|w| w[0].1 < w[1].1));
    }

    fn check(l: &Look, [ink_least, soft_least, accent_least, leaf_least]: [f64; 4]) {
        for i in 0..2 {
            let p = l.paper[i].0;
            let ink = over(l.ink[i], p);
            for (what, c, least) in [("ink", ink, ink_least), ("soft", l.soft[i].0, soft_least), ("accent", l.accent[i].0, accent_least), ("leaf", l.leaf[i].0, leaf_least)] {
                for (ground, g) in [("paper", p), ("wash", over(l.wash[i], p))] {
                    assert!(ratio(c, g) >= least, "{what} on {ground} {i}: {:.2}", ratio(c, g));
                }
            }
            for (what, ground) in [("select", over(l.select[i], p)), ("mark", over(l.mark[i], p))] {
                for (t, c) in [("ink", ink), ("soft", l.soft[i].0)] {
                    let least = if t == "ink" { 4.5 } else { 3.0 };
                    if t == "soft" && what == "mark" {
                        continue;
                    }
                    assert!(ratio(c, ground) >= least, "{t} on {what} {i}: {:.2}", ratio(c, ground));
                }
            }
        }
    }

    /// Only these two looks exist: nothing reads a theme from a file.
    #[test]
    fn custom_themes_are_gone() {
        let app = include_str!("app.rs");
        for gone in ["Themes", ".theme", "setTheme", "look::read", "BUILT_IN"] {
            assert!(!app.contains(gone), "{gone}");
        }
        assert!(!include_str!("look.rs").split("mod tests").next().unwrap().contains("fn read"));
    }
}
