//! Full-screen slides: one section to a page, in the current look.
//! A section taller than the screen continues on the next slide.
//! Notes go on a second screen; with one screen they stay hidden.

use crate::editor::{TextDelegate, TextView};
use crate::theme::colors;
use crate::window::Page;
use catchword::slides::{Slide, deck, piece_end, slice_body};
use catchword::text::Text;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// What a key does while presenting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Next,
    Prev,
    First,
    Last,
    End,
}

/// Space, the arrows, J and K, Home and End, and Escape.
pub fn step(code: u16, chars: &str, shift: bool) -> Option<Step> {
    match (code, chars) {
        (53, _) => Some(Step::End),
        (49, _) if shift => Some(Step::Prev),
        (49, _) => Some(Step::Next),
        (124 | 125, _) => Some(Step::Next),
        (123 | 126, _) => Some(Step::Prev),
        (115, _) => Some(Step::First),
        (119, _) => Some(Step::Last),
        (_, "j" | "J") => Some(Step::Next),
        (_, "k" | "K") => Some(Step::Prev),
        _ => None,
    }
}

/// Notes show only when a second screen is there.
pub fn notes_on_second(screens: usize) -> bool {
    screens > 1
}

thread_local! {
    static SHOW: RefCell<Option<Show>> = const { RefCell::new(None) };
}

struct Show {
    page: Weak<Page>,
    slides: Vec<Slide>,
    at: Cell<usize>,
    window: Retained<NSWindow>,
    view: Retained<TextView>,
    _text: Retained<TextDelegate>,
    keys: Retained<Keys>,
    notes: Option<Notes>,
    was_present: NSApplicationPresentationOptions,
}

struct Notes {
    window: Retained<NSWindow>,
    words: Retained<NSTextField>,
    place: Retained<NSTextField>,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSlideKeys"]
    #[ivars = ()]
    struct Keys;

    unsafe impl NSObjectProtocol for Keys {}

    impl Keys {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let flags = e.modifierFlags();
            if flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option) {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), keyDown: e] }
                return;
            }
            let chars = e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            match step(e.keyCode(), &chars, flags.contains(NSEventModifierFlags::Shift)) {
                Some(Step::End) => stop(),
                Some(s) => go(s),
                None => {}
            }
        }
    }
);

define_class!(
    // SAFETY: NSWindow may be subclassed; no Drop is implemented.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSlideWindow"]
    #[ivars = bool]
    struct Stage;

    unsafe impl NSObjectProtocol for Stage {}

    impl Stage {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            true
        }
    }
);

impl Keys {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Keys> {
        let v = Keys::alloc(mtm).set_ivars(());
        // SAFETY: a plain initialiser of the superclass.
        unsafe { msg_send![super(v), initWithFrame: frame] }
    }
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("window code runs on the main thread")
}

/// The file being presented, if any.
pub fn page() -> Option<Rc<Page>> {
    SHOW.with_borrow(|s| s.as_ref()?.page.upgrade())
}

pub fn showing() -> bool {
    SHOW.with_borrow(Option::is_some)
}

/// What the test script reads.
#[cfg(feature = "dev")]
pub fn said() -> String {
    SHOW.with_borrow(|s| {
        let Some(s) = s else { return "presenting=false".into() };
        let screens = NSScreen::screens(mtm()).count();
        let slide = s.slides.get(s.at.get());
        format!(
            "presenting=true at={} of={} notes_shown={} screens={} notes={:?} body={:?}",
            s.at.get(),
            s.slides.len(),
            s.notes.is_some(),
            screens,
            slide.map(|s| s.notes.as_str()).unwrap_or(""),
            slide.map(|s| s.body.as_str()).unwrap_or("")
        )
    })
}

#[cfg(feature = "dev")]
pub fn shot_slide(to: &str) {
    SHOW.with_borrow(|s| {
        if let Some(s) = s {
            shot_window(&s.window, to);
        }
    });
}

/// A real click on the presenting slide, for the test script.
#[cfg(feature = "dev")]
pub fn click_slide() {
    let Some((window, view)) = SHOW.with_borrow(|s| s.as_ref().map(|s| (s.window.clone(), s.view.clone()))) else { return };
    let b = view.visibleRect();
    let at = NSPoint::new(b.origin.x + b.size.width / 2.0, b.origin.y + b.size.height / 2.0);
    let q = view.convertPoint_toView(at, None);
    let app = NSApplication::sharedApplication(mtm());
    app.postEvent_atStart(&mouse(&window, NSEventType::LeftMouseUp, q), false);
    view.mouseDown(&mouse(&window, NSEventType::LeftMouseDown, q));
}

/// A real key on the presenting stage, for the test script.
#[cfg(feature = "dev")]
pub fn key_slide(rest: &str) {
    let Some((window, keys)) = SHOW.with_borrow(|s| s.as_ref().map(|s| (s.window.clone(), s.keys.clone()))) else { return };
    let mut flags = NSEventModifierFlags::empty();
    let mut name = "";
    for w in rest.split_whitespace() {
        match w {
            "cmd" => flags |= NSEventModifierFlags::Command,
            "opt" => flags |= NSEventModifierFlags::Option,
            "shift" => flags |= NSEventModifierFlags::Shift,
            "ctrl" => flags |= NSEventModifierFlags::Control,
            k => name = k,
        }
    }
    let (ch, code, fkey) = match name {
        "left" => ('\u{F702}', 123, true),
        "right" => ('\u{F703}', 124, true),
        "up" => ('\u{F700}', 126, true),
        "down" => ('\u{F701}', 125, true),
        "escape" => ('\u{1b}', 53, false),
        "space" => (' ', 49, false),
        "j" => ('j', 38, false),
        "k" => ('k', 40, false),
        _ => panic!("no key {name}"),
    };
    if fkey {
        flags |= NSEventModifierFlags::Function | if code < 127 && code > 122 { NSEventModifierFlags::NumericPad } else { NSEventModifierFlags::empty() };
    }
    let c = NSString::from_str(&ch.to_string());
    let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::ZERO,
        flags,
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        &c,
        &c,
        false,
        code,
    );
    keys.keyDown(&e.unwrap());
}

#[cfg(feature = "dev")]
fn mouse(w: &NSWindow, t: NSEventType, p: NSPoint) -> Retained<NSEvent> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        t,
        p,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        w.windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .unwrap()
}

#[cfg(feature = "dev")]
pub fn shot_notes(to: &str) {
    SHOW.with_borrow(|s| {
        if let Some(n) = s.as_ref().and_then(|s| s.notes.as_ref()) {
            shot_window(&n.window, to);
        }
    });
}

#[cfg(feature = "dev")]
fn shot_window(w: &NSWindow, to: &str) {
    w.displayIfNeeded();
    let c = w.contentView().unwrap();
    // SAFETY: the frame view is only read.
    let f = unsafe { c.superview() }.unwrap_or(c);
    let r = f.bounds();
    let rep = f.bitmapImageRepForCachingDisplayInRect(r).unwrap();
    f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
    // SAFETY: no properties are passed.
    let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
    d.writeToFile_atomically(&NSString::from_str(to), true);
}

/// View > Present: the file full screen, one section to a page.
pub fn start(page: &Rc<Page>) {
    stop();
    page.view.finish_composing();
    let mtm = mtm();
    let screen = page.window.screen().or_else(|| NSScreen::mainScreen(mtm)).expect("a screen");
    let frame = screen.frame();
    let inset = (frame.size.height * 0.12).max(36.0);
    let room = (frame.size.height - 2.0 * inset).max(100.0);
    let slides = fitted(page, deck(&page.view.whole().whole()), frame.size.width, room, 29.0, false);
    let window = stage_window(mtm, frame);
    window.setBackgroundColor(Some(&colors().paper));
    window.setAppearance(Some(&page.window.effectiveAppearance()));
    let content = window.contentView().expect("a new window has a content view");
    let keys = Keys::new(mtm, content.bounds());
    keys.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    content.addSubview(&keys);

    let none: Weak<Page> = Weak::new();
    let host: Weak<dyn crate::editor::Host> = none;
    let (view, text) = TextView::new(mtm, 29.0, host);
    view.setEditable(false);
    view.setSelectable(false);
    view.set_reading(true);
    view.core().slide.set(true);
    view.core().folder.replace(page.view.core().folder.borrow().clone());
    view.core().web.set(page.view.core().web.get());
    view.setAppearance(Some(&page.window.effectiveAppearance()));
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), content.bounds());
    scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setAutohidesScrollers(true);
    scroll.setBorderType(NSBorderType::NoBorder);
    scroll.setDrawsBackground(true);
    scroll.setBackgroundColor(&colors().paper);
    scroll.setDocumentView(Some(&view));
    keys.addSubview(&scroll);

    let notes = notes_window(mtm, &screen, &page.window.effectiveAppearance());
    let app = NSApplication::sharedApplication(mtm);
    let was_present = app.presentationOptions();
    app.setPresentationOptions(NSApplicationPresentationOptions::HideDock | NSApplicationPresentationOptions::HideMenuBar);
    let show = Show { page: Rc::downgrade(page), slides, at: Cell::new(0), window, view, _text: text, keys, notes, was_present };
    SHOW.set(Some(show));
    place();
    show_slide();
    SHOW.with_borrow(|s| {
        let s = s.as_ref().unwrap();
        if cfg!(feature = "dev") {
            s.window.orderBack(None);
            if let Some(n) = &s.notes {
                n.window.orderBack(None);
            }
        } else {
            s.window.makeKeyAndOrderFront(None);
            if let Some(n) = &s.notes {
                n.window.orderFrontRegardless();
            }
        }
        s.window.makeFirstResponder(Some(&s.keys));
    });
}

pub fn stop() {
    SHOW.with_borrow_mut(|s| {
        if let Some(show) = s.take() {
            show.window.orderOut(None);
            if let Some(n) = show.notes {
                n.window.orderOut(None);
            }
            NSApplication::sharedApplication(mtm()).setPresentationOptions(show.was_present);
        }
    });
}

pub fn stop_if(page: &Page) {
    if self::page().is_some_and(|p| p.id == page.id) {
        stop();
    }
}

fn go(s: Step) {
    SHOW.with_borrow(|show| {
        let Some(show) = show else { return };
        let n = show.slides.len();
        if n == 0 {
            return;
        }
        let at = show.at.get();
        let next = match s {
            Step::Next => (at + 1).min(n - 1),
            Step::Prev => at.saturating_sub(1),
            Step::First => 0,
            Step::Last => n - 1,
            Step::End => at,
        };
        show.at.set(next);
    });
    show_slide();
}

#[cfg(feature = "dev")]
pub fn jump(s: Step) {
    if s == Step::End {
        stop();
    } else {
        go(s);
    }
}

/// A click on the slide goes to the next slide, and stays on the last.
pub fn clicked() {
    go(Step::Next);
}

fn show_slide() {
    SHOW.with_borrow(|show| {
        let Some(show) = show else { return };
        let Some(slide) = show.slides.get(show.at.get()) else { return };
        show.view.load(&Text::from_bytes(slide.body.clone().into_bytes()));
        show.view.set_reading(true);
        place();
        if let Some(n) = &show.notes {
            let words = if slide.notes.is_empty() { "No notes on this slide." } else { slide.notes.as_str() };
            n.words.setStringValue(&NSString::from_str(words));
            n.place.setStringValue(&NSString::from_str(&format!("{} of {}", show.at.get() + 1, show.slides.len())));
        }
        show.window.displayIfNeeded();
    });
}

fn place() {
    SHOW.with_borrow(|show| {
        let Some(show) = show else { return };
        let Some(scroll) = show.view.enclosingScrollView() else { return };
        let b = scroll.contentSize();
        show.view.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(b.width, b.height.max(100.0))));
        show.view.setTextContainerInset(NSSize::new(0.0, (b.height * 0.12).max(36.0)));
        show.view.fit();
        let high = show.view.frame().size.height.max(b.height);
        show.view.setFrameSize(NSSize::new(b.width, high));
    });
}

fn stage_window(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSWindow> {
    let w = Stage::alloc(mtm).set_ivars(false);
    // SAFETY: the designated initialiser; the window is kept by `Retained`, not released on close.
    let w: Retained<Stage> = unsafe { msg_send![super(w), initWithContentRect: frame, styleMask: NSWindowStyleMask::Borderless, backing: NSBackingStoreType::Buffered, defer: false] };
    // SAFETY: the window is kept by `Retained`, not released on close.
    unsafe { w.setReleasedWhenClosed(false) };
    w.setFrame_display(frame, true);
    w.setLevel(NSMainMenuWindowLevel + 1);
    w.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary);
    Retained::into_super(w)
}

fn notes_window(mtm: MainThreadMarker, presenting: &NSScreen, appearance: &NSAppearance) -> Option<Notes> {
    let screens = NSScreen::screens(mtm);
    if !notes_on_second(screens.count()) {
        return None;
    }
    let other = (0..screens.count()).map(|i| screens.objectAtIndex(i)).find(|s| s.frame() != presenting.frame())?;
    let frame = other.frame();
    let window = stage_window(mtm, frame);
    window.setBackgroundColor(Some(&colors().paper));
    window.setAppearance(Some(appearance));
    let content = window.contentView()?;
    let b = content.bounds();
    let place = NSTextField::labelWithString(ns_string!(""), mtm);
    place.setFont(Some(&crate::theme::font(18.0, crate::theme::TEXT)));
    place.setTextColor(Some(&colors().soft));
    place.setFrame(NSRect::new(NSPoint::new(48.0, b.size.height - 64.0), NSSize::new(b.size.width - 96.0, 24.0)));
    let words = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
    words.setFont(Some(&crate::theme::font(28.0, crate::theme::TEXT)));
    words.setTextColor(Some(&colors().ink));
    words.setFrame(NSRect::new(NSPoint::new(48.0, 48.0), NSSize::new(b.size.width - 96.0, b.size.height - 128.0)));
    content.addSubview(&place);
    content.addSubview(&words);
    Some(Notes { window, words, place })
}

/// Splits any slide that is taller than `room` so each piece can be read
/// without scrolling or shrinking the type.
pub fn fitted(page: &Page, slides: Vec<Slide>, width: f64, room: f64, size: f64, paper: bool) -> Vec<Slide> {
    let mut out = Vec::new();
    for slide in slides {
        out.extend(fit_one(page, slide, width, room, size, paper));
    }
    if out.is_empty() {
        out.push(Slide { body: String::new(), notes: String::new() });
    }
    out
}

fn fit_one(page: &Page, slide: Slide, width: f64, room: f64, size: f64, paper: bool) -> Vec<Slide> {
    let mut body = slide.body;
    let mut pieces = Vec::new();
    for _ in 0..500 {
        let (view, _text) = measure(page, &body, width, size, paper);
        let parsed = view.parsed();
        let kinds: Vec<_> = parsed.lines.iter().map(|l| l.kind).collect();
        let feet = view.line_feet();
        let n = kinds.len();
        if n == 0 || feet.last().copied().unwrap_or(0.0) <= room + 0.5 {
            pieces.push(Slide { body, notes: slide.notes });
            return pieces;
        }
        let end = piece_end(&kinds, &feet, room).max(1).min(n);
        if end >= n {
            pieces.push(Slide { body, notes: slide.notes });
            return pieces;
        }
        let head = slice_body(&body, 0, end);
        let tail = slice_body(&body, end, n);
        if head.is_empty() || tail.is_empty() || tail == body {
            // A cut that does not move would loop; keep the rest as one piece.
            if !head.is_empty() && head != body {
                pieces.push(Slide { body: head, notes: slide.notes.clone() });
                body = tail;
                continue;
            }
            pieces.push(Slide { body, notes: slide.notes });
            return pieces;
        }
        pieces.push(Slide { body: head, notes: slide.notes.clone() });
        body = tail;
    }
    pieces.push(Slide { body, notes: slide.notes });
    pieces
}

fn measure(page: &Page, body: &str, width: f64, size: f64, paper: bool) -> (Retained<TextView>, Retained<TextDelegate>) {
    if paper {
        return paper_slide(page, body, width, false);
    }
    let mtm = page.view.mtm();
    let none: Weak<Page> = Weak::new();
    let host: Weak<dyn crate::editor::Host> = none;
    let (v, d) = TextView::new(mtm, size, host);
    v.core().slide.set(true);
    v.core().folder.replace(page.view.core().folder.borrow().clone());
    v.core().web.set(page.view.core().web.get());
    v.setDrawsBackground(false);
    v.setEditable(false);
    v.set_reading(true);
    v.setAppearance(Some(&page.window.effectiveAppearance()));
    v.setTextContainerInset(NSSize::ZERO);
    v.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width, 100.0)));
    v.load(&Text::from_bytes(body.as_bytes().to_vec()));
    v.fit();
    (v, d)
}

/// A view of one slide, as it would be drawn on paper.
pub fn paper_slide(page: &Page, body: &str, width: f64, night: bool) -> (Retained<TextView>, Retained<TextDelegate>) {
    let mtm = page.view.mtm();
    let none: Weak<Page> = Weak::new();
    let host: Weak<dyn crate::editor::Host> = none;
    let (v, d) = TextView::new(mtm, 18.0, host);
    v.core().paper.set(true);
    v.core().night.set(night);
    v.core().folder.replace(page.view.core().folder.borrow().clone());
    v.core().web.set(page.view.core().web.get());
    v.setDrawsBackground(false);
    v.setEditable(false);
    v.set_reading(true);
    // SAFETY: the name is a constant exported by AppKit.
    v.setAppearance(NSAppearance::appearanceNamed(unsafe { if night { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } }).as_deref());
    v.setTextContainerInset(NSSize::ZERO);
    v.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width, 100.0)));
    v.load(&Text::from_bytes(body.as_bytes().to_vec()));
    v.fit();
    (v, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presenting_keys_move_and_leave() {
        assert_eq!(step(49, " ", false), Some(Step::Next));
        assert_eq!(step(49, " ", true), Some(Step::Prev));
        assert_eq!(step(124, "", false), Some(Step::Next));
        assert_eq!(step(123, "", false), Some(Step::Prev));
        assert_eq!(step(53, "", false), Some(Step::End));
        assert_eq!(step(0, "j", false), Some(Step::Next));
        assert_eq!(step(0, "k", false), Some(Step::Prev));
        assert_eq!(step(0, "x", false), None);
    }

    #[test]
    fn notes_need_a_second_screen() {
        assert!(!notes_on_second(1));
        assert!(notes_on_second(2));
    }
}
