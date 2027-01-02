//! Long files. The text view holds only the part of the text around what is on
//! screen, so opening, typing and styling cost the same in any file. The whole
//! text is in a `Book`. The view stands in a sheet as tall as the whole text
//! would be, and takes on more of it as the page is scrolled.
//!
//! Places in here are UTF-16 units of the whole text, unless said otherwise.

use crate::commands::board;
use crate::editor::{TextView, plain};
use catchword::book::{Book, Done, Head, Job};
use catchword::edit::{Change, Cmd, run};
use catchword::markdown::{Heading, Kind, Marker, parse_part, parse_with};
use catchword::text::Text;
use catchword::undo::Edit;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

/// Files up to this many bytes are in the view as a whole.
pub const WHOLE: usize = 512 << 10;
/// About how much of a longer one is in the view.
const PART: usize = 64 << 10;

/// The part of the text that is in the view.
#[derive(Clone, Default, Debug)]
pub struct Here {
    pub byte: Range<usize>,
    /// Where it starts.
    pub unit: usize,
    /// What it is read after: see `Book::lead`.
    pub lead: String,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSheet"]
    pub struct Sheet;

    impl Sheet {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: NSObject may be subclassed; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWFinder"]
    #[ivars = Asked]
    pub struct Finder;

    unsafe impl NSObjectProtocol for Finder {}

    /// The find bar over the whole text. The view's own one knows only a part.
    unsafe impl NSTextFinderClient for Finder {
        #[unsafe(method(isEditable))]
        fn editable(&self) -> bool {
            self.ivars().view.load().is_some_and(|v| v.isEditable())
        }

        #[unsafe(method(isSelectable))]
        fn selectable(&self) -> bool {
            true
        }

        #[unsafe(method(allowsMultipleSelection))]
        fn several(&self) -> bool {
            false
        }

        #[unsafe(method_id(string))]
        fn string(&self) -> Retained<NSString> {
            Retained::into_super(self.ivars().text.borrow().clone())
        }

        #[unsafe(method(firstSelectedRange))]
        fn first(&self) -> NSRange {
            self.ivars().view.load().map_or(NSRange::new(0, 0), |v| to_ns(v.chosen()))
        }

        #[unsafe(method_id(selectedRanges))]
        fn selected(&self) -> Retained<NSArray<NSValue>> {
            list(self.ivars().view.load().map_or(0..0, |v| v.chosen()))
        }

        #[unsafe(method(setSelectedRanges:))]
        fn select(&self, r: &NSArray<NSValue>) {
            if let (Some(v), Some(r)) = (self.ivars().view.load(), r.firstObject()) {
                // SAFETY: the values are ranges.
                let r = unsafe { r.rangeValue() };
                v.choose(r.location, r.location + r.length);
            }
        }

        #[unsafe(method(scrollRangeToVisible:))]
        fn scroll(&self, r: NSRange) {
            if let Some(v) = self.ivars().view.load() {
                v.reach(r.location..r.location + r.length);
            }
        }

        #[unsafe(method(shouldReplaceCharactersInRanges:withStrings:))]
        fn should_replace(&self, _r: &NSArray<NSValue>, _s: &NSArray<NSString>) -> bool {
            self.ivars().view.load().is_some_and(|v| v.isEditable())
        }

        /// Replace All asks for every match in turn: they are kept and made
        /// at once when it is done, or each one would read the whole text again.
        #[unsafe(method(replaceCharactersInRange:withString:))]
        fn replace(&self, r: NSRange, s: &NSString) {
            self.ivars().waiting.borrow_mut().push((r.location..r.location + r.length, plain(s)));
        }

        #[unsafe(method(didReplaceCharacters))]
        fn replaced(&self) {
            let waiting = std::mem::take(&mut *self.ivars().waiting.borrow_mut());
            if let Some(v) = self.ivars().view.load() {
                v.write_all(waiting);
                let at = v.chosen();
                v.renew(at.start);
                v.told();
            }
        }

        #[unsafe(method_id(contentViewAtIndex:effectiveCharacterRange:))]
        fn content(&self, _i: usize, r: *mut NSRange) -> Option<Retained<NSView>> {
            let v = self.ivars().view.load();
            if let Some(v) = v.as_ref().filter(|_| !r.is_null()) {
                // SAFETY: AppKit passes a place for the answer.
                unsafe { *r = to_ns(v.held()) };
            }
            v.map(|v| Retained::into_super(Retained::into_super(Retained::into_super(v))))
        }

        #[unsafe(method_id(rectsForCharacterRange:))]
        fn rects(&self, r: NSRange) -> Option<Retained<NSArray<NSValue>>> {
            self.ivars().view.load().map(|v| {
                let all: Vec<_> = v
                    .rects(r.location..r.location + r.length)
                    .into_iter()
                    // SAFETY: a rectangle is a plain value.
                    .map(|r| unsafe { NSValue::valueWithRect(r) })
                    .collect();
                NSArray::from_retained_slice(&all)
            })
        }

        #[unsafe(method_id(visibleCharacterRanges))]
        fn visible(&self) -> Retained<NSArray<NSValue>> {
            list(self.ivars().view.load().map_or(0..0, |v| v.in_view()))
        }

        #[unsafe(method(drawCharactersInRange:forContentView:))]
        fn draw(&self, r: NSRange, _v: &NSView) {
            if let Some(v) = self.ivars().view.load() {
                v.draw_range(r.location..r.location + r.length);
            }
        }
    }
);

/// What the find bar asks about.
pub struct Asked {
    view: Weak<TextView>,
    text: RefCell<Retained<Words>>,
    /// Replacements asked for and not yet made, in the order they were.
    waiting: RefCell<Vec<(Range<usize>, String)>>,
}

/// The text a search reads, and the piece it is at, as UTF-16.
pub struct Read {
    text: Text,
    near: Mutex<(Range<usize>, Vec<u16>)>,
}

impl Read {
    /// Gives `put` the units of a stretch, in one run or more.
    fn units(&self, r: Range<usize>, mut put: impl FnMut(&[u16])) {
        let mut near = self.near.lock().unwrap_or_else(PoisonError::into_inner);
        let mut at = r.start;
        while at < r.end {
            if !near.0.contains(&at) {
                let (s, own) = self.text.piece_at(at);
                *near = (own, s.encode_utf16().collect());
                if !near.0.contains(&at) || near.1.len() != near.0.len() {
                    // Past the end. AppKit does not ask for that.
                    return;
                }
            }
            let end = r.end.min(near.0.end);
            put(&near.1[at - near.0.start..end - near.0.start]);
            at = end;
        }
    }
}

define_class!(
    // SAFETY: a subclass of NSString has to answer for its length and its
    // characters, and does. It never changes, and any thread may ask.
    #[unsafe(super(NSString))]
    #[name = "CWWords"]
    #[ivars = Read]
    pub struct Words;

    /// A long text as a string, without a copy.
    impl Words {
        #[unsafe(method(length))]
        fn length_of(&self) -> usize {
            self.ivars().text.units()
        }

        #[unsafe(method(characterAtIndex:))]
        fn character(&self, at: usize) -> u16 {
            let mut c = 0;
            self.ivars().units(at..at + 1, |u| c = u[0]);
            c
        }

        #[unsafe(method(getCharacters:range:))]
        fn characters(&self, to: *mut u16, r: NSRange) {
            let mut at = 0;
            self.ivars().units(r.location..r.location + r.length, |u| {
                // SAFETY: the buffer has room for all of the range.
                unsafe { std::ptr::copy_nonoverlapping(u.as_ptr(), to.add(at), u.len()) };
                at += u.len();
            });
        }

        #[unsafe(method(copyWithZone:))]
        fn copied(&self, _z: *mut NSZone) -> *mut NSString {
            // It does not change, so it is its own copy.
            // SAFETY: a copy belongs to the caller.
            unsafe { msg_send![self, retain] }
        }
    }
);

impl Words {
    fn new(text: Text) -> Retained<Words> {
        let w = Words::alloc().set_ivars(Read { text, near: Mutex::default() });
        // SAFETY: a plain initialiser of the superclass.
        unsafe { msg_send![super(w), init] }
    }
}

/// The replacements the find bar asked for, by where they are in the text as
/// it was before any of them, from the start on. The bar asks from the end
/// back, so that each place is still right; from the start on, each place is
/// after the ones before it were made. None if they overlap.
fn in_order(mut asked: Vec<(Range<usize>, String)>) -> Option<Vec<(Range<usize>, String)>> {
    if asked.windows(2).all(|w| w[1].0.end <= w[0].0.start) {
        asked.reverse();
        return Some(asked);
    }
    let mut moved = 0isize;
    let mut end = 0;
    for (r, s) in &mut asked {
        let start = r.start as isize - moved;
        if start < end as isize {
            return None;
        }
        let grown = units(s) as isize - r.len() as isize;
        *r = start as usize..(start as usize + r.len());
        end = r.end;
        moved += grown;
    }
    Some(asked)
}

/// How much unchanged text may lie inside one recorded edit, in UTF-16 units.
const GAP: usize = 1 << 12;

/// What undo keeps of the replacements: one edit for each run of matches that
/// lie near each other, not one for the whole stretch from the first to the
/// last, so the unchanged text between far apart matches is not copied twice.
/// Each place is where the edit is when those before it have been made.
fn steps(list: &[(Range<usize>, String)], old: &[u16], base: usize) -> Vec<Edit> {
    let mut out: Vec<Edit> = Vec::new();
    let mut grown = 0isize;
    let mut i = 0;
    while i < list.len() {
        let mut j = i;
        while j + 1 < list.len() && list[j + 1].0.start - list[j].0.end <= GAP {
            j += 1;
        }
        let (from, to) = (list[i].0.start, list[j].0.end);
        let (mut new, mut at) = (Vec::new(), from);
        for (r, s) in &list[i..=j] {
            new.extend_from_slice(&old[at - base..r.start - base]);
            new.extend(s.encode_utf16());
            at = r.end;
        }
        out.push(Edit { at: (from as isize + grown) as usize, old: old[from - base..to - base].to_vec(), new });
        let last = out.last().map_or(0, |e| e.new.len() as isize - e.old.len() as isize);
        grown += last;
        i = j + 1;
    }
    out
}

/// The part around a byte, and all of each closed heading it reaches into, so
/// that what comes after a fold is in the view with the heading above it. It
/// grows to no more than twice a part: past a larger closed section, the
/// text after it is reached by going there.
fn around_folds(b: &Book, folds: &[usize], byte: usize) -> Range<usize> {
    let mut r = b.around(byte, PART);
    if folds.is_empty() {
        return r;
    }
    let closed: Vec<Range<usize>> =
        crate::editor::folds::closed_sections(b, folds).into_iter().map(|(a, end)| b.text.byte_of(a)..if end == usize::MAX { b.text.len() } else { b.text.byte_of(end) }).collect();
    // No more than twice a part: each change copies what is in the view.
    let fits = |x: &Range<usize>| x.len() <= 2 * PART;
    loop {
        let was = r.clone();
        for c in &closed {
            if c.start < r.end && c.end > r.end {
                let wider = r.start..r.end.max(b.around(c.end, PART).end);
                if fits(&wider) {
                    r = wider;
                }
            }
            if c.start < r.start && c.end > r.start {
                let wider = r.start.min(b.around(c.start, PART).start)..r.end;
                if fits(&wider) {
                    r = wider;
                }
            }
        }
        if r == was {
            return r;
        }
    }
}

fn to_ns(r: Range<usize>) -> NSRange {
    NSRange::new(r.start, r.len())
}

fn list(r: Range<usize>) -> Retained<NSArray<NSValue>> {
    // SAFETY: a range is a plain value.
    NSArray::from_retained_slice(&[unsafe { NSValue::valueWithRange(to_ns(r)) }])
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The search for a long text, with what it asks.
pub struct Search {
    pub finder: Retained<NSTextFinder>,
    client: Retained<Finder>,
}

impl TextView {
    /// Only a part of the text is in the view.
    pub fn is_long(&self) -> bool {
        self.core().book.borrow().is_some()
    }

    /// The whole text.
    pub fn whole(&self) -> Text {
        match &*self.core().book.borrow() {
            Some(b) => b.text.clone(),
            None => Text::from(&*self.text()),
        }
    }

    pub fn units(&self) -> usize {
        self.core().book.borrow().as_ref().map_or_else(|| self.storage().length(), |b| b.text.units())
    }

    fn unit(&self) -> usize {
        self.core().here.borrow().unit
    }

    /// What of the text is in the view.
    fn held(&self) -> Range<usize> {
        let a = self.unit();
        a..a + self.storage().length()
    }

    /// Remember where a drag of the selection began, in the whole text.
    pub fn begin_drag(&self, at: NSPoint, shift: bool) {
        let click = self.unit() + self.characterIndexForInsertionAtPoint(at);
        let (a, h) = self.ends();
        let from = if shift { if click.abs_diff(a) >= click.abs_diff(h) { a } else { h } } else { click };
        self.core().drag_from.set(Some(from));
    }

    /// While a long file is dragged, keep the start in the whole text and
    /// follow the pointer, even after the view has taken on another part.
    pub fn drag_along(&self) {
        let core = self.core();
        let Some(from) = core.drag_from.get() else { return };
        if core.along.replace(true) {
            return;
        }
        // Follow the posted event, so a scripted drag uses the same point.
        let mtm = self.mtm();
        if let Some(e) = NSApplication::sharedApplication(mtm).currentEvent() {
            let t = e.r#type();
            if t == NSEventType::LeftMouseDragged || t == NSEventType::LeftMouseDown || t == NSEventType::LeftMouseUp {
                let p = self.convertPoint_fromView(e.locationInWindow(), None);
                let to = self.unit() + self.characterIndexForInsertionAtPoint(p);
                let (a, h) = self.ends();
                if a.min(h) != from.min(to) || a.max(h) != from.max(to) {
                    self.choose(from, to);
                }
            }
        }
        core.along.set(false);
    }

    /// The selection.
    pub fn chosen(&self) -> Range<usize> {
        let (a, h) = self.ends();
        a.min(h)..a.max(h)
    }

    /// Where the selection was begun, and where it is moved.
    fn ends(&self) -> (usize, usize) {
        let (s, u) = (self.selected(), self.unit());
        self.core().wide.get().unwrap_or((u + s.location, u + s.location + s.length))
    }

    /// Selects from one place to another, in the view or not.
    pub fn choose(&self, from: usize, to: usize) {
        let core = self.core();
        let r = self.held();
        let near = |at: usize| at.clamp(r.start, r.end) - r.start;
        let (a, z) = (near(from.min(to)), near(from.max(to)));
        core.wide.set(None);
        let held = core.shifting.replace(true);
        self.setSelectedRange(NSRange::new(a, z - a));
        core.shifting.set(held);
        let fits = (r.start..=r.end).contains(&from) && (r.start..=r.end).contains(&to);
        core.wide.set((!fits).then_some((from, to)));
        self.moved_cursor();
    }

    fn sheet(&self) -> Option<Retained<Sheet>> {
        // SAFETY: only asks for the view this one is in.
        unsafe { self.superview() }?.downcast().ok()
    }

    /// Shows a long text for the first time.
    pub fn begin_long(&self, text: Text) {
        let core = self.core();
        let mtm = self.mtm();
        if self.sheet().is_none()
            && let Some(scroll) = self.enclosingScrollView()
        {
            let b = scroll.contentSize();
            // SAFETY: a plain initialiser of the superclass.
            let sheet: Retained<Sheet> = unsafe { msg_send![Sheet::alloc(mtm), initWithFrame: NSRect::new(NSPoint::ZERO, b)] };
            sheet.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
            sheet.setAutoresizesSubviews(true);
            // Heights settle in `fill`, which keeps the page still.
            self.layout_quietly();
            scroll.setDocumentView(Some(&sheet));
            sheet.addSubview(self);
            self.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(b.width, 100.0)));
        }
        core.rate.set(0.3);
        *core.book.borrow_mut() = Some(Book::new(text, crate::settings::extras()));
        self.put(0);
        self.learn_rate();
        self.set_y(0.0);
        if core.search.borrow().is_none()
            && let Some(scroll) = self.enclosingScrollView()
        {
            let client: Retained<Finder> = {
                let c = Finder::alloc(mtm).set_ivars(Asked { view: Weak::from_retained(&self.retain_self()), text: RefCell::new(Words::new(Text::default())), waiting: RefCell::default() });
                // SAFETY: a plain initialiser of the superclass.
                unsafe { msg_send![super(c), init] }
            };
            let finder = NSTextFinder::new();
            // SAFETY: the client lives as long as the finder, and so does the scroll view.
            unsafe {
                finder.setClient(Some(ProtocolObject::from_ref(&*client)));
                finder.setFindBarContainer(Some(ProtocolObject::from_ref(&*scroll)));
            }
            finder.setIncrementalSearchingEnabled(true);
            *core.search.borrow_mut() = Some(Search { finder, client });
        }
        self.noted();
    }

    /// How high a unit of the text is on the page, as far as it is known.
    pub fn learn_rate(&self) {
        let n = self.storage().length();
        if !self.is_long() || n < 1000 {
            return;
        }
        let end = n.min(20_000) - 1;
        self.lay_out(0..end);
        let y = self.line_y(end) - self.line_y(0);
        if y > 1.0 {
            self.core().rate.set(y / end as f64);
        }
        self.outgrow();
    }

    /// The part around a byte, in place of what is in the view.
    fn put(&self, byte: usize) {
        let core = self.core();
        let (to, text, lead, unit) = {
            let mut b = core.book.borrow_mut();
            let b = b.as_mut().expect("only for a long text");
            let to = around_folds(b, &core.folds.borrow(), byte);
            b.read(to.clone());
            let text = b.text.string(to.clone());
            let lead = b.lead(to.clone(), &text);
            let unit = b.text.unit_of(to.start);
            (to, text, lead, unit)
        };
        let held = core.shifting.replace(true);
        let st = self.storage();
        st.replaceCharactersInRange_withString(NSRange::new(0, st.length()), &NSString::from_str(&text));
        self.adopt(Here { byte: to, unit, lead }, text);
        self.setSelectedRange(NSRange::new(0, 0));
        core.forget_styles();
        self.style_all();
        self.outgrow();
        core.shifting.set(held);
    }

    /// The characters are in place; what they mean follows.
    fn adopt(&self, here: Here, text: String) {
        let core = self.core();
        let mut p = parse_part(&text, &here.lead, crate::settings::extras());
        self.list_contents(&mut p);
        *core.text.borrow_mut() = text.into();
        *core.parsed.borrow_mut() = Rc::new(p);
        *core.here.borrow_mut() = here;
    }

    /// A table of contents lists the whole file.
    pub fn list_contents(&self, p: &mut catchword::markdown::Parsed) {
        if p.lines.iter().any(|l| l.kind == Kind::Toc)
            && let Some(b) = &*self.core().book.borrow()
        {
            p.toc = Some(b.heads().into_iter().map(|h| Heading { level: h.level, line: 0, text: h.text }).collect());
        }
    }

    /// Takes on the text of `to` and lets go of what is outside it. What is on
    /// screen stays where it is.
    fn shift(&self, to: Range<usize>) {
        let core = self.core();
        let from = core.here.borrow().byte.clone();
        let keep = from.start.max(to.start)..from.end.min(to.end);
        if from == to || keep.start >= keep.end {
            return;
        }
        let (anchor, offset) = self.top();
        let anchor = anchor + self.unit();
        let ends = self.ends();
        let scrolled = self.visibleRect().origin.y + self.frame().origin.y;
        let was = core.here.borrow().unit;
        let (text, lead, unit, a, z, front, back) = {
            let mut b = core.book.borrow_mut();
            let Some(b) = b.as_mut() else { return };
            b.read(to.clone());
            let text = b.text.string(to.clone());
            let lead = b.lead(to.clone(), &text);
            let (a, z) = (b.text.unit_of(keep.start), b.text.unit_of(keep.end));
            (text, lead, b.text.unit_of(to.start), a, z, b.text.string(to.start..keep.start), b.text.string(keep.end..to.end))
        };
        let held = core.shifting.replace(true);
        let (st, old) = (self.storage(), core.parsed.borrow().clone());
        st.beginEditing();
        st.replaceCharactersInRange_withString(NSRange::new(z - was, st.length() - (z - was)), &NSString::from_str(&back));
        st.replaceCharactersInRange_withString(NSRange::new(0, a - was), &NSString::from_str(&front));
        st.endEditing();
        self.adopt(Here { byte: to, unit, lead }, text);
        let p = core.parsed.borrow().clone();
        // The lines that were there before, and which they are now.
        let (first, new_first) = (old.line_at(a - was), p.line_at(a - unit));
        let count = p.line_at(z - unit) - new_first;
        core.shifted(first, new_first, count, p.lines.len());
        let r = self.held();
        let near = |at: usize| at.clamp(r.start, r.end) - r.start;
        let (x, y) = (near(ends.0.min(ends.1)), near(ends.0.max(ends.1)));
        self.setSelectedRange(NSRange::new(x, y - x));
        let fits = |at: usize| (r.start..=r.end).contains(&at);
        core.wide.set((!(fits(ends.0) && fits(ends.1))).then_some(ends));
        let same = |i: usize| i > new_first + 1 && i + 1 < new_first + count && old.lines[first + i - new_first] == p.lines[i];
        self.style_some(&p, |i| !same(i));
        self.moved_cursor();
        let at = anchor.clamp(r.start, r.end) - r.start;
        self.lay_out_near(at);
        self.set_y(scrolled + offset - self.line_y(at));
        core.shifting.set(held);
        self.redraw();
        self.fill();
    }

    fn lay_out_near(&self, at: usize) {
        // All before it is laid out too, so nothing above moves later.
        self.lay_out(at..(at + 8000).min(self.storage().length()));
    }

    /// Lays out the rest of the part a little at a time. Until a line is laid
    /// out its height is a guess, so what is on screen is held in its place.
    fn fill(&self) {
        let core = self.core();
        core.filled.set(0);
        if core.filling.replace(true) {
            return;
        }
        self.fill_later();
    }

    fn fill_later(&self) {
        let me = Weak::from_retained(&self.retain_self());
        crate::window::later(0.005, move || {
            if let Some(v) = me.load() {
                v.fill_some();
            }
        });
    }

    fn fill_some(&self) {
        let core = self.core();
        let n = self.storage().length();
        let from = core.filled.get().max(self.hole());
        if from >= n {
            core.filling.set(false);
            return;
        }
        if !self.busy() && !core.styling() {
            let to = (from + 6000).min(n);
            let at = self.top().0;
            let y = self.line_y(at);
            self.lay_out(from..to);
            let moved = self.line_y(at) - y;
            if moved.abs() > 0.01 {
                self.set_y(self.frame().origin.y - moved);
            }
            core.filled.set(to);
        }
        self.fill_later();
    }

    /// Where the view stands in the sheet.
    fn set_y(&self, y: f64) {
        let core = self.core();
        let held = core.shifting.replace(true);
        let f = self.frame().origin;
        if (f.y - y).abs() > 0.01 {
            self.setFrameOrigin(NSPoint::new(f.x, y.round()));
        }
        // The top of the text is at the top of the sheet, and nothing is above it.
        let y = self.frame().origin.y;
        let want = if self.unit() == 0 { 0.0 } else { self.unit() as f64 * core.rate.get() };
        if y != want
            && (self.unit() == 0 || y < want / 2.0)
            && let Some(c) = self.enclosingScrollView().map(|s| s.contentView())
        {
            let at = c.bounds().origin;
            self.setFrameOrigin(NSPoint::new(f.x, want.round()));
            self.outgrow();
            c.setBoundsOrigin(NSPoint::new(at.x, (at.y + want.round() - y).max(0.0)));
        }
        core.shifting.set(held);
        self.outgrow();
    }

    /// Makes the sheet as tall as the whole text, as well as it is known.
    pub fn outgrow(&self) {
        let Some(sheet) = self.sheet() else { return };
        let left = self.units().saturating_sub(self.held().end);
        let f = self.frame();
        let h = (f.origin.y + f.size.height + left as f64 * self.core().rate.get()).ceil();
        let s = sheet.frame().size;
        if (s.height - h).abs() > 0.5 {
            sheet.setFrameSize(NSSize::new(s.width, h));
            if let Some(scroll) = self.enclosingScrollView() {
                scroll.reflectScrolledClipView(&scroll.contentView());
            }
        }
    }

    /// The page was scrolled: the text near what is in view has to be there.
    pub fn follow_page(&self) {
        let core = self.core();
        // A selection drag holds the mouse, but the page still has to follow
        // so more of a long file can come into the view.
        if !self.is_long() || core.shifting.get() || self.page_busy() || core.styling() {
            return;
        }
        let Some(scroll) = self.enclosingScrollView() else { return };
        let (see, f) = (scroll.contentView().bounds(), self.frame());
        let (top, foot) = (see.origin.y, see.origin.y + see.size.height);
        let (len, here) = (core.book.borrow().as_ref().map_or(0, |b| b.text.len()), core.here.borrow().byte.clone());
        let near = (1.5 * see.size.height).max(1200.0);
        let above = here.start > 0 && top - f.origin.y < near;
        let below = here.end < len && f.origin.y + f.size.height - foot < near;
        if !above && !below {
            return;
        }
        if foot < f.origin.y || top > f.origin.y + f.size.height {
            // The knob was dragged. As far through the text as through the page.
            let all = self.sheet().map_or(1.0, |s| s.frame().size.height) - see.size.height;
            let unit = ((top / all.max(1.0)).clamp(0.0, 1.0) * self.units() as f64) as usize;
            self.jump(unit, 0.0, Some(top));
            return;
        }
        let at = self.unit() + self.top().0;
        let to = {
            let b = core.book.borrow();
            let Some(b) = b.as_ref() else { return };
            around_folds(b, &core.folds.borrow(), b.text.byte_of(at))
        };
        self.shift(to);
    }

    /// Another part, with a line of it `offset` under the top edge. `keep` is
    /// where the page is scrolled to, if that must not change.
    fn jump(&self, unit: usize, offset: f64, keep: Option<f64>) {
        let ends = self.ends();
        let core = self.core();
        let byte = core.book.borrow().as_ref().map_or(0, |b| b.text.byte_of(unit));
        let moving = core.shifting.replace(true);
        self.put(byte);
        self.choose(ends.0, ends.1);
        let Some(scroll) = self.enclosingScrollView() else {
            core.shifting.set(moving);
            return;
        };
        let at = unit.saturating_sub(self.unit()).min(self.storage().length());
        self.lay_out_near(at);
        let y = self.line_y(at) - offset;
        let see = scroll.contentView().bounds();
        let to = keep.unwrap_or((self.unit() as f64 * core.rate.get()).round() + y).max(0.0);
        if keep.is_none() {
            self.set_y(to - y);
        }
        let held = core.shifting.replace(true);
        // A sheet too short for that place would keep the page from going there.
        if let Some(s) = self.sheet()
            && s.frame().size.height < to + see.size.height
        {
            s.setFrameSize(NSSize::new(s.frame().size.width, to + see.size.height));
        }
        scroll.contentView().setBoundsOrigin(NSPoint::new(see.origin.x, to));
        core.shifting.set(held);
        self.set_y(to - y);
        self.fill();
        scroll.reflectScrolledClipView(&scroll.contentView());
        core.shifting.set(moving);
        self.redraw();
    }

    /// The folds changed: the part in view is chosen again around what is at
    /// the top, with what is on screen where it was.
    pub fn refit(&self) {
        let (at, offset) = self.top();
        self.jump(self.unit() + at, offset, None);
    }

    /// Goes to a line, which ends up `offset` under the top edge.
    pub fn go_unit(&self, unit: usize, offset: f64) {
        let r = self.held();
        let margin = 8000;
        let inside = (r.start == 0 || unit >= r.start + margin) && (r.end == self.units() || unit + margin <= r.end);
        if inside && r.contains(&unit) {
            self.show_at(unit - r.start, offset);
            self.follow_page();
        } else {
            self.jump(unit, offset, None);
        }
    }

    /// Brings a stretch into the view, scrolling only if it has to.
    pub fn reach(&self, r: Range<usize>) {
        let h = self.held();
        if !(h.start..=h.end).contains(&r.start) || r.end > h.end && r.len() < 16_000 {
            self.jump(r.start, self.visibleRect().size.height * 0.3, None);
        }
        let h = self.held();
        self.scrollRangeToVisible(NSRange::new(r.start.clamp(h.start, h.end) - h.start, r.len().min(h.end.saturating_sub(r.start))));
        self.follow_page();
    }

    /// Changes the text and the list of steps, but not the view.
    fn write(&self, r: Range<usize>, new: &str) {
        let core = self.core();
        {
            let mut b = core.book.borrow_mut();
            let Some(b) = b.as_mut() else { return };
            // Whole characters only, or undo could not put them back.
            let whole = |at: usize, up: bool| {
                let own = b.text.unit_of(b.text.byte_of(at));
                if own < at && up { own + 2 } else { own }
            };
            let r = whole(r.start, false)..whole(r.end, true);
            let e = Edit { at: r.start, old: b.text.slice(r.clone()), new: new.encode_utf16().collect() };
            let bytes = b.text.byte_of(r.start)..b.text.byte_of(r.end);
            b.change(bytes, new.as_bytes());
            core.folds_moved(r.start, r.len(), units(new));
            core.note_step(e, r);
        }
        self.noted();
    }

    /// Makes the replacements the find bar asked for, as one change and one
    /// step to undo. The text is read and written once, however many there are.
    fn write_all(&self, asked: Vec<(Range<usize>, String)>) {
        let Some(first) = asked.first().map(|(r, _)| r.clone()) else { return };
        match in_order(asked.clone()) {
            Some(list) => self.write_list(&list, first),
            // Each as it was asked for, as before.
            None => asked.iter().for_each(|(r, s)| self.write(r.clone(), s)),
        }
    }

    fn write_list(&self, list: &[(Range<usize>, String)], sel: Range<usize>) {
        let (Some(a), Some(z)) = (list.first().map(|e| e.0.start), list.last().map(|e| e.0.end)) else { return };
        let core = self.core();
        let made = core.book.borrow_mut().as_mut().map(|b| {
            let old = b.text.slice(a..z);
            let mut new = Vec::with_capacity(old.len());
            let mut at = a;
            for (r, s) in list {
                new.extend_from_slice(&old[at - a..r.start - a]);
                new.extend(s.encode_utf16());
                at = r.end;
            }
            new.extend_from_slice(&old[at - a..]);
            // A match that splits a character could not be put back whole.
            let (Ok(text), true) = (String::from_utf16(&new), String::from_utf16(&old).is_ok()) else { return false };
            let bytes = b.text.byte_of(a)..b.text.byte_of(z);
            b.change(bytes, text.as_bytes());
            for (r, s) in list.iter().rev() {
                core.folds_moved(r.start, r.len(), units(s));
            }
            core.new_step();
            for e in steps(list, &old, a) {
                core.note_step(e, sel.clone());
            }
            core.name_step(if list.len() > 1 { "Replace All" } else { "Replace" });
            true
        });
        match made {
            Some(true) => self.noted(),
            // One at a time, from the end back, each made whole as before.
            Some(false) => list.iter().rev().for_each(|(r, s)| self.write(r.clone(), s)),
            None => {}
        }
    }

    /// The find bar must ask for the text again.
    pub fn noted(&self) {
        let core = self.core();
        if let (Some(s), Some(b)) = (&*core.search.borrow(), &*core.book.borrow()) {
            // It stops reading the old text before it is told of the new one.
            s.finder.noteClientStringWillChange();
            *s.client.ivars().text.borrow_mut() = Words::new(b.text.clone());
        }
    }

    /// The text changed behind the view: shows it as it is now.
    fn renew(&self, unit: usize) {
        self.core().wide.set(None);
        let unit = unit.min(self.units());
        self.jump(unit, self.visibleRect().size.height * 0.3, None);
        self.choose(unit, unit);
    }

    /// A change anywhere in the text, with the cursor after it. It can be undone.
    pub fn change(&self, r: Range<usize>, new: &str, name: Option<&str>) -> bool {
        if !self.isEditable() {
            return false;
        }
        let h = self.held();
        if r.start >= h.start && r.end <= h.end && new.len() < WHOLE {
            return self.edit_here(NSRange::new(r.start - h.start, r.len()), new, name);
        }
        self.write(r.clone(), new);
        if let Some(n) = name {
            self.core().name_step(n);
        }
        self.renew(r.start + units(new));
        self.told();
        true
    }

    /// Undo or redo where it is not all in the view. False if it is.
    pub fn step_far(&self, edits: &[(Range<usize>, Vec<u16>)], sel: &Range<usize>) -> bool {
        let h = self.held();
        let mut end = h.end;
        let near = edits.iter().all(|(r, new)| {
            let ok = r.start >= h.start && r.end <= end && new.len() < WHOLE;
            end = (end + new.len()).saturating_sub(r.len());
            ok
        });
        if near && sel.start >= h.start && sel.end <= end {
            return false;
        }
        if let Some(b) = &mut *self.core().book.borrow_mut() {
            for (r, new) in edits {
                let bytes = b.text.byte_of(r.start)..b.text.byte_of(r.end);
                b.change(bytes, String::from_utf16_lossy(new).as_bytes());
                self.core().folds_moved(r.start, r.len(), new.len());
            }
        }
        self.noted();
        self.renew(sel.start);
        self.choose(sel.start, sel.end);
        self.told();
        true
    }

    /// Takes in a new version of a long file: see `take`.
    pub fn take_long(&self, new: &Text) {
        let core = self.core();
        let old = self.whole();
        let most = old.len().min(new.len());
        // Whole characters at both ends.
        let mut a = old.same_start(new);
        while a > 0 && (a < old.len() && old.near(a)[0] & 0xC0 == 0x80 || a < new.len() && new.near(a)[0] & 0xC0 == 0x80) {
            a -= 1;
        }
        let mut z = old.same_end(new).min(most - a);
        while z > 0 && old.near(old.len() - z)[0] & 0xC0 == 0x80 {
            z -= 1;
        }
        let (x, y) = (old.string(a..old.len() - z), new.string(a..new.len() - z));
        if x.is_empty() && y.is_empty() {
            return;
        }
        let from = old.unit_of(a);
        let edits: Vec<(Range<usize>, String)> =
            if x.len().max(y.len()) < 4 << 20 { catchword::merge::edits(&x, &y).into_iter().map(|(r, s)| (r.start + from..r.end + from, s)).collect() } else { vec![(from..from + units(&x), y)] };
        let (top, offset) = self.top();
        let (mut top, mut ends) = (top + self.unit(), self.ends());
        let mut moves = Vec::new();
        if let Some(b) = &mut *core.book.borrow_mut() {
            for (r, s) in &edits {
                let n = units(s);
                let shift = |at: usize| if at >= r.end { at - r.len() + n } else { at.min(r.start + n) };
                (top, ends) = (shift(top), (shift(ends.0), shift(ends.1)));
                let bytes = b.text.byte_of(r.start)..b.text.byte_of(r.end);
                b.change(bytes, s.as_bytes());
                core.folds_moved(r.start, r.len(), n);
                moves.push((r.clone(), n));
            }
        }
        core.moved_steps(&moves);
        self.noted();
        core.wide.set(None);
        self.jump(top, offset, None);
        self.choose(ends.0, ends.1);
    }

    /// Before a key or a command works on the selection: what is selected must
    /// be in the view. A longer one is removed, if `cut`. True if that was done.
    pub fn gather(&self, cut: bool) -> bool {
        if !self.is_long() || self.core().wide.get().is_none() {
            return false;
        }
        let r = self.chosen();
        if r.is_empty() || !cut {
            self.reach(r.start..r.start);
            self.choose(r.start, if r.len() < 16_000 { r.end } else { r.start });
            if self.core().wide.get().is_some() {
                // Still more than the view holds: where it begins, and not the
                // part of it that is in the view.
                self.choose(r.start, r.start);
            }
            return false;
        }
        self.change(r, "", None)
    }

    /// Brings all of the selection into the view, the text unchanged. False if
    /// it does not fit there, and then the selection is as it was.
    pub fn gather_whole(&self) -> bool {
        if !self.is_long() || self.core().wide.get().is_none() {
            return true;
        }
        let (a, h) = self.ends();
        self.reach(a.min(h)..a.max(h));
        self.choose(a, h);
        self.core().wide.get().is_none()
    }

    /// Keys that move or work in the whole text. True when done.
    pub fn do_long(&self, s: Sel, pass: impl Fn(Sel)) -> bool {
        if !self.is_long() {
            return false;
        }
        let name = s.name().to_string_lossy().into_owned();
        let more = name.strip_suffix("AndModifySelection:");
        let (a, h) = self.ends();
        let (lo, hi) = (a.min(h), a.max(h));
        let end = self.units();
        let to = match more.unwrap_or(name.trim_end_matches(':')) {
            "moveToBeginningOfDocument" => Some((0, hi)),
            "moveToEndOfDocument" => Some((end, lo)),
            "scrollToBeginningOfDocument" => {
                self.go_unit(0, 1e6);
                return true;
            }
            "scrollToEndOfDocument" => {
                self.go_unit(end, 0.0);
                return true;
            }
            _ => None,
        };
        let wide = self.core().wide.get();
        if let Some((to, other)) = to {
            let from = if more.is_none() { to } else { wide.map_or(other, |w| w.0) };
            self.reach(to..to);
            self.choose(from, to);
            return true;
        }
        if wide.is_none() {
            return false;
        }
        if let Some(m) = more {
            // The end that moves goes alone, as a cursor.
            self.reach(h..h);
            self.choose(h, h);
            pass(Sel::register(&std::ffi::CString::new(format!("{m}:")).unwrap_or_default()));
            let to = self.ends().1;
            self.choose(a, to);
            return true;
        }
        if name.starts_with("delete") {
            self.gather(true);
            return lo < hi;
        }
        if name.starts_with("insert") {
            self.gather(true);
            return false;
        }
        if name.starts_with("move") || name.starts_with("page") {
            let back = ["Left", "Up", "Backward", "Beginning"].iter().any(|w| name.contains(w));
            let at = if back { lo } else { hi };
            self.reach(at..at);
            self.choose(at, at);
            return lo < hi && ["Left", "Right", "Forward", "Backward"].iter().any(|w| name.contains(w));
        }
        if !name.starts_with("scroll") && !name.starts_with("cancel") && name != "noop:" {
            // Whatever else works at the cursor.
            self.gather(false);
        }
        false
    }

    /// A click with Shift held, far from where the selection was begun.
    pub fn click_far(&self, at: NSPoint) -> bool {
        let Some((from, _)) = self.core().wide.get() else { return false };
        let to = self.unit() + self.characterIndexForInsertionAtPoint(at);
        self.choose(from, to);
        true
    }

    /// Runs a command on the whole blocks it touches. `None` if they are all in
    /// the view, where it runs as in any file.
    pub fn command_far(&self, cmd: Cmd, name: &str) -> Option<bool> {
        let core = self.core();
        let r = self.chosen();
        let (bytes, base, text) = {
            let b = core.book.borrow();
            let b = b.as_ref()?;
            let t = &b.text;
            let own = b.whole_blocks(t.byte_of(r.start)..t.byte_of(r.end));
            let all = b.whole_blocks(own.start.saturating_sub(1)..(own.end + 1).min(t.len()));
            let here = core.here.borrow().byte.clone();
            if cmd != Cmd::Footnote && core.wide.get().is_none() && all.start >= here.start && all.end <= here.end {
                return None;
            }
            (all.clone(), t.unit_of(all.start), t.string(all))
        };
        if cmd == Cmd::Footnote {
            return Some(self.footnote(r.end, name));
        }
        let p = parse_with(&text, crate::settings::extras());
        debug_assert_eq!(bytes.len(), text.len());
        let Some(Change { range, new, select }) = run(&text, &p, r.start - base..r.end - base, cmd) else {
            NSBeep();
            return Some(false);
        };
        let done = self.change(range.start + base..range.end + base, &new, Some(name));
        if done {
            self.reach(select.start + base..select.start + base);
            self.choose(select.start + base, select.end + base);
        }
        Some(done)
    }

    /// The mark goes here, its words to the end of the file.
    fn footnote(&self, at: usize, name: &str) -> bool {
        let text = self.whole();
        let all = text.whole();
        let mut n = 1;
        while all.contains(&format!("[^{n}]")) {
            n += 1;
        }
        let nl = self.line_ending();
        let body = all.trim_end_matches(['\n', '\r']);
        let near = {
            let b = self.core().book.borrow();
            b.as_ref().is_some_and(|b| {
                let part = b.part_at(body.len()).1;
                let p = parse_with(&all[part..body.len().max(part)], b.extras());
                p.lines.iter().rev().find(|l| l.kind != Kind::Blank).is_some_and(|l| matches!(l.marker, Some(Marker::Note(_))))
            })
        };
        let gap = if near { nl.to_owned() } else { format!("{nl}{nl}") };
        let end = text.unit_of(body.len()).max(at);
        let foot = format!("{gap}[^{n}]: {nl}");
        let mark = format!("[^{n}]");
        self.write(end..text.units(), &foot);
        self.write(at..at, &mark);
        self.core().name_step(name);
        self.renew(end + units(&mark) + units(&foot) - units(nl));
        self.told();
        true
    }

    /// Copies a selection that is not all in the view, as it is written.
    pub fn copy_far(&self) -> bool {
        if self.core().wide.get().is_none() {
            return false;
        }
        let r = self.chosen();
        let text = self.whole();
        if !r.is_empty() {
            let b = board();
            b.clearContents();
            let s = NSString::from_str(&text.string(text.byte_of(r.start)..text.byte_of(r.end)));
            // SAFETY: the type name is a constant exported by AppKit.
            b.setString_forType(&s, unsafe { NSPasteboardTypeString });
        }
        true
    }

    // What the window and the sidebar ask about headings. In a file that is
    // all in the view, these are the ones in it.

    pub fn heads(&self) -> Vec<Head> {
        if let Some(b) = &*self.core().book.borrow() {
            return b.heads();
        }
        let p = self.parsed();
        p.headings.iter().map(|h| Head { at: p.starts[h.line], level: h.level, text: h.text.clone() }).collect()
    }

    pub fn head(&self, n: usize) -> Option<Head> {
        if let Some(b) = &*self.core().book.borrow() {
            return b.head(n);
        }
        let p = self.parsed();
        p.headings.get(n).map(|h| Head { at: p.starts[h.line], level: h.level, text: h.text.clone() })
    }

    /// The names links use for headings.
    pub fn slugs(&self) -> Vec<String> {
        let all: Vec<_> = self.heads().into_iter().map(|h| Heading { level: h.level, line: 0, text: h.text }).collect();
        catchword::html::slugs(&all)
    }

    /// Where a footnote's words are, in a long file.
    pub fn far_note(&self, name: &str) -> Option<usize> {
        self.core().book.borrow().as_ref()?.note(name)
    }

    pub fn head_count(&self) -> usize {
        self.core().book.borrow().as_ref().map_or_else(|| self.parsed().headings.len(), Book::head_count)
    }

    /// Turns headings of the part in view into those of the file.
    pub fn around_all(&self, near: (Option<usize>, Option<usize>)) -> (Option<usize>, Option<usize>) {
        let core = self.core();
        let mut b = core.book.borrow_mut();
        let Some(b) = b.as_mut() else { return near };
        let here = core.here.borrow().clone();
        b.read(here.byte);
        let first = b.heads_before(here.unit);
        let next = first + core.parsed.borrow().headings.len();
        let above = near.0.map(|i| i + first).or(first.checked_sub(1));
        (above, near.1.map(|i| i + first).or((next < b.head_count()).then_some(next)))
    }

    /// The next thing to read ahead, away from the window.
    pub fn job(&self) -> Option<Job> {
        self.core().book.borrow().as_ref()?.job()
    }

    pub fn job_done(&self, d: Done) {
        if let Some(b) = &mut *self.core().book.borrow_mut() {
            b.done(d);
        }
    }

    /// Links and footnotes of other parts are known now.
    pub fn read_again(&self) {
        let core = self.core();
        if self.composing() || core.styling() {
            return;
        }
        let here = core.here.borrow().clone();
        let text = self.text();
        let Some(lead) = core.book.borrow().as_ref().map(|b| b.lead(here.byte.clone(), &text)) else { return };
        if lead == here.lead && !self.parsed().lines.iter().any(|l| l.kind == Kind::Toc) {
            return;
        }
        let old = self.parsed();
        self.adopt(Here { lead, ..here }, text.to_string());
        core.restyle_from(old);
        self.refresh();
    }
}

#[cfg(feature = "dev")]
impl TextView {
    /// What is in the view is what the whole text has in its place.
    pub fn agrees(&self) -> bool {
        let b = self.core().book.borrow();
        let Some(b) = b.as_ref() else { return true };
        let h = self.core().here.borrow().clone();
        let own = plain(&self.storage().string());
        b.text.string(h.byte.clone()) == own && b.text.unit_of(h.byte.start) == h.unit && *own == *self.text()
    }
}

/// So that the finder can be asked about a menu item.
pub fn action(s: Option<&AnyObject>) -> Option<NSTextFinderAction> {
    // SAFETY: what sends this action has a tag.
    let tag: isize = unsafe { msg_send![s?, tag] };
    Some(NSTextFinderAction(tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(list: &[(Range<usize>, &str)], text: &str) -> (String, Vec<Edit>) {
        let list: Vec<_> = list.iter().map(|(r, s)| (r.clone(), s.to_string())).collect();
        let old: Vec<u16> = text.encode_utf16().collect();
        let (a, z) = (list[0].0.start, list.last().unwrap().0.end);
        let edits = steps(&list, &old[a..z], a);
        // Make them in order, each where it is after those before it.
        let mut t = old.clone();
        for e in &edits {
            t.splice(e.at..e.at + e.old.len(), e.new.iter().copied());
        }
        (String::from_utf16(&t).unwrap(), edits)
    }

    #[test]
    fn far_matches_are_kept_apart() {
        let far = "-".repeat(GAP * 3);
        let text = format!("aa{far}aa{far}aa");
        let (a, b, c) = (0..2, GAP * 3 + 2..GAP * 3 + 4, 2 * (GAP * 3 + 2)..2 * (GAP * 3 + 2) + 2);
        let (out, edits) = run(&[(a, "xxx"), (b, ""), (c, "y")], &text);
        assert_eq!(out, format!("xxx{far}{far}y"));
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().all(|e| e.old.len() <= 2 && e.new.len() <= 3));
    }

    #[test]
    fn near_matches_make_one_edit() {
        let (out, edits) = run(&[(0..1, "bb"), (2..3, "c")], "a-a-a");
        assert_eq!(out, "bb-c-a");
        assert_eq!(edits.len(), 1);
    }
}
