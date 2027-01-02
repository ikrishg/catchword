//! Numbers for formulas that stand on their own, and references to them.
//! The Markdown keeps what was written: `\label{name}` in a block names it,
//! `\eqref{name}` or `\ref{name}` in any maths refers to it, and the numbers
//! are only drawn and exported, never put in the file.

use crate::markdown::{Parsed, What};
use std::collections::HashMap;
use std::rc::Rc;

/// What a reference to a name no formula has shows, in red.
pub const UNKNOWN: &str = "??";

/// The numbers of a file's display formulas, in the order they stand.
#[derive(Debug, Default, PartialEq)]
pub struct Numbers {
    /// What each block shows beside it, if anything. A `\tag` the writer gave
    /// is drawn by the maths itself and is not repeated here.
    pub shown: Vec<Option<String>>,
    /// Each label, with what a reference to it shows and the block it is on.
    pub labels: HashMap<String, (String, usize)>,
}

/// The argument of the first `\name{...}` in `src`, and where the command runs.
fn command<'a>(src: &'a str, name: &str) -> Option<(&'a str, std::ops::Range<usize>)> {
    let mut from = 0;
    while let Some(i) = src[from..].find(name).map(|i| i + from) {
        let rest = &src[i + name.len()..];
        from = i + name.len();
        if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let pad = rest.len() - rest.trim_start().len();
        let Some(body) = rest[pad..].strip_prefix('{') else { continue };
        let end = body.find('}')?;
        return Some((body[..end].trim(), i..i + name.len() + pad + 1 + end + 1));
    }
    None
}

/// Whether `src` has `\name` as a whole command.
fn has(src: &str, name: &str) -> bool {
    src.match_indices(name).any(|(i, _)| !src[i + name.len()..].starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// Numbers counted by block, in document order. With `all` every block is
/// numbered; otherwise only those with a `\label`, so a reference always has
/// something to show. `\tag{x}` shows x and takes no number; `\notag` and
/// `\nonumber` take the number away. Of two blocks with one label, the first
/// keeps it.
pub fn number(blocks: &[&str], all: bool) -> Numbers {
    let mut out = Numbers::default();
    let mut n = 0;
    for (i, b) in blocks.iter().enumerate() {
        let label = command(b, "\\label").map(|l| l.0.to_owned());
        let shown = if has(b, "\\notag") || has(b, "\\nonumber") {
            None
        } else if let Some((t, _)) = command(b, "\\tag*").or_else(|| command(b, "\\tag")) {
            // The maths draws the tag; a reference shows it as it is.
            label.clone().filter(|l| !out.labels.contains_key(l)).map(|l| out.labels.insert(l, (t.to_owned(), i)));
            out.shown.push(None);
            continue;
        } else if all || label.is_some() {
            n += 1;
            Some(n.to_string())
        } else {
            None
        };
        if let (Some(l), Some(s)) = (label, &shown) {
            out.labels.entry(l).or_insert((s.clone(), i));
        }
        out.shown.push(shown);
    }
    out
}

/// `src` as it is laid out: labels and `\notag` taken away, references put in
/// as their numbers, a name no formula has in red, and `shown` after it.
pub fn prepare(src: &str, shown: Option<&str>, labels: &HashMap<String, (String, usize)>) -> String {
    let mut s = src.to_owned();
    while let Some((_, r)) = command(&s, "\\label") {
        s.replace_range(r, "");
    }
    for name in ["\\notag", "\\nonumber"] {
        while let Some(i) = s.match_indices(name).map(|m| m.0).find(|&i| !s[i + name.len()..].starts_with(|c: char| c.is_ascii_alphabetic())) {
            s.replace_range(i..i + name.len(), "");
        }
    }
    for (name, open, close) in [("\\eqref", "(", ")"), ("\\ref", "", "")] {
        while let Some((l, r)) = command(&s, name) {
            let put = match labels.get(l) {
                Some((t, _)) => format!("\\text{{{open}{t}{close}}}"),
                None => format!("\\textcolor{{red}}{{\\text{{{open}{UNKNOWN}{close}}}}}"),
            };
            s.replace_range(r, &put);
        }
    }
    if let Some(t) = shown {
        // After a wide space, as RaTeX lays a tag out where it stands.
        s.push_str(&format!(" \\qquad\\text{{({t})}}"));
    }
    physics(&s)
}

/// The labels `src` refers to, in order.
pub fn references(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for name in ["\\eqref", "\\ref"] {
        let mut from = 0;
        while let Some((l, r)) = command(&src[from..], name) {
            out.push(l);
            from += r.end;
        }
    }
    out
}

/// The label of the formula that `src` refers to, if it refers to one the file
/// has: the first such reference, as a click and a link in an export follow it.
pub fn refers_to<'a>(src: &'a str, labels: &HashMap<String, (String, usize)>) -> Option<&'a str> {
    references(src).into_iter().find(|l| labels.contains_key(*l))
}

/// Commands of the `physics` package, as macros the maths knows.
const PHYSICS: &[(&str, &str)] = &[
    ("\\abs", "\\def\\abs#1{\\left\\lvert #1\\right\\rvert}"),
    ("\\norm", "\\def\\norm#1{\\left\\lVert #1\\right\\rVert}"),
    ("\\qty", "\\def\\qty#1{\\left( #1\\right)}"),
    ("\\pqty", "\\def\\pqty#1{\\left( #1\\right)}"),
    ("\\bqty", "\\def\\bqty#1{\\left[ #1\\right]}"),
    ("\\Bqty", "\\def\\Bqty#1{\\left\\{ #1\\right\\}}"),
    ("\\eval", "\\def\\eval#1{\\left. #1\\right\\rvert}"),
    ("\\expval", "\\def\\expval#1{\\left\\langle #1\\right\\rangle}"),
    ("\\ev", "\\def\\ev#1{\\left\\langle #1\\right\\rangle}"),
    ("\\mel", "\\def\\mel#1#2#3{\\left\\langle #1\\middle\\vert #2\\middle\\vert #3\\right\\rangle}"),
    ("\\ketbra", "\\def\\ketbra#1#2{\\left\\vert #1\\middle\\rangle\\!\\middle\\langle #2\\right\\vert}"),
    ("\\comm", "\\def\\comm#1#2{\\left[ #1, #2\\right]}"),
    ("\\acomm", "\\def\\acomm#1#2{\\left\\{ #1, #2\\right\\}}"),
    ("\\order", "\\def\\order#1{\\mathcal{O}\\left( #1\\right)}"),
    ("\\dd", "\\def\\dd{\\mathop{}\\!\\mathrm{d}}"),
    ("\\dv", "\\def\\dv#1#2{\\frac{\\mathrm{d}#1}{\\mathrm{d}#2}}"),
    ("\\pdv", "\\def\\pdv#1#2{\\frac{\\partial #1}{\\partial #2}}"),
    ("\\fdv", "\\def\\fdv#1#2{\\frac{\\delta #1}{\\delta #2}}"),
    ("\\grad", "\\def\\grad{\\nabla}"),
    ("\\curl", "\\def\\curl{\\nabla\\times}"),
    ("\\divergence", "\\def\\divergence{\\nabla\\cdot}"),
    ("\\laplacian", "\\def\\laplacian{\\nabla^2}"),
    ("\\vb", "\\def\\vb#1{\\mathbf{#1}}"),
    ("\\va", "\\def\\va#1{\\vec{\\mathbf{#1}}}"),
    ("\\vu", "\\def\\vu#1{\\hat{\\mathbf{#1}}}"),
    ("\\vdot", "\\def\\vdot{\\cdot}"),
    ("\\cross", "\\def\\cross{\\times}"),
    ("\\Tr", "\\def\\Tr{\\operatorname{Tr}}"),
    ("\\tr", "\\def\\tr{\\operatorname{tr}}"),
    ("\\rank", "\\def\\rank{\\operatorname{rank}}"),
    ("\\erf", "\\def\\erf{\\operatorname{erf}}"),
    ("\\Res", "\\def\\Res{\\operatorname{Res}}"),
];

/// `src` with the definitions of the `physics` commands it uses put first.
pub fn physics(src: &str) -> String {
    let defs: String = PHYSICS.iter().filter(|(name, _)| has(src, name)).map(|(_, d)| *d).collect();
    if defs.is_empty() { src.to_owned() } else { format!("{defs}{src}") }
}

/// Each display formula's number and the labels of a file, as `body` and the
/// window count them: `blocks` of the parsed text, numbered.
pub fn of(p: &Parsed, all: bool) -> (Vec<Rc<str>>, Numbers) {
    let b = blocks(p);
    let n = number(&b.iter().map(|s| &**s).collect::<Vec<_>>(), all);
    (b, n)
}

/// The id a block with `label` has in HTML, for links to it.
pub fn anchor(label: &str) -> String {
    format!("eq-{}", label.replace(|c: char| c.is_whitespace() || c == '"', "-"))
}

/// The formulas that stand on their own in `p`, in order, each once.
pub fn blocks(p: &Parsed) -> Vec<Rc<str>> {
    let mut out: Vec<Rc<str>> = Vec::new();
    for o in p.lines.iter().flat_map(|l| &l.objects) {
        if let What::Math(t, true) = &o.what
            && out.last().is_none_or(|l| !Rc::ptr_eq(l, t))
        {
            out.push(t.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(n: &Numbers) -> Vec<Option<&str>> {
        n.shown.iter().map(|s| s.as_deref()).collect()
    }

    #[test]
    fn blocks_are_counted_in_order() {
        let n = number(&["a", "b \\label{b}", "c"], true);
        assert_eq!(shown(&n), [Some("1"), Some("2"), Some("3")]);
        assert_eq!(n.labels["b"], ("2".into(), 1));
    }

    #[test]
    fn without_the_setting_only_labelled_blocks_have_numbers() {
        let n = number(&["a", "b \\label{b}", "c", "d\\label{ d }"], false);
        assert_eq!(shown(&n), [None, Some("1"), None, Some("2")]);
        assert_eq!(n.labels["d"].0, "2");
    }

    #[test]
    fn tags_and_notag() {
        let n = number(&["a", "b \\tag{*} \\label{b}", "c \\notag \\label{c}", "d \\nonumber", "e"], true);
        assert_eq!(shown(&n), [Some("1"), None, None, None, Some("2")]);
        assert_eq!(n.labels["b"].0, "*");
        assert!(!n.labels.contains_key("c"));
        // \notagged is not \notag.
        assert_eq!(shown(&number(&["\\notagged"], true)), [Some("1")]);
    }

    #[test]
    fn the_first_of_two_blocks_keeps_a_label() {
        let n = number(&["a \\label{x}", "b \\label{x}"], true);
        assert_eq!(n.labels["x"], ("1".into(), 0));
    }

    #[test]
    fn references_show_numbers_and_an_unknown_name_shows_a_mark() {
        let n = number(&["E = mc^2 \\label{e}"], true);
        assert_eq!(prepare("E = mc^2 \\label{e}", Some("1"), &n.labels), "E = mc^2  \\qquad\\text{(1)}");
        assert_eq!(prepare("\\eqref{e}", None, &n.labels), "\\text{(1)}");
        assert_eq!(prepare("see \\ref{ e }", None, &n.labels), "see \\text{1}");
        assert_eq!(prepare("\\eqref{nope}", None, &n.labels), "\\textcolor{red}{\\text{(??)}}");
        assert_eq!(prepare("x \\nonumber", None, &n.labels), "x ");
        // A command only looks like one of these.
        assert_eq!(prepare("\\labels{x} \\reference", None, &n.labels), "\\labels{x} \\reference");
        assert_eq!(references("\\eqref{a} and \\ref{b} \\eqref{c}"), ["a", "c", "b"]);
    }

    #[test]
    fn physics_commands_are_defined_only_when_used() {
        assert_eq!(physics("x^2"), "x^2");
        let p = physics("\\abs{x} + \\dv{f}{x}");
        assert!(p.starts_with("\\def\\abs") && p.contains("\\def\\dv") && !p.contains("\\def\\pdv") && p.ends_with("\\abs{x} + \\dv{f}{x}"));
        // \ddot is not \dd.
        assert_eq!(physics("\\ddot x"), "\\ddot x");
    }

    #[test]
    fn what_is_prepared_can_be_laid_out() {
        let mut labels = HashMap::new();
        labels.insert("a".to_owned(), ("1".to_owned(), 0));
        for (name, _) in PHYSICS {
            let src = format!("{name}{{x}}{{y}}{{z}} + \\eqref{{a}} + \\ref{{b}}");
            let s = prepare(&src, Some("2"), &labels);
            assert!(ratex_parser::parse(&s).is_ok(), "{s}");
        }
    }

    #[test]
    fn html_numbers_blocks_and_links_references_to_them() {
        let hooks = crate::html::Hooks { picture: &|_| None, math: &|t, _| Some(format!("[{t}]")), diagram: &|_, _| None };
        let x = crate::markdown::Extras::default();
        let h = crate::html::body("$$\na \\label{a}\n$$\n\n$$b$$\n\nSee $\\eqref{a}$ and $\\eqref{z}$.\n\n```math\nc \\label{c}\n```\n", x, &hooks);
        assert!(h.contains("<span id=\"eq-a\">[a  \\qquad\\text{(1)}]</span>"), "{h}");
        assert!(h.contains("[b]"), "{h}");
        assert!(h.contains("<a href=\"#eq-a\">[\\text{(1)}]</a>"), "{h}");
        assert!(h.contains("[\\textcolor{red}{\\text{(??)}}]"), "{h}");
        assert!(h.contains("<figure id=\"eq-c\">[c  \\qquad\\text{(2)}]</figure>"), "{h}");
        let all = crate::html::body("$$a$$\n\n$$b$$\n", crate::markdown::Extras { numbers: true, ..x }, &hooks);
        assert!(all.contains("[a \\qquad\\text{(1)}]") && all.contains("[b \\qquad\\text{(2)}]"), "{all}");
    }

    /// What the window and a PDF draw for each block and reference, as the
    /// window works it out: from the parsed text, with `of` and `prepare`.
    fn as_drawn(text: &str, all: bool) -> Vec<String> {
        let p = crate::markdown::parse(text);
        let (blocks, n) = of(&p, all);
        let mut out: Vec<String> = blocks.iter().enumerate().map(|(k, b)| prepare(b, n.shown[k].as_deref(), &n.labels)).collect();
        for o in p.lines.iter().flat_map(|l| &l.objects) {
            if let What::Math(t, false) = &o.what {
                out.push(prepare(t, None, &n.labels));
            }
        }
        out
    }

    #[test]
    fn the_window_and_html_give_every_formula_and_reference_the_same_number() {
        let text = "$$\na \\label{a}\n$$\n\n$$b$$\n\n$$c \\tag{*} \\label{c}$$\n\nSee $\\eqref{a}$, $\\ref{b}$, $\\eqref{c}$ and $\\eqref{nope}$.\n\n```math\nd \\label{d}\n```\n\n$$e \\notag$$\n\n$$f \\label{two words}$$\n\nAnd $\\eqref{d}$ and $\\eqref{two words}$ with $x$.\n";
        for all in [false, true] {
            let drawn = as_drawn(text, all);
            let hooks = crate::html::Hooks { picture: &|_| None, math: &|t, _| Some(format!("<<{t}>>")), diagram: &|_, _| None };
            let x = crate::markdown::Extras { numbers: all, ..Default::default() };
            let h = crate::html::body(text, x, &hooks);
            let said: Vec<&str> = h.split("<<").skip(1).filter_map(|s| s.split(">>").next()).collect();
            assert_eq!(said.len(), drawn.len(), "{h}");
            for d in &drawn {
                assert!(said.contains(&d.as_str()), "the window draws {d:?}; the page has {said:?}");
            }
            // Every formula a reference can lead to has the name the window and a PDF look for.
            let (_, n) = of(&crate::markdown::parse(text), all);
            for label in n.labels.keys() {
                let id = anchor(label);
                assert!(h.contains(&format!("id=\"{id}\"")), "{id} has no formula in {h}");
            }
            assert!(h.contains("href=\"#eq-two-words\""), "{h}");
            assert_eq!(refers_to("x \\eqref{nope} \\ref{a}", &n.labels), Some("a"));
            assert_eq!(refers_to("\\eqref{nope}", &n.labels), None);
        }
    }

    #[test]
    fn display_blocks_are_found_once_each_in_order() {
        let p = crate::markdown::parse("$$\na\n\\label{a}\n$$\n\nText $x$ and $$b$$\n\n```math\nc\n```\n");
        let b: Vec<String> = blocks(&p).iter().map(|s| s.to_string()).collect();
        assert_eq!(b, ["a\n\\label{a}", "b", "c"]);
    }
}
