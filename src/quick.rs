//! Open Quickly: a few letters of a file's name, then Return.

use crate::app;
use crate::theme::{TEXT, colors, font};
use catchword::find::{fits, walk};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::path::PathBuf;

const ROW: f64 = 30.0;
const WIDE: f64 = 560.0;

define_class!(
    // SAFETY: NSTableRowView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWQuickRow"]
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
    all: RefCell<Vec<PathBuf>>,
    shown: RefCell<Vec<PathBuf>>,
}

define_class!(
    // SAFETY: NSPanel may be subclassed; no Drop is implemented.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWQuick"]
    #[ivars = Ivars]
    struct Quick;

    unsafe impl NSObjectProtocol for Quick {}
    unsafe impl NSTextFieldDelegate for Quick {}
    unsafe impl NSTableViewDelegate for Quick {}

    unsafe impl NSControlTextEditingDelegate for Quick {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, _n: &NSNotification) {
            self.sift();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _c: &NSControl, _t: &NSTextView, s: Sel) -> bool {
            self.press(s)
        }
    }

    unsafe impl NSTableViewDataSource for Quick {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn count(&self, _t: &NSTableView) -> isize {
            self.ivars().shown.borrow().len() as isize
        }
    }

    impl Quick {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(&self, _t: &NSTableView, _c: Option<&NSTableColumn>, row: isize) -> Option<Retained<NSView>> {
            let p = self.ivars().shown.borrow().get(row as usize).cloned();
            let p = p.unwrap_or_default();
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let dir = p.parent().unwrap_or(&p);
            let dir = app::folder().and_then(|f| dir.strip_prefix(f).ok().map(|d| d.display().to_string())).unwrap_or_else(|| app::tilde(dir));
            let mtm = self.mtm();
            let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, ROW)));
            let c = colors();
            let label = |s: &str, x: f64, w: f64, size: f64, soft: bool| {
                let t = NSTextField::labelWithString(&NSString::from_str(s), mtm);
                t.setFont(Some(&font(size, TEXT)));
                t.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
                t.setTextColor(Some(if soft { &c.soft } else { &c.ink }));
                if soft {
                    t.setAlignment(NSTextAlignment::Right);
                }
                t.setFrame(NSRect::new(NSPoint::new(x, 6.0), NSSize::new(w, 18.0)));
                holder.addSubview(&t);
            };
            label(&name, 4.0, WIDE * 0.55, 13.5, false);
            label(&dir, WIDE * 0.56, WIDE * 0.44 - 44.0, 11.5, true);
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

        #[unsafe(method(canBecomeKeyWindow))]
        fn can_be_key(&self) -> bool {
            true
        }

        // Escape is taken here, before the field, the list or an input method
        // see it, so it closes the panel whatever is in front (#80).
        #[unsafe(method(sendEvent:))]
        fn send(&self, e: &NSEvent) {
            if e.r#type() == NSEventType::KeyDown && closes(e.keyCode(), e.modifierFlags()) && !self.composing() {
                self.orderOut(None);
                return;
            }
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), sendEvent: e] };
        }

        // Command-Period, and Escape from anything that passes it on.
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
    static PANEL: RefCell<Option<Retained<Quick>>> = const { RefCell::new(None) };
}

impl Quick {
    fn make(mtm: MainThreadMarker) -> Retained<Quick> {
        let q = Quick::alloc(mtm).set_ivars(Ivars {
            field: NSTextField::new(mtm),
            list: NSTableView::new(mtm),
            none: NSTextField::labelWithString(ns_string!(""), mtm),
            all: RefCell::default(),
            shown: RefCell::default(),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, 56.0 + ROW * 9.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: the designated initialiser; the panel is kept, not released on close.
        let q: Retained<Quick> = unsafe { msg_send![super(q), initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false] };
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
        f.setPlaceholderString(Some(ns_string!("Open Quickly")));
        f.setFrame(NSRect::new(NSPoint::new(20.0, frame.size.height - 44.0), NSSize::new(WIDE - 40.0, 28.0)));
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
        let s = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, ROW * 9.0)));
        s.setHasVerticalScroller(true);
        s.setAutohidesScrollers(true);
        s.setDrawsBackground(false);
        s.setDocumentView(Some(l));
        let none = &i.none;
        none.setFont(Some(&font(15.0, TEXT)));
        none.setTextColor(Some(&colors().soft));
        none.setAlignment(NSTextAlignment::Center);
        none.setFrame(NSRect::new(NSPoint::new(20.0, ROW * 9.0 - 60.0), NSSize::new(WIDE - 40.0, 22.0)));
        none.setHidden(true);
        if let Some(v) = q.contentView() {
            v.addSubview(f);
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
        self.ivars().list.reloadData();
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

    fn sift(&self) {
        let i = self.ivars();
        let words = i.field.stringValue().to_string();
        let root = app::folder();
        let mut hits: Vec<(i32, PathBuf)> = i
            .all
            .borrow()
            .iter()
            .filter_map(|p| {
                let name = root.as_ref().and_then(|r| p.strip_prefix(r).ok()).unwrap_or(p).to_string_lossy().into_owned();
                fits(&words, &name).map(|s| (s, p.clone()))
            })
            .collect();
        // The order they came in decides between equals: recent files first.
        hits.sort_by_key(|h| -h.0);
        hits.truncate(60);
        let said = note(&words, hits.len());
        i.none.setStringValue(&NSString::from_str(said.unwrap_or_default()));
        i.none.setHidden(said.is_none());
        i.shown.replace(hits.into_iter().map(|h| h.1).collect());
        i.list.reloadData();
        i.list.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(0), false);
        i.list.scrollRowToVisible(0);
    }

    fn take(&self, row: isize) {
        let p = self.ivars().shown.borrow().get(row.max(0) as usize).cloned();
        self.orderOut(None);
        if let Some(p) = p.filter(|_| row >= 0) {
            app::open(&p);
        }
    }
}

/// Whether a key press closes the panel: Escape, with no modifier but
/// Caps Lock.
fn closes(key: u16, mods: NSEventModifierFlags) -> bool {
    const ESCAPE: u16 = 53;
    key == ESCAPE && (mods & NSEventModifierFlags::DeviceIndependentFlagsMask & !NSEventModifierFlags::CapsLock).is_empty()
}

/// What the panel says in place of the list: something only when letters
/// were typed and no file fits them.
fn note(words: &str, found: usize) -> Option<&'static str> {
    (found == 0 && !words.trim().is_empty()).then_some("No matches")
}

pub fn show(mtm: MainThreadMarker) {
    let q = PANEL.with_borrow_mut(|p| p.get_or_insert_with(|| Quick::make(mtm)).clone());
    let recent = app::recent();
    q.ivars().all.replace(recent.clone());
    q.ivars().field.setStringValue(ns_string!(""));
    q.wear();
    q.sift();
    q.center();
    if !cfg!(feature = "dev") {
        q.makeKeyAndOrderFront(None);
        q.makeFirstResponder(Some(&q.ivars().field));
    } else {
        // A test runs in the back.
        q.setHidesOnDeactivate(false);
        q.orderBack(None);
    }
    if let Some(root) = app::folder() {
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let more = walk(&root, &|| false);
            dispatch2::DispatchQueue::main().exec_async(move || {
                PANEL.with_borrow(|q| {
                    if let Some(q) = q {
                        let mut all = recent;
                        all.extend(more.into_iter().filter(|p| !all.contains(p)).collect::<Vec<_>>());
                        q.ivars().all.replace(all);
                        q.sift();
                    }
                });
            });
        });
    }
}

/// A picture of the Open Quickly panel, for the test script.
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
pub fn test(words: &str) -> Vec<String> {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return Vec::new() };
        q.ivars().field.setStringValue(&NSString::from_str(words));
        q.sift();
        let mut out: Vec<String> = q.ivars().shown.borrow().iter().take(5).map(|p| p.display().to_string()).collect();
        if !q.ivars().none.isHidden() {
            out.push(format!("note: {}", q.ivars().none.stringValue()));
        }
        out
    })
}

/// Sends a real Escape key press to the panel, with the field or the list in
/// front (`on`), and says whether the panel was showing before and after.
#[cfg(feature = "dev")]
pub fn test_escape(on: &str) -> (bool, bool) {
    PANEL.with_borrow(|q| {
        let Some(q) = q else { return (false, false) };
        q.orderBack(None);
        if on.starts_with("list") {
            q.makeFirstResponder(Some(&q.ivars().list));
        } else {
            q.makeFirstResponder(Some(&q.ivars().field));
        }
        let before = q.isVisible();
        let c = ns_string!("\u{1b}");
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),
            q.windowNumber(),
            None,
            c,
            c,
            false,
            53,
        );
        if on.ends_with("app") {
            // Through the app, as a key typed would come: the panel key.
            q.makeKeyWindow();
            NSApplication::sharedApplication(q.mtm()).sendEvent(&e.unwrap());
        } else {
            q.sendEvent(&e.unwrap());
        }
        (before, q.isVisible())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_closes_with_no_modifier_or_caps_lock() {
        assert!(closes(53, NSEventModifierFlags::empty()));
        assert!(closes(53, NSEventModifierFlags::CapsLock));
    }

    #[test]
    fn other_keys_and_modified_escape_do_not_close() {
        assert!(!closes(36, NSEventModifierFlags::empty()));
        assert!(!closes(125, NSEventModifierFlags::empty()));
        assert!(!closes(53, NSEventModifierFlags::Option));
        assert!(!closes(53, NSEventModifierFlags::Command));
    }

    #[test]
    fn no_matches_only_when_letters_find_nothing() {
        assert_eq!(note("zzq", 0), Some("No matches"));
        assert_eq!(note("zzq", 3), None);
        assert_eq!(note("", 0), None);
        assert_eq!(note("   ", 0), None);
    }
}
