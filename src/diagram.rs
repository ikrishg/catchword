//! Mermaid diagrams as SVG, in the colours of a look. naiad does the work.

use crate::look::Look;
use serde_json::{Map, Value, json};
use std::fmt::Write;

/// `sequence` blocks have the words of js-sequence-diagrams, which are nearly
/// the same as Mermaid's.
fn mermaid(lang: &str, src: &str) -> String {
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

/// A diagram and its size, or what is wrong with its source.
pub fn svg(lang: &str, src: &str, look: &Look, dark: bool) -> Result<(String, f64, f64), String> {
    let src = &mermaid(lang, src);
    let mut o = naiad::Options::default();
    o.theme = Some("base".into());
    o.theme_variables = Some(colours(look, dark));
    o.output.css_variables = Some(false.into());
    let s = std::panic::catch_unwind(|| naiad::render(src, &o)).map_err(|_| "This diagram cannot be drawn".to_owned())?.map_err(|e| e.to_string())?;
    let size: Vec<f64> = value(&s, "viewBox").unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let &[_, _, w, h] = &size[..] else { return Err("This diagram has no size".into()) };
    if !(w > 0.0 && h > 0.0 && w < 50_000.0 && h < 50_000.0) {
        return Err("This diagram is empty".into());
    }
    Ok((tidy(&s).replacen("width=\"100%\"", &format!("width=\"{w}\" height=\"{h}\""), 1), w, h))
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
        assert_eq!(tidy("<g><text x=\"1\" y=\"2\" dominant-baseline=\"hanging\" font-size=\"10\">a</text></g>"), "<g><text x=\"1\" font-size=\"10\" y=\"11.00\">a</text></g>");
        assert_eq!(
            tidy("<text a=\"b\"><tspan x=\"1\" y=\"2\">c </tspan><tspan font-weight=\"bold\">d</tspan><tspan x=\"1\" y=\"9\">e</tspan></text>"),
            "<text a=\"b\" x=\"1\" y=\"2\">c <tspan font-weight=\"bold\">d</tspan></text><text a=\"b\" x=\"1\" y=\"9\">e</text>"
        );
    }
}
