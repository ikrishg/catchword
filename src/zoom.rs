//! Look closely: a picture or a diagram fills the window, to zoom and to move
//! around in, and the arrows go on to the next one. Drawn natively; nothing
//! here is a web view.
//!
//! The view covers the page of one window. It is a scroll view that the Mac
//! itself lets pinch, with a few things of ours on top: the wheel of a mouse
//! zooms, a held Command or Option makes the scroll of a trackpad zoom, and
//! the keys zoom too. Copy, Save and Open in Preview are buttons on its foot
//! and keys.

use crate::draw;
use crate::pictures::{self, Place};
use crate::theme::colors;
use crate::window::Page;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

/// What is looked at.
#[derive(Clone)]
pub enum Kind {
    Picture(Place),
    /// Its kind, its source, and whether it is drawn for a dark page.
    Diagram(Rc<str>, Rc<str>, bool),
}

/// A picture or a diagram of the text, and where it is there.
#[derive(Clone)]
pub struct Drawing {
    pub line: usize,
    pub object: usize,
    pub kind: Kind,
    pub name: String,
}

/// What a key does while looking closely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Previous,
    Next,
    In,
    Out,
    Fit,
    Actual,
    Copy,
    Save,
    Preview,
    Done,
}

/// The key that was pressed, without Command. Escape, Space and Return leave.
pub fn key(code: u16, chars: &str) -> Option<Key> {
    match (code, chars) {
        (53 | 49 | 36 | 76, _) => Some(Key::Done),
        (123 | 126, _) => Some(Key::Previous),
        (124 | 125, _) => Some(Key::Next),
        (_, "+" | "=") => Some(Key::In),
        (_, "-") => Some(Key::Out),
        (_, "0") => Some(Key::Fit),
        (_, "1") => Some(Key::Actual),
        (_, "c" | "C") => Some(Key::Copy),
        (_, "s" | "S") => Some(Key::Save),
        (_, "p" | "P") => Some(Key::Preview),
        _ => None,
    }
}

/// Empty room round a picture that fits, in points.
const MARGIN: f64 = 20.0;
/// The height of the foot with the buttons.
const FOOT: f64 = 44.0;
/// One press of a key, or one notch of a wheel.
const STEP: f64 = 1.25;
/// A small picture is shown larger than itself up to this much, not more.
const BLOWN: f64 = 8.0;

/// The zoom at which a picture of this size fills a view of that size.
pub fn fit(view: NSSize, image: NSSize) -> f64 {
    let (w, h) = ((view.width - 2.0 * MARGIN).max(40.0), (view.height - 2.0 * MARGIN).max(40.0));
    (w / image.width.max(1.0)).min(h / image.height.max(1.0))
}

/// Where a picture starts: filling the window, but a small one not blown up past `BLOWN`.
pub fn first(fit: f64) -> f64 {
    fit.min(BLOWN)
}

/// The smallest and the largest zoom for a picture that fits at `fit`.
pub fn limits(fit: f64) -> (f64, f64) {
    (first(fit).min(1.0), (fit * 4.0).max(32.0))
}

/// The number of the picture `by` places on, stopping at the ends.
pub fn moved(at: usize, len: usize, by: isize) -> usize {
    (at as isize + by).clamp(0, len.max(1) as isize - 1) as usize
}

/// A mouse wheel zooms. A trackpad scrolls, and zooms with Command, Option or Control held.
pub fn wheel_zooms(precise: bool, modifier: bool) -> bool {
    !precise || modifier
}

/// How much one scroll event zooms.
pub fn wheel_factor(dy: f64, precise: bool) -> f64 {
    (dy * if precise { 0.01 } else { 0.08 }).clamp(-1.0, 1.0).exp()
}

pub fn percent(m: f64) -> i64 {
    (m * 100.0).round() as i64
}

struct Shown {
    image: Retained<NSImage>,
    size: NSSize,
    /// Pixels stay square when zoomed far in.
    crisp: bool,
}

struct Look {
    page: Weak<Page>,
    items: Vec<Drawing>,
    at: Cell<usize>,
    stage: Retained<Stage>,
    scroll: Retained<Lens>,
    canvas: Retained<Canvas>,
    caption: Retained<NSTextField>,
    /// In this order: previous, next, out, in, fit, copy, save, preview, done.
    buttons: Vec<Retained<NSButton>>,
    was: Option<Retained<NSResponder>>,
    shown: RefCell<Option<Shown>>,
    /// The zoom that was set last to fit the window.
    fitted: Cell<f64>,
}

thread_local! {
    static LOOK: RefCell<Option<Rc<Look>>> = const { RefCell::new(None) };
}

fn current() -> Option<Rc<Look>> {
    LOOK.with_borrow(Clone::clone)
}

pub fn showing() -> bool {
    LOOK.with_borrow(Option::is_some)
}

struct Ink {
    image: RefCell<Option<Retained<NSImage>>>,
    crisp: Cell<bool>,
    /// Where the pointer and the page were when a drag began.
    grab: Cell<(NSPoint, NSPoint)>,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWLookCanvas"]
    #[ivars = Ink]
    struct Canvas;

    unsafe impl NSObjectProtocol for Canvas {}

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: NSRect) {
            let ink = self.ivars();
            let Some(image) = ink.image.borrow().clone() else { return };
            if let Some(c) = NSGraphicsContext::currentContext() {
                let close = current().is_some_and(|l| l.scroll.magnification() > 2.0);
                c.setImageInterpolation(if ink.crisp.get() && close { NSImageInterpolation::None } else { NSImageInterpolation::High });
            }
            // SAFETY: no hints are passed.
            unsafe { image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(self.bounds(), NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0, true, None) };
        }

        #[unsafe(method(resetCursorRects))]
        fn cursor_rects(&self) {
            self.addCursorRect_cursor(self.visibleRect(), &NSCursor::openHandCursor());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let Some(l) = current() else { return };
            if e.clickCount() >= 2 {
                toggle(&l, e.locationInWindow());
                return;
            }
            self.ivars().grab.set((e.locationInWindow(), l.scroll.contentView().bounds().origin));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let Some(l) = current() else { return };
            let (from, origin) = self.ivars().grab.get();
            let (now, m) = (e.locationInWindow(), l.scroll.magnification().max(0.001));
            // The page is flipped, so what the pointer moves up the window shows more of the foot.
            scroll_to(&l, NSPoint::new(origin.x - (now.x - from.x) / m, origin.y + (now.y - from.y) / m));
        }
    }
);

impl Canvas {
    fn new(mtm: MainThreadMarker) -> Retained<Canvas> {
        let v = Canvas::alloc(mtm).set_ivars(Ink { image: RefCell::new(None), crisp: Cell::new(false), grab: Cell::new((NSPoint::ZERO, NSPoint::ZERO)) });
        // SAFETY: a plain initialiser of the superclass.
        unsafe { msg_send![super(v), initWithFrame: NSRect::ZERO] }
    }
}

define_class!(
    // SAFETY: NSClipView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSClipView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWLookClip"]
    #[ivars = ()]
    struct Gaze;

    unsafe impl NSObjectProtocol for Gaze {}

    impl Gaze {
        /// A picture smaller than the window stands in the middle of it.
        #[unsafe(method(constrainBoundsRect:))]
        fn constrain(&self, proposed: NSRect) -> NSRect {
            // SAFETY: the same call, passed on.
            let mut r: NSRect = unsafe { msg_send![super(self), constrainBoundsRect: proposed] };
            if let Some(d) = self.documentView() {
                let f = d.frame();
                if r.size.width > f.size.width {
                    r.origin.x = f.origin.x - (r.size.width - f.size.width) / 2.0;
                }
                if r.size.height > f.size.height {
                    r.origin.y = f.origin.y - (r.size.height - f.size.height) / 2.0;
                }
            }
            r
        }
    }
);

define_class!(
    // SAFETY: NSScrollView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWLookScroll"]
    #[ivars = ()]
    struct Lens;

    unsafe impl NSObjectProtocol for Lens {}

    impl Lens {
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let precise = e.hasPreciseScrollingDeltas();
            let held = e.modifierFlags().intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Option | NSEventModifierFlags::Control);
            if wheel_zooms(precise, held) {
                if let Some(l) = current() {
                    wheel(&l, e.scrollingDeltaY(), precise, Some(e.locationInWindow()));
                }
            } else {
                // SAFETY: the same call, passed on.
                let _: () = unsafe { msg_send![super(self), scrollWheel: e] };
            }
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, e: &NSEvent) {
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), magnifyWithEvent: e] };
            if let Some(l) = current() {
                caption(&l);
            }
        }
    }
);

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWLookStage"]
    #[ivars = ()]
    struct Stage;

    unsafe impl NSObjectProtocol for Stage {}

    impl Stage {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(isOpaque))]
        fn opaque(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: NSRect) {
            let (c, b) = (colors(), self.bounds());
            c.paper.setFill();
            NSRectFill(b);
            c.line.setFill();
            NSRectFill(NSRect::new(NSPoint::new(0.0, FOOT), NSSize::new(b.size.width, 1.0)));
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, s: NSSize) {
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), setFrameSize: s] };
            arrange();
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let flags = e.modifierFlags();
            if flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option) {
                return;
            }
            let chars = e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            if let Some(k) = key(e.keyCode(), &chars) {
                run(k);
            }
        }

        /// Copy and Save, and the keys that zoom, are the picture's while it is up.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, e: &NSEvent) -> Bool {
            let flags = e.modifierFlags().intersection(NSEventModifierFlags::DeviceIndependentFlagsMask);
            if !flags.contains(NSEventModifierFlags::Command) || flags.intersects(NSEventModifierFlags::Control | NSEventModifierFlags::Option) {
                return Bool::NO;
            }
            let chars = e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            match &*chars {
                "c" | "C" => run(Key::Copy),
                "s" | "S" => run(Key::Save),
                "+" | "=" => run(Key::In),
                "-" => run(Key::Out),
                "0" => run(Key::Fit),
                _ => return Bool::NO,
            }
            Bool::YES
        }

        #[unsafe(method(previous:))]
        fn previous(&self, _s: Option<&AnyObject>) {
            run(Key::Previous);
        }

        #[unsafe(method(next:))]
        fn next(&self, _s: Option<&AnyObject>) {
            run(Key::Next);
        }

        #[unsafe(method(zoomIn:))]
        fn zoom_in(&self, _s: Option<&AnyObject>) {
            run(Key::In);
        }

        #[unsafe(method(zoomOut:))]
        fn zoom_out(&self, _s: Option<&AnyObject>) {
            run(Key::Out);
        }

        #[unsafe(method(fitWindow:))]
        fn fit_window(&self, _s: Option<&AnyObject>) {
            run(Key::Fit);
        }

        #[unsafe(method(copyIt:))]
        fn copy_it(&self, _s: Option<&AnyObject>) {
            run(Key::Copy);
        }

        #[unsafe(method(saveIt:))]
        fn save_it(&self, s: Option<&AnyObject>) {
            // A diagram can be saved two ways, so the button asks which.
            let Some(l) = current() else { return };
            if matches!(l.items.get(l.at.get()).map(|d| &d.kind), Some(Kind::Diagram(..))) {
                let m = NSMenu::new(self.mtm());
                for (title, action) in [("Save as SVG…", sel!(saveSvg:)), ("Save as PNG…", sel!(savePng:))] {
                    // SAFETY: the stage implements both actions and lives as long as the menu.
                    unsafe {
                        let i = m.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(action), ns_string!(""));
                        i.setTarget(Some(self));
                    }
                }
                let at = s.and_then(|b| b.downcast_ref::<NSView>()).map_or(NSPoint::ZERO, |b| NSPoint::new(0.0, b.bounds().size.height + 2.0));
                m.popUpMenuPositioningItem_atLocation_inView(None, at, s.and_then(|b| b.downcast_ref::<NSView>()));
            } else {
                run(Key::Save);
            }
        }

        #[unsafe(method(saveSvg:))]
        fn save_svg(&self, _s: Option<&AnyObject>) {
            save_diagram(false);
        }

        #[unsafe(method(savePng:))]
        fn save_png(&self, _s: Option<&AnyObject>) {
            save_diagram(true);
        }

        #[unsafe(method(previewIt:))]
        fn preview_it(&self, _s: Option<&AnyObject>) {
            run(Key::Preview);
        }

        #[unsafe(method(done:))]
        fn done(&self, _s: Option<&AnyObject>) {
            run(Key::Done);
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _s: Option<&AnyObject>) {
            run(Key::Done);
        }
    }
);

fn button(mtm: MainThreadMarker, title: &str, tip: &str, action: Sel, to: &Stage) -> Retained<NSButton> {
    // SAFETY: the target implements the action and lives as long as the button.
    let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), Some(to), Some(action), mtm) };
    b.setControlSize(NSControlSize::Small);
    b.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    b.setToolTip(Some(&NSString::from_str(tip)));
    // The keys stay with the picture.
    b.setRefusesFirstResponder(true);
    b
}

/// Looks closely at the picture or diagram at a line and a number on it.
pub fn start(page: &Rc<Page>, line: usize, object: usize) {
    let (items, _) = page.view.drawings();
    if let Some(at) = items.iter().position(|d| d.line == line && d.object == object) {
        open(page, items, at);
    }
}

/// Looks closely at the one the caret is on, or else the first in view.
pub fn start_here(page: &Rc<Page>) {
    let (items, at) = page.view.drawings();
    if !items.is_empty() {
        open(page, items, at);
    }
}

fn open(page: &Rc<Page>, items: Vec<Drawing>, at: usize) {
    stop();
    let mtm = page.view.mtm();
    let Some(content) = page.window.contentView() else { return };
    let frame = content.bounds();
    let stage = {
        let v = Stage::alloc(mtm).set_ivars(());
        // SAFETY: a plain initialiser of the superclass.
        let v: Retained<Stage> = unsafe { msg_send![super(v), initWithFrame: frame] };
        v
    };
    stage.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);

    let scroll = {
        let v = Lens::alloc(mtm).set_ivars(());
        // SAFETY: a plain initialiser of the superclass.
        let v: Retained<Lens> = unsafe { msg_send![super(v), initWithFrame: NSRect::ZERO] };
        v
    };
    let clip = {
        let v = Gaze::alloc(mtm).set_ivars(());
        // SAFETY: a plain initialiser of the superclass.
        let v: Retained<Gaze> = unsafe { msg_send![super(v), initWithFrame: NSRect::ZERO] };
        v
    };
    scroll.setContentView(&clip);
    scroll.setBorderType(NSBorderType::NoBorder);
    scroll.setDrawsBackground(true);
    scroll.setBackgroundColor(&colors().paper);
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setAllowsMagnification(true);
    let canvas = Canvas::new(mtm);
    canvas.setAccessibilityElement(true);
    // SAFETY: the role is a constant exported by AppKit.
    canvas.setAccessibilityRole(Some(unsafe { NSAccessibilityImageRole }));
    scroll.setDocumentView(Some(&canvas));
    stage.addSubview(&scroll);

    let caption = NSTextField::labelWithString(ns_string!(""), mtm);
    caption.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    caption.setTextColor(Some(&colors().soft));
    caption.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    caption.setSelectable(false);
    stage.addSubview(&caption);

    let buttons: Vec<_> = [
        ("←", "Previous picture", sel!(previous:)),
        ("→", "Next picture", sel!(next:)),
        ("−", "Zoom out", sel!(zoomOut:)),
        ("+", "Zoom in", sel!(zoomIn:)),
        ("Fit", "Fit the window", sel!(fitWindow:)),
        ("Copy", "Copy the picture", sel!(copyIt:)),
        ("Save…", "Save the picture", sel!(saveIt:)),
        ("Open in Preview", "Open in Preview", sel!(previewIt:)),
        ("Done", "Back to the text", sel!(done:)),
    ]
    .into_iter()
    .map(|(t, tip, a)| {
        let b = button(mtm, t, tip, a, &stage);
        stage.addSubview(&b);
        b
    })
    .collect();

    let look = Rc::new(Look {
        page: Rc::downgrade(page),
        items,
        at: Cell::new(at),
        stage: stage.clone(),
        scroll,
        canvas,
        caption,
        buttons,
        was: page.window.firstResponder(),
        shown: RefCell::new(None),
        fitted: Cell::new(0.0),
    });
    content.addSubview(&stage);
    LOOK.set(Some(look.clone()));
    arrange();
    // The one asked for may not be readable; the next that is comes instead.
    let n = look.items.len();
    let shown = (0..n).map(|i| (at + i) % n).find(|i| show(&look, *i));
    if shown.is_none() {
        stop();
        return;
    }
    page.window.makeFirstResponder(Some(&stage));
    stage.setNeedsDisplay(true);
}

pub fn stop() {
    let Some(l) = LOOK.take() else { return };
    l.stage.removeFromSuperview();
    if let Some(p) = l.page.upgrade() {
        p.window.makeFirstResponder(l.was.as_deref());
    }
}

pub fn stop_if(page: &Page) {
    if current().and_then(|l| l.page.upgrade()).is_some_and(|p| p.id == page.id) {
        stop();
    }
}

/// Reads a picture for looking closely: in its own pixels, as far as memory allows.
fn load(k: &Kind) -> Option<Shown> {
    match k {
        Kind::Picture(p) => {
            let (image, size) = pictures::large(p)?;
            Some(Shown { image, size, crisp: pictures::raster(p) })
        }
        Kind::Diagram(lang, src, dark) => {
            let d = draw::diagram(lang, src, *dark).ok()?;
            Some(Shown { image: d.image.clone(), size: d.size, crisp: false })
        }
    }
}

/// Shows the one at a place of the list. Says whether it could be read.
fn show(l: &Rc<Look>, at: usize) -> bool {
    let Some(item) = l.items.get(at) else { return false };
    let Some(shown) = load(&item.kind) else { return false };
    l.at.set(at);
    *l.canvas.ivars().image.borrow_mut() = Some(shown.image.clone());
    l.canvas.ivars().crisp.set(shown.crisp);
    l.canvas.setFrame(NSRect::new(NSPoint::ZERO, shown.size));
    let size = shown.size;
    l.shown.replace(Some(shown));
    let f = fit_now(l, size);
    set_limits(l, f);
    l.scroll.setMagnification_centeredAtPoint(first(f), NSPoint::new(size.width / 2.0, size.height / 2.0));
    l.fitted.set(l.scroll.magnification());
    l.canvas.setNeedsDisplay(true);
    l.canvas.setAccessibilityLabel(Some(&NSString::from_str(&item.name)));
    l.canvas.window().inspect(|w| w.invalidateCursorRectsForView(&l.canvas));
    caption(l);
    true
}

fn fit_now(l: &Look, image: NSSize) -> f64 {
    fit(l.scroll.frame().size, image)
}

fn set_limits(l: &Look, f: f64) {
    let (lo, hi) = limits(f);
    l.scroll.setMinMagnification(lo);
    l.scroll.setMaxMagnification(hi);
}

/// Puts the parts in their places, and keeps a picture that fitted fitting.
fn arrange() {
    let Some(l) = current() else { return };
    let b = l.stage.bounds();
    l.scroll.setFrame(NSRect::new(NSPoint::new(0.0, FOOT), NSSize::new(b.size.width, (b.size.height - FOOT).max(0.0))));
    // The way on and the caption are on the left. The buttons are on the right, and the ones
    // that the window has no room for go, the zoom ones first; the keys still do their work.
    let (high, nav) = (22.0, 12.0 + 2.0 * 38.0);
    let y = ((FOOT - high) / 2.0).round();
    let wide: Vec<f64> = l.buttons.iter().map(|b| b.fittingSize().width.max(30.0)).collect();
    let mut shown = [false; 9];
    let mut used = 12.0;
    for i in [8, 6, 5, 7, 4, 3, 2] {
        if b.size.width - used - wide[i] - 6.0 < nav + 8.0 {
            break;
        }
        shown[i] = true;
        used += wide[i] + if i == 5 { 14.0 } else { 6.0 };
    }
    let mut x = b.size.width - 12.0;
    for i in [8, 7, 6, 5, 4, 3, 2] {
        l.buttons[i].setHidden(!shown[i]);
        if shown[i] {
            x -= wide[i];
            l.buttons[i].setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(wide[i], high)));
            x -= if i == 5 { 14.0 } else { 6.0 };
        }
    }
    let mut left = 12.0;
    for i in [0, 1] {
        l.buttons[i].setFrame(NSRect::new(NSPoint::new(left, y), NSSize::new(34.0, high)));
        left += 38.0;
    }
    let room = x - left - 6.0;
    l.caption.setHidden(room < 60.0);
    l.caption.setFrame(NSRect::new(NSPoint::new(left + 6.0, y + 2.0), NSSize::new(room.max(0.0), 16.0)));
    let Some(size) = l.shown.borrow().as_ref().map(|s| s.size) else { return };
    let f = fit_now(&l, size);
    let was_fitted = (l.scroll.magnification() - l.fitted.get()).abs() < 1e-6;
    set_limits(&l, f);
    if was_fitted {
        l.scroll.setMagnification_centeredAtPoint(first(f), NSPoint::new(size.width / 2.0, size.height / 2.0));
        l.fitted.set(l.scroll.magnification());
    }
    caption(&l);
}

/// The words at the foot: which one, its name and the zoom.
fn caption(l: &Look) {
    let n = l.items.len();
    let at = l.at.get();
    let name = l.items.get(at).map_or("", |d| d.name.as_str());
    let zoom = percent(l.scroll.magnification());
    let words = if n > 1 { format!("{} of {n}  ·  {name}  ·  {zoom}%", at + 1) } else { format!("{name}  ·  {zoom}%") };
    l.caption.setStringValue(&NSString::from_str(&words));
    l.buttons[0].setEnabled(at > 0);
    l.buttons[1].setEnabled(at + 1 < n);
    let (m, lo, hi) = (l.scroll.magnification(), l.scroll.minMagnification(), l.scroll.maxMagnification());
    l.buttons[2].setEnabled(m > lo + 1e-6);
    l.buttons[3].setEnabled(m < hi - 1e-6);
}

fn scroll_to(l: &Look, want: NSPoint) {
    let clip = l.scroll.contentView();
    let r = clip.constrainBoundsRect(NSRect::new(want, clip.bounds().size));
    clip.scrollToPoint(r.origin);
    l.scroll.reflectScrolledClipView(&clip);
}

/// Zooms to `m`, keeping the place at `anchor` (in the window) where it is, or the middle.
fn zoom_to(l: &Look, m: f64, anchor: Option<NSPoint>) {
    let clip = l.scroll.contentView();
    let (old, b) = (l.scroll.magnification().max(0.001), clip.bounds());
    let m = m.clamp(l.scroll.minMagnification(), l.scroll.maxMagnification());
    let at = match anchor {
        Some(w) => clip.convertPoint_fromView(w, None),
        None => NSPoint::new(b.origin.x + b.size.width / 2.0, b.origin.y + b.size.height / 2.0),
    };
    // Where the place is in the window, counted from the corner of the page.
    let off = NSPoint::new((at.x - b.origin.x) * old, (at.y - b.origin.y) * old);
    l.scroll.setMagnification(m);
    scroll_to(l, NSPoint::new(at.x - off.x / m, at.y - off.y / m));
    caption(l);
}

fn wheel(l: &Look, dy: f64, precise: bool, at: Option<NSPoint>) {
    zoom_to(l, l.scroll.magnification() * wheel_factor(dy, precise), at);
}

/// A double-click goes to the actual size at that place, and back to filling the window.
fn toggle(l: &Look, at: NSPoint) {
    let m = l.scroll.magnification();
    if (m - l.fitted.get()).abs() < 1e-6 && (1.0 - m).abs() > 1e-6 {
        zoom_to(l, 1.0, Some(at));
    } else {
        fit_window(l);
    }
}

fn fit_window(l: &Look) {
    let size = l.shown.borrow().as_ref().map_or(NSSize::new(1.0, 1.0), |s| s.size);
    let f = fit_now(l, size);
    set_limits(l, f);
    l.scroll.setMagnification_centeredAtPoint(first(f), NSPoint::new(size.width / 2.0, size.height / 2.0));
    l.fitted.set(l.scroll.magnification());
    caption(l);
}

/// Goes to the next readable one in a direction; stays if there is none.
fn go(l: &Rc<Look>, by: isize) {
    let n = l.items.len();
    let mut at = l.at.get();
    loop {
        let to = moved(at, n, by);
        if to == at {
            return;
        }
        if show(l, to) {
            return;
        }
        at = to;
    }
}

pub fn run(k: Key) {
    let Some(l) = current() else { return };
    let m = l.scroll.magnification();
    match k {
        Key::Previous => go(&l, -1),
        Key::Next => go(&l, 1),
        Key::In => zoom_to(&l, m * STEP, None),
        Key::Out => zoom_to(&l, m / STEP, None),
        Key::Fit => fit_window(&l),
        Key::Actual => zoom_to(&l, 1.0, None),
        Key::Copy => {
            copy(&l);
        }
        Key::Save => save(&l),
        Key::Preview => {
            if let Err(e) = preview(&l, true) {
                crate::app::alert("The picture can’t be opened in Preview.", &format!("{e}."));
            }
        }
        Key::Done => stop(),
    }
}

fn board() -> Retained<NSPasteboard> {
    let b = crate::commands::board();
    b.clearContents();
    b
}

/// The diagram shown, as a PNG on the light paper.
fn diagram_png(l: &Look) -> std::io::Result<Vec<u8>> {
    let Some(Kind::Diagram(lang, src, _)) = l.items.get(l.at.get()).map(|d| d.kind.clone()) else { return Err(std::io::Error::other("it is not a diagram")) };
    let d = draw::diagram(&lang, &src, false).map_err(std::io::Error::other)?;
    Page::diagram_png(&d)
}

/// The picture shown, as a PNG.
fn picture_png(l: &Look) -> std::io::Result<Vec<u8>> {
    if matches!(l.items.get(l.at.get()).map(|d| &d.kind), Some(Kind::Diagram(..))) {
        return diagram_png(l);
    }
    let tiff = l.shown.borrow().as_ref().and_then(|s| s.image.TIFFRepresentation());
    tiff.and_then(|t| pictures::png(&t)).ok_or_else(|| std::io::Error::other("the picture can’t be made"))
}

/// Puts the picture or diagram on the pasteboard. Says what was copied.
fn copy(l: &Look) -> &'static str {
    match l.items.get(l.at.get()).map(|d| &d.kind) {
        Some(Kind::Diagram(..)) => {
            let Ok(png) = diagram_png(l) else { return "nothing" };
            // SAFETY: the type name is a constant exported by AppKit.
            board().setData_forType(Some(&NSData::with_bytes(&png)), unsafe { NSPasteboardTypePNG });
            "diagram"
        }
        Some(Kind::Picture(_)) => {
            let Some(image) = l.shown.borrow().as_ref().map(|s| s.image.clone()) else { return "nothing" };
            board().writeObjects(&NSArray::from_retained_slice(&[ProtocolObject::from_retained(image)]));
            "picture"
        }
        None => "nothing",
    }
}

/// Asks where, then saves a copy of the picture. A diagram asks by its own menu.
fn save(l: &Rc<Look>) {
    let Some(item) = l.items.get(l.at.get()) else { return };
    let Some(page) = l.page.upgrade() else { return };
    if matches!(item.kind, Kind::Diagram(..)) {
        save_diagram(true);
        return;
    }
    let name = match &item.kind {
        Kind::Picture(Place::File(f)) => f.file_name().map_or_else(|| "Picture.png".into(), |n| n.to_string_lossy().into_owned()),
        _ => "Picture.png".into(),
    };
    let panel = NSSavePanel::savePanel(page.view.mtm());
    panel.setNameFieldStringValue(&NSString::from_str(&name));
    panel.setCanCreateDirectories(true);
    panel.setExtensionHidden(false);
    if !page.is_draft()
        && let Some(d) = page.path().parent()
    {
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&d.to_string_lossy()))));
    }
    if panel.runModal() != NSModalResponseOK {
        return;
    }
    let Some(to) = panel.URL().and_then(|u| u.path()) else { return };
    if let Err(e) = save_to(l, Path::new(&to.to_string())) {
        crate::app::alert("The picture can’t be saved.", &format!("{e}."));
    }
}

/// Writes the picture to a file: the picture's own file, byte for byte, or else as a PNG.
fn save_to(l: &Look, to: &Path) -> std::io::Result<()> {
    match l.items.get(l.at.get()).map(|d| &d.kind) {
        Some(Kind::Picture(Place::File(f))) => catchword::doc::write_new(to, &std::fs::read(f)?, true),
        _ => catchword::doc::write_new(to, &picture_png(l)?, true),
    }
}

fn save_diagram(png: bool) {
    let Some(l) = current() else { return };
    let Some(page) = l.page.upgrade() else { return };
    if let Some(Kind::Diagram(lang, src, _)) = l.items.get(l.at.get()).map(|d| d.kind.clone()) {
        page.diagram.replace(Some((lang, src)));
        page.save_diagram(png);
    }
}

/// The file to hand to Preview: the picture's own, or one made for it.
fn preview_file(l: &Look) -> std::io::Result<PathBuf> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    if let Some(Kind::Picture(Place::File(f))) = l.items.get(l.at.get()).map(|d| &d.kind)
        && f.is_file()
        && !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        return Ok(f.clone());
    }
    let png = picture_png(l)?;
    let name = l.items.get(l.at.get()).map_or("picture", |d| d.name.as_str());
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(40).collect();
    let to = std::env::temp_dir().join(format!("catchword-{}-{}-{safe}.png", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&to)?.write_all(&png)?;
    Ok(to)
}

/// Opens the picture in Preview, or the Mac's own app for it when there is no Preview. Says which file.
fn preview(l: &Look, launch: bool) -> std::io::Result<PathBuf> {
    let file = preview_file(l)?;
    if !launch {
        return Ok(file);
    }
    let ws = NSWorkspace::sharedWorkspace();
    let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
    match ws.URLForApplicationWithBundleIdentifier(ns_string!("com.apple.Preview")) {
        Some(app) => ws.openURLs_withApplicationAtURL_configuration_completionHandler(&NSArray::from_retained_slice(&[url]), &app, &NSWorkspaceOpenConfiguration::configuration(), None),
        None => {
            ws.openURL(&url);
        }
    }
    Ok(file)
}

/// What the test script reads.
#[cfg(feature = "dev")]
pub fn said() -> String {
    let Some(l) = current() else { return "looking=false".into() };
    let Some(d) = l.items.get(l.at.get()) else { return "looking=true".into() };
    let kind = match d.kind {
        Kind::Picture(_) => "picture",
        Kind::Diagram(..) => "diagram",
    };
    let size = l.shown.borrow().as_ref().map_or(NSSize::ZERO, |s| s.size);
    let clip = l.scroll.contentView().bounds();
    let f = fit_now(&l, size);
    format!(
        "looking=true item={} of={} kind={kind} name={:?} size={}x{} zoom={}% fit={}% min={}% max={}% view={}x{} origin={:.0},{:.0} prev={} next={}",
        l.at.get() + 1,
        l.items.len(),
        d.name,
        size.width.round(),
        size.height.round(),
        percent(l.scroll.magnification()),
        percent(first(f)),
        percent(l.scroll.minMagnification()),
        percent(l.scroll.maxMagnification()),
        clip.size.width.round(),
        clip.size.height.round(),
        clip.origin.x,
        clip.origin.y,
        l.buttons[0].isEnabled(),
        l.buttons[1].isEnabled()
    )
}

/// A real key on the picture, for the test script: `lookkey cmd c`.
#[cfg(feature = "dev")]
pub fn key_event(rest: &str) {
    let Some(l) = current() else { return };
    let mut flags = NSEventModifierFlags::empty();
    let mut name = "";
    for w in rest.split_whitespace() {
        match w {
            "cmd" => flags |= NSEventModifierFlags::Command,
            "shift" => flags |= NSEventModifierFlags::Shift,
            k => name = k,
        }
    }
    let (ch, code) = match name {
        "left" => ('\u{F702}', 123),
        "right" => ('\u{F703}', 124),
        "up" => ('\u{F700}', 126),
        "down" => ('\u{F701}', 125),
        "escape" => ('\u{1b}', 53),
        "space" => (' ', 49),
        "return" => ('\r', 36),
        "plus" => ('+', 24),
        "equals" => ('=', 24),
        "minus" => ('-', 27),
        "zero" => ('0', 29),
        "one" => ('1', 18),
        "c" => ('c', 8),
        "s" => ('s', 1),
        "p" => ('p', 35),
        _ => panic!("no key {name}"),
    };
    let c = NSString::from_str(&ch.to_string());
    let Some(w) = l.stage.window() else { return };
    let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::ZERO,
        flags,
        NSProcessInfo::processInfo().systemUptime(),
        w.windowNumber(),
        None,
        &c,
        &c,
        false,
        code,
    );
    let Some(e) = e else { return };
    // As the app does: a key with Command is offered to the views first.
    if flags.contains(NSEventModifierFlags::Command) && l.stage.performKeyEquivalent(&e) {
        return;
    }
    l.stage.keyDown(&e);
}

/// A wheel of the mouse or the trackpad, for the test script: `lookwheel 3 mouse`, `lookwheel 40 trackpad cmd`.
#[cfg(feature = "dev")]
pub fn wheel_event(rest: &str) {
    let Some(l) = current() else { return };
    let w: Vec<&str> = rest.split_whitespace().collect();
    let dy: f64 = w.first().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    let precise = w.get(1) == Some(&"trackpad");
    if wheel_zooms(precise, w.contains(&"cmd")) {
        let b = l.scroll.bounds();
        wheel(&l, dy, precise, Some(l.scroll.convertPoint_toView(NSPoint::new(b.size.width / 2.0, b.size.height / 2.0), None)));
    } else {
        // A trackpad that only scrolls moves the page.
        let o = l.scroll.contentView().bounds().origin;
        scroll_to(&l, NSPoint::new(o.x, o.y - dy / l.scroll.magnification().max(0.001)));
    }
}

/// A drag of the picture by the pointer, for the test script: `lookdrag -200 100`.
#[cfg(feature = "dev")]
pub fn drag_event(rest: &str) {
    let Some(l) = current() else { return };
    let d: Vec<f64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let (Some(w), [dx, dy]) = (l.stage.window(), &d[..]) else { return };
    let event = |t: NSEventType, at: NSPoint| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            t,
            at,
            NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),
            w.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
    };
    let from = l.canvas.convertPoint_toView(NSPoint::new(l.canvas.bounds().size.width / 2.0, l.canvas.bounds().size.height / 2.0), None);
    let (Some(down), Some(drag)) = (event(NSEventType::LeftMouseDown, from), event(NSEventType::LeftMouseDragged, NSPoint::new(from.x + dx, from.y + dy))) else { return };
    l.canvas.mouseDown(&down);
    l.canvas.mouseDragged(&drag);
}

/// A double-click on the picture, for the test script.
#[cfg(feature = "dev")]
pub fn double_click(_rest: &str) {
    let Some(l) = current() else { return };
    let Some(w) = l.stage.window() else { return };
    let b = l.scroll.frame();
    let at = l.stage.convertPoint_toView(NSPoint::new(b.size.width / 2.0, b.origin.y + b.size.height / 2.0), None);
    let Some(e) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDown,
        at,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        w.windowNumber(),
        None,
        0,
        2,
        1.0,
    ) else {
        return;
    };
    l.canvas.mouseDown(&e);
}

/// A pinch, for the test script: the scroll view's own magnify gesture cannot be made by a script, so this asks for the zoom it would end in.
#[cfg(feature = "dev")]
pub fn pinch(factor: f64) {
    if let Some(l) = current() {
        zoom_to(&l, l.scroll.magnification() * factor, None);
    }
}

/// A press of a button by its title, for the test script.
#[cfg(feature = "dev")]
pub fn press(title: &str) -> bool {
    let Some(l) = current() else { return false };
    let Some(b) = l.buttons.iter().find(|b| b.title().to_string() == title) else { return false };
    // SAFETY: a plain click on a button of ours, with no sender.
    unsafe { b.performClick(None) };
    true
}

#[cfg(feature = "dev")]
pub fn copy_said() -> String {
    current().map_or("nothing".into(), |l| copy(&l).into())
}

/// The kinds on the pasteboard, and how large the PNG is, for the test script.
#[cfg(feature = "dev")]
pub fn board_said() -> String {
    let b = crate::commands::board();
    let types: Vec<String> = b.types().map(|t| t.iter().map(|t| t.to_string()).collect()).unwrap_or_default();
    // SAFETY: the type name is a constant exported by AppKit.
    let png = b.dataForType(unsafe { NSPasteboardTypePNG }).map(|d| d.length());
    format!("types={types:?} png_bytes={png:?}")
}

#[cfg(feature = "dev")]
pub fn save_said(to: &str) -> String {
    current().map_or("nothing".into(), |l| format!("{:?}", save_to(&l, Path::new(to)).map_err(|e| e.to_string())))
}

#[cfg(feature = "dev")]
pub fn preview_said(launch: bool) -> String {
    current().map_or("nothing".into(), |l| format!("{:?}", preview(&l, launch).map_err(|e| e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: f64, h: f64) -> NSSize {
        NSSize::new(w, h)
    }

    #[test]
    fn the_arrows_go_on_and_escape_leaves() {
        assert_eq!(key(124, ""), Some(Key::Next));
        assert_eq!(key(125, ""), Some(Key::Next));
        assert_eq!(key(123, ""), Some(Key::Previous));
        assert_eq!(key(126, ""), Some(Key::Previous));
        assert_eq!(key(53, ""), Some(Key::Done));
        assert_eq!(key(49, " "), Some(Key::Done));
        assert_eq!(key(0, "x"), None);
    }

    #[test]
    fn keys_zoom_and_act() {
        assert_eq!(key(24, "+"), Some(Key::In));
        assert_eq!(key(24, "="), Some(Key::In));
        assert_eq!(key(27, "-"), Some(Key::Out));
        assert_eq!(key(29, "0"), Some(Key::Fit));
        assert_eq!(key(18, "1"), Some(Key::Actual));
        assert_eq!(key(8, "c"), Some(Key::Copy));
        assert_eq!(key(1, "s"), Some(Key::Save));
        assert_eq!(key(35, "p"), Some(Key::Preview));
    }

    #[test]
    fn a_picture_fits_the_room_it_has() {
        // A wide picture is bound by the width, a tall one by the height.
        let f = fit(size(1000.0, 800.0), size(1920.0, 1080.0));
        assert!((f - 960.0 / 1920.0).abs() < 1e-9);
        let f = fit(size(1000.0, 800.0), size(500.0, 2000.0));
        assert!((f - 760.0 / 2000.0).abs() < 1e-9);
        // A window with no room does not make the zoom nothing or infinite.
        assert!(fit(size(0.0, 0.0), size(100.0, 100.0)) > 0.0);
        assert!(fit(size(500.0, 500.0), size(0.0, 0.0)).is_finite());
    }

    #[test]
    fn a_small_picture_is_not_blown_up_without_end() {
        assert_eq!(first(0.4), 0.4);
        assert_eq!(first(3.0), 3.0);
        assert_eq!(first(40.0), BLOWN);
    }

    #[test]
    fn the_zoom_can_reach_the_actual_size_and_far_in() {
        let (lo, hi) = limits(0.25);
        assert_eq!(lo, 0.25);
        assert!(hi >= 32.0);
        // A small picture can still go down to its own size.
        let (lo, hi) = limits(5.0);
        assert_eq!(lo, 1.0);
        assert!(hi >= 20.0);
    }

    #[test]
    fn the_next_picture_stops_at_the_ends() {
        assert_eq!(moved(0, 3, 1), 1);
        assert_eq!(moved(2, 3, 1), 2);
        assert_eq!(moved(0, 3, -1), 0);
        assert_eq!(moved(1, 3, -1), 0);
        assert_eq!(moved(0, 0, 1), 0);
    }

    #[test]
    fn a_mouse_wheel_zooms_and_a_trackpad_scrolls() {
        assert!(wheel_zooms(false, false));
        assert!(!wheel_zooms(true, false));
        assert!(wheel_zooms(true, true));
        assert!(wheel_factor(3.0, false) > 1.0);
        assert!(wheel_factor(-3.0, false) < 1.0);
        assert!(wheel_factor(10.0, true) > 1.0);
        // A wild delta does not zoom without end.
        assert!(wheel_factor(1e9, false) < 3.0);
        assert_eq!(percent(1.5), 150);
    }
}
