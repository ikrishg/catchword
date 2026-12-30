//! Search in Folder: words, then matching files and lines.
//! Case, whole words and a regular expression are switches.

use crate::app;
use crate::theme::{TEXT, colors, font};
use catchword::find;
use catchword::pattern::{self, How};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const ROW: f64 = 26.0;
const WIDE: f64 = 560.0;
const SWITCH: f64 = 24.0;
const TALL: f64 = 56.0 + SWITCH + ROW * 12.0;

/// A row of the results: a file, then each matching line under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    /// The line in the file, or none for the file's own row.
    pub line: Option<usize>,
    pub text: String,
}

/// What the panel says in place of the list.
pub fn note(has_folder: bool, words: &str, found: usize, done: bool, error: Option<&str>) -> Option<String> {
    if !has_folder {
        Some("No folder is open. Choose one with File > Open Folder.".into())
    } else if let Some(e) = error.filter(|e| !e.is_empty()) {
        Some(e.lines().next().unwrap_or(e).to_owned())
    } else if done && !words.trim().is_empty() && found == 0 {
        Some("No results".into())
    } else {
        None
    }
}

/// Files and their matching lines, as rows of the list.
pub fn hits(found: &[(PathBuf, Vec<(usize, String)>)]) -> Vec<Hit> {
    let mut out = Vec::new();
    for (p, lines) in found {
        out.push(Hit { path: p.clone(), line: None, text: name_of(p) });
        for (n, s) in lines {
            out.push(Hit { path: p.clone(), line: Some(*n), text: s.clone() });
        }
    }
    out
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

define_class!(
    // SAFETY: NSTableRowView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSearchRow"]
    struct Row;

    /// The row in front has the page's own selection colour.
    impl Row {
        #[unsafe(method(drawBackgroundInRect:))]
        fn ground(&self, _r: NSRect) {
            if !self.isSelected() {
                return;
            }
            let b = self.visibleRect();
            let r = NSRect::new(NSPoint::new(b.origin.x + 8.0, 1.0), NSSize::new((b.size.width - 16.0).max(0.0), self.bounds().size.height - 2.0));
            colors().select.setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 4.0, 4.0).fill();
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn selection(&self, _r: NSRect) {}

        #[unsafe(method(setSelected:))]
        fn set_selected(&self, on: bool) {
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), setSelected: on] };
            self.setNeedsDisplay(true);
        }
    }
);

pub struct Ivars {
    field: Retained<NSTextField>,
    list: Retained<NSTableView>,
    none: Retained<NSTextField>,
    case: Retained<NSButton>,
    words: Retained<NSButton>,
    regex: Retained<NSButton>,
    found: RefCell<Vec<(PathBuf, Vec<(usize, String)>)>>,
    shown: RefCell<Vec<Hit>>,
    /// A search that has been overtaken stops when this moves on.
    turn: Arc<AtomicUsize>,
    done: Cell<bool>,
    how: Cell<How>,
    error: RefCell<String>,
}

define_class!(
    // SAFETY: NSPanel may be subclassed; no Drop is implemented.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSearch"]
    #[ivars = Ivars]
    struct Search;

    unsafe impl NSObjectProtocol for Search {}
    unsafe impl NSTextFieldDelegate for Search {}
    unsafe impl NSTableViewDelegate for Search {}

    unsafe impl NSControlTextEditingDelegate for Search {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, _n: &NSNotification) {
            self.look();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _c: &NSControl, _t: &NSTextView, s: Sel) -> bool {
            self.press(s)
        }
    }

    unsafe impl NSTableViewDataSource for Search {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn count(&self, _t: &NSTableView) -> isize {
            self.ivars().shown.borrow().len() as isize
        }
    }

    impl Search {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(&self, _t: &NSTableView, _c: Option<&NSTableColumn>, row: isize) -> Option<Retained<NSView>> {
            let hit = self.ivars().shown.borrow().get(row as usize).cloned();
            let hit = hit.unwrap_or(Hit { path: PathBuf::new(), line: None, text: String::new() });
            let mtm = self.mtm();
            let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, ROW)));
            let c = colors();
            let file = hit.line.is_none();
            let t = NSTextField::labelWithString(&NSString::from_str(&hit.text), mtm);
            let face = if file { font(13.0, crate::theme::Face { bold: true, ..TEXT }) } else { font(12.5, TEXT) };
            t.setFont(Some(&face));
            t.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            t.setTextColor(Some(if file { &c.ink } else { &c.soft }));
            let x = if file { 8.0 } else { 22.0 };
            t.setFrame(NSRect::new(NSPoint::new(x, 4.0), NSSize::new(WIDE - x - 16.0, 18.0)));
            holder.addSubview(&t);
            Some(holder)
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row_view(&self, _t: &NSTableView, _row: isize) -> Option<Retained<NSTableRowView>> {
            // SAFETY: a plain initialiser of the superclass.
            let r: Retained<Row> = unsafe { msg_send![Row::alloc(self.mtm()), init] };
            Some(Retained::into_super(r))
        }

        #[unsafe(method(pick:))]
        fn pick(&self, _s: Option<&AnyObject>) {
            self.take(self.ivars().list.clickedRow());
        }

        #[unsafe(method(huntCase:))]
        fn case_on(&self, _s: Option<&AnyObject>) {
            self.take_how();
        }

        #[unsafe(method(huntWords:))]
        fn words_on(&self, _s: Option<&AnyObject>) {
            self.take_how();
        }

        #[unsafe(method(huntRegex:))]
        fn regex_on(&self, _s: Option<&AnyObject>) {
            self.take_how();
        }

        #[unsafe(method(canBecomeKeyWindow))]
        fn can_be_key(&self) -> bool {
            true
        }

        // Escape is taken here, before the field, the list or an input method
        // see it, so it closes the panel whatever is in front.
        #[unsafe(method(sendEvent:))]
        fn send(&self, e: &NSEvent) {
            if e.r#type() == NSEventType::KeyDown && closes(e.keyCode(), e.modifierFlags()) && !self.composing() {
                self.orderOut(None);
                return;
            }
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), sendEvent: e] };
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _s: Option<&AnyObject>) {
            self.orderOut(None);
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign(&self) {
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), resignKeyWindow] };
            self.orderOut(None);
        }
    }
);

thread_local! {
    static PANEL: RefCell<Option<Retained<Search>>> = const { RefCell::new(None) };
}

impl Search {
    fn make(mtm: MainThreadMarker) -> Retained<Search> {
        let q = Search::alloc(mtm).set_ivars(Ivars {
            field: NSTextField::new(mtm),
            list: NSTableView::new(mtm),
            none: NSTextField::labelWithString(ns_string!(""), mtm),
            case: NSButton::new(mtm),
            words: NSButton::new(mtm),
            regex: NSButton::new(mtm),
            found: RefCell::default(),
            shown: RefCell::default(),
            turn: Arc::default(),
            done: Cell::new(true),
            how: Cell::new(How::default()),
            error: RefCell::new(String::new()),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, TALL));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: the designated initialiser; the panel is kept, not released on close.
        let q: Retained<Search> = unsafe { msg_send![super(q), initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false] };
        // SAFETY: as above.
        unsafe { q.setReleasedWhenClosed(false) };
        q.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        q.setTitlebarAppearsTransparent(true);
        q.setMovableByWindowBackground(true);
        q.wear();
        for b in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(b) = q.standardWindowButton(b) {
                b.setHidden(true);
            }
        }
        let i = q.ivars();
        let f = &i.field;
        f.setBordered(false);
        f.setDrawsBackground(false);
        f.setFocusRingType(NSFocusRingType::None);
        f.setFont(Some(&font(20.0, TEXT)));
        f.setPlaceholderString(Some(ns_string!("Search in Folder")));
        f.setFrame(NSRect::new(NSPoint::new(20.0, frame.size.height - 44.0), NSSize::new(WIDE - 40.0, 28.0)));
        let y = frame.size.height - 44.0 - SWITCH;
        for (b, title, name, action, x, w) in [
            (&i.case, "Case", ns_string!("Match Case"), sel!(huntCase:), 20.0, 70.0),
            (&i.words, "Whole Words", ns_string!("Whole Words"), sel!(huntWords:), 96.0, 120.0),
            (&i.regex, "Regex", ns_string!("Regular Expression"), sel!(huntRegex:), 222.0, 80.0),
        ] {
            b.setButtonType(NSButtonType::Switch);
            b.setTitle(&NSString::from_str(title));
            b.setFont(Some(&font(12.0, TEXT)));
            b.setAccessibilityLabel(Some(name));
            b.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, 20.0)));
            // SAFETY: the panel implements the actions and lives as long as the buttons.
            unsafe {
                b.setTarget(Some(&q));
                b.setAction(Some(action));
            }
        }
        let l = &i.list;
        let col = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("name"));
        col.setWidth(WIDE - 34.0);
        l.addTableColumn(&col);
        l.setHeaderView(None);
        l.setRowHeight(ROW);
        l.setStyle(NSTableViewStyle::Plain);
        l.setSelectionHighlightStyle(NSTableViewSelectionHighlightStyle::None);
        l.setBackgroundColor(&NSColor::clearColor());
        // SAFETY: the panel implements what these ask of it and holds them.
        unsafe {
            f.setDelegate(Some(ProtocolObject::from_ref(&*q)));
            l.setDataSource(Some(ProtocolObject::from_ref(&*q)));
            l.setDelegate(Some(ProtocolObject::from_ref(&*q)));
            l.setTarget(Some(&q));
            l.setAction(Some(sel!(pick:)));
        }
        let s = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, ROW * 12.0)));
        s.setHasVerticalScroller(true);
        s.setAutohidesScrollers(true);
        s.setDrawsBackground(false);
        s.setDocumentView(Some(l));
        let none = &i.none;
        none.setFont(Some(&font(15.0, TEXT)));
        none.setTextColor(Some(&colors().soft));
        none.setAlignment(NSTextAlignment::Center);
        none.setFrame(NSRect::new(NSPoint::new(20.0, ROW * 12.0 - 60.0), NSSize::new(WIDE - 40.0, 44.0)));
        none.setHidden(true);
        none.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        none.setMaximumNumberOfLines(2);
        if let Some(v) = q.contentView() {
            v.addSubview(f);
            v.addSubview(&i.case);
            v.addSubview(&i.words);
            v.addSubview(&i.regex);
            v.addSubview(&s);
            v.addSubview(none);
        }
        q
    }

    fn wear(&self) {
        let c = colors();
        self.setBackgroundColor(Some(&c.paper));
        self.setAppearance(NSApplication::sharedApplication(self.mtm()).appearance().as_deref());
        let f = &self.ivars().field;
        f.setFont(Some(&font(20.0, TEXT)));
        f.setTextColor(Some(&c.ink));
        self.ivars().none.setFont(Some(&font(15.0, TEXT)));
        self.ivars().none.setTextColor(Some(&c.soft));
        for b in [&self.ivars().case, &self.ivars().words, &self.ivars().regex] {
            b.setFont(Some(&font(12.0, TEXT)));
        }
        self.ivars().list.reloadData();
    }

    fn how(&self) -> How {
        self.ivars().how.get()
    }

    fn take_how(&self) {
        let i = self.ivars();
        i.how.set(How { case: i.case.state() == NSControlStateValueOn, words: i.words.state() == NSControlStateValueOn, regex: i.regex.state() == NSControlStateValueOn });
        self.look();
    }

    #[cfg(feature = "dev")]
    fn mark_how(&self) {
        let i = self.ivars();
        let how = i.how.get();
        i.case.setState(if how.case { NSControlStateValueOn } else { NSControlStateValueOff });
        i.words.setState(if how.words { NSControlStateValueOn } else { NSControlStateValueOff });
        i.regex.setState(if how.regex { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    fn press(&self, s: Sel) -> bool {
        let l = &self.ivars().list;
        let step = |by: isize| {
            let n = (l.selectedRow() + by).clamp(0, (l.numberOfRows() - 1).max(0));
            l.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(n as usize), false);
            l.scrollRowToVisible(n);
        };
        if s == sel!(moveDown:) {
            step(1);
        } else if s == sel!(moveUp:) {
            step(-1);
        } else if s == sel!(insertNewline:) {
            self.take(l.selectedRow());
        } else if s == sel!(cancelOperation:) {
            self.orderOut(None);
        } else {
            return false;
        }
        true
    }

    /// Whether an input method is part way through a word in the field, when
    /// Escape is its to take back.
    fn composing(&self) -> bool {
        // SAFETY: the field's editor is a text view, which answers this.
        self.ivars().field.currentEditor().is_some_and(|e| unsafe { msg_send![&*e, hasMarkedText] })
    }

    fn words(&self) -> String {
        self.ivars().field.stringValue().to_string()
    }

    fn look(&self) {
        let i = self.ivars();
        let words = self.words();
        let turn = i.turn.fetch_add(1, Ordering::Relaxed) + 1;
        i.found.borrow_mut().clear();
        i.shown.borrow_mut().clear();
        i.list.reloadData();
        i.done.set(false);
        i.error.borrow_mut().clear();
        let Some(root) = app::folder() else {
            i.done.set(true);
            self.tell();
            return;
        };
        if words.trim().is_empty() {
            i.done.set(true);
            self.tell();
            return;
        }
        let how = i.how.get();
        if let Err(e) = pattern::compile(words.trim(), how) {
            i.done.set(true);
            *i.error.borrow_mut() = e;
            self.tell();
            return;
        }
        self.tell();
        let count = i.turn.clone();
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let old = || count.load(Ordering::Relaxed) != turn;
            // Wait for the rest of the word.
            std::thread::sleep(std::time::Duration::from_millis(120));
            if old() {
                return;
            }
            let send = move |found: Vec<(PathBuf, Vec<(usize, String)>)>, done: bool| {
                dispatch2::DispatchQueue::main().exec_async(move || {
                    PANEL.with_borrow(|p| {
                        if let Some(p) = p
                            && p.ivars().turn.load(Ordering::Relaxed) == turn
                        {
                            p.found(found, done);
                        }
                    });
                });
            };
            let Ok(re) = pattern::compile(words.trim(), how) else { return };
            let (mut found, mut since) = (Vec::new(), std::time::Instant::now());
            for p in find::walk(&root, &old) {
                if old() {
                    return;
                }
                let Ok(f) = std::fs::File::open(&p) else { continue };
                let size = f.metadata().map_or(0, |m| m.len());
                if find::due(found.len(), since.elapsed(), size) {
                    send(std::mem::take(&mut found), false);
                    since = std::time::Instant::now();
                }
                let hits = find::search_re(std::io::BufReader::new(f), &re, &old);
                if !hits.is_empty() {
                    found.push((p, hits));
                }
            }
            if !old() {
                send(found, true);
            }
        });
    }

    /// Adds a batch of results to the list.
    fn found(&self, batch: Vec<(PathBuf, Vec<(usize, String)>)>, done: bool) {
        let i = self.ivars();
        i.found.borrow_mut().extend(batch);
        i.shown.replace(hits(&i.found.borrow()));
        i.list.reloadData();
        if i.list.numberOfRows() > 0 && i.list.selectedRow() < 0 {
            i.list.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(0), false);
        }
        i.done.set(done);
        self.tell();
    }

    fn tell(&self) {
        let i = self.ivars();
        let err = i.error.borrow();
        let said = note(app::folder().is_some(), &self.words(), i.shown.borrow().len(), i.done.get(), (!err.is_empty()).then_some(err.as_str()));
        i.none.setStringValue(&NSString::from_str(said.as_deref().unwrap_or_default()));
        i.none.setHidden(said.is_none());
    }

    fn take(&self, row: isize) {
        let hit = self.ivars().shown.borrow().get(row.max(0) as usize).cloned();
        let words = self.words();
        let how = self.how();
        self.orderOut(None);
        let Some(hit) = hit.filter(|_| row >= 0) else { return };
        app::open(&hit.path);
        if let Some(line) = hit.line {
            let real = std::fs::canonicalize(&hit.path).unwrap_or_else(|_| hit.path.clone());
            if let Some(p) = app::pages().into_iter().find(|p| p.path() == real) {
                p.go_line(line, words.trim(), how);
            }
        }
    }
}

/// Whether a key press closes the panel: Escape, with no modifier but
/// Caps Lock.
fn closes(key: u16, mods: NSEventModifierFlags) -> bool {
    const ESCAPE: u16 = 53;
    key == ESCAPE && (mods & NSEventModifierFlags::DeviceIndependentFlagsMask & !NSEventModifierFlags::CapsLock).is_empty()
}

pub fn show(mtm: MainThreadMarker) {
    let q = PANEL.with_borrow_mut(|p| p.get_or_insert_with(|| Search::make(mtm)).clone());
    q.wear();
    q.look();
    q.center();
    if !cfg!(feature = "dev") {
        q.makeKeyAndOrderFront(None);
        q.makeFirstResponder(Some(&q.ivars().field));
    } else {
        // A test runs in the back.
        q.setHidesOnDeactivate(false);
        q.orderBack(None);
    }
}

/// A picture of the Search in Folder panel, for the test script.
#[cfg(feature = "dev")]
pub fn shot(path: &str) {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return };
        q.displayIfNeeded();
        let Some(c) = q.contentView() else { return };
        // SAFETY: the frame view is only read.
        let f = unsafe { c.superview() }.unwrap_or(c);
        let r = f.bounds();
        let Some(rep) = f.bitmapImageRepForCachingDisplayInRect(r) else { return };
        f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
        // SAFETY: no properties are passed.
        let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
        d.writeToFile_atomically(&NSString::from_str(path), true);
    });
}

#[cfg(feature = "dev")]
pub fn look_for(words: &str) {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return };
        q.ivars().field.setStringValue(&NSString::from_str(words));
        q.look();
    });
}

#[cfg(feature = "dev")]
pub fn set_how(how: How) {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return };
        q.ivars().how.set(how);
        q.mark_how();
        q.look();
    });
}

#[cfg(feature = "dev")]
pub fn said() -> String {
    PANEL.with_borrow(|q| q.as_ref().map(|q| q.ivars().error.borrow().clone()).unwrap_or_default())
}

#[cfg(feature = "dev")]
pub fn how() -> How {
    PANEL.with_borrow(|q| q.as_ref().map(|q| q.how()).unwrap_or_default())
}

#[cfg(feature = "dev")]
pub fn rows() -> Vec<String> {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return Vec::new() };
        let mut out: Vec<String> = q.ivars().shown.borrow().iter().map(|h| if h.line.is_some() { format!("  {}", h.text) } else { h.text.clone() }).collect();
        if !q.ivars().none.isHidden() {
            out.push(format!("note: {}", q.ivars().none.stringValue()));
        }
        if !q.ivars().done.get() {
            out.push("searching".into());
        }
        out
    })
}

#[cfg(feature = "dev")]
pub fn press_row(r: isize) {
    PANEL.with_borrow(|q| {
        if let Some(q) = q {
            q.take(r);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_folder_is_said_in_words() {
        assert_eq!(note(false, "", 0, true, None).as_deref(), Some("No folder is open. Choose one with File > Open Folder."));
        assert_eq!(note(false, "cat", 0, true, None).as_deref(), Some("No folder is open. Choose one with File > Open Folder."));
    }

    #[test]
    fn no_results_only_when_the_search_is_done() {
        assert_eq!(note(true, "cat", 0, true, None).as_deref(), Some("No results"));
        assert_eq!(note(true, "cat", 0, false, None), None);
        assert_eq!(note(true, "", 0, true, None), None);
        assert_eq!(note(true, "   ", 0, true, None), None);
        assert_eq!(note(true, "cat", 2, true, None), None);
    }

    #[test]
    fn a_broken_pattern_is_said_in_words() {
        let said = note(true, "(a", 0, true, Some("The pattern is not a valid regular expression."));
        assert_eq!(said.as_deref(), Some("The pattern is not a valid regular expression."));
        assert_eq!(note(true, "(a", 0, false, Some("The pattern is not a valid regular expression.")).as_deref(), Some("The pattern is not a valid regular expression."));
        assert_eq!(note(false, "(a", 0, true, Some("The pattern is not a valid regular expression.")).as_deref(), Some("No folder is open. Choose one with File > Open Folder."));
    }

    #[test]
    fn each_file_is_listed_with_its_matching_lines() {
        let found = vec![(PathBuf::from("/notes/a.md"), vec![(0, "a cat".into()), (2, "the cat".into())]), (PathBuf::from("/notes/b.md"), vec![(1, "cats".into())])];
        let h = hits(&found);
        assert_eq!(h.iter().map(|r| (r.text.as_str(), r.line)).collect::<Vec<_>>(), [("a.md", None), ("a cat", Some(0)), ("the cat", Some(2)), ("b.md", None), ("cats", Some(1))]);
        assert_eq!(h[1].path, PathBuf::from("/notes/a.md"));
        assert_eq!(h[4].path, PathBuf::from("/notes/b.md"));
        assert!(hits(&[]).is_empty());
    }

    #[test]
    fn escape_closes_with_no_modifier_or_caps_lock() {
        assert!(closes(53, NSEventModifierFlags::empty()));
        assert!(closes(53, NSEventModifierFlags::CapsLock));
        assert!(!closes(36, NSEventModifierFlags::empty()));
        assert!(!closes(53, NSEventModifierFlags::Command));
    }
}
