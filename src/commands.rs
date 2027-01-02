//! The Format menu, and what happens to text on its way in and out: pairs,
//! smart punctuation, completion, copying and pasting.

use crate::editor::{TextView, plain};
use crate::settings::on;
use catchword::edit::{Change, Cmd, List, run, styled_at, verbatim};
use catchword::markdown::*;
use objc2::rc::Retained;
use objc2::{DefinedClass, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::ops::Range;
use std::rc::Rc;

use NSEventModifierFlags as M;

const C: M = M::Command;
const CS: M = M::Command.union(M::Shift);
const CO: M = M::Command.union(M::Option);
const CC: M = M::Command.union(M::Control);
const COC: M = CC.union(M::Option);
const NONE: M = M::empty();

/// What is being completed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Completing {
    Language,
    Emoji,
    /// The name of a note in `[[double brackets]]`.
    Note,
    /// A heading of a note, after its name and `#`.
    Heading,
}

type Item = (&'static str, &'static str, M, Cmd);

pub const HEADINGS: &[Item] = &[
    ("Heading 1", "1", C, Cmd::Heading(1)),
    ("Heading 2", "2", C, Cmd::Heading(2)),
    ("Heading 3", "3", C, Cmd::Heading(3)),
    ("Heading 4", "4", C, Cmd::Heading(4)),
    ("Heading 5", "5", C, Cmd::Heading(5)),
    ("Heading 6", "6", C, Cmd::Heading(6)),
    ("Paragraph", "0", C, Cmd::Heading(0)),
    ("-", "", NONE, Cmd::Clear),
    ("Raise Heading", "=", CC, Cmd::Raise),
    ("Lower Heading", "-", CC, Cmd::Lower),
];
pub const BLOCKS: &[Item] = &[
    ("Bullet List", "u", CO, Cmd::List(List::Bullet)),
    ("Numbered List", "o", CO, Cmd::List(List::Number)),
    ("Task List", "x", CO, Cmd::List(List::Task)),
    ("Quote", "q", CO, Cmd::Quote),
    ("Code Block", "c", CO, Cmd::Fence("```")),
    ("Maths Block", "b", CO, Cmd::Fence("$$")),
    ("-", "", NONE, Cmd::Clear),
    ("Indent", "]", C, Cmd::Indent(false)),
    ("Outdent", "[", C, Cmd::Indent(true)),
];
pub const STYLES: &[Item] = &[
    ("Bold", "b", C, Cmd::Wrap("**", "**")),
    ("Italic", "i", C, Cmd::Wrap("*", "*")),
    ("Underline", "u", C, Cmd::Wrap("<u>", "</u>")),
    ("Strikethrough", "`", M::Control.union(M::Shift), Cmd::Wrap("~~", "~~")),
    ("Highlight", "h", CS, Cmd::Wrap("==", "==")),
    ("Code", "`", CS, Cmd::Wrap("`", "`")),
    ("Maths", "m", M::Control, Cmd::Wrap("$", "$")),
    ("Superscript", "", NONE, Cmd::Wrap("<sup>", "</sup>")),
    ("Subscript", "", NONE, Cmd::Wrap("<sub>", "</sub>")),
    ("Key", "", NONE, Cmd::Wrap("<kbd>", "</kbd>")),
    ("-", "", NONE, Cmd::Clear),
    ("Clear Style", "\\", C, Cmd::Clear),
];
pub const TABLE: &[Item] = &[
    ("Row Above", "", NONE, Cmd::Row { below: false }),
    ("Row Below", "", NONE, Cmd::Row { below: true }),
    ("Column Before", "", NONE, Cmd::Column { right: false }),
    ("Column After", "", NONE, Cmd::Column { right: true }),
    ("-", "", NONE, Cmd::Clear),
    ("Move Row Up", "", NONE, Cmd::MoveRow(true)),
    ("Move Row Down", "", NONE, Cmd::MoveRow(false)),
    ("Move Column Left", "\u{F702}", CC, Cmd::MoveColumn(true)),
    ("Move Column Right", "\u{F703}", CC, Cmd::MoveColumn(false)),
    ("-", "", NONE, Cmd::Clear),
    ("Sort Rows by Column, A to Z", "", NONE, Cmd::Sort(false)),
    ("Sort Rows by Column, Z to A", "", NONE, Cmd::Sort(true)),
    ("-", "", NONE, Cmd::Clear),
    ("Align Left", "", NONE, Cmd::Align(Some(Align::Left))),
    ("Align Centre", "", NONE, Cmd::Align(Some(Align::Center))),
    ("Align Right", "", NONE, Cmd::Align(Some(Align::Right))),
    ("No Alignment", "", NONE, Cmd::Align(None)),
    ("-", "", NONE, Cmd::Clear),
    ("Delete Row", "", NONE, Cmd::DeleteRow),
    ("Delete Column", "", NONE, Cmd::DeleteColumn),
    ("Delete Table", "", NONE, Cmd::DeleteTable),
];
pub const INSERT: &[Item] = &[("Footnote", "r", CO, Cmd::Footnote), ("Table of Contents", "", NONE, Cmd::Insert("[toc]")), ("Line", "-", CO, Cmd::Insert("---"))];
pub const ALERT: &[Item] =
    &[("Note", "", NONE, Cmd::Alert(0)), ("Tip", "", NONE, Cmd::Alert(1)), ("Important", "", NONE, Cmd::Alert(2)), ("Warning", "", NONE, Cmd::Alert(3)), ("Caution", "", NONE, Cmd::Alert(4))];
pub const LINES: &[Item] = &[
    ("Move Line Up", "\u{F700}", CC, Cmd::MoveLines(true)),
    ("Move Line Down", "\u{F701}", CC, Cmd::MoveLines(false)),
    ("Duplicate Line", "d", CS, Cmd::CopyLines),
    ("-", "", NONE, Cmd::Clear),
    ("Delete Word", "", NONE, Cmd::DeleteWord),
    ("Delete Styled Words", "e", COC, Cmd::DeleteStyled),
    ("Delete Line", "\u{8}", CS, Cmd::DeleteLines),
];
const ALL: &[&[Item]] = &[HEADINGS, BLOCKS, STYLES, TABLE, INSERT, ALERT, LINES];

/// The pasteboard. A test build has its own and leaves the person's alone.
pub fn board() -> Retained<NSPasteboard> {
    if cfg!(feature = "dev") { NSPasteboard::pasteboardWithName(ns_string!("catchword-dev")) } else { NSPasteboard::generalPasteboard() }
}

/// Adds a group to a menu. The tag says which command an item is.
pub fn fill(m: &NSMenu, items: &[Item]) {
    let set = ALL.iter().position(|a| std::ptr::eq(*a, items)).unwrap_or(0);
    for (n, (title, key, mask, _)) in items.iter().enumerate() {
        if *title == "-" {
            m.addItem(&NSMenuItem::separatorItem(objc2::MainThreadOnly::mtm(m)));
            continue;
        }
        // SAFETY: the text view implements `format:`.
        let i = unsafe { m.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(sel!(format:)), &NSString::from_str(key)) };
        i.setKeyEquivalentModifierMask(*mask);
        i.setTag((set * 100 + n) as isize);
    }
}

fn of(tag: isize) -> Option<&'static Item> {
    ALL.get(tag as usize / 100)?.get(tag as usize % 100)
}

const PAIRS: [(char, char); 5] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('`', '`')];
/// These only go around a selection.
const AROUND: [char; 5] = ['*', '_', '~', '=', '$'];

impl TextView {
    pub fn format(&self, tag: isize) {
        if let Some((title, _, _, cmd)) = of(tag) {
            self.command(*cmd, title);
        }
    }

    #[cfg(feature = "dev")]
    pub fn any(&self, n: usize) -> &'static str {
        let all: Vec<_> = ALL.iter().flat_map(|a| a.iter()).map(|i| i.0).collect();
        all[n % all.len()]
    }

    #[cfg(feature = "dev")]
    pub fn by_name(&self, name: &str) -> bool {
        ALL.iter().flat_map(|a| a.iter()).find(|i| i.0 == name).is_some_and(|i| self.command(i.3, i.0))
    }

    /// Whether a command makes sense where the cursor is.
    pub fn can(&self, tag: isize) -> bool {
        let Some((_, _, _, cmd)) = of(tag) else { return false };
        let table = matches!(cmd, Cmd::Row { .. } | Cmd::Column { .. } | Cmd::DeleteRow | Cmd::DeleteColumn | Cmd::DeleteTable | Cmd::MoveRow(_) | Cmd::MoveColumn(_) | Cmd::Align(_) | Cmd::Sort(_));
        self.isEditable() && (!table || self.in_table())
    }

    pub fn in_table(&self) -> bool {
        if self.core().wide.get().is_some() {
            // Not in the view. Asking must not move the page.
            return false;
        }
        let p = self.parsed();
        p.lines.get(p.line_at(self.selected().location)).is_some_and(|l| !l.cells.is_empty())
    }

    pub fn command(&self, cmd: Cmd, name: &str) -> bool {
        if !self.isEditable() {
            return false;
        }
        self.finish_composing();
        self.engage();
        if self.is_long()
            && let Some(done) = self.command_far(cmd, name)
        {
            if matches!(cmd, Cmd::Sort(_)) {
                self.clear_view_sort();
            }
            return done;
        }
        let s = self.selected();
        let ok = match run(&self.text(), &self.parsed(), s.location..s.location + s.length, cmd) {
            Some(c) => self.apply(c, name),
            None => {
                NSBeep();
                false
            }
        };
        if matches!(cmd, Cmd::Sort(_)) {
            self.clear_view_sort();
        }
        ok
    }

    fn apply(&self, c: Change, name: &str) -> bool {
        // Only what differs is replaced, so the rest keeps its place.
        let old: Vec<u16> = self.text().encode_utf16().skip(c.range.start).take(c.range.len()).collect();
        let new: Vec<u16> = c.new.encode_utf16().collect();
        let half = |u: Option<&u16>| u.is_some_and(|u| (0xD800..0xE000).contains(u) || *u == 13 || *u == 10);
        let mut a = old.iter().zip(&new).take_while(|(x, y)| x == y).count();
        while a > 0 && half(old.get(a - 1)) {
            a -= 1;
        }
        let mut z = old[a..].iter().rev().zip(new[a..].iter().rev()).take_while(|(x, y)| x == y).count();
        while z > 0 && half(old.get(old.len() - z)) {
            z -= 1;
        }
        let r = NSRange::new(c.range.start + a, old.len() - a - z);
        let mid = String::from_utf16_lossy(&new[a..new.len() - z]);
        if (r.length > 0 || !mid.is_empty()) && !self.edit(r, &mid, Some(name)) {
            return false;
        }
        let s = NSRange::new(c.select.start, c.select.len());
        self.put_cursor(s);
        true
    }

    /// Puts the snippet whose word is before the cursor, or selected, in its
    /// place, as one undo step. The file is read each time, so a change to it
    /// counts at once.
    pub fn expand_snippet(&self) -> bool {
        if !self.isEditable() {
            return false;
        }
        self.finish_composing();
        let file = crate::app::snippets_file();
        let all = std::fs::read_to_string(&file).map(|f| catchword::snippets::read(&f)).unwrap_or_default();
        let (text, s) = (self.text(), self.selected());
        let fill = |name: &str| -> Option<String> {
            let day = NSDateFormatter::new();
            match name {
                "clipboard" => return Some(board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()).unwrap_or_default()),
                "date" | "time" => {
                    day.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(ns_string!("en_US_POSIX"))));
                    day.setDateFormat(Some(if name == "date" { ns_string!("yyyy-MM-dd") } else { ns_string!("HH:mm") }));
                }
                _ => day.setDateFormat(Some(&NSString::from_str(name.strip_prefix("date:")?))),
            }
            Some(day.stringFromDate(&NSDate::now()).to_string())
        };
        let Some((range, new, cursor)) = catchword::snippets::expansion(&text, s.location..s.location + s.length, &all, fill) else {
            NSBeep();
            let word = if s.length > 0 { String::new() } else { catchword::snippets::word_before(&text, s.location) };
            let said = match (all.is_empty(), word.is_empty()) {
                (true, _) => "There are no snippets yet. Edit > Snippets > Edit Snippets… makes the file.".to_string(),
                (false, true) => "Type a snippet’s word before the cursor, then expand it.".to_string(),
                (false, false) => format!("No snippet is named “{word}”."),
            };
            if let Some(p) = crate::app::front() {
                p.note(&said);
            }
            return false;
        };
        self.engage();
        if !self.edit(NSRange::new(range.start, range.len()), &new, Some("Expand Snippet")) {
            return false;
        }
        self.put_cursor(NSRange::new(cursor, 0));
        true
    }

    /// A link around the selection, to the address on the pasteboard if there
    /// is one.
    pub fn make_link(&self) {
        // The words go into the link, so all of them must be in the view.
        if !self.gather_whole() {
            NSBeep();
            return;
        }
        let s = self.selected();
        let at = s.location..s.location + s.length;
        match catchword::edit::link_at(&self.text(), &self.parsed(), at.clone()) {
            Some(Ok(r)) => {
                self.engage();
                self.put_cursor(NSRange::new(r.start, r.len()));
                return;
            }
            Some(Err(())) => {
                NSBeep();
                return;
            }
            None => {}
        }
        let words = self.slice(at);
        let url = |t: &str| {
            let t = t.trim();
            (["https://", "http://", "mailto:"].iter().any(|h| t.starts_with(h)) && !t.contains(char::is_whitespace)).then(|| t.to_owned())
        };
        // SAFETY: the type name is a constant exported by AppKit.
        let board = board().stringForType(unsafe { NSPasteboardTypeString }).and_then(|s| url(&plain(&s)));
        let n = |s: &str| s.encode_utf16().count();
        let (new, at) = match (url(&words), board) {
            (Some(u), _) => (format!("[]({u})"), 1),
            (None, Some(u)) => {
                let new = format!("[{words}]({u})");
                let at = if words.is_empty() { 1 } else { n(&new) };
                (new, at)
            }
            (None, None) => (format!("[{words}]()"), n(&words) + 3),
        };
        self.engage();
        let at = s.location + at;
        self.apply(Change { range: s.location..s.location + s.length, new, select: at..at }, "Link");
    }

    pub fn front_matter(&self) {
        if self.is_long() {
            self.go_unit(0, 1e6);
            self.choose(0, 0);
        }
        let t = self.text();
        if t.starts_with("---") || t.starts_with("+++") {
            self.setSelectedRange(NSRange::new(t.find('\n').map_or(0, |i| i + 1), 0));
            return;
        }
        let nl = self.line_ending();
        let at = 3 + nl.len();
        self.engage();
        self.apply(Change { range: 0..0, new: format!("---{nl}{nl}---{nl}{nl}"), select: at..at }, "Front Matter");
    }

    pub fn select_styled(&self) {
        self.gather(false);
        let r = styled_at(&self.parsed(), self.selected().location);
        self.setSelectedRange(NSRange::new(r.start, r.len()));
    }

    /// The selected text as Markdown, as Copy As > Markdown copies it.
    pub fn selected_markdown(&self) -> String {
        let r = self.selected();
        self.slice(r.location..r.location + r.length)
    }

    fn slice(&self, r: Range<usize>) -> String {
        String::from_utf16_lossy(&self.text().encode_utf16().skip(r.start).take(r.len()).collect::<Vec<_>>())
    }

    /// Pairs and smart punctuation. True when the character has been dealt with.
    pub fn typed(&self, t: &str) -> bool {
        let mut it = t.chars();
        let (Some(c), None) = (it.next(), it.next()) else { return false };
        if !self.isEditable() || !(c.is_ascii_punctuation()) {
            return false;
        }
        let s = self.selected();
        let end = s.location + s.length;
        let before = self.slice(s.location.saturating_sub(3)..s.location);
        let next = self.slice(end..end + 1).chars().next();
        let prev = before.chars().next_back();
        let code = self.in_code(s.location) || self.is_source();
        if on("Pairs") {
            if s.length > 0 {
                let close = PAIRS.iter().find(|p| p.0 == c).map(|p| p.1).or(AROUND.contains(&c).then_some(c));
                let words = self.slice(s.location..end);
                if let Some(z) = close
                    && !code
                    && !words.contains(['\n', '\r'])
                {
                    self.apply(Change { range: s.location..end, new: format!("{c}{words}{z}"), select: s.location + 1..end + 1 }, "Typing");
                    return true;
                }
            } else if next == Some(c) && PAIRS.iter().any(|p| p.1 == c) && self.pair_open(s.location, c) {
                // Over the closing half of a pair.
                self.setSelectedRange(NSRange::new(end + 1, 0));
                return true;
            } else if let Some((_, z)) = PAIRS.iter().find(|p| p.0 == c)
                && next.is_none_or(|n| n.is_whitespace() || matches!(n, ')' | ']' | '}' | '|'))
                && !(c == '"' && (prev.is_some_and(|p| p.is_alphanumeric()) || on("Smart")))
                && !(c == '`' && prev == Some('`'))
                && prev != Some('\\')
            {
                self.apply(Change { range: end..end, new: format!("{c}{z}"), select: end + 1..end + 1 }, "Typing");
                return true;
            }
        }
        if on("Smart") && !code && s.length == 0 && !verbatim(&self.text(), &self.parsed(), s.location, crate::settings::extras().math) {
            let line = self.line_start(s.location);
            let so_far = self.slice(line..s.location);
            let words = so_far.chars().any(|c| !matches!(c, '-' | ' ' | '|' | ':' | '>'));
            // Not inside `code`, where it would be taken as it is.
            if so_far.matches('`').count() % 2 == 1 {
                return false;
            }
            let open = prev.is_none_or(|p| p.is_whitespace() || matches!(p, '(' | '[' | '{' | '—' | '“' | '‘' | '*' | '_'));
            let (back, new) = match c {
                '"' => (0, if open { "“" } else { "”" }),
                '\'' => (0, if open { "‘" } else { "’" }),
                '-' if words && prev == Some('-') => (1, "–"),
                '-' if words && prev == Some('–') => (1, "—"),
                '.' if before.ends_with("..") && !before.ends_with("...") => (2, "…"),
                _ => return false,
            };
            let a = s.location - back;
            self.apply(Change { range: a..s.location, new: new.into(), select: a + 1..a + 1 }, "Typing");
            return true;
        }
        false
    }

    /// Whether a half pair before the cursor waits for this character.
    fn pair_open(&self, at: usize, close: char) -> bool {
        let s = self.slice(self.line_start(at)..at);
        match PAIRS.iter().find(|p| p.1 == close) {
            Some((o, z)) if o == z => s.matches(*o).count() % 2 == 1,
            Some((o, z)) => s.matches(*o).count() > s.matches(*z).count(),
            None => false,
        }
    }

    /// Backspace between two halves takes both.
    pub fn unpair(&self) -> bool {
        let s = self.selected();
        if s.length > 0 || s.location == 0 || !on("Pairs") {
            return false;
        }
        let t: Vec<char> = self.slice(s.location - 1..s.location + 1).chars().collect();
        t.len() == 2 && PAIRS.contains(&(t[0], t[1])) && self.edit(NSRange::new(s.location - 1, 2), "", None)
    }

    fn line_start(&self, at: usize) -> usize {
        let p = self.parsed();
        p.starts.get(p.line_at(at)).copied().unwrap_or(0)
    }

    // Completion of emoji names, of languages after ```, and of notes and their headings in [[double brackets]].

    /// The notes a name in double brackets may lead to from this file, if it may lead anywhere.
    fn wiki_notes(&self) -> Option<Rc<catchword::wiki::Scope>> {
        crate::app::wiki_scope(&self.ivars().folder.borrow(), false)
    }

    /// The name and the heading written so far in the double brackets the caret is in.
    fn wiki_typing(&self) -> Option<(String, Option<String>)> {
        let s = self.selected();
        if s.length > 0 {
            return None;
        }
        let t = self.slice(self.line_start(s.location)..s.location);
        let after = &t[t.rfind("[[")? + 2..];
        if after.contains([']', '[', '|']) || self.in_code(s.location) || self.wiki_notes().is_none() {
            return None;
        }
        Some(match after.split_once('#') {
            Some((note, heading)) => (note.to_owned(), Some(heading.to_owned())),
            None => (after.to_owned(), None),
        })
    }

    /// What is being written, and where it starts.
    pub fn completing(&self) -> Option<(NSRange, Completing)> {
        let s = self.selected();
        if s.length > 0 {
            return None;
        }
        if let Some((note, heading)) = self.wiki_typing() {
            let typed = heading.as_deref().unwrap_or(&note).encode_utf16().count();
            return Some((NSRange::new(s.location - typed, typed), if heading.is_some() { Completing::Heading } else { Completing::Note }));
        }
        let line = self.line_start(s.location);
        let t = self.slice(line..s.location);
        if let Some(l) = t.trim_start().strip_prefix("```") {
            let known = l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-'));
            return (!l.is_empty() && known).then(|| (NSRange::new(s.location - l.len(), l.len()), Completing::Language));
        }
        let i = t.rfind(':')?;
        let name = &t[i + 1..];
        let ok = name.len() > 1 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')) && name.starts_with(|c: char| c.is_ascii_alphabetic());
        let free = t[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric() && c != ':');
        (ok && free && on("Emoji") && !self.in_code(s.location)).then(|| (NSRange::new(s.location - name.len() - 1, name.len() + 1), Completing::Emoji))
    }

    /// The names of notes that hold what was typed, those that start with it first.
    fn note_names(&self, typed: &str) -> Vec<String> {
        let Some(scope) = self.wiki_notes() else { return Vec::new() };
        let want = typed.trim().to_lowercase();
        let stem = |p: &std::path::Path| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut v: Vec<(bool, usize, String)> = scope
            .notes
            .iter()
            .filter_map(|p| {
                let rel = p.strip_prefix(&scope.root).unwrap_or(p).with_extension("").to_string_lossy().into_owned();
                // Two notes of one name are told apart by the folder.
                let name = if scope.notes.iter().filter(|o| stem(o).eq_ignore_ascii_case(&stem(p))).count() > 1 { rel } else { stem(p) };
                let low = name.to_lowercase();
                low.contains(&want).then(|| (!low.starts_with(&want), name.len(), name))
            })
            .collect();
        v.sort();
        v.dedup();
        v.into_iter().map(|x| x.2).take(12).collect()
    }

    /// The headings of the note a name leads to that hold what was typed.
    fn note_headings(&self, note: &str, typed: &str) -> Vec<String> {
        let Some(scope) = self.wiki_notes() else { return Vec::new() };
        let Some(file) = catchword::wiki::find(note.trim(), &self.ivars().folder.borrow(), &scope) else { return Vec::new() };
        use std::io::Read;
        let mut bytes = Vec::new();
        if std::fs::File::open(file).ok().and_then(|f| f.take(512 * 1024).read_to_end(&mut bytes).ok()).is_none() {
            return Vec::new();
        }
        let want = typed.trim().to_lowercase();
        let text = String::from_utf8_lossy(&bytes);
        let mut v: Vec<(bool, usize, String)> = catchword::markdown::parse(&text)
            .headings
            .into_iter()
            .map(|h| h.text)
            .filter(|h| !h.contains([']', '|', '#']) && h.to_lowercase().contains(&want))
            .map(|h| (!h.to_lowercase().starts_with(&want), h.len(), h))
            .collect();
        v.sort();
        v.dedup();
        v.into_iter().map(|x| x.2).take(12).collect()
    }

    pub fn completions(&self) -> Vec<String> {
        let Some((r, kind)) = self.completing() else { return Vec::new() };
        let t = self.slice(r.location..r.location + r.length).to_ascii_lowercase();
        match kind {
            Completing::Note => return self.note_names(&self.slice(r.location..r.location + r.length)),
            Completing::Heading => {
                let note = self.wiki_typing().map(|x| x.0).unwrap_or_default();
                return self.note_headings(&note, &self.slice(r.location..r.location + r.length));
            }
            Completing::Language => {
                let mut v: Vec<String> = catchword::code::names().filter(|n| n.starts_with(&t) && *n != t).map(str::to_owned).collect();
                v.sort();
                v.dedup();
                return v;
            }
            Completing::Emoji => {}
        }
        let name = t.trim_start_matches(':');
        let mut v: Vec<(usize, String)> =
            emojis::iter().flat_map(|e| e.shortcodes().map(move |s| (e, s))).filter_map(|(e, s)| s.find(name).map(|i| (i.min(1) * 100 + s.len(), format!(":{s}: {}", e.as_str())))).collect();
        v.sort();
        v.into_iter().map(|x| x.1).take(12).collect()
    }

    pub fn take_completion(&self, word: &str) {
        let Some((r, kind)) = self.completing() else { return };
        let new = if kind == Completing::Emoji { word.rfind(':').map_or(word, |i| &word[..=i]) } else { word };
        self.edit(r, new, Some("Completion"));
    }

    // Copy and paste.

    /// The words of the selection as they are read, without marks.
    fn words(&self, r: NSRange) -> String {
        if self.is_source() {
            return self.shown(r);
        }
        catchword::edit::plain_words(&self.parsed(), r.location..r.location + r.length, |x| self.shown(NSRange::new(x.start, x.len())))
    }

    pub fn copy_as(&self, how: Copy) {
        if self.copy_far() {
            return;
        }
        let r = self.selected();
        if let Copy::Csv = how {
            let csv = catchword::edit::table_csv_as(&self.parsed(), r.location, |x| self.shown(NSRange::new(x.start, x.len())), self.view_order().as_deref());
            if let Some(c) = csv {
                let b = board();
                b.clearContents();
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&NSString::from_str(&c), unsafe { NSPasteboardTypeString });
            }
            return;
        }
        if let Copy::Code = how {
            if let Some(c) = self.code_here() {
                let b = board();
                b.clearContents();
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&NSString::from_str(&c), unsafe { NSPasteboardTypeString });
            }
            return;
        }
        if r.length == 0 {
            return;
        }
        let md = self.slice(r.location..r.location + r.length);
        let b = board();
        b.clearContents();
        let html = || catchword::html::body(&md, crate::settings::extras(), &catchword::html::PLAIN);
        let put = |s: &str| {
            // SAFETY: the type name is a constant exported by AppKit.
            b.setString_forType(&NSString::from_str(s), unsafe { NSPasteboardTypeString })
        };
        match how {
            Copy::Markdown => put(&md),
            Copy::Html => put(&html()),
            Copy::Words => put(&self.words(r)),
            Copy::Code | Copy::Csv => false,
            Copy::Usual => {
                put(&md);
                if !self.in_code(r.location) && !self.is_source() {
                    // SAFETY: as above.
                    b.setString_forType(&NSString::from_str(&format!("<meta charset=\"utf-8\">{}", html())), unsafe { NSPasteboardTypeHTML });
                }
                true
            }
        };
    }

    pub fn code_here(&self) -> Option<String> {
        self.code_of(self.core().parsed.borrow().line_at(self.selected().location))
    }

    /// The code block at a line, without its fence. Line numbers are drawn only.
    pub fn code_of(&self, line: usize) -> Option<String> {
        let p = self.core().parsed.borrow().clone();
        let span = catchword::markdown::code_span(&p, line)?;
        Some(span.map(|i| self.slice(p.starts[i] + p.lines[i].prefix..p.starts[i] + p.lines[i].len.max(p.lines[i].prefix))).collect::<Vec<_>>().join("\n"))
    }

    /// Rich text on the pasteboard as Markdown, unless it is copied from here.
    pub fn rich_paste(&self) -> Option<String> {
        if !on("RichPaste") || self.in_code(self.selected().location) || self.in_table() || self.is_source() {
            return None;
        }
        // SAFETY: the type names are constants exported by AppKit.
        let h = board().stringForType(unsafe { NSPasteboardTypeHTML })?;
        let h = plain(&h);
        catchword::paste::from_html(&h).filter(|_| !h.starts_with("<meta charset=\"utf-8\"><") || !self.from_here(&h))
    }

    /// Our own copies carry their Markdown next to the HTML.
    fn from_here(&self, h: &str) -> bool {
        // SAFETY: as above.
        let s = board().stringForType(unsafe { NSPasteboardTypeString });
        s.is_some_and(|s| h == format!("<meta charset=\"utf-8\">{}", catchword::html::body(&plain(&s), crate::settings::extras(), &catchword::html::PLAIN)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Copy {
    Usual,
    Markdown,
    Html,
    Words,
    /// The code block the cursor is in, without its fence.
    Code,
    /// The table the cursor is in, as comma-separated values.
    Csv,
}

/// The table commands, for the menu under the pointer.
pub fn table_menu(m: &NSMenu) {
    let mtm = objc2::MainThreadOnly::mtm(m);
    let sub = NSMenu::new(mtm);
    fill(&sub, TABLE);
    let i: Retained<NSMenuItem> = NSMenuItem::new(mtm);
    i.setTitle(ns_string!("Table"));
    i.setSubmenu(Some(&sub));
    m.insertItem_atIndex(&i, 0);
    m.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 1);
}
