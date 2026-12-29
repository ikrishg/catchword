//! Find: a small overlay in the top right, with Replace and Replace All.

use crate::editor::{Host, TextView};
use crate::theme::{TEXT, colors, font};
use crate::window::Page;
use catchword::pattern::How;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::Cell;
use std::rc::Weak;

const WIDE: f64 = 368.0;
const ROW: f64 = 28.0;
const PAD: f64 = 8.0;
const PLAIN: How = How { case: false, words: false, regex: false };

pub struct FindBar {
    pub view: Retained<FindView>,
    field: Retained<NSTextField>,
    replace: Retained<NSTextField>,
    prev: Retained<NSButton>,
    next: Retained<NSButton>,
    close: Retained<NSButton>,
    one: Retained<NSButton>,
    all: Retained<NSButton>,
    replace_on: Cell<bool>,
    _delegate: Retained<FindDelegate>,
}

pub struct Ivars {
    page: Weak<Page>,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWFindView"]
    pub struct FindView;

    impl FindView {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let c = colors();
            let r = self.bounds();
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 8.0, 8.0);
            c.wash.setFill();
            path.fill();
            c.line.setStroke();
            path.setLineWidth(1.0);
            path.stroke();
        }
    }
);

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWFindDelegate"]
    #[ivars = Ivars]
    struct FindDelegate;

    unsafe impl NSObjectProtocol for FindDelegate {}
    unsafe impl NSTextFieldDelegate for FindDelegate {}

    unsafe impl NSControlTextEditingDelegate for FindDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, n: &NSNotification) {
            let Some(p) = self.page() else { return };
            if n.object().and_then(|o| o.downcast::<NSTextField>().ok()).is_some_and(|f| std::ptr::eq(&*f, &*p.find.field)) {
                p.find.remember();
                p.find.look(&p.view, false, true);
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, c: &NSControl, _t: &NSTextView, s: Sel) -> bool {
            let Some(p) = self.page() else { return false.into() };
            if s == sel!(cancelOperation:) {
                Host::hide_find(&*p);
                true.into()
            } else if s == sel!(insertNewline:) {
                if std::ptr::eq(c as *const NSControl, &*p.find.replace as *const NSTextField as *const NSControl) {
                    p.find.put(&p.view);
                } else {
                    p.find.look(&p.view, false, false);
                }
                true.into()
            } else {
                false.into()
            }
        }
    }

    impl FindDelegate {
        #[unsafe(method(findPrev:))]
        fn prev(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.look(&p.view, true, false);
            }
        }

        #[unsafe(method(findNext:))]
        fn next(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.look(&p.view, false, false);
            }
        }

        #[unsafe(method(findClose:))]
        fn close(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                Host::hide_find(&*p);
            }
        }

        #[unsafe(method(findReplace:))]
        fn replace(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.put(&p.view);
            }
        }

        #[unsafe(method(findReplaceAll:))]
        fn replace_all(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.put_all(&p.view);
            }
        }
    }
);

impl FindDelegate {
    fn page(&self) -> Option<std::rc::Rc<Page>> {
        self.ivars().page.upgrade()
    }
}

impl FindBar {
    pub fn new(mtm: MainThreadMarker, page: Weak<Page>) -> FindBar {
        let d = FindDelegate::alloc(mtm).set_ivars(Ivars { page });
        // SAFETY: a plain initialiser of the superclass.
        let d: Retained<FindDelegate> = unsafe { msg_send![super(d), init] };
        let view: Retained<FindView> = unsafe { msg_send![super(FindView::alloc(mtm).set_ivars(())), initWithFrame: NSRect::new(NSPoint::ZERO, NSSize::new(WIDE, PAD * 2.0 + ROW))] };
        view.setHidden(true);
        let field = text_field(mtm, "Find");
        let replace = text_field(mtm, "Replace");
        let prev = button(mtm, "‹", sel!(findPrev:), &d);
        let next = button(mtm, "›", sel!(findNext:), &d);
        let close = button(mtm, "×", sel!(findClose:), &d);
        let one = button(mtm, "Replace", sel!(findReplace:), &d);
        let all = button(mtm, "Replace All", sel!(findReplaceAll:), &d);
        // SAFETY: the overlay implements what the fields ask of it and holds them.
        unsafe {
            field.setDelegate(Some(ProtocolObject::from_ref(&*d)));
            replace.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        }
        for v in [&*field as &NSView, &*replace, &*prev, &*next, &*close, &*one, &*all] {
            view.addSubview(v);
        }
        let bar = FindBar { view, field, replace, prev, next, close, one, all, replace_on: Cell::new(false), _delegate: d };
        bar.wear();
        bar.layout();
        bar
    }

    pub fn shown(&self) -> bool {
        !self.view.isHidden()
    }

    pub fn replacing(&self) -> bool {
        self.replace_on.get()
    }

    pub fn wear(&self) {
        let c = colors();
        let f = font(13.0, TEXT);
        for t in [&self.field, &self.replace] {
            t.setFont(Some(&f));
            t.setTextColor(Some(&c.ink));
            t.setDrawsBackground(true);
            t.setBackgroundColor(Some(&c.paper));
            if let Some(e) = t.currentEditor().and_then(|e| e.downcast::<NSTextView>().ok()) {
                e.setTextColor(Some(&c.ink));
                e.setInsertionPointColor(Some(&c.red));
                e.setBackgroundColor(&c.paper);
            }
        }
        for b in [&self.prev, &self.next, &self.close, &self.one, &self.all] {
            b.setFont(Some(&f));
            b.setContentTintColor(Some(&c.ink));
        }
        self.view.setNeedsDisplay(true);
    }

    pub fn place(&self, bounds: NSRect) {
        let h = self.view.frame().size.height;
        let x = (bounds.size.width - WIDE - 10.0).max(8.0);
        let y = (bounds.size.height - h - 10.0).max(8.0);
        self.view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(WIDE, h)));
    }

    pub fn show(&self, window: &NSWindow, view: &TextView, replace: bool) {
        self.replace_on.set(replace);
        self.layout();
        self.wear();
        if self.field.stringValue().to_string().is_empty() {
            if let Some(s) = find_words() {
                self.field.setStringValue(&NSString::from_str(&s));
            }
        }
        let sel = view.selected();
        if sel.length > 0 && sel.length < 200 {
            let s = view.shown(sel);
            if !s.is_empty() && !s.contains('\n') {
                self.field.setStringValue(&NSString::from_str(&s));
                self.remember();
            }
        }
        self.view.setHidden(false);
        window.makeFirstResponder(Some(&self.field));
        // SAFETY: the field is in the window and may become first responder.
        unsafe { self.field.selectText(None) };
        if !self.field.stringValue().to_string().is_empty() {
            self.look(view, false, true);
        }
    }

    pub fn hide(&self, window: &NSWindow, view: &TextView) {
        self.view.setHidden(true);
        window.makeFirstResponder(Some(view));
    }

    pub fn set_query(&self, s: &str) {
        self.field.setStringValue(&NSString::from_str(s));
        self.remember();
    }

    pub fn set_with(&self, s: &str) {
        self.replace.setStringValue(&NSString::from_str(s));
    }

    pub fn query(&self) -> String {
        self.field.stringValue().to_string()
    }

    pub fn look(&self, view: &TextView, back: bool, from_here: bool) {
        let q = self.query();
        if q.is_empty() {
            return;
        }
        if from_here {
            let c = view.chosen();
            view.choose(c.start, c.start);
        }
        let _ = crate::seek::find(view, &q, PLAIN, back);
    }

    pub fn put(&self, view: &TextView) {
        let (q, with) = (self.query(), self.replace.stringValue().to_string());
        if q.is_empty() {
            return;
        }
        let _ = crate::seek::replace(view, &q, &with, PLAIN);
    }

    pub fn put_all(&self, view: &TextView) {
        let (q, with) = (self.query(), self.replace.stringValue().to_string());
        if q.is_empty() {
            return;
        }
        let _ = crate::seek::replace_all(view, &q, &with, PLAIN);
    }

    pub fn take_selection(&self, view: &TextView) {
        let sel = view.selected();
        if sel.length == 0 {
            return;
        }
        let s = view.shown(sel);
        if s.is_empty() {
            return;
        }
        self.set_query(&s);
    }

    fn remember(&self) {
        set_find_words(&self.query());
    }

    fn layout(&self) {
        let replace = self.replace_on.get();
        let h = PAD * 2.0 + ROW + if replace { ROW + 6.0 } else { 0.0 };
        self.view.setFrameSize(NSSize::new(WIDE, h));
        let y = PAD;
        self.field.setFrame(NSRect::new(NSPoint::new(PAD, y), NSSize::new(WIDE - PAD * 2.0 - 78.0, ROW)));
        self.prev.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 78.0, y), NSSize::new(24.0, ROW)));
        self.next.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 52.0, y), NSSize::new(24.0, ROW)));
        self.close.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 26.0, y), NSSize::new(24.0, ROW)));
        let y2 = y + ROW + 6.0;
        self.replace.setFrame(NSRect::new(NSPoint::new(PAD, y2), NSSize::new(WIDE - PAD * 2.0 - 168.0, ROW)));
        self.one.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 168.0, y2), NSSize::new(68.0, ROW)));
        self.all.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 96.0, y2), NSSize::new(96.0, ROW)));
        for v in [&*self.replace as &NSView, &*self.one, &*self.all] {
            v.setHidden(!replace);
        }
        self.view.setNeedsDisplay(true);
    }
}

fn text_field(mtm: MainThreadMarker, place: &str) -> Retained<NSTextField> {
    let f = NSTextField::textFieldWithString(ns_string!(""), mtm);
    f.setPlaceholderString(Some(&NSString::from_str(place)));
    f.setBezeled(true);
    f.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
    f.setFocusRingType(NSFocusRingType::None);
    f.setDrawsBackground(true);
    f.setFont(Some(&font(13.0, TEXT)));
    f
}

fn button(mtm: MainThreadMarker, title: &str, action: Sel, d: &FindDelegate) -> Retained<NSButton> {
    // SAFETY: the target and action are set before the button can be pressed.
    let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), Some(d), Some(action), mtm) };
    b.setBordered(false);
    b.setFont(Some(&font(13.0, TEXT)));
    b
}

fn find_board() -> Retained<NSPasteboard> {
    // SAFETY: the name is a constant exported by AppKit.
    NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameFind })
}

fn find_words() -> Option<String> {
    // SAFETY: the type name is a constant exported by AppKit.
    find_board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()).filter(|s| !s.is_empty())
}

fn set_find_words(s: &str) {
    let b = find_board();
    b.clearContents();
    // SAFETY: the type name is a constant exported by AppKit.
    b.setString_forType(&NSString::from_str(s), unsafe { NSPasteboardTypeString });
}
