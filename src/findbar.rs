//! Find: a small overlay in the top right, with Replace and Replace All.
//! Case, whole words and a regular expression are switches.

use crate::editor::{Host, TextView};
use crate::theme::{TEXT, colors, font};
use crate::window::Page;
use catchword::pattern::How;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::rc::Weak;

const WIDE: f64 = 368.0;
const ROW: f64 = 28.0;
const SWITCH: f64 = 22.0;
const NOTE: f64 = 32.0;
const PAD: f64 = 8.0;

pub struct FindBar {
    pub view: Retained<FindView>,
    field: Retained<NSTextField>,
    replace: Retained<NSTextField>,
    prev: Retained<NSButton>,
    next: Retained<NSButton>,
    close: Retained<NSButton>,
    one: Retained<NSButton>,
    all: Retained<NSButton>,
    case: Retained<NSButton>,
    words: Retained<NSButton>,
    regex: Retained<NSButton>,
    note: Retained<NSTextField>,
    replace_on: Cell<bool>,
    how: Cell<How>,
    said: RefCell<String>,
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

        #[unsafe(method(findCase:))]
        fn case(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.take_how(&p.view);
            }
        }

        #[unsafe(method(findWords:))]
        fn words(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.take_how(&p.view);
            }
        }

        #[unsafe(method(findRegex:))]
        fn regex(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.find.take_how(&p.view);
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
        let case = check(mtm, "Case", sel!(findCase:), &d);
        let words = check(mtm, "Whole Words", sel!(findWords:), &d);
        let regex = check(mtm, "Regex", sel!(findRegex:), &d);
        case.setAccessibilityLabel(Some(ns_string!("Match Case")));
        words.setAccessibilityLabel(Some(ns_string!("Whole Words")));
        regex.setAccessibilityLabel(Some(ns_string!("Regular Expression")));
        let note = NSTextField::labelWithString(ns_string!(""), mtm);
        note.setFont(Some(&font(11.0, TEXT)));
        note.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        note.setMaximumNumberOfLines(2);
        note.setHidden(true);
        // SAFETY: the overlay implements what the fields ask of it and holds them.
        unsafe {
            field.setDelegate(Some(ProtocolObject::from_ref(&*d)));
            replace.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        }
        for v in [&*field as &NSView, &*replace, &*prev, &*next, &*close, &*one, &*all, &*case, &*words, &*regex, &*note] {
            view.addSubview(v);
        }
        let bar = FindBar {
            view,
            field,
            replace,
            prev,
            next,
            close,
            one,
            all,
            case,
            words,
            regex,
            note,
            replace_on: Cell::new(false),
            how: Cell::new(How::default()),
            said: RefCell::new(String::new()),
            _delegate: d,
        };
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
        let small = font(11.0, TEXT);
        for b in [&self.case, &self.words, &self.regex] {
            b.setFont(Some(&small));
            b.setContentTintColor(Some(&c.ink));
        }
        self.note.setFont(Some(&small));
        self.note.setTextColor(Some(&c.red));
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

    #[cfg(feature = "dev")]
    pub fn how(&self) -> How {
        self.how.get()
    }

    /// What the overlay last said of a pattern, or nothing.
    #[cfg(feature = "dev")]
    pub fn said(&self) -> String {
        self.said.borrow().clone()
    }

    #[cfg(feature = "dev")]
    pub fn set_how(&self, how: How, view: &TextView) {
        self.how.set(how);
        self.mark_how();
        if !self.query().is_empty() {
            self.look(view, false, true);
        } else {
            self.tell("");
        }
    }

    fn take_how(&self, view: &TextView) {
        self.how.set(How { case: self.case.state() == NSControlStateValueOn, words: self.words.state() == NSControlStateValueOn, regex: self.regex.state() == NSControlStateValueOn });
        if !self.query().is_empty() {
            self.look(view, false, true);
        }
    }

    #[cfg(feature = "dev")]
    fn mark_how(&self) {
        let how = self.how.get();
        self.case.setState(if how.case { NSControlStateValueOn } else { NSControlStateValueOff });
        self.words.setState(if how.words { NSControlStateValueOn } else { NSControlStateValueOff });
        self.regex.setState(if how.regex { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    fn tell(&self, s: &str) {
        let line = s.lines().next().unwrap_or(s);
        *self.said.borrow_mut() = s.to_owned();
        self.note.setStringValue(&NSString::from_str(line));
        self.note.setHidden(line.is_empty());
        self.layout();
        // SAFETY: the overlay is only read from its parent, which holds it.
        if let Some(parent) = unsafe { self.view.superview() } {
            self.place(parent.bounds());
        }
    }

    pub fn look(&self, view: &TextView, back: bool, from_here: bool) {
        let q = self.query();
        if q.is_empty() {
            self.tell("");
            return;
        }
        if from_here {
            let c = view.chosen();
            view.choose(c.start, c.start);
        }
        match crate::seek::find(view, &q, self.how.get(), back) {
            Ok(_) => self.tell(""),
            Err(e) => self.tell(&e),
        }
    }

    pub fn put(&self, view: &TextView) {
        let (q, with) = (self.query(), self.replace.stringValue().to_string());
        if q.is_empty() {
            return;
        }
        match crate::seek::replace(view, &q, &with, self.how.get()) {
            Ok(_) => self.tell(""),
            Err(e) => self.tell(&e),
        }
    }

    pub fn put_all(&self, view: &TextView) {
        let (q, with) = (self.query(), self.replace.stringValue().to_string());
        if q.is_empty() {
            return;
        }
        match crate::seek::replace_all(view, &q, &with, self.how.get()) {
            Ok(_) => self.tell(""),
            Err(e) => self.tell(&e),
        }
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
        let note = !self.said.borrow().is_empty();
        let mut h = PAD * 2.0 + ROW + 4.0 + SWITCH;
        if replace {
            h += ROW + 6.0;
        }
        if note {
            h += NOTE;
        }
        self.view.setFrameSize(NSSize::new(WIDE, h));
        let y = PAD;
        self.field.setFrame(NSRect::new(NSPoint::new(PAD, y), NSSize::new(WIDE - PAD * 2.0 - 78.0, ROW)));
        self.prev.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 78.0, y), NSSize::new(24.0, ROW)));
        self.next.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 52.0, y), NSSize::new(24.0, ROW)));
        self.close.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 26.0, y), NSSize::new(24.0, ROW)));
        let ys = y + ROW + 4.0;
        self.case.setFrame(NSRect::new(NSPoint::new(PAD, ys), NSSize::new(64.0, SWITCH)));
        self.words.setFrame(NSRect::new(NSPoint::new(PAD + 68.0, ys), NSSize::new(110.0, SWITCH)));
        self.regex.setFrame(NSRect::new(NSPoint::new(PAD + 182.0, ys), NSSize::new(80.0, SWITCH)));
        let y2 = ys + SWITCH + 4.0;
        self.replace.setFrame(NSRect::new(NSPoint::new(PAD, y2), NSSize::new(WIDE - PAD * 2.0 - 168.0, ROW)));
        self.one.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 168.0, y2), NSSize::new(68.0, ROW)));
        self.all.setFrame(NSRect::new(NSPoint::new(WIDE - PAD - 96.0, y2), NSSize::new(96.0, ROW)));
        for v in [&*self.replace as &NSView, &*self.one, &*self.all] {
            v.setHidden(!replace);
        }
        let yn = if replace { y2 + ROW + 4.0 } else { y2 };
        self.note.setFrame(NSRect::new(NSPoint::new(PAD, yn), NSSize::new(WIDE - PAD * 2.0, NOTE - 4.0)));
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

fn check(mtm: MainThreadMarker, title: &str, action: Sel, d: &FindDelegate) -> Retained<NSButton> {
    // SAFETY: the target and action are set before the button can be pressed.
    let b = unsafe { NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), Some(d), Some(action), mtm) };
    b.setFont(Some(&font(11.0, TEXT)));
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
