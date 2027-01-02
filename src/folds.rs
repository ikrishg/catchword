//! Folds in the view: a closed heading, list item or code block keeps its
//! first line and draws nothing of the rest. The characters stay in the view,
//! so saving, copying, printing and exporting have all of them. Which lines
//! are hidden is `catchword::fold`'s; this is how they are drawn and opened.
//!
//! A closed line is kept as the place its line starts, in UTF-16 units of the
//! whole text, so a fold outlives the part of a long file that is in view.

use super::*;
use catchword::fold;

/// What the Fold menu items ask for, by tag.
pub const HERE: isize = 0;
pub const OPEN_HERE: isize = 1;
pub const ALL: isize = 2;
pub const OPEN_ALL: isize = 3;
/// Plus a level from 1 to 6.
pub const LEVEL: isize = 10;

/// Lines of the part in view that are hidden, with what they were found for.
#[derive(Default)]
pub struct Shut {
    /// The reading it is for. Held, so no other reading can take its place in memory.
    read: Option<Rc<Parsed>>,
    key: (usize, usize),
    lines: Rc<Vec<Range<usize>>>,
}

/// Each closed heading of a long text, by where it starts, and where its
/// section ends (`usize::MAX` at the end of the text). `folds` is in order.
pub fn closed_sections(b: &Book, folds: &[usize]) -> Vec<(usize, usize)> {
    let heads = b.head_places();
    let ends = fold::section_ends(&heads.iter().map(|h| h.1).collect::<Vec<_>>());
    folds
        .iter()
        .filter_map(|&a| {
            let n = heads.binary_search_by_key(&a, |h| h.0).ok()?;
            Some((a, heads.get(ends[n]).map_or(usize::MAX, |h| h.0)))
        })
        .collect()
}

impl Core {
    /// The lines of the part in view that folds hide.
    pub(super) fn shut(&self) -> Rc<Vec<Range<usize>>> {
        let p = self.parsed();
        let unit = self.here.borrow().unit;
        let key = (self.fold_gen.get(), unit);
        {
            let s = self.shut.borrow();
            if s.key == key && s.read.as_ref().is_some_and(|r| Rc::ptr_eq(r, &p)) {
                return s.lines.clone();
            }
        }
        let len = p.starts.last().map_or(0, |s| s + p.lines.last().map_or(0, |l| l.full));
        let mut heads = Vec::new();
        let mut before = Vec::new();
        {
            let mut folds = self.folds.borrow_mut();
            let mut kept = Vec::with_capacity(folds.len());
            for &a in folds.iter() {
                if a < unit {
                    before.push(a);
                    kept.push(a);
                    continue;
                }
                if a - unit > len || p.lines.is_empty() {
                    kept.push(a);
                    continue;
                }
                let i = p.line_at(a - unit);
                // A line that can no longer be closed lets go of its fold.
                if fold::what(&p, i).is_some() {
                    heads.push(i);
                    kept.push(unit + p.starts[i]);
                } else {
                    self.fold_lost.set(true);
                }
            }
            kept.sort_unstable();
            kept.dedup();
            *folds = kept;
        }
        let mut lines = fold::hidden(&p, &heads);
        // A heading above the part in view may close some of its first lines.
        if !before.is_empty()
            && let Some(b) = &*self.book.borrow()
        {
            for (_, end) in closed_sections(b, &before) {
                if end > unit && !p.lines.is_empty() {
                    let mut to = if end - unit >= len { p.lines.len() } else { p.line_at(end - unit) };
                    while to > 0 && p.lines[to - 1].kind == Kind::Blank {
                        to -= 1;
                    }
                    if to > 0 {
                        lines.push(0..to);
                    }
                }
            }
            fold::join(&mut lines);
        }
        let lines = Rc::new(lines);
        *self.shut.borrow_mut() = Shut { read: Some(p), key, lines: lines.clone() };
        lines
    }

    /// Line `i` of the part in view is hidden by a fold.
    pub(super) fn is_shut(&self, i: usize) -> bool {
        let s = self.shut();
        let n = s.partition_point(|r| r.end <= i);
        s.get(n).is_some_and(|r| r.contains(&i))
    }

    /// Whether the character at `ch` is hidden by a fold, and the stretch of
    /// characters that answer holds for. The line ends stay, so each hidden
    /// line is still a line.
    pub(super) fn fold_run(&self, ch: usize) -> (bool, Range<usize>) {
        let p = self.parsed();
        let i = p.line_at(ch);
        let Some(l) = p.lines.get(i) else { return (false, ch..ch + 1) };
        let at = p.starts[i];
        if self.is_shut(i) && ch < at + l.len { (true, at..at + l.len) } else { (false, ch..(ch + 1).max(if ch < at + l.len { at + l.len } else { at + l.full })) }
    }

    /// `at..at + old` of the whole text became `new` units long.
    pub fn folds_moved(&self, at: usize, old: usize, new: usize) {
        if self.folds.borrow().is_empty() || old == new && old == 0 {
            return;
        }
        if fold::shift(&mut self.folds.borrow_mut(), at, old, new) {
            self.fold_lost.set(true);
        }
        self.fold_gen.set(self.fold_gen.get() + 1);
    }
}

impl TextView {
    /// A callout written `> [!NOTE]-` starts shut, when a file is first shown.
    /// Only the view is shut: the text is as it was, and is saved and exported whole.
    pub fn close_callouts(&self) {
        // On paper nothing can be opened, so all of it is printed.
        if self.ivars().paper.get() {
            return;
        }
        let p = self.ivars().parsed();
        let shut: Vec<usize> = (0..p.lines.len()).filter(|&i| p.lines[i].callout == Some(false) && fold::reach(&p, i).is_some()).map(|i| p.starts[i]).collect();
        if !shut.is_empty() {
            self.set_folds(|f| f.extend(shut));
        }
    }

    /// What a Fold menu item does.
    pub fn fold(&self, tag: isize) {
        let core = self.ivars();
        let p = core.parsed();
        let unit = core.here.borrow().unit;
        let line = p.line_at(self.sel().location);
        let said = |i: usize| self.said_line(&p, i);
        match tag {
            HERE => {
                // The closest open line that holds the cursor; one already closed stays.
                let open = |h: usize| core.folds.borrow().binary_search(&(unit + p.starts[h])).is_err();
                let mut at = fold::holder(&p, line);
                while let Some(h) = at.filter(|h| !open(*h)) {
                    at = h.checked_sub(1).and_then(|u| fold::holder(&p, u));
                }
                let Some(h) = at else {
                    self.announce("Nothing here to fold");
                    return;
                };
                self.set_folds(|f| f.push(unit + p.starts[h]));
                self.announce(&format!("Folded {}", said(h)));
            }
            OPEN_HERE => {
                // The closest closed line at or above the cursor that holds it.
                let near = {
                    let f = core.folds.borrow();
                    let (a, z) = (f.partition_point(|x| *x < unit), f.partition_point(|x| *x <= unit + p.starts[line]));
                    f[a..z].iter().rev().map(|x| p.line_at(x - unit)).find(|&h| fold::reach(&p, h).is_some_and(|r| h == line || r.contains(&line)))
                };
                let Some(h) = near else {
                    self.announce("Nothing here is folded");
                    return;
                };
                self.set_folds(|f| f.retain(|a| *a != unit + p.starts[h]));
                self.announce(&format!("Unfolded {}", said(h)));
            }
            ALL | LEVEL.. => {
                let least = if tag == ALL { 1 } else { (tag - LEVEL).clamp(1, 6) as u8 };
                let heads: Vec<usize> = match &*core.book.borrow() {
                    Some(b) => b.head_places().into_iter().filter(|h| h.1 >= least).map(|h| h.0).collect(),
                    None => (0..p.lines.len()).filter(|&i| matches!(p.lines[i].kind, Kind::Heading(n) if n >= least) && fold::reach(&p, i).is_some()).map(|i| p.starts[i]).collect(),
                };
                let n = heads.len();
                self.set_folds(|f| {
                    f.clear();
                    f.extend(heads);
                });
                self.announce(&match (tag, n) {
                    (_, 0) => "No headings to fold".to_string(),
                    (ALL, n) => format!("Folded {n} heading{}", if n == 1 { "" } else { "s" }),
                    _ => format!("Folded to level {least}"),
                });
            }
            OPEN_ALL => {
                let n = core.folds.borrow().len();
                self.set_folds(Vec::clear);
                self.announce(if n == 0 { "Nothing is folded" } else { "Unfolded all" });
            }
            _ => {}
        }
    }

    /// The words of a line, for VoiceOver.
    fn said_line(&self, p: &Parsed, i: usize) -> String {
        let (a, l) = (p.starts[i], &p.lines[i]);
        let words = self.shown(NSRange::new(a + l.prefix, l.len - l.prefix.min(l.len)));
        let words = words.trim();
        let kind = match fold::what(p, i) {
            Some(fold::What::Heading(n)) => format!("heading level {n}"),
            Some(fold::What::Item) => "list item".into(),
            Some(fold::What::Code) => "code block".into(),
            Some(fold::What::Callout) => "callout".into(),
            Some(fold::What::Details) => "details".into(),
            None => String::new(),
        };
        format!("{kind}, {words}")
    }

    /// Changes the folds and lays out again what that hides or shows.
    fn set_folds(&self, change: impl FnOnce(&mut Vec<usize>)) {
        let core = self.ivars();
        let before = core.shut();
        change(&mut core.folds.borrow_mut());
        core.folds.borrow_mut().sort_unstable();
        core.folds.borrow_mut().dedup();
        core.fold_gen.set(core.fold_gen.get() + 1);
        if self.is_long() {
            // The part is chosen again, so a closed heading is in it with what follows.
            self.refit();
        }
        let now = core.shut();
        if *before == *now && !self.is_long() {
            self.setNeedsDisplay(true);
            return;
        }
        // The cursor may not stay in what is hidden: it goes to the line that holds it.
        let p = core.parsed();
        let sel = self.sel();
        let line = p.line_at(sel.location);
        if let Some(r) = now.iter().find(|r| r.contains(&line)) {
            // The closed line may be above the part in view: then after the hidden lines.
            let to = match r.start.checked_sub(1) {
                Some(h) => Some(p.starts[h] + p.lines[h].len),
                None => p.starts.get(r.end).copied(),
            };
            if let Some(to) = to {
                let held = core.shifting.replace(true);
                self.setSelectedRange(NSRange::new(to, 0));
                core.shifting.set(held);
                core.wide.set(None);
                self.moved_cursor();
            }
        }
        if !self.is_long() {
            self.refold(&p, &before, &now);
        }
    }

    /// Makes glyphs again for the lines whose fold changed.
    fn refold(&self, p: &Parsed, before: &[Range<usize>], now: &[Range<usize>]) {
        let mut all: Vec<Range<usize>> = before.iter().chain(now.iter()).cloned().collect();
        fold::join(&mut all);
        let n = self.storage().length();
        let lm = self.layout();
        for r in all {
            // The line above holds the mark, and the line below moves.
            let a = p.starts[r.start.saturating_sub(1)];
            let z = p.starts.get(r.end + 1).copied().unwrap_or(n).min(n);
            // SAFETY: the range lies in the storage; a null range pointer is allowed.
            unsafe {
                lm.invalidateGlyphsForCharacterRange_changeInLength_actualCharacterRange(NSRange::new(a, z - a), 0, std::ptr::null_mut());
                lm.invalidateLayoutForCharacterRange_actualCharacterRange(NSRange::new(a, z - a), std::ptr::null_mut());
            }
        }
        self.ivars().row.take();
        self.redraw();
    }

    /// The selection has moved: a fold that hides either end of it opens. A
    /// selection from outside a fold to outside it leaves it closed.
    pub(super) fn open_chosen(&self) {
        let core = self.ivars();
        if core.fold_lost.take() {
            // A change let go of a fold: what it hid is drawn again.
            let n = self.storage().length();
            // SAFETY: the range lies in the storage; a null range pointer is allowed.
            unsafe {
                self.layout().invalidateGlyphsForCharacterRange_changeInLength_actualCharacterRange(NSRange::new(0, n), 0, std::ptr::null_mut());
                self.layout().invalidateLayoutForCharacterRange_actualCharacterRange(NSRange::new(0, n), std::ptr::null_mut());
            }
            core.row.take();
            self.redraw();
        }
        if core.folds.borrow().is_empty() || core.shifting.get() {
            return;
        }
        let shut = core.shut();
        if shut.is_empty() {
            return;
        }
        let p = core.parsed();
        let sel = self.sel();
        self.open_lines(&p, &shut, p.line_at(sel.location), p.line_at(sel.location + sel.length));
    }

    /// Opens what hides a place of the whole text, as going to a heading does
    /// without moving the cursor. True if something opened.
    pub fn open_unit(&self, at: usize) -> bool {
        let core = self.ivars();
        let unit = core.here.borrow().unit;
        if core.folds.borrow().is_empty() || at < unit || at - unit > self.storage().length() {
            return false;
        }
        let (p, shut) = (core.parsed(), core.shut());
        let i = p.line_at(at - unit);
        self.open_lines(&p, &shut, i, i)
    }

    /// The folds whose closed line is in the hidden stretch `r` of the part in
    /// view, or just above it, or above the part when `r` starts it.
    fn closing(&self, p: &Parsed, r: &Range<usize>) -> Vec<usize> {
        let unit = self.ivars().here.borrow().unit;
        let from = match r.start.checked_sub(1) {
            Some(h) => unit + p.starts[h],
            None => 0,
        };
        let to = p.starts.get(r.end).map_or(usize::MAX, |s| unit + s);
        self.ivars().folds.borrow().iter().copied().filter(|f| (from..to).contains(f)).collect()
    }

    fn open_lines(&self, p: &Parsed, shut: &[Range<usize>], a: usize, z: usize) -> bool {
        let mut hiding: Vec<usize> = Vec::new();
        for i in [a, z] {
            if let Some(r) = shut.iter().find(|r| r.contains(&i)) {
                hiding.extend(self.closing(p, r));
            }
        }
        if hiding.is_empty() {
            return false;
        }
        self.set_folds(|f| f.retain(|x| !hiding.contains(x)));
        self.announce("Unfolded");
        true
    }

    /// A change of `r` in the view is about to be made. If it reaches text a
    /// fold hides, the fold opens first, so nothing hidden is changed unseen.
    pub(super) fn open_for_edit(&self, r: NSRange) {
        let core = self.ivars();
        if core.folds.borrow().is_empty() {
            return;
        }
        let (p, shut) = (core.parsed(), core.shut());
        let n = self.storage().length();
        let edit = r.location..r.location + r.length;
        let mut hiding: Vec<usize> = Vec::new();
        for b in shut.iter() {
            let head = b.start.checked_sub(1).map_or(0, |h| p.starts[h]);
            let span = p.starts[b.start].saturating_sub(1)..p.starts.get(b.end).copied().unwrap_or(n);
            // A part that starts in hidden lines has no closed line to keep.
            let reaches = if b.start == 0 { edit.start < span.end && (edit.end > 0 || edit.is_empty()) } else { fold::edit_reaches(head, span, edit.clone()) };
            if reaches {
                hiding.extend(self.closing(&p, b));
            }
        }
        if !hiding.is_empty() {
            self.set_folds(|f| f.retain(|x| !hiding.contains(x)));
            self.announce("Unfolded to change it");
        }
    }

    /// Where a step of the cursor goes when it would land in hidden lines:
    /// over them, the way it was going.
    pub(super) fn step_over_folds(&self, old: usize, new: usize) -> usize {
        let core = self.ivars();
        if core.folds.borrow().is_empty() {
            return new;
        }
        let p = core.parsed();
        let i = p.line_at(new);
        let shut = core.shut();
        let Some(r) = shut.iter().find(|r| r.contains(&i)) else { return new };
        let head = r.start.saturating_sub(1);
        let end_of_head = p.starts[head] + p.lines[head].len;
        if new >= old && r.end < p.lines.len() && old <= end_of_head { p.starts[r.end] } else { end_of_head }
    }

    /// The lines whose fold mark shows: the closed ones, and the one the pointer is near.
    fn marked(&self) -> Vec<(usize, bool)> {
        let core = self.ivars();
        let p = core.parsed();
        let unit = core.here.borrow().unit;
        let mut out: Vec<(usize, bool)> = Vec::new();
        // Only what is on screen: a line off it has no mark to draw.
        let seen = self.in_view();
        let (from, to) = (seen.start.max(unit), seen.end + 1);
        let folds = core.folds.borrow();
        let (a, z) = (folds.partition_point(|x| *x < from), folds.partition_point(|x| *x <= to));
        for &f in &folds[a..z] {
            let i = p.line_at(f - unit);
            if i < p.lines.len() && p.starts[i] + unit == f && fold::reach(&p, i).is_some() && !core.is_shut(i) {
                out.push((i, true));
            }
        }
        // A `<details>` always shows its triangle, as a browser draws it.
        let (a, z) = (p.line_at(from.saturating_sub(unit)), p.line_at(to.saturating_sub(unit)));
        for i in a..=z.min(p.lines.len().saturating_sub(1)) {
            if fold::what(&p, i) == Some(fold::What::Details) && !out.iter().any(|o| o.0 == i) && !core.is_shut(i) && fold::reach(&p, i).is_some() {
                out.push((i, false));
            }
        }
        if let Some(h) = core.hover_fold.get().filter(|h| !out.iter().any(|o| o.0 == *h)) {
            out.push((h, false));
        }
        out
    }

    /// The mark beside line `i`, in the view.
    fn fold_mark(&self, p: &Parsed, i: usize) -> Option<NSRect> {
        let core = self.ivars();
        let l = p.lines.get(i)?;
        if l.rtl || core.paper.get() || core.slide.get() {
            return None;
        }
        let s = core.size.get();
        let m = (s * 0.8).round();
        let o = self.textContainerOrigin();
        let (left, _) = core.column(self.frame().size.width - 2.0 * o.x);
        let f = self.layout().frag(p.starts[i] + l.prefix.min(l.len));
        if f.size.height < 1.0 {
            return None;
        }
        let x = match l.kind {
            Kind::Code { .. } => left + core.indent(l) - s * 0.9 - core.numbers(l) - m - s * 0.5,
            Kind::Heading(_) => left + core.indent(l) - m - s * 0.5,
            _ => left + core.indent(l) - s * 1.65 - m * 0.6,
        };
        let h = core.look(l, false).height.min(f.size.height);
        Some(NSRect::new(NSPoint::new(o.x + x, o.y + f.origin.y + f.size.height - h + ((h - m) / 2.0).round()), NSSize::new(m, m)))
    }

    /// The dots after a closed line, in the view: a click there opens it too.
    fn fold_dots(&self, p: &Parsed, i: usize) -> Option<NSRect> {
        let l = p.lines.get(i)?;
        let lm = self.layout();
        let last = p.starts[i] + l.len.max(1) - 1;
        let g = lm.glyph(last)?;
        // SAFETY: a null range pointer is allowed.
        let u = unsafe { lm.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(g, std::ptr::null_mut()) };
        let s = self.ivars().size.get();
        let o = self.textContainerOrigin();
        let (w, h) = ((s * 1.6).round(), (s * 0.9).round());
        let mut x = o.x + u.origin.x + u.size.width + (s * 0.4).round();
        if let Kind::Alert(n) = l.kind
            && !self.ivars().is_active(i)
        {
            // The title of a callout is drawn, not written there: the dots follow it.
            let (left, _) = self.ivars().column(self.frame().size.width - 2.0 * o.x);
            let title: Vec<u16> = ALERTS[n as usize].encode_utf16().collect();
            x = o.x + left + self.ivars().indent(l) + self.ivars().advance(&title, true, false, s) + (s * 0.4).round();
        }
        Some(NSRect::new(NSPoint::new(x, o.y + u.origin.y + u.size.height - h - (s * 0.25).round()), NSSize::new(w, h)))
    }

    pub(super) fn draw_folds(&self) {
        let core = self.ivars();
        if core.paper.get() || !NSGraphicsContext::currentContextDrawingToScreen() {
            return;
        }
        let p = core.parsed();
        let c = colors();
        for (i, closed) in self.marked() {
            if let Some(r) = self.fold_mark(&p, i) {
                let path = NSBezierPath::bezierPath();
                let (x, y, w, h) = (r.origin.x, r.origin.y, r.size.width, r.size.height);
                // Closed points to the words; open points down.
                if closed {
                    path.moveToPoint(NSPoint::new(x + w * 0.3, y + h * 0.15));
                    path.lineToPoint(NSPoint::new(x + w * 0.8, y + h * 0.5));
                    path.lineToPoint(NSPoint::new(x + w * 0.3, y + h * 0.85));
                } else {
                    path.moveToPoint(NSPoint::new(x + w * 0.15, y + h * 0.3));
                    path.lineToPoint(NSPoint::new(x + w * 0.5, y + h * 0.8));
                    path.lineToPoint(NSPoint::new(x + w * 0.85, y + h * 0.3));
                }
                path.closePath();
                c.soft.setFill();
                path.fill();
            }
            if closed && let Some(r) = self.fold_dots(&p, i) {
                c.line.setFill();
                let radius = r.size.height / 2.0;
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius).fill();
                c.soft.setFill();
                let d = (core.size.get() * 0.14).round().max(2.0);
                for k in 0..3 {
                    let cx = r.origin.x + r.size.width * (0.28 + 0.22 * k as f64);
                    let dot = NSRect::new(NSPoint::new(cx - d / 2.0, r.origin.y + (r.size.height - d) / 2.0), NSSize::new(d, d));
                    NSBezierPath::bezierPathWithOvalInRect(dot).fill();
                }
            }
        }
    }

    /// The pointer is at `at`: the fold mark of the line it is near shows.
    pub(super) fn hover_fold(&self, at: NSPoint) {
        let core = self.ivars();
        let near = if core.reading.get() || core.paper.get() || core.slide.get() || self.storage().length() == 0 {
            None
        } else {
            let p = core.parsed();
            let i = p.line_at(self.characterIndexForInsertionAtPoint(at));
            let f = self.layout().frag(p.starts[i]);
            let o = self.textContainerOrigin();
            let inside = at.y >= o.y + f.origin.y - 2.0 && at.y <= o.y + f.origin.y + f.size.height + 2.0;
            (inside && !core.is_shut(i) && fold::reach(&p, i).is_some()).then_some(i)
        };
        if core.hover_fold.replace(near) != near {
            self.setNeedsDisplay(true);
        }
    }

    pub(super) fn hover_fold_off(&self) {
        if self.ivars().hover_fold.replace(None).is_some() {
            self.setNeedsDisplay(true);
        }
    }

    /// A click on a fold mark, or on the dots after a closed line, opens or closes it.
    pub(super) fn fold_click(&self, at: NSPoint) -> bool {
        let core = self.ivars();
        if core.reading.get() && core.folds.borrow().is_empty() {
            return false;
        }
        self.hover_fold(at);
        let p = core.parsed();
        let unit = core.here.borrow().unit;
        let grow = |r: NSRect| NSRect::new(NSPoint::new(r.origin.x - 4.0, r.origin.y - 4.0), NSSize::new(r.size.width + 8.0, r.size.height + 8.0));
        let hit = |r: Option<NSRect>| r.is_some_and(|r| NSPointInRect(at, grow(r)));
        for (i, closed) in self.marked() {
            if hit(self.fold_mark(&p, i)) || closed && hit(self.fold_dots(&p, i)) {
                let a = unit + p.starts[i];
                if closed {
                    self.set_folds(|f| f.retain(|x| *x != a));
                    self.announce(&format!("Unfolded {}", self.said_line(&p, i)));
                } else {
                    self.set_folds(|f| f.push(a));
                    self.announce(&format!("Folded {}", self.said_line(&p, i)));
                }
                return true;
            }
        }
        false
    }

    /// What a script needs to see of folds.
    #[cfg(feature = "dev")]
    pub fn folds_said(&self) -> String {
        let core = self.ivars();
        let p = core.parsed();
        let shut = core.shut();
        let marks: Vec<String> = self
            .marked()
            .into_iter()
            .map(|(i, closed)| match self.fold_mark(&p, i) {
                Some(r) => format!("{i}{}@{:.0},{:.0}", if closed { "+" } else { "-" }, r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0),
                None => format!("{i}{}@none", if closed { "+" } else { "-" }),
            })
            .collect();
        format!("folds={:?} hidden={:?} marks={marks:?} height={:.0}", core.folds.borrow(), shut, self.frame().size.height)
    }

    /// The pointer is near a line, as a script asks: its mark shows.
    #[cfg(feature = "dev")]
    pub fn near_line(&self, i: usize) -> Option<NSPoint> {
        let p = self.ivars().parsed();
        let a = *p.starts.get(i)?;
        let f = self.layout().frag(a);
        let o = self.textContainerOrigin();
        let at = NSPoint::new(o.x + f.origin.x + 4.0, o.y + f.origin.y + f.size.height / 2.0);
        self.hover_fold(at);
        self.fold_mark(&p, i).map(|r| NSPoint::new(r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0))
    }
}
