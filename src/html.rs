//! Markdown as HTML: for the pasteboard and for export.

use crate::code;
use crate::look::Look;
use crate::markdown::*;
use pulldown_cmark::{BlockQuoteKind, CodeBlockKind, CowStr, Event, LinkType, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::fmt::Write;

/// How things that are not text become part of a page. Each may decline.
pub struct Hooks<'a> {
    /// The address to use for a picture.
    pub picture: &'a dyn Fn(&str) -> Option<String>,
    /// TeX, and whether it stands on its own.
    pub math: &'a dyn Fn(&str, bool) -> Option<String>,
    /// The language after the backticks, and the source.
    pub diagram: &'a dyn Fn(&str, &str) -> Option<String>,
}

pub const PLAIN: Hooks<'static> = Hooks { picture: &|_| None, math: &|_, _| None, diagram: &|_, _| None };

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// GitHub's name for a heading.
pub fn slug(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| match c {
            ' ' | '-' => Some('-'),
            c if c.is_alphanumeric() || c == '_' || ('\u{900}'..'\u{E00}').contains(&c) => Some(c),
            _ => None,
        })
        .collect()
}

/// One for every heading; a name used before gets `-1`, `-2` and so on.
pub fn slugs(headings: &[Heading]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    headings
        .iter()
        .map(|h| {
            let s = slug(&h.text);
            let n = seen.entry(s.clone()).or_default();
            *n += 1;
            if *n == 1 { s } else { format!("{s}-{}", *n - 1) }
        })
        .collect()
}

/// The stretches of a line that carry `flag`, with runs that touch made one.
fn stretches(l: &Line, flag: u32) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for r in l.runs.iter().filter(|r| r.flags & flag != 0) {
        match out.last_mut() {
            Some(last) if last.end == r.range.start => last.end = r.range.end,
            _ => out.push(r.range.clone()),
        }
    }
    out
}

/// What goes beyond the common reader is written as HTML first.
fn prepared(text: &str, p: &Parsed) -> String {
    let u: Vec<u16> = text.encode_utf16().collect();
    let mut out: Vec<u16> = Vec::with_capacity(u.len());
    let mut at = 0;
    // Notes written in the line become notes at the foot of the page.
    let mut notes: Vec<String> = Vec::new();
    for (l, s) in p.lines.iter().zip(&p.starts) {
        let mut put: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for o in &l.objects {
            if let What::Emoji(e) = o.what {
                put.push((o.range.clone(), e.to_owned()));
            }
        }
        if !matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. }) {
            let src = |r: &std::ops::Range<usize>| String::from_utf16_lossy(&u[s + r.start..s + r.end]);
            // Comments, and the lines that say what an abbreviation is, are not part of the page.
            for r in stretches(l, crate::code::COMMENT) {
                put.push((r, String::new()));
            }
            for r in stretches(l, INOTE) {
                let all = src(&r);
                let words = all.strip_prefix("^[").and_then(|w| w.strip_suffix(']')).unwrap_or(&all);
                notes.push(words.trim().to_owned());
                put.push((r, format!("[^inline-note-{}]", notes.len())));
            }
            for r in stretches(l, ABBR) {
                let name = src(&r);
                if let Some((_, what)) = p.abbrs.iter().find(|a| a.0 == name) {
                    put.push((r, format!("<abbr title=\"{}\">{}</abbr>", escape(what), escape(&name))));
                }
            }
            for r in l.runs.iter().filter(|r| r.flags & MARK != 0) {
                let (t, open) = (src(&r.range), l.runs.iter().any(|n| n.range.start == r.range.end && n.flags & MARK == 0));
                let tag = match &*t {
                    "==" if r.flags & HILITE != 0 => "mark",
                    "^" if r.flags & SUP != 0 => "sup",
                    "~" if r.flags & SUB != 0 => "sub",
                    _ => continue,
                };
                put.push((r.range.clone(), format!("<{}{tag}>", if open { "" } else { "/" })));
            }
            for r in l.runs.iter().filter(|r| r.flags & LINK != 0 && r.flags & (MARK | CODE | IMAGE) == 0) {
                let (t, to) = (src(&r.range), r.link.as_deref().unwrap_or(""));
                let bare = t == to || format!("http://{t}") == *to || format!("mailto:{t}") == *to;
                let before = r.range.start.checked_sub(1).map(|i| u[s + i]);
                if bare && !l.runs.iter().any(|m| m.flags & (LINK | MARK) == (LINK | MARK) && (m.range.end == r.range.start || m.range.start == r.range.end)) && before != Some(60) {
                    put.push((r.range.clone(), format!("<a href=\"{}\">{}</a>", escape(to), escape(&t))));
                }
            }
        }
        put.sort_by_key(|x| x.0.start);
        for (r, t) in put {
            if s + r.start < at {
                continue;
            }
            out.extend_from_slice(&u[at..s + r.start]);
            out.extend(t.encode_utf16());
            at = s + r.end;
        }
    }
    out.extend_from_slice(&u[at..]);
    let mut text = String::from_utf16_lossy(&out);
    for (n, words) in notes.iter().enumerate() {
        let _ = write!(text, "\n\n[^inline-note-{}]: {words}\n", n + 1);
    }
    text
}

fn coloured(info: &str, body: &str) -> String {
    let Some(l) = code::lang(info) else { return escape(body) };
    let mut state = code::State::default();
    let mut out = String::new();
    for line in body.split_inclusive('\n') {
        let mut at = 0;
        for (r, f) in code::colour(l, line, &mut state) {
            out.push_str(&escape(&line[at..r.start]));
            let class = match f {
                code::COMMENT => "c",
                code::STRING => "s",
                _ => "k",
            };
            let _ = write!(out, "<span class=\"{class}\">{}</span>", escape(&line[r.clone()]));
            at = r.end;
        }
        out.push_str(&escape(&line[at..]));
    }
    out
}

fn contents(p: &Parsed, names: &[String]) -> String {
    let mut out = String::from("<nav class=\"toc\">\n");
    let list = p.contents();
    let least = p.headings[list.clone()].iter().map(|h| h.level).min().unwrap_or(1);
    for i in list {
        let h = &p.headings[i];
        let way = if right_to_left(&h.text) == Some(true) { " dir=\"rtl\"" } else { "" };
        let _ = writeln!(out, "<a href=\"#{}\"{way} style=\"margin-inline-start:{}em\">{}</a>", names[i], f64::from(h.level - least) * 1.3, escape(&h.text));
    }
    out + "</nav>\n"
}

/// A few words that a browser would put on two lines when the cell beside them
/// is long, though the page has room for them.
fn short(cell: &[Event]) -> bool {
    let words: String = cell.iter().filter_map(|e| if let Event::Text(t) | Event::Code(t) = e { Some(&**t) } else { None }).collect();
    words.chars().count() <= 16 && words.contains([' ', '-'])
}

pub fn body(text: &str, extras: Extras, hooks: &Hooks) -> String {
    let p = parse_with(text, extras);
    let names = slugs(&p.headings);
    let (blocks, numbers) = crate::formulas::of(&p, extras.numbers);
    let labels = &numbers.labels;
    // The next display formula of `blocks` to be met, in step with the reader.
    let mut next = 0;
    // A display formula with its number, and the id of its label if it has one.
    let mut block = |src: &str| -> (String, Option<String>) {
        let src = src.trim();
        let k = blocks[next.min(blocks.len())..].iter().position(|b| b.trim() == src).map(|k| k + next);
        let Some(k) = k else { return (crate::formulas::prepare(src, None, labels), None) };
        next = k + 1;
        let id = labels.iter().filter(|(_, v)| v.1 == k).map(|(l, _)| crate::formulas::anchor(l)).next();
        (crate::formulas::prepare(src, numbers.shown[k].as_deref(), labels), id)
    };
    // Maths in a line, as a link to the formula it refers to, if one.
    let inline = |src: &str, made: String| match crate::formulas::refers_to(src, labels) {
        Some(l) => format!("<a href=\"#{}\">{made}</a>", escape(&crate::formulas::anchor(l))),
        None => made,
    };
    let with_id = |id: Option<String>| id.map_or(String::new(), |i| format!(" id=\"{}\"", escape(&i)));
    let text = prepared(text, &p);
    let raw = |s: String| Event::Html(CowStr::from(s));
    let mut out: Vec<Event> = Vec::new();
    let mut heading = 0;
    let mut code: Option<(String, String)> = None;
    let mut meta = false;
    // Inside a link that is left out, and only its words stay.
    let mut bare_words = false;
    // The end of a callout needs another tag than the end of a quote: 0 for a quote, 1 for a callout, 2 for one that folds.
    let mut quotes: Vec<u8> = Vec::new();
    let (calm, o, _) = crate::markdown::reading(if extras.math { masked(&text) } else { std::borrow::Cow::Borrowed(&*text) }, extras);
    // How deep in blocks the reader is, and whether the outermost one of them
    // runs from right to left, as its first line does in the window.
    let (mut deep, mut rtl) = (0usize, false);
    // Where the words of the table cell being read begin.
    let mut cell = 0;
    let line = |byte: usize| calm[..byte].matches('\n').count();
    for (e, at) in Parser::new_ext(&calm, o).into_offset_iter() {
        let mut closes = false;
        match &e {
            Event::Start(t) if !matches!(t, Tag::CodeBlock(_)) => {
                if deep == 0 && matches!(t, Tag::Paragraph | Tag::Heading { .. } | Tag::List(_) | Tag::BlockQuote(_) | Tag::Table(_) | Tag::FootnoteDefinition(_)) {
                    // The first line of a callout only says its kind.
                    let first = line(at.start) + usize::from(matches!(t, Tag::BlockQuote(Some(_))));
                    rtl = p.lines.get(first).is_some_and(|l| l.rtl);
                    if rtl {
                        out.push(raw("<div dir=\"rtl\">\n".into()));
                    }
                }
                deep += 1;
            }
            Event::End(t) if !matches!(t, TagEnd::CodeBlock) => {
                deep = deep.saturating_sub(1);
                closes = deep == 0 && std::mem::take(&mut rtl);
            }
            _ => {}
        }
        if let Some((info, src)) = &mut code {
            match e {
                Event::Text(t) => src.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let name = info.split_whitespace().next().unwrap_or_default().to_owned();
                    let mut id = None;
                    let made = if name == "math" {
                        let (m, i) = block(src);
                        id = i;
                        (hooks.math)(&m, true)
                    } else {
                        (hooks.diagram)(&name, src)
                    };
                    let class = if name.is_empty() { String::new() } else { format!(" class=\"language-{}\"", escape(&name)) };
                    out.push(raw(match made {
                        Some(m) => format!("<figure{}>{m}</figure>\n", with_id(id)),
                        // Code is read from the left wherever it stands.
                        None => format!("<pre{}><code{class}>{}</code></pre>\n", if rtl { " dir=\"ltr\"" } else { "" }, coloured(info, src)),
                    }));
                    code = None;
                }
                _ => {}
            }
            continue;
        }
        match e {
            Event::Start(Tag::MetadataBlock(_)) => meta = true,
            Event::End(TagEnd::MetadataBlock(_)) => meta = false,
            _ if meta => {}
            Event::Start(Tag::CodeBlock(k)) => {
                let info = if let CodeBlockKind::Fenced(i) = k { i.to_string() } else { String::new() };
                code = Some((info, String::new()));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let id = names.get(heading).cloned().unwrap_or_default();
                heading += 1;
                out.push(raw(format!("<h{} id=\"{}\">", level as u8, escape(&id))));
            }
            Event::Start(Tag::BlockQuote(Some(k))) => {
                let fold = p.lines.get(line(at.start)).and_then(|l| l.callout);
                quotes.push(if fold.is_some() { 2 } else { 1 });
                let (class, name) = match k {
                    BlockQuoteKind::Note => ("note", 0),
                    BlockQuoteKind::Tip => ("tip", 1),
                    BlockQuoteKind::Important => ("important", 2),
                    BlockQuoteKind::Warning => ("warning", 3),
                    BlockQuoteKind::Caution => ("caution", 4),
                };
                out.push(raw(match fold {
                    // Shut unless the sign says open. The words of the title stay where a click is.
                    Some(open) => format!("<details class=\"alert {class}\"{}>\n<summary class=\"alert-title\">{}</summary>\n", if open { " open" } else { "" }, ALERTS[name]),
                    None => format!("<blockquote class=\"alert {class}\">\n<p class=\"alert-title\">{}</p>\n", ALERTS[name]),
                }));
            }
            Event::Start(Tag::BlockQuote(None)) => {
                quotes.push(0);
                out.push(e);
            }
            Event::End(TagEnd::BlockQuote(_)) => match quotes.pop() {
                Some(1) => out.push(raw("</blockquote>\n".into())),
                Some(2) => out.push(raw("</details>\n".into())),
                _ => out.push(e),
            },
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                let dest_url = (hooks.picture)(&dest_url).map_or(dest_url, CowStr::from);
                out.push(Event::Start(Tag::Image { link_type, dest_url, title, id }));
            }
            Event::InlineHtml(t) | Event::Html(t) if t.contains("<img") => {
                let mut s = t.to_string();
                for (k, v) in attributes(&t[t.find("<img").unwrap_or(0)..]) {
                    if k == "src"
                        && let Some(n) = (hooks.picture)(&v)
                    {
                        let old = if s.contains(&v) { v } else { escape(&v) };
                        s = s.replacen(&old, &n, 1);
                    }
                }
                out.push(raw(tame(&s)));
            }
            Event::InlineHtml(t) => out.push(Event::InlineHtml(tame(&t).into())),
            Event::Html(t) => out.push(raw(tame(&t))),
            Event::InlineMath(t) => out.push(match (hooks.math)(&crate::formulas::prepare(&t, None, labels), false) {
                Some(m) => Event::InlineHtml(inline(&t, m).into()),
                None => Event::Code(format!("${t}$").into()),
            }),
            Event::DisplayMath(t) => {
                // The words of a block were hidden from the reader of Markdown.
                let t = text.get(at.start + 2..at.end.saturating_sub(2)).unwrap_or(&t).trim();
                let (m, id) = block(t);
                out.push(match (hooks.math)(&m, true) {
                    Some(m) if id.is_some() => Event::InlineHtml(format!("<span{}>{m}</span>", with_id(id)).into()),
                    Some(m) => Event::InlineHtml(m.into()),
                    None => Event::Code(format!("$${t}$$").into()),
                });
            }
            // A name in double brackets needs the folder it is written in: a page has
            // only its words, except where the name is a heading of the page itself.
            Event::Start(Tag::Link { link_type: LinkType::WikiLink { .. }, dest_url, title, id }) => {
                let (note, heading) = crate::wiki::split(&dest_url);
                if note.is_empty() && !heading.is_empty() {
                    out.push(Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url: format!("#{}", slug(heading)).into(), title, id }));
                } else {
                    bare_words = true;
                }
            }
            Event::End(TagEnd::Link) if std::mem::take(&mut bare_words) => {}
            Event::Start(Tag::TableCell) => {
                out.push(e);
                cell = out.len();
            }
            Event::End(TagEnd::TableCell) => {
                if short(&out[cell..]) {
                    out.insert(cell, raw("<span class=\"short\">".into()));
                    out.push(raw("</span>".into()));
                }
                out.push(e);
            }
            e => out.push(e),
        }
        if closes {
            out.push(raw("</div>\n".into()));
        }
    }
    // A paragraph that is only `[toc]`.
    if p.lines.iter().any(|l| l.kind == Kind::Toc) {
        let mut i = 0;
        while i < out.len() {
            if matches!(out[i], Event::Start(Tag::Paragraph))
                && let Some(n) = out[i..].iter().position(|e| matches!(e, Event::End(TagEnd::Paragraph)))
            {
                let t: String = out[i..i + n].iter().filter_map(|e| if let Event::Text(t) = e { Some(&**t) } else { None }).collect();
                if t.eq_ignore_ascii_case("[toc]") {
                    out.splice(i..=i + n, [raw(contents(&p, &names))]);
                }
            }
            i += 1;
        }
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, out.into_iter());
    html
}

/// The words of a file as a title: its first heading, or its name.
pub fn title(p: &Parsed, name: &str) -> String {
    p.headings.first().map_or_else(|| name.to_owned(), |h| h.text.clone())
}

pub const CSS: &str = include_str!("export.css");

/// A page that stands on its own.
/// A whole page. With a look it is styled, and needs nothing beside it.
pub fn page(title: &str, body: &str, look: Option<&Look>) -> String {
    let style = look.map_or(String::new(), |l| format!("<style>\n{}{CSS}</style>\n", root(l)));
    // Scripts in the text are not run here either.
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'; object-src 'none'; frame-src 'none'\">\n<title>{}</title>\n{style}</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
        escape(title)
    )
}

/// The colours and type of a look.
fn root(l: &Look) -> String {
    let mut s = String::from(":root {\n  color-scheme: light dark;\n");
    let c = |(rgb, a): (u32, f64)| if a >= 1.0 { format!("#{rgb:06x}") } else { format!("#{rgb:06x}{:02x}", (a * 255.0).round() as u8) };
    for (name, v) in [("paper", l.paper), ("ink", l.ink), ("soft", l.soft), ("line", l.line), ("wash", l.wash), ("red", l.accent), ("leaf", l.leaf), ("mark", l.mark)] {
        let _ = writeln!(s, "  --{name}: light-dark({}, {});", c(v[0]), c(v[1]));
    }
    let _ = writeln!(
        s,
        "  --text: \"New York\", ui-serif, Charter, Georgia, serif;\n  --code: ui-monospace, \"SF Mono\", Menlo, monospace;\n  --width: {}em;\n}}",
        crate::look::WIDTHS[crate::look::DEFAULT_WIDTH].1
    );
    s
}

/// GitHub's list of tags that are shown and never run.
fn tame(t: &str) -> String {
    const BAD: [&str; 9] = ["title", "textarea", "style", "xmp", "iframe", "noembed", "noframes", "script", "plaintext"];
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let name: String = after.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
        // A page inside the page is a link to that page, as in the window.
        if name.eq_ignore_ascii_case("iframe")
            && let Some(end) = after.find('>')
        {
            if !after.starts_with('/') {
                let src = attributes(&rest[i..i + 2 + end]).into_iter().find(|a| a.0 == "src").map(|a| a.1);
                if let Some(src) = src.filter(|s| {
                    let s = s.trim().to_ascii_lowercase();
                    s.starts_with("https://") || s.starts_with("http://")
                }) {
                    let src = escape(src.trim());
                    out.push_str(&format!("<a class=\"embed\" href=\"{src}\">{src}</a>"));
                }
            }
            rest = &after[end + 1..];
            continue;
        }
        out.push_str(if BAD.iter().any(|b| name.eq_ignore_ascii_case(b)) { "&lt;" } else { "<" });
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> String {
        body(s, Extras { scripts: true, ..Extras::default() }, &PLAIN)
    }

    #[test]
    fn a_wiki_link_is_its_words_and_a_link_only_to_a_heading_of_the_page() {
        let out = h("# One\n\nSee [[Note]], [[Note#Big Part]], [[Note|my words]] and [[#One]] or [[#A Second One|the top]].\n\n`[[code]]`\n\n## A Second One\n");
        assert!(out.contains("See Note, Note#Big Part, my words and <a href=\"#one\">#One</a> or <a href=\"#a-second-one\">the top</a>."), "{out}");
        assert!(out.contains("<code>[[code]]</code>") && !out.contains("href=\"Note"), "{out}");
        // Off, the brackets are plain words again.
        let off = body("[[Note]]\n", Extras { wiki: false, ..Extras::default() }, &PLAIN);
        assert!(off.contains("[[Note]]"), "{off}");
    }

    #[test]
    fn a_block_below_the_top_is_not_front_matter_in_the_export() {
        let out = h("# One\n\ntext\n\n---\ntitle: a\n---\n\n# Two\n");
        assert!(out.contains("<h1 id=\"two\">Two</h1>"), "{out}");
        assert!(!out.contains("title: a</h2>") || out.contains("id=\"title-a\""), "{out}");
        // Front matter at the top stays out of the page.
        assert_eq!(h("---\ntitle: é\n---\n\n# Two\n\n---\nb: c\n---\n"), h("---\ntitle: e\n---\n\n# Two\n\n---\nb: c\n---\n"));
    }

    #[test]
    fn writes_html() {
        assert_eq!(h("==a== x^2^ :tada: `==b==`"), "<p><mark>a</mark> x<sup>2</sup> 🎉 <code>==b==</code></p>\n");
        assert_eq!(
            h("www.a.b and <https://c.d> [e](https://f.g) https://h.i"),
            "<p><a href=\"http://www.a.b\">www.a.b</a> and <a href=\"https://c.d\">https://c.d</a> <a href=\"https://f.g\">e</a> <a href=\"https://h.i\">https://h.i</a></p>\n"
        );
        assert_eq!(h("# A & B\n# A & B"), "<h1 id=\"a--b\">A &amp; B</h1>\n<h1 id=\"a--b-1\">A &amp; B</h1>\n");
        assert_eq!(h("```rust\nlet a = \"<\";\n```"), "<pre><code class=\"language-rust\"><span class=\"k\">let</span> a = <span class=\"s\">&quot;&lt;&quot;</span>;\n</code></pre>\n");
        assert_eq!(h("> [!TIP]\n> x"), "<blockquote class=\"alert tip\">\n<p class=\"alert-title\">Tip</p>\n<p>x</p>\n</blockquote>\n");
        assert_eq!(h("---\na: b\n---\n\nx"), "<p>x</p>\n");
        assert_eq!(h("# T\n\n[toc]\n\n## U"), "<h1 id=\"t\">T</h1>\n<nav class=\"toc\">\n<a href=\"#u\" style=\"margin-inline-start:0em\">U</a>\n</nav>\n<h2 id=\"u\">U</h2>\n");
        assert_eq!(
            h("# שלום\n\n> [!TIP]\n> עולם\n\nx"),
            "<div dir=\"rtl\">\n<h1 id=\"שלום\">שלום</h1>\n</div>\n<div dir=\"rtl\">\n<blockquote class=\"alert tip\">\n<p class=\"alert-title\">Tip</p>\n<p>עולם</p>\n</blockquote>\n</div>\n<p>x</p>\n"
        );
        assert_eq!(h("- א\n\n  ```\n  b\n  ```"), "<div dir=\"rtl\">\n<ul>\n<li>\n<p>א</p>\n<pre dir=\"ltr\"><code>b\n</code></pre>\n</li>\n</ul>\n</div>\n");
        assert_eq!(
            h("|a|b|\n|-|-|\n|alpha 1|a sentence far too long to hold on one line|"),
            "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody>\n<tr><td><span class=\"short\">alpha 1</span></td><td>a sentence far too long to hold on one line</td></tr>\n</tbody></table>\n"
        );
        let hooks = Hooks { picture: &|s| Some(format!("new/{s}")), ..PLAIN };
        assert_eq!(body("![a](b.png) <img src=\"c.png\">", Extras::default(), &hooks), "<p><img src=\"new/b.png\" alt=\"a\" /> <img src=\"new/c.png\"></p>\n");
    }

    #[test]
    fn a_definition_list_is_a_definition_list() {
        assert_eq!(
            h("Apple\n: A fruit\n: Also a firm\n\nPear\n\n:   Another, *sweet*\n"),
            "<dl>\n<dt>Apple</dt>\n<dd>\n<p>A fruit</p>\n</dd>\n<dd>\n<p>Also a firm</p>\n</dd>\n<dt>Pear</dt>\n<dd>\n<p>Another, <em>sweet</em></p>\n</dd>\n</dl>\n"
        );
        // Off, it is the words as written.
        assert_eq!(body("Apple\n: A fruit\n", Extras::PLAIN, &PLAIN), "<p>Apple\n: A fruit</p>\n");
    }

    #[test]
    fn an_abbreviation_explains_itself_and_its_definition_is_not_shown() {
        let out = h("The HTML and CSS of HTMLS.\n\n*[HTML]: Hyper Text Markup Language\n*[CSS]: Cascading \"Style\" Sheets\n\n`HTML` stays.");
        assert_eq!(
            out,
            "<p>The <abbr title=\"Hyper Text Markup Language\">HTML</abbr> and <abbr title=\"Cascading &quot;Style&quot; Sheets\">CSS</abbr> of HTMLS.</p>\n<p><code>HTML</code> stays.</p>\n"
        );
        assert!(body("HTML\n\n*[HTML]: x\n", Extras::PLAIN, &PLAIN).contains("*[HTML]: x"));
    }

    #[test]
    fn a_note_in_the_line_is_a_note_at_the_foot() {
        let out = h("One^[the *first* note] and two^[second].\n\nA[^a].\n\n[^a]: named\n");
        assert!(out.contains("<sup class=\"footnote-reference\"><a href=\"#inline-note-1\">1</a></sup>"), "{out}");
        assert!(out.contains("<div class=\"footnote-definition\" id=\"inline-note-1\">"), "{out}");
        assert!(out.contains("the <em>first</em> note"), "{out}");
        assert!(!out.contains("^["), "{out}");
        assert_eq!(body("a^[b]", Extras::PLAIN, &PLAIN), "<p>a^[b]</p>\n");
        // Not closed, empty, or in code: as written.
        assert_eq!(h("a^[b and `^[c]` ^[] ^[d"), "<p>a^[b and <code>^[c]</code> ^[] ^[d</p>\n");
    }

    #[test]
    fn a_comment_is_left_out() {
        assert_eq!(h("a %% hidden *words* %% b `%%x%%` c"), "<p>a  b <code>%%x%%</code> c</p>\n");
        assert_eq!(h("one\n\n%%\nall of\n\n# this\n- goes\n%%\n\ntwo"), "<p>one</p>\n<p>two</p>\n");
        // Without an end it is not a comment.
        assert_eq!(h("%%\nstays\n\n# Head"), "<p>%%\nstays</p>\n<h1 id=\"head\">Head</h1>\n");
        assert_eq!(h("a %% b\nc"), "<p>a %% b\nc</p>\n");
        assert_eq!(body("a %% b %% c", Extras::PLAIN, &PLAIN), "<p>a %% b %% c</p>\n");
        // A comment for the speaker is still the browser's own kind.
        assert_eq!(h("a\n\n<!-- say -->\n\nb"), "<p>a</p>\n<!-- say -->\n<p>b</p>\n");
    }

    #[test]
    fn an_embed_only_links_to_a_web_address() {
        for bad in ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "JaVaScRiPt:1"] {
            let out = h(&format!("<div>\n<iframe src=\"{bad}\"></iframe>\n</div>\n"));
            assert!(!out.contains("class=\"embed\""), "{bad}: {out}");
        }
    }

    #[test]
    fn an_embed_is_a_link_and_a_script_is_text() {
        let out = h("<div>\n<iframe src=\"https://www.youtube.com/embed/x?a=1&b=2\" width=\"5\"></iframe>\n</div>\n\n<script>alert(1)</script>\n");
        assert!(out.contains("<a class=\"embed\" href=\"https://www.youtube.com/embed/x?a=1&amp;b=2\">"), "{out}");
        assert!(!out.contains("<iframe") && !out.contains("</iframe"), "{out}");
        assert!(out.contains("&lt;script>"), "{out}");
    }

    #[test]
    fn a_callout_that_folds_is_a_details_element() {
        assert_eq!(h("> [!NOTE]-\n> inside\n"), "<details class=\"alert note\">\n<summary class=\"alert-title\">Note</summary>\n<p>inside</p>\n</details>\n");
        assert_eq!(h("> [!WARNING]+  \n> open\n"), "<details class=\"alert warning\" open>\n<summary class=\"alert-title\">Warning</summary>\n<p>open</p>\n</details>\n");
        assert_eq!(h("> [!TIP]\n> plain\n"), "<blockquote class=\"alert tip\">\n<p class=\"alert-title\">Tip</p>\n<p>plain</p>\n</blockquote>\n");
        // Off, or in code, it is as written.
        assert_eq!(body("> [!NOTE]-\n> x\n", Extras::PLAIN, &PLAIN), "<blockquote>\n<p>[!NOTE]-\nx</p>\n</blockquote>\n");
        assert_eq!(h("```\n> [!NOTE]-\n```\n"), "<pre><code>&gt; [!NOTE]-\n</code></pre>\n");
        // A quote inside one that folds closes each in turn.
        assert_eq!(
            h("> [!NOTE]-\n> > inner\n\n> plain\n"),
            "<details class=\"alert note\">\n<summary class=\"alert-title\">Note</summary>\n<blockquote>\n<p>inner</p>\n</blockquote>\n</details>\n<blockquote>\n<p>plain</p>\n</blockquote>\n"
        );
    }
}
