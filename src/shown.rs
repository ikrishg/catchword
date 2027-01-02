//! HTML blocks shown as what they say, as GitHub shows them: a short list of
//! tags, each drawn by Catchword itself. Nothing in them is run, and nothing is
//! fetched here. A block with any other tag, a comment or a tag that goes on
//! past its line stays as source, so nothing is dropped without being seen.
//! As everywhere, the text is not changed: tags are only marks that are hidden.

use super::*;

/// The tags that are shown. Any other keeps its whole block as source.
pub const SHOWN: [&str; 25] =
    ["details", "summary", "img", "picture", "source", "a", "br", "p", "div", "kbd", "sub", "sup", "b", "strong", "i", "em", "u", "ins", "mark", "s", "del", "strike", "video", "audio", "iframe"];

/// A tag in a line, by its bytes in the text.
pub(super) struct Tag {
    pub range: Range<usize>,
    pub name: String,
    pub close: bool,
}

/// The tags of `text[from..to]`, in order. None when one is not finished
/// there, or there is a comment or the like, which are not shown.
pub(super) fn tags(text: &str, from: usize, to: usize) -> Option<Vec<Tag>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = from;
    while i < to {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let close = b.get(i + 1) == Some(&b'/');
        let n = i + 1 + usize::from(close);
        match b.get(n) {
            Some(c) if c.is_ascii_alphabetic() => {}
            Some(b'!' | b'?') if n < to => return None,
            _ => {
                i += 1;
                continue;
            }
        }
        let mut j = n;
        while j < to && b[j].is_ascii_alphanumeric() {
            j += 1;
        }
        let name = text[n..j].to_ascii_lowercase();
        let mut quote = None;
        while j < to {
            match (b[j], quote) {
                (q @ (b'"' | b'\''), None) => quote = Some(q),
                (q, Some(o)) if q == o => quote = None,
                (b'>', None) => break,
                _ => {}
            }
            j += 1;
        }
        if j >= to {
            return None;
        }
        out.push(Tag { range: i..j + 1, name, close });
        i = j + 1;
    }
    Some(out)
}

fn attribute(text: &str, t: &Tag, name: &str) -> Option<String> {
    attributes(&text[t.range.clone()]).into_iter().find(|a| a.0 == name).map(|a| a.1)
}

fn align(text: &str, t: &Tag) -> Align {
    match attribute(text, t, "align").map(|a| a.trim().to_ascii_lowercase()).as_deref() {
        Some("center" | "middle") => Align::Center,
        Some("right") => Align::Right,
        _ => Align::Left,
    }
}

/// Adds `flags` to the stretch `r`, which may run over several lines of the block.
fn span(raw: &mut [Raw], lines: &Range<usize>, r: Range<usize>, flags: u32, link: Option<Rc<str>>) {
    for l in &mut raw[lines.clone()] {
        let (s, e) = (r.start.max(l.start), r.end.min(l.end));
        if s < e {
            l.spans.push((s..e, flags, link.clone()));
        }
    }
}

/// What an open `<video>`, `<audio>` or `<iframe>` tag among words is drawn as.
pub(super) fn inline(tag: &str) -> Option<What> {
    let name: String = tag.trim_start_matches('<').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let src = attributes(tag).into_iter().find(|a| a.0 == "src").map(|a| a.1.trim().to_owned()).filter(|s| !s.is_empty())?;
    Some(match name.as_str() {
        "iframe" => What::Embed(src.into()),
        "video" | "audio" => What::Media(Rc::new(Media { src, video: name == "video", poster: attributes(tag).into_iter().find(|a| a.0 == "poster").map(|a| a.1) })),
        _ => return None,
    })
}

/// Shows the HTML block of `lines`, if every tag in it is one of `SHOWN`.
pub(super) fn show(raw: &mut [Raw], text: &str, lines: Range<usize>) {
    let mut all: Vec<(usize, Tag)> = Vec::new();
    for i in lines.clone() {
        let l = &raw[i];
        let Some(found) = tags(text, (l.start + l.prefix).min(l.end), l.end) else { return };
        for t in found {
            if !SHOWN.contains(&t.name.as_str()) {
                return;
            }
            all.push((i, t));
        }
    }
    if all.is_empty() {
        return;
    }
    // Tags that wait for their end: name, where the open tag is, and its link.
    let mut open: Vec<(String, Range<usize>, Option<Rc<str>>)> = Vec::new();
    let mut aligns: Vec<Align> = Vec::new();
    let mut objects: Vec<(usize, Range<usize>, What)> = Vec::new();
    // What a video or sound being read has: its line, its tag, and what it says.
    let mut media: Option<(usize, Range<usize>, Media)> = None;
    let mut content: Vec<bool> = vec![false; lines.len()];
    let mut set_align: Vec<Option<Align>> = vec![None; lines.len()];
    // Whether there is text to show between `a` and `z`, on line `i`.
    let words = |a: usize, z: usize| text[a..z].chars().any(|c| !c.is_whitespace());
    let mut seen = |i: usize, content: &mut Vec<bool>, aligns: &Vec<Align>| {
        let n = i - lines.start;
        content[n] = true;
        if set_align[n].is_none() {
            set_align[n] = Some(aligns.last().copied().unwrap_or_default());
        }
    };
    let mut last = (lines.start, (raw[lines.start].start + raw[lines.start].prefix).min(raw[lines.start].end));
    for (i, t) in &all {
        let (i, t) = (*i, t);
        // Text between the last tag and this one.
        let from = if last.0 == i { last.1 } else { (raw[i].start + raw[i].prefix).min(raw[i].end) };
        if last.0 != i && words(last.1, raw[last.0].end) {
            seen(last.0, &mut content, &aligns);
        }
        if words(from, t.range.start) && media.is_none() {
            seen(i, &mut content, &aligns);
        }
        last = (i, t.range.end);
        span(raw, &(i..i + 1), t.range.clone(), MARK, None);
        let tag = &text[t.range.clone()];
        match (t.name.as_str(), t.close) {
            ("p" | "div", false) => aligns.push(align(text, t)),
            ("p" | "div", true) => {
                aligns.pop();
            }
            ("img", false) => {
                if let Some(p) = picture_tag(tag) {
                    seen(i, &mut content, &aligns);
                    objects.push((i, t.range.clone(), What::Picture(Rc::new(p))));
                }
            }
            // Alone on its line it only ends the line, as the line itself does.
            ("br", _) => objects.push((i, t.range.clone(), What::Break)),
            ("iframe", false) => {
                if let Some(src) = attribute(text, t, "src").filter(|s| !s.trim().is_empty()) {
                    seen(i, &mut content, &aligns);
                    let url: Rc<str> = src.trim().into();
                    span(raw, &(i..i + 1), t.range.clone(), LINK, Some(url.clone()));
                    objects.push((i, t.range.clone(), What::Embed(url)));
                }
            }
            ("video" | "audio", false) => {
                let m = Media { src: attribute(text, t, "src").unwrap_or_default(), video: t.name == "video", poster: attribute(text, t, "poster") };
                media = Some((i, t.range.clone(), m));
                seen(i, &mut content, &aligns);
            }
            ("source", false) => {
                if let Some((_, _, m)) = &mut media
                    && m.src.is_empty()
                {
                    m.src = attribute(text, t, "src").unwrap_or_default();
                }
            }
            ("video" | "audio", true) => {
                if let Some((l, r, m)) = media.take() {
                    // Words inside are for browsers that cannot play it.
                    let r = if l == i { r.start..t.range.end } else { r };
                    objects.push((l, r, What::Media(Rc::new(m))));
                }
            }
            (name, false) => {
                let link = (name == "a").then(|| attribute(text, t, "href").map(|h| h.trim().into())).flatten();
                if tag_flags(name).is_some() || link.is_some() {
                    open.push((name.to_owned(), t.range.clone(), link));
                }
            }
            (name, true) => {
                if let Some(k) = open.iter().rposition(|o| o.0 == name) {
                    let (_, a, link) = open.swap_remove(k);
                    open.truncate(k);
                    let f = tag_flags(name).unwrap_or(LINK);
                    span(raw, &lines, a.end..t.range.start, f, link);
                }
            }
        }
    }
    if words(last.1, raw[last.0].end) {
        seen(last.0, &mut content, &aligns);
    }
    if let Some((l, r, m)) = media.take() {
        objects.push((l, r, What::Media(Rc::new(m))));
    }
    objects.sort_by_key(|o| o.1.start);
    for (i, r, what) in objects {
        let l = &mut raw[i];
        // One drawing never stands inside another.
        if l.objects.last().is_none_or(|o| o.0.end <= r.start) {
            l.objects.push((r, what));
        }
    }
    for (n, i) in lines.enumerate() {
        raw[i].shown = if content[n] { Shown::Words } else { Shown::Bare };
        raw[i].align = set_align[n].unwrap_or_default();
    }
}

/// Finds each `<details>` in the HTML of the text, and the line with its end.
/// Its summary holds the fold, shut unless the tag says `open`.
pub(super) fn details(raw: &mut [Raw], text: &str) {
    // The line of each `<details>` open here, whether it says `open`, and its summary's line.
    let mut stack: Vec<(usize, bool, Option<usize>)> = Vec::new();
    let close = |raw: &mut [Raw], d: (usize, bool, Option<usize>), end: usize| {
        if let Some(s) = d.2
            && raw[d.0].shown != Shown::No
        {
            raw[s].callout = Some(d.1);
            raw[s].holds = end - s;
        }
    };
    for i in 0..raw.len() {
        if raw[i].kind != Kind::Html {
            continue;
        }
        let Some(found) = tags(text, raw[i].start, raw[i].end) else { continue };
        for t in found {
            match (t.name.as_str(), t.close) {
                ("details", false) => stack.push((i, attributes(&text[t.range.clone()]).iter().any(|a| a.0 == "open"), None)),
                ("summary", false) => {
                    if let Some(d) = stack.last_mut()
                        && d.2.is_none()
                        && raw[i].shown != Shown::No
                    {
                        d.2 = Some(i);
                    }
                }
                ("details", true) => {
                    if let Some(d) = stack.pop() {
                        close(raw, d, i);
                    }
                }
                _ => {}
            }
        }
    }
    let n = raw.len();
    while let Some(d) = stack.pop() {
        close(raw, d, n - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn at(p: &Parsed, n: usize) -> &Line {
        &p.lines[n]
    }

    #[test]
    fn a_block_of_known_tags_is_shown_and_its_tags_are_marks() {
        let s = "<p align=\"center\">\n  <img src=\"logo.png\" width=\"100\"> <kbd>Cmd</kbd> and H<sub>2</sub>O\n</p>\n";
        let p = parse(s);
        assert_eq!(at(&p, 0).shown, Shown::Bare);
        assert_eq!(at(&p, 1).shown, Shown::Words);
        assert_eq!(at(&p, 1).align, Align::Center);
        assert!(matches!(at(&p, 1).objects[0].what, What::Picture(_)));
        let key = at(&p, 1).runs.iter().find(|r| r.flags & KEY != 0).unwrap();
        assert_eq!(&s[s.find("Cmd").unwrap()..][..3], "Cmd");
        assert_eq!(key.range.len(), 3);
        assert!(at(&p, 1).runs.iter().any(|r| r.flags & SUB != 0 && r.range.len() == 1));
        assert_eq!(at(&p, 2).shown, Shown::Bare);
    }

    #[test]
    fn a_block_with_any_other_tag_stays_as_source() {
        for s in [
            "<div>\n<script>alert(1)</script>\n</div>\n",
            "<div>\n<span style=\"x\">a</span>\n</div>\n",
            "<div>\n<!-- a note -->\n</div>\n",
            "<div>\n<img src=\"a.png\"\n  alt=\"over two lines\">\n</div>\n",
        ] {
            let p = parse(s);
            assert!(p.lines.iter().all(|l| l.shown == Shown::No), "{s}");
        }
        assert!(parse("<script>\nalert(1)\n</script>\n").lines.iter().all(|l| l.shown == Shown::No && l.objects.is_empty()));
    }

    #[test]
    fn an_embed_is_a_link_to_its_page() {
        let p = parse("<div>\n<iframe src=\"https://www.youtube.com/embed/x\" width=\"560\"></iframe>\n</div>\n");
        let l = at(&p, 1);
        assert!(matches!(&l.objects[0].what, What::Embed(u) if &**u == "https://www.youtube.com/embed/x"));
        assert!(l.runs.iter().any(|r| r.flags & LINK != 0 && r.link.as_deref() == Some("https://www.youtube.com/embed/x")));
    }

    #[test]
    fn video_and_sound_find_their_source() {
        let p = parse("<div>\n<video controls poster=\"p.png\">\n  <source src=\"clip.mp4\" type=\"video/mp4\">\n</video>\n<audio src=\"song.m4a\" controls></audio>\n</div>\n");
        let m = |n: usize| match &at(&p, n).objects[0].what {
            What::Media(m) => (**m).clone(),
            _ => panic!(),
        };
        assert_eq!(m(1), Media { src: "clip.mp4".into(), video: true, poster: Some("p.png".into()) });
        assert_eq!(m(4), Media { src: "song.m4a".into(), video: false, poster: None });
        assert_eq!(at(&p, 2).shown, Shown::Bare);
    }

    #[test]
    fn video_and_embeds_among_words_are_drawn_too() {
        let p = parse("<video src=\"clip.mov\" controls></video>\n\n<iframe src=\"https://e.com/x\"></iframe>\n");
        assert!(matches!(&at(&p, 0).objects[0].what, What::Media(m) if m.src == "clip.mov" && m.video));
        assert!(matches!(&at(&p, 2).objects[0].what, What::Embed(u) if &**u == "https://e.com/x"));
        // Its closing tag is a mark, hidden with the rest.
        assert!(at(&p, 0).runs.iter().any(|r| r.flags & MARK != 0 && r.range == (31..39)));
    }

    #[test]
    fn details_fold_from_their_summary_to_their_end() {
        let s = "<details>\n<summary>More</summary>\n\nHidden **words**.\n\n</details>\n\nAfter\n\n<details open><summary>Open</summary>\n\nx\n</details>\n";
        let p = parse(s);
        assert_eq!(at(&p, 1).callout, Some(false));
        assert_eq!(at(&p, 1).holds, 4);
        assert_eq!(crate::fold::reach(&p, 1), Some(2..6));
        assert_eq!(at(&p, 9).callout, Some(true));
        assert_eq!(crate::fold::reach(&p, 9), Some(10..13));
        // The Markdown inside is still Markdown.
        assert!(at(&p, 3).runs.iter().any(|r| r.flags & BOLD != 0));
    }

    #[test]
    fn nested_details_find_their_own_ends() {
        let s = "<details><summary>A</summary>\n\n<details><summary>B</summary>\n\nb\n\n</details>\n\na\n\n</details>\n";
        let p = parse(s);
        assert_eq!(crate::fold::reach(&p, 0), Some(1..11));
        assert_eq!(crate::fold::reach(&p, 2), Some(3..7));
    }

    #[test]
    fn showing_never_changes_the_text() {
        let s = "<details><summary>A <b>bold</b></summary>\n<p align=right>x<br>y</p>\n</details>\n";
        let p = parse(s);
        let total: usize = p.lines.iter().map(|l| l.full).sum();
        assert_eq!(total, s.encode_utf16().count());
    }
}
