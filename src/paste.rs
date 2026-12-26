//! Rich text from other programs, which arrives as HTML, as Markdown.

use crate::markdown::attributes;

/// The Markdown for some HTML, or nothing when it holds no more than plain
/// words, as when code is copied from an editor.
pub fn from_html(html: &str) -> Option<String> {
    let mut c = Writer::default();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |i| &r[i + 3..]);
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')) {
            let end = tag_end(rest);
            c.tag(&rest[..end]);
            rest = &rest[end..];
        } else {
            let first = rest.chars().next().map_or(1, char::len_utf8);
            let n = rest[first..].find('<').map_or(rest.len(), |i| i + first);
            c.text(&entities(&rest[..n]));
            rest = &rest[n..];
        }
    }
    let rich = c.rich;
    let out = c.finish();
    (rich && !out.is_empty()).then_some(out)
}

fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let made = end.and_then(|e| {
            let n = &rest[1..e];
            if let Some(d) = n.strip_prefix('#') {
                let v = if let Some(h) = d.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16) } else { d.parse() };
                return v.ok().and_then(char::from_u32);
            }
            Some(match n {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                "lsquo" => '‘',
                "rsquo" => '’',
                "ldquo" => '“',
                "rdquo" => '”',
                "bull" => '•',
                "copy" => '©',
                "times" => '×',
                "rarr" => '→',
                "larr" => '←',
                _ => return None,
            })
        });
        match (made, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[derive(Default)]
struct Writer {
    out: String,
    /// The open lists: the number of the next item, or none for bullets.
    lists: Vec<Option<u32>>,
    quote: usize,
    /// The same for the last line written.
    last: usize,
    /// Ends of the open inline tags, by name.
    open: Vec<(String, String)>,
    skip: usize,
    pre: usize,
    cell: bool,
    row: usize,
    cells: usize,
    /// Something that plain text cannot say.
    rich: bool,
    /// Lines to leave before the next words, and what those begin with.
    gap: usize,
    start: String,
}

impl Writer {
    fn block(&mut self, lines: usize) {
        if !self.cell {
            self.gap = self.gap.max(lines);
        }
    }

    /// The marks at the start of a line inside quotes and lists.
    fn indent(&self) -> String {
        let mut s = "> ".repeat(self.quote);
        for l in &self.lists[..self.lists.len().saturating_sub(1)] {
            s.push_str(if l.is_some() { "   " } else { "  " });
        }
        s
    }

    fn open_line(&mut self) {
        if self.gap > 0 || self.out.is_empty() {
            let keep = self.out.trim_end_matches([' ', '\n']).len();
            // Closing marks stay with their words.
            self.out.truncate(keep);
            let indent = self.indent();
            if !self.out.is_empty() {
                let empty = "> ".repeat(self.quote.min(self.last));
                for _ in 1..self.gap {
                    self.out.push('\n');
                    self.out.push_str(empty.trim_end());
                }
                self.out.push('\n');
            }
            self.out.push_str(&indent);
            if self.start.is_empty()
                && let Some(l) = self.lists.last()
            {
                // More of an item that has begun.
                self.out.push_str(if l.is_some() { "   " } else { "  " });
            }
            self.gap = 0;
            self.last = self.quote;
        }
        self.out.push_str(&std::mem::take(&mut self.start));
    }

    fn text(&mut self, t: &str) {
        if self.skip > 0 {
            return;
        }
        if self.pre > 0 {
            self.open_line();
            let ind = self.indent();
            self.out.push_str(&t.replace('\r', "").replace('\n', &format!("\n{ind}")));
            return;
        }
        let blank = t.chars().all(char::is_whitespace);
        if blank && (self.gap > 0 || self.out.is_empty() || !self.start.is_empty()) {
            return;
        }
        let fresh = self.gap > 0 || self.out.is_empty() || !self.start.is_empty();
        self.open_line();
        let mut words = String::new();
        for c in t.chars() {
            let space = c.is_whitespace();
            if space && (words.ends_with(' ') || (words.is_empty() && (fresh || self.out.ends_with([' ', '\n'])))) {
                continue;
            }
            words.push(if space { ' ' } else { c });
        }
        let code = self.open.iter().any(|o| o.0 == "code");
        self.out.push_str(&if code { words } else { guard(&words, fresh, self.cell) });
    }

    /// Opens inline marks after the words before them.
    fn mark(&mut self, name: &str, open: &str, close: &str) {
        self.rich = true;
        self.open_line();
        self.out.push_str(open);
        self.open.push((name.to_owned(), close.to_owned()));
    }

    fn close(&mut self, name: &str) {
        let Some(i) = self.open.iter().rposition(|o| o.0 == name) else { return };
        let (_, close) = self.open.remove(i);
        if close.is_empty() {
            return;
        }
        // Marks do not close after a space.
        let t = self.out.trim_end_matches(' ').len();
        let sp = self.out.split_off(t);
        let empty = ["**", "*", "`", "~~", "=="].iter().any(|m| *m == close && self.out.ends_with(m) && !self.out.ends_with(&format!("*{m}")));
        if empty {
            self.out.truncate(t - close.len());
        } else {
            self.out.push_str(&close);
        }
        self.out.push_str(&sp);
    }

    fn tag(&mut self, tag: &str) {
        let end = tag.starts_with("</");
        let name: String = tag.trim_start_matches(['<', '/']).chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        match &*name {
            "style" | "script" | "head" | "title" | "noscript" | "svg" | "button" => {
                if !tag.ends_with("/>") {
                    self.skip = if end { self.skip.saturating_sub(1) } else { self.skip + 1 };
                }
                return;
            }
            _ if self.skip > 0 => return,
            _ => {}
        }
        let a = if end { Vec::new() } else { attributes(tag) };
        let get = |k: &str| a.iter().find(|x| x.0 == k).map(|x| x.1.as_str());
        let style = get("style").unwrap_or_default().replace(' ', "").to_ascii_lowercase();
        match (&*name, end) {
            ("p" | "div" | "section" | "article" | "header" | "footer" | "figure" | "main" | "dl" | "dt" | "dd" | "address", _) => {
                self.block(if matches!(&*name, "p") && self.lists.is_empty() { 2 } else { 1 })
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                self.rich = true;
                self.block(2);
                self.start = format!("{} ", "#".repeat((name.as_bytes()[1] - b'0') as usize));
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => {
                self.start.clear();
                self.block(2);
            }
            ("ul" | "ol", false) => {
                self.rich = true;
                self.block(if self.lists.is_empty() { 2 } else { 1 });
                self.lists.push((name == "ol").then(|| get("start").and_then(|s| s.parse().ok()).unwrap_or(1)));
            }
            ("ul" | "ol", true) => {
                self.lists.pop();
                self.block(if self.lists.is_empty() { 2 } else { 1 });
            }
            ("li", false) => {
                self.block(1);
                self.start = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "- ".into(),
                };
            }
            ("li", true) => {
                self.start.clear();
                self.block(1);
            }
            ("input", false) if get("type") == Some("checkbox") => {
                self.rich = true;
                self.start.push_str(if get("checked").is_some() { "[x] " } else { "[ ] " });
            }
            ("blockquote", false) => {
                self.rich = true;
                self.block(2);
                self.open_quote(true);
            }
            ("blockquote", true) => {
                self.block(2);
                self.open_quote(false);
            }
            ("pre", false) => {
                self.rich = true;
                self.block(2);
                self.start.push_str("```\n");
                self.pre += 1;
            }
            ("pre", true) => {
                if self.pre > 0 {
                    self.pre -= 1;
                    let ind = self.indent();
                    let t = self.out.trim_end().len();
                    self.out.truncate(t);
                    self.out.push_str(&format!("\n{ind}```"));
                    self.block(2);
                }
            }
            ("hr", _) => {
                self.rich = true;
                self.block(2);
                self.open_line();
                self.out.push_str("---");
                self.block(2);
            }
            ("br", _) => {
                if self.cell {
                    self.out.push_str("<br>");
                } else if self.pre > 0 {
                    self.text("\n");
                } else {
                    self.block(1);
                }
            }
            ("table", false) => {
                self.rich = true;
                self.block(2);
                self.row = 0;
            }
            ("table", true) => self.block(2),
            ("tr", false) => {
                self.block(1);
                self.cells = 0;
                self.open_line();
                self.out.push('|');
            }
            ("tr", true) => {
                self.row += 1;
                if self.row == 1 {
                    let ind = self.indent();
                    self.out.push_str(&format!("\n{ind}|{}", " --- |".repeat(self.cells)));
                }
                self.block(1);
            }
            ("td" | "th", false) => {
                self.cell = true;
                self.cells += 1;
                self.out.push(' ');
            }
            ("td" | "th", true) => {
                self.cell = false;
                let t = self.out.trim_end().len();
                self.out.truncate(t);
                self.out.push_str(" |");
            }
            ("img", false) => {
                if let Some(src) = get("src").filter(|s| !s.starts_with("data:") || s.len() < 2000) {
                    self.rich = true;
                    self.open_line();
                    self.out.push_str(&format!("![{}]({})", get("alt").unwrap_or_default().replace(['[', ']', '\n'], " ").trim(), address(src)));
                }
            }
            ("a", false) => match get("href").filter(|h| !h.is_empty() && !h.starts_with("javascript:")) {
                Some(h) => self.mark("a", "[", &format!("]({})", address(h))),
                None => self.open.push(("a".into(), String::new())),
            },
            _ if self.pre > 0 => {}
            ("b" | "strong", false) => {
                // Google Docs wraps all it copies in a <b> that is not bold.
                if style.contains("font-weight:normal") || style.contains("font-weight:400") {
                    self.open.push((name, String::new()));
                } else {
                    self.mark(&name, "**", "**");
                }
            }
            ("i" | "em", false) => self.mark(&name, "*", "*"),
            ("s" | "del" | "strike", false) => self.mark(&name, "~~", "~~"),
            ("code" | "tt", false) => self.mark("code", "`", "`"),
            ("tt", true) => self.close("code"),
            ("mark", false) => self.mark(&name, "==", "=="),
            ("u" | "kbd" | "sub" | "sup", false) => self.mark(&name, &format!("<{name}>"), &format!("</{name}>")),
            ("span", false) => {
                let bold = ["font-weight:bold", "font-weight:600", "font-weight:700", "font-weight:800"].iter().any(|w| style.contains(w));
                let italic = style.contains("font-style:italic");
                match (bold, italic) {
                    (true, true) => self.mark("span", "***", "***"),
                    (true, false) => self.mark("span", "**", "**"),
                    (false, true) => self.mark("span", "*", "*"),
                    _ => self.open.push(("span".into(), String::new())),
                }
            }
            (_, true) => self.close(&name),
            _ => {}
        }
    }

    fn open_quote(&mut self, on: bool) {
        // The gap before a quote belongs to what came before it.
        if on {
            if !self.out.is_empty() {
                let keep = self.out.trim_end_matches([' ', '\n']).len();
                self.out.truncate(keep);
            }
            self.quote += 1;
        } else {
            self.quote = self.quote.saturating_sub(1);
        }
    }

    fn finish(self) -> String {
        self.out.trim_end().replace('\u{a0}', " ")
    }
}

fn address(s: &str) -> String {
    let s = s.replace(' ', "%20");
    if s.matches('(').count() == s.matches(')').count() { s } else { s.replace('(', "%28").replace(')', "%29") }
}

/// Keeps ordinary characters from being read as marks.
fn guard(s: &str, start: bool, cell: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let b: Vec<char> = s.chars().collect();
    for (i, c) in b.iter().enumerate() {
        let (before, after) = (i.checked_sub(1).map(|i| b[i]), b.get(i + 1));
        let joined = before.is_some_and(char::is_alphanumeric) && after.is_some_and(|c| c.is_alphanumeric());
        let loose = before.is_none_or(char::is_whitespace) && after.is_none_or(|c| c.is_whitespace());
        let needs = match c {
            '\\' => after.is_some_and(char::is_ascii_punctuation),
            '*' => !loose,
            '_' => !joined && !loose,
            '`' => true,
            '[' => s.contains("]("),
            '<' => after.is_some_and(|c| c.is_ascii_alphabetic() || *c == '/'),
            '|' => cell,
            '#' | '>' | '+' | '-' => start && i == 0 && (*c == '>' || after.is_none_or(|c| c.is_whitespace() || c == &'#')),
            _ => false,
        };
        if needs {
            out.push('\\');
        }
        out.push(*c);
    }
    let digits = out.bytes().take_while(u8::is_ascii_digit).count();
    if start && digits > 0 && (out[digits..].starts_with(". ") || out[digits..].starts_with(") ")) {
        out.insert(digits, '\\');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(s: &str) -> String {
        from_html(s).unwrap_or_else(|| "none".into())
    }

    #[test]
    fn html_becomes_markdown() {
        assert_eq!(md("<h2>Hi <b>there</b></h2><p>a <em>b </em>c<br>d &amp; &#233;</p><p>e</p>"), "## Hi **there**\n\na *b* c\nd & é\n\ne");
        assert_eq!(md("<ul><li>a<ul><li>b</li></ul></li><li><p>c</p></li></ul><ol start=3><li>x</li><li>y</li></ol>"), "- a\n  - b\n- c\n\n3. x\n4. y");
        assert_eq!(md("<ul><li><input type=checkbox checked> a</li><li><input type=\"checkbox\"> b</li></ul>"), "- [x] a\n- [ ] b");
        assert_eq!(md("<p>q</p><blockquote><p>a</p><p>b</p></blockquote><p>c</p>"), "q\n\n> a\n>\n> b\n\nc");
        assert_eq!(md("<table><tr><th>A</th><th>B</th></tr><tr><td>1|2</td><td><b>x</b><br>y</td></tr></table>"), "| A | B |\n| --- | --- |\n| 1\\|2 | **x**<br>y |");
        assert_eq!(md("<pre><code>a &lt; b\n  c\n</code></pre>"), "```\na < b\n  c\n```");
        assert_eq!(md("<a href='http://a.b/c d'>x</a> <img src=\"i.png\" alt=\"y\">"), "[x](http://a.b/c%20d) ![y](i.png)");
        assert_eq!(md("<b style=\"font-weight:normal\"><p>x <span style=\"font-weight: 700\">y</span> 1*2 snake_case *</p></b>"), "x **y** 1\\*2 snake_case *");
        assert_eq!(md("<div><span style='color:red'>let</span> x</div>"), "none");
        assert_eq!(md("<style>p{}</style><!-- c --><p><i></i># no</p><hr>"), "\\# no\n\n---");
    }

    #[test]
    fn odd_html_is_survived() {
        let s = "<p a=\"é>'<b>x</i><li></ul></td></pre></blockquote>&#xffffff;&é;<ul><table><tr><td>👩🏽‍💻</table><<>";
        for i in s.char_indices().map(|c| c.0) {
            from_html(&s[..i]);
            from_html(&s[i..]);
        }
    }
}
