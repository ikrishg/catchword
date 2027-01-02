//! Mermaid diagrams as SVG, in the colours of a look. naiad does the work.

use crate::look::Look;
use serde_json::{Map, Value, json};
use std::fmt::Write;

/// `sequence` blocks have the words of js-sequence-diagrams, which are nearly
/// the same as Mermaid's. `flow` blocks have those of flowchart.js.
fn mermaid(lang: &str, src: &str) -> String {
    if lang == "flow" {
        return flow(src);
    }
    if lang != "sequence" {
        return src.to_owned();
    }
    let mut out = String::from("sequenceDiagram\n");
    for l in src.lines().map(str::trim) {
        let line = if let Some(t) = l.strip_prefix("Title:") {
            format!("title {}", t.trim())
        } else if let (Some(n), true) = (l.find("->"), l.contains(':'))
            && l.find(':').is_some_and(|c| n < c)
        {
            let (a, b) = l.split_at(n + 2);
            format!("{a}>{}", b.trim_start_matches('>'))
        } else {
            l.to_owned()
        };
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A flowchart.js diagram in Mermaid's words. A node is `name=>kind: words`,
/// with `|state` and `:>link[target]` after the words if it likes; a path is
/// `a->b(right)->c`, and a condition or a parallel says which way it goes
/// first, as in `c(yes, right)` or `p(path1)`. Directions are left to the
/// layout, and states and targets are not drawn.
fn flow(src: &str) -> String {
    let mut nodes = String::new();
    let mut paths = String::new();
    let name = |s: &str| -> String { s.trim().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect() };
    for l in src.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some((id, rest)) = l.split_once("=>") {
            let (kind, words) = rest.split_once(':').unwrap_or((rest, ""));
            let (words, link) = match words.split_once(":>") {
                Some((w, k)) => (w, Some(k.split('[').next().unwrap_or_default().trim())),
                None => (words, None),
            };
            let words = words.rsplit_once('|').map_or(words, |(w, _)| w).trim();
            // A node with no words shows its name.
            let words = if words.is_empty() { id.trim() } else { words }.replace('"', "#quot;");
            let (open, close) = match kind.trim() {
                "start" | "end" => ("([", "])"),
                "subroutine" => ("[[", "]]"),
                "condition" => ("{", "}"),
                "inputoutput" => ("[/", "/]"),
                _ => ("[", "]"),
            };
            let id = name(id);
            let _ = writeln!(nodes, "  {id}{open}\"{words}\"{close}");
            if let Some(k) = link.filter(|k| !k.is_empty()) {
                let _ = writeln!(nodes, "  click {id} \"{}\"", k.replace('"', "%22"));
            }
        } else if l.contains("->") {
            let steps: Vec<(String, Option<&str>)> = l
                .split("->")
                .map(|s| match s.split_once('(') {
                    Some((n, a)) => {
                        let first = a.trim_end_matches(')').split(',').next().unwrap_or_default().trim();
                        (name(n), Some(first).filter(|f| matches!(*f, "yes" | "no") || f.starts_with("path")))
                    }
                    None => (name(s), None),
                })
                .collect();
            for w in steps.windows(2) {
                let ((a, way), (b, _)) = (&w[0], &w[1]);
                match way {
                    Some(way) => _ = writeln!(paths, "  {a} -->|{way}| {b}"),
                    None => _ = writeln!(paths, "  {a} --> {b}"),
                }
            }
        }
    }
    format!("flowchart TD\n{nodes}{paths}")
}

/// One of Mermaid's five themes, when the diagram names it in an `init`
/// directive or in the `config` of its front matter.
fn own_theme(src: &str) -> Option<&'static str> {
    let named = |s: &str| {
        let s = s.trim().trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | '}' | ' '));
        ["default", "neutral", "dark", "forest", "base"].into_iter().find(|t| s == *t)
    };
    let mut lines = src.lines().map(str::trim).skip_while(|l| l.is_empty());
    if lines.clone().next() == Some("---") {
        lines.next();
        for l in lines.by_ref().take_while(|l| *l != "---") {
            if let Some(t) = l.strip_prefix("theme:").and_then(named) {
                return Some(t);
            }
        }
    }
    for l in lines.filter(|l| l.starts_with("%%{")) {
        let at = l.find("theme\"").or_else(|| l.find("theme'"))? + 6;
        let value = l[at..].trim_start().strip_prefix(':')?;
        let end = value.find([',', '}']).unwrap_or(value.len());
        if let Some(t) = named(&value[..end]) {
            return Some(t);
        }
    }
    None
}

/// A link in a diagram: where it is, as x, y, width and height in the
/// diagram's own points, and where it leads.
pub type Link = ([f64; 4], String);

/// A diagram ready to draw: its SVG, its size and its links.
pub struct Drawn {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    pub links: Vec<Link>,
}

/// A diagram and its size, or what is wrong with its source.
pub fn svg(lang: &str, src: &str, look: &Look, dark: bool) -> Result<(String, f64, f64), String> {
    drawn(lang, src, look, dark).map(|d| (d.svg, d.width, d.height))
}

/// A diagram, in the colours of the look unless it names a theme of its own.
pub fn drawn(lang: &str, src: &str, look: &Look, dark: bool) -> Result<Drawn, String> {
    let src = &mermaid(lang, src);
    let mut o = naiad::Options::default();
    if let Some(t) = own_theme(src) {
        o.theme = Some(t.into());
    } else {
        o.theme = Some("base".into());
        o.theme_variables = Some(colours(look, dark));
    }
    o.output.css_variables = Some(false.into());
    let s = std::panic::catch_unwind(|| naiad::render(src, &o)).map_err(|_| "This diagram cannot be drawn".to_owned())?.map_err(|e| e.to_string())?;
    let size: Vec<f64> = value(&s, "viewBox").unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let &[x, y, w, h] = &size[..] else { return Err("This diagram has no size".into()) };
    fits(w, h)?;
    let links = links(&s).into_iter().map(|([lx, ly, lw, lh], k)| ([lx - x, ly - y, lw, lh], k)).collect();
    Ok(Drawn { svg: tidy(&s).replacen("width=\"100%\"", &format!("width=\"{w}\" height=\"{h}\""), 1), width: w, height: h, links })
}

/// Whether a drawing of this size can be shown: it has room inside and is not
/// as big as 50,000 points either way.
fn fits(w: f64, h: f64) -> Result<(), String> {
    if !(w > 0.0 && h > 0.0) {
        Err("This diagram is empty".into())
    } else if w >= 50_000.0 || h >= 50_000.0 {
        Err("This diagram is too large".into())
    } else {
        Ok(())
    }
}

/// The link at a point of a diagram, in its own points.
pub fn link_at(links: &[Link], x: f64, y: f64) -> Option<&str> {
    links.iter().find(|([lx, ly, w, h], _)| x >= *lx && x <= lx + w && y >= *ly && y <= ly + h).map(|(_, k)| &**k)
}

/// The links of a diagram as naiad writes it, each with the box around the
/// shapes inside it. Only `translate` moves are followed, which is all naiad
/// writes on a group.
fn links(s: &str) -> Vec<Link> {
    let mut out = Vec::new();
    // The move of each open group, and the link being read with its box.
    let mut groups: Vec<(f64, f64)> = Vec::new();
    let mut open: Option<(String, [f64; 4])> = None;
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        let shut = tag.starts_with("</");
        let name = tag[1 + usize::from(shut)..].split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or_default();
        let num = |k: &str| value(tag, k).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok());
        // The corners of a shape, or the points it goes through.
        let mut points: Vec<(f64, f64)> = Vec::new();
        match (shut, name) {
            (false, "g") if !tag.ends_with("/>") => {
                let t = value(tag, "transform").and_then(|t| t.trim().strip_prefix("translate(")?.strip_suffix(')').map(str::to_owned));
                let n: Vec<f64> = t.unwrap_or_default().split([',', ' ']).filter_map(|n| n.trim().parse().ok()).collect();
                groups.push((n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0)));
            }
            (true, "g") => _ = groups.pop(),
            (false, "a") if open.is_none() => {
                let href = value(tag, "href").or_else(|| value(tag, "xlink:href")).unwrap_or_default();
                let href = href.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
                open = Some((href, [f64::MAX, f64::MAX, f64::MIN, f64::MIN]));
            }
            (true, "a") => {
                if let Some((k, [x0, y0, x1, y1])) = open.take()
                    && !k.trim().is_empty()
                    && x1 > x0
                    && y1 > y0
                {
                    out.push(([x0, y0, x1 - x0, y1 - y0], k.trim().to_owned()));
                }
            }
            (false, "rect" | "image" | "foreignObject") => {
                let (x, y) = (num("x").unwrap_or(0.0), num("y").unwrap_or(0.0));
                points = vec![(x, y), (x + num("width").unwrap_or(0.0), y + num("height").unwrap_or(0.0))];
            }
            (false, "circle" | "ellipse") => {
                let (x, y) = (num("cx").unwrap_or(0.0), num("cy").unwrap_or(0.0));
                let (rx, ry) = (num("rx").or(num("r")).unwrap_or(0.0), num("ry").or(num("r")).unwrap_or(0.0));
                points = vec![(x - rx, y - ry), (x + rx, y + ry)];
            }
            (false, "polygon" | "polyline") => {
                let n: Vec<f64> = value(tag, "points").unwrap_or_default().split([',', ' ']).filter_map(|n| n.parse().ok()).collect();
                points = n.chunks_exact(2).map(|p| (p[0], p[1])).collect();
            }
            (false, "path") => points = path_points(value(tag, "d").unwrap_or_default()),
            _ => {}
        }
        if let Some((_, b)) = &mut open {
            let (dx, dy) = groups.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
            for (x, y) in points {
                *b = [b[0].min(x + dx), b[1].min(y + dy), b[2].max(x + dx), b[3].max(y + dy)];
            }
        }
    }
    out
}

/// Everything is drawn in the ink and the paper of the page, with a little of
/// its two colours where parts have to be told apart.
fn colours(l: &Look, dark: bool) -> Value {
    let n = usize::from(dark);
    let paper = l.paper[n].0;
    // `a` parts of a colour laid over the paper.
    let over = |c: u32, a: f64| {
        let m = |s: u32| (f64::from(c >> s & 255) * a + f64::from(paper >> s & 255) * (1.0 - a)).round() as u32;
        format!("#{:06x}", m(16) << 16 | m(8) << 8 | m(0))
    };
    let (ink, soft, red, leaf) = (l.ink[n].0, l.soft[n].0, l.accent[n].0, l.leaf[n].0);
    let mut v = Map::new();
    let mut set = |k: &str, c: String| v.insert(k.into(), c.into());
    set("background", over(ink, 0.0));
    set("primaryColor", over(ink, 0.06));
    set("primaryTextColor", over(ink, 1.0));
    set("primaryBorderColor", over(ink, 0.35));
    set("secondaryColor", over(ink, 0.11));
    set("tertiaryColor", over(ink, 0.03));
    set("lineColor", over(soft, 1.0));
    set("textColor", over(ink, 1.0));
    set("noteBkgColor", over(l.mark[n].0, 0.6));
    set("noteTextColor", over(ink, 1.0));
    set("sequenceNumberColor", over(paper, 1.0));
    set("noteBorderColor", over(ink, 0.2));
    set("fontFamily", "Helvetica, Arial, sans-serif".into());
    let mut plot = Vec::new();
    for i in 0..12 {
        let strength = [0.3, 0.5, 0.18, 0.4][i / 3];
        let c = over([red, leaf, soft][i % 3], strength);
        set(&format!("cScale{i}"), c.clone());
        set(&format!("cScaleLabel{i}"), over(ink, 1.0));
        set(&format!("pie{}", i + 1), c.clone());
        if i < 8 {
            set(&format!("git{i}"), over([soft, red, leaf][i % 3], if i < 3 { 0.8 } else { 0.5 }));
            set(&format!("gitBranchLabel{i}"), over(paper, 1.0));
        }
        plot.push(over([soft, red, leaf][i % 3], [0.45, 1.0, 1.0, 0.7][i.min(3)]));
    }
    set("pieStrokeColor", over(paper, 1.0));
    set("pieOuterStrokeColor", over(ink, 0.2));
    set("pieSectionTextColor", over(ink, 1.0));
    v.insert("pieOpacity".into(), "1".into());
    v.insert("darkMode".into(), dark.into());
    v.insert("xyChart".into(), json!({ "plotColorPalette": plot.join(",") }));
    Value::Object(v)
}

/// The points a path goes through, ends and control points alike, which is
/// near enough for the box around a shape.
fn path_points(d: &str) -> Vec<(f64, f64)> {
    let (mut out, mut nums, mut here, mut start) = (Vec::new(), Vec::new(), (0.0, 0.0), (0.0, 0.0));
    let mut cmd = ' ';
    let flush = |cmd: char, nums: &mut Vec<f64>, here: &mut (f64, f64), start: &mut (f64, f64), out: &mut Vec<(f64, f64)>| {
        let (up, rel) = (cmd.to_ascii_uppercase(), cmd.is_ascii_lowercase());
        let step = match up {
            'H' | 'V' => 1,
            'M' | 'L' | 'T' => 2,
            'S' | 'Q' => 4,
            'C' => 6,
            'A' => 7,
            'Z' => {
                *here = *start;
                0
            }
            _ => 0,
        };
        for (i, c) in nums.chunks_exact(step.max(1)).take(if step == 0 { 0 } else { usize::MAX }).enumerate() {
            let base = if rel { *here } else { (0.0, 0.0) };
            let ends: Vec<(f64, f64)> = match up {
                'H' => vec![(base.0 + c[0], here.1)],
                'V' => vec![(here.0, base.1 + c[0])],
                'A' => vec![(base.0 + c[5], base.1 + c[6])],
                _ => c.chunks_exact(2).map(|p| (base.0 + p[0], base.1 + p[1])).collect(),
            };
            out.extend(&ends);
            if let Some(e) = ends.last() {
                *here = *e;
            }
            if i == 0 && up == 'M' {
                *start = *here;
            }
        }
        nums.clear();
    };
    let mut number = String::new();
    for ch in d.chars().chain([' ']) {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' || ch == 'e' {
            // `1-2` and `1.5.5` are two numbers each.
            if !number.is_empty() && (ch == '-' && !number.ends_with('e') || ch == '.' && number.contains('.')) {
                nums.extend(number.parse::<f64>().ok());
                number.clear();
            }
            number.push(ch);
            continue;
        }
        if !number.is_empty() {
            nums.extend(number.parse::<f64>().ok());
            number.clear();
        }
        if ch.is_ascii_alphabetic() {
            flush(cmd, &mut nums, &mut here, &mut start, &mut out);
            cmd = ch;
        }
    }
    flush(cmd, &mut nums, &mut here, &mut start, &mut out);
    out
}

fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[at..].split('"').next()
}

/// The attributes of a tag, without its name.
fn attributes(tag: &str) -> Vec<(&str, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some((k, r)) = rest.split_once("=\"") {
        let Some((v, r)) = r.split_once('"') else { break };
        out.push((k.trim(), v.to_owned()));
        rest = r;
    }
    out
}

/// The Mac draws SVG, but not all of it: a line of text has to start in its own
/// element, stand on its feet, and not be inside a link.
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = rest.split_at(end + 1);
        let name = tag[1..].trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or_default();
        match name {
            // Nothing outside the file is ever asked for.
            "a" | "image" | "script" => {}
            "text" if !tag.starts_with("</") && !tag.ends_with("/>") => {
                let stop = after.find("</text>").unwrap_or(after.len());
                words(&attributes(&tag[5..end]), &after[..stop], &mut out);
                rest = after[stop..].strip_prefix("</text>").unwrap_or_default();
                continue;
            }
            _ => out.push_str(tag),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn words(own: &[(&str, String)], inner: &str, out: &mut String) {
    let mut runs: Vec<(Vec<(&str, String)>, &str)> = Vec::new();
    let mut rest = inner;
    while let Some(at) = rest.find("<tspan") {
        if at > 0 {
            runs.push((Vec::new(), &rest[..at]));
        }
        let Some(end) = rest[at..].find('>').map(|n| at + n) else { break };
        let stop = rest.find("</tspan>").unwrap_or(rest.len());
        runs.push((attributes(&rest[at + 6..end]), rest.get(end + 1..stop).unwrap_or_default()));
        rest = rest.get(stop + 8..).unwrap_or_default();
    }
    if !rest.is_empty() || runs.is_empty() {
        runs.push((Vec::new(), rest));
    }
    let tag = |name: &str, a: &[(&str, String)], out: &mut String| {
        let _ = write!(out, "<{name}");
        for (k, v) in a {
            let _ = write!(out, " {k}=\"{v}\"");
        }
        out.push('>');
    };
    let mut open = false;
    for (a, t) in runs {
        let place = |k: &str| matches!(k, "x" | "y" | "dy");
        if !open || a.iter().any(|(k, _)| *k == "x") {
            if open {
                out.push_str("</text>");
            }
            open = true;
            let mut line: Vec<(&str, String)> = own.to_vec();
            for (k, v) in a.iter().filter(|(k, _)| place(k)) {
                line.retain(|x| x.0 != *k);
                line.push((k, v.clone()));
            }
            if let Some(n) = line.iter().position(|x| x.0 == "dominant-baseline") {
                let base = line.remove(n).1;
                let get = |k: &str| line.iter().find(|x| x.0 == k).and_then(|x| x.1.trim_end_matches("px").parse::<f64>().ok());
                let up = match &*base {
                    "middle" => 0.27,
                    "central" => 0.35,
                    "hanging" | "text-before-edge" | "text-top" => 0.9,
                    _ => 0.0,
                };
                let y = get("y").unwrap_or(0.0) + get("font-size").unwrap_or(14.0) * up;
                line.retain(|x| x.0 != "y");
                line.push(("y", format!("{y:.2}")));
            }
            tag("text", &line, out);
        }
        let rest: Vec<(&str, String)> = a.into_iter().filter(|(k, _)| !place(k)).collect();
        if rest.is_empty() {
            out.push_str(t);
        } else {
            tag("tspan", &rest, out);
            out.push_str(t);
            out.push_str("</tspan>");
        }
    }
    out.push_str("</text>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diagram_too_big_is_not_called_empty() {
        assert_eq!(fits(300.0, 200.0), Ok(()));
        assert_eq!(fits(49_999.0, 1.0), Ok(()));
        assert_eq!(fits(0.0, 200.0), Err("This diagram is empty".into()));
        assert_eq!(fits(300.0, -1.0), Err("This diagram is empty".into()));
        assert_eq!(fits(f64::NAN, 200.0), Err("This diagram is empty".into()));
        assert_eq!(fits(50_000.0, 200.0), Err("This diagram is too large".into()));
        assert_eq!(fits(300.0, 120_000.0), Err("This diagram is too large".into()));
    }

    #[test]
    fn draws_what_the_mac_can_read() {
        let l = Look::default();
        let (s, w, h) = svg("mermaid", "flowchart LR\n  A[\"two<br/>lines\"] --> B\n  click A \"https://example.com\"", &l, false).unwrap();
        assert!(w > 50.0 && h > 20.0 && s.starts_with("<svg") && s.ends_with("</svg>"));
        assert!(!s.contains("var(") && !s.contains("<a ") && !s.contains("</a>") && !s.contains("https://example"));
        assert_eq!((s.matches("<text").count(), s.matches("</text>").count()), (3, 3));
        assert!(svg("mermaid", "flowchart LR\n  A[never closed", &l, true).is_err());
        assert!(svg("mermaid", "nothing like it", &l, true).is_err() && svg("mermaid", "", &l, false).is_err());
        assert_eq!(mermaid("sequence", "Title: A\nA->B: x\nB-->>A: y: z\nNote left of A: n->m"), "sequenceDiagram\ntitle A\nA->>B: x\nB-->>A: y: z\nNote left of A: n->m\n");
        assert!(svg("sequence", "A->B: x", &l, false).is_ok());
        assert!(svg("flow", "st=>start: Go\ne=>end\nst->e", &l, false).is_ok());
        assert_eq!(tidy("<g><text x=\"1\" y=\"2\" dominant-baseline=\"hanging\" font-size=\"10\">a</text></g>"), "<g><text x=\"1\" font-size=\"10\" y=\"11.00\">a</text></g>");
        assert_eq!(
            tidy("<text a=\"b\"><tspan x=\"1\" y=\"2\">c </tspan><tspan font-weight=\"bold\">d</tspan><tspan x=\"1\" y=\"9\">e</tspan></text>"),
            "<text a=\"b\" x=\"1\" y=\"2\">c <tspan font-weight=\"bold\">d</tspan></text><text a=\"b\" x=\"1\" y=\"9\">e</text>"
        );
    }

    #[test]
    fn a_saved_diagram_is_a_whole_svg_file_with_a_size_of_its_own() {
        let (s, w, h) = svg("mermaid", "flowchart LR\n  A --> B", &Look::default(), false).unwrap();
        // Other programs read it from a file: a namespace, a size in points and nothing they cannot follow.
        assert!(s.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""), "{}", &s[..60]);
        assert!(s.contains(&format!("width=\"{w}\" height=\"{h}\"")) && s.contains("viewBox="));
        assert!(!s.contains("width=\"100%\"") && !s.contains("<script") && !s.contains("var("));
    }

    #[test]
    fn reads_flowchart_js() {
        let src = "st=>start: Start|past:>http://example.com[blank]\nop=>operation: Say \"hi\"\nsub=>subroutine: Sub\ncond=>condition: Yes or no?\nio=>inputoutput: Read\npara=>parallel: Both\ne=>end: End\n\nst->op(right)->cond\ncond(yes, right)->io->e\ncond(no)->sub(left)->op\npara(path1, bottom)->e";
        assert_eq!(
            flow(src),
            "flowchart TD\n  st([\"Start\"])\n  click st \"http://example.com\"\n  op[\"Say #quot;hi#quot;\"]\n  sub[[\"Sub\"]]\n  cond{\"Yes or no?\"}\n  io[/\"Read\"/]\n  para[\"Both\"]\n  e([\"End\"])\n  st --> op\n  op --> cond\n  cond -->|yes| io\n  io --> e\n  cond -->|no| sub\n  sub --> op\n  para -->|path1| e\n"
        );
        let d = drawn("flow", src, &Look::default(), false).unwrap();
        assert_eq!(d.links.iter().map(|l| &*l.1).collect::<Vec<_>>(), ["http://example.com"]);
        assert!(!d.svg.contains("<a ") && d.svg.matches("<text").count() >= 7);
    }

    #[test]
    fn follows_a_theme_set_in_the_diagram() {
        let l = Look::default();
        // The fill and the edge of the first box.
        let paint = |src: &str| {
            let s = svg("mermaid", src, &l, false).unwrap().0;
            let rect = &s[s.find("<rect").unwrap()..];
            format!("{:?} {:?}", value(rect, "fill"), value(rect, "stroke"))
        };
        let mut seen = vec![paint("flowchart LR\n  A --> B")];
        for t in ["default", "neutral", "dark", "forest", "base"] {
            let ways = [
                format!("%%{{init: {{\"theme\": \"{t}\"}}}}%%\nflowchart LR\n  A --> B"),
                format!("---\nconfig:\n  theme: {t}\n---\nflowchart LR\n  A --> B"),
                format!("%%{{init: {{'theme':'{t}'}}}}%%\nflowchart LR\n  A --> B"),
            ];
            let p: Vec<String> = ways.iter().inspect(|s| assert_eq!(own_theme(s), Some(t), "{s}")).map(|s| paint(s)).collect();
            assert!(p.iter().all(|x| *x == p[0]), "{t}: {p:?}");
            assert!(!seen.contains(&p[0]), "{t} looks like another theme: {p:?} {seen:?}");
            seen.push(p[0].clone());
        }
        assert_eq!(own_theme("flowchart LR\n  A --> B"), None);
        assert_eq!(own_theme("%%{init: {\"theme\": \"redux\"}}%%\nflowchart LR"), None);
    }

    #[test]
    fn finds_links_and_where_they_are() {
        let src = "flowchart LR\n  A --> B --> C\n  click A \"https://example.com/?a=1&b=2\"\n  click B href \"#part\"\n  C{Which?}\n  click C \"notes.md\"";
        let d = drawn("mermaid", src, &Look::default(), false).unwrap();
        let k: Vec<&str> = d.links.iter().map(|l| &*l.1).collect();
        assert_eq!(k, ["https://example.com/?a=1&b=2", "#part", "notes.md"]);
        for ([x, y, w, h], _) in &d.links {
            assert!(*x >= -1.0 && *y >= -1.0 && x + w <= d.width + 1.0 && y + h <= d.height + 1.0 && *w > 10.0 && *h > 10.0);
        }
        let ([x, y, w, h], _) = &d.links[1];
        assert_eq!(link_at(&d.links, x + w / 2.0, y + h / 2.0), Some("#part"));
        assert_eq!(link_at(&d.links, -5.0, -5.0), None);
        assert!(d.links[0].0[0] < d.links[1].0[0] && d.links[1].0[0] < d.links[2].0[0]);
    }

    #[test]
    fn reads_paths() {
        assert_eq!(path_points("M1,2L3-4h2v1z m1 1"), [(1.0, 2.0), (3.0, -4.0), (5.0, -4.0), (5.0, -3.0), (2.0, 3.0)]);
        assert_eq!(path_points("M0 0 A5 5 0 0 1 10 0 C1 1 2 2 3 3"), [(0.0, 0.0), (10.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0)]);
        assert_eq!(path_points("M.5.5"), [(0.5, 0.5)]);
    }
}
