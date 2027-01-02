//! Drives the real window from a script, with real events, for testing.
//! `CATCHWORD_SCRIPT=file catchword`. Built only with `--features dev`.

use crate::app::{self, pages};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

/// A drop the script posts, since a real drag cannot be started from here.
struct Dropped {
    window: Retained<NSWindow>,
    board: Retained<NSPasteboard>,
    at: NSPoint,
}

define_class!(
    // SAFETY: NSObject may be subclassed; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWDropped"]
    #[ivars = Dropped]
    struct FakeDrag;

    unsafe impl NSObjectProtocol for FakeDrag {}

    unsafe impl NSDraggingInfo for FakeDrag {
        #[unsafe(method_id(draggingDestinationWindow))]
        fn window(&self) -> Option<Retained<NSWindow>> {
            Some(self.ivars().window.clone())
        }

        #[unsafe(method(draggingSourceOperationMask))]
        fn mask(&self) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingLocation))]
        fn location(&self) -> NSPoint {
            self.ivars().at
        }

        #[unsafe(method(draggedImageLocation))]
        fn image_location(&self) -> NSPoint {
            self.ivars().at
        }

        #[unsafe(method_id(draggedImage))]
        fn image(&self) -> Option<Retained<NSImage>> {
            None
        }

        #[unsafe(method_id(draggingPasteboard))]
        fn board(&self) -> Retained<NSPasteboard> {
            self.ivars().board.clone()
        }

        #[unsafe(method_id(draggingSource))]
        fn source(&self) -> Option<Retained<AnyObject>> {
            None
        }

        #[unsafe(method(draggingSequenceNumber))]
        fn sequence(&self) -> NSInteger {
            1
        }

        #[unsafe(method(slideDraggedImageTo:))]
        fn slide(&self, _p: NSPoint) {}

        #[unsafe(method_id(namesOfPromisedFilesDroppedAtDestination:))]
        fn promised(&self, _u: &NSURL) -> Option<Retained<NSArray<NSString>>> {
            Some(NSArray::new())
        }

        #[unsafe(method(draggingFormation))]
        fn formation(&self) -> NSDraggingFormation {
            NSDraggingFormation::Default
        }

        #[unsafe(method(setDraggingFormation:))]
        fn set_formation(&self, _f: NSDraggingFormation) {}

        #[unsafe(method(animatesToDestination))]
        fn animates(&self) -> bool {
            false
        }

        #[unsafe(method(setAnimatesToDestination:))]
        fn set_animates(&self, _a: bool) {}

        #[unsafe(method(numberOfValidItemsForDrop))]
        fn valid(&self) -> NSInteger {
            1
        }

        #[unsafe(method(setNumberOfValidItemsForDrop:))]
        fn set_valid(&self, _n: NSInteger) {}

        #[unsafe(method(springLoadingHighlight))]
        fn spring(&self) -> NSSpringLoadingHighlight {
            NSSpringLoadingHighlight::None
        }

        #[unsafe(method(resetSpringLoading))]
        fn reset_spring(&self) {}

        #[unsafe(method(enumerateDraggingItemsWithOptions:forView:classes:searchOptions:usingBlock:))]
        fn enumerate(
            &self,
            _opts: NSDraggingItemEnumerationOptions,
            _view: Option<&NSView>,
            _classes: &NSArray<objc2::runtime::AnyClass>,
            _search: &NSDictionary<NSPasteboardReadingOptionKey, AnyObject>,
            _block: &block2::DynBlock<dyn Fn(NonNull<NSDraggingItem>, NSInteger, NonNull<objc2::runtime::Bool>)>,
        ) {
        }
    }
);

fn fake_drag(mtm: objc2::MainThreadMarker, w: &NSWindow, at: NSPoint, fill: impl FnOnce(&NSPasteboard)) -> Retained<FakeDrag> {
    let board = NSPasteboard::pasteboardWithUniqueName();
    fill(&board);
    let d = FakeDrag::alloc(mtm).set_ivars(Dropped { window: w.retain(), board, at });
    // SAFETY: a plain initialiser of the superclass.
    unsafe { msg_send![super(d), init] }
}

fn view_char(v: &crate::editor::TextView, whole: usize) -> usize {
    whole.saturating_sub(v.core().here.borrow().unit)
}

thread_local! {
    static HOW: std::cell::Cell<(bool, i64)> = const { std::cell::Cell::new((true, 0)) };
    static STEPS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
}

/// Says where an exception of the Mac's own comes from; AppKit catches most.
fn tell_exceptions() {
    use objc2::runtime::AnyObject;
    use std::sync::atomic::{AtomicU32, Ordering};
    unsafe extern "C" {
        fn objc_setExceptionPreprocessor(f: extern "C" fn(*mut AnyObject) -> *mut AnyObject) -> *const std::ffi::c_void;
    }
    extern "C" fn tell(e: *mut AnyObject) -> *mut AnyObject {
        static N: AtomicU32 = AtomicU32::new(0);
        if N.fetch_add(1, Ordering::Relaxed) == 0 {
            println!("exception from");
            for l in objc2_foundation::NSThread::callStackSymbols().iter() {
                println!("{l}");
            }
        }
        e
    }
    // SAFETY: the function has the type the runtime asks for and lives as long.
    unsafe { objc_setExceptionPreprocessor(tell) };
}

/// The find pasteboard of a test build: the words to find are shared by all
/// apps, and a test must not change what the person last looked for.
pub const FIND: &str = "catchword-dev-find";

/// Every find pasteboard asked for in this process, the find bar's own
/// included, is the test build's.
fn own_find_board() {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use std::sync::OnceLock;
    unsafe extern "C" {
        fn class_getClassMethod(c: *const AnyClass, s: Sel) -> *mut std::ffi::c_void;
        fn method_setImplementation(m: *mut std::ffi::c_void, i: Imp) -> Option<Imp>;
    }
    type Named = unsafe extern "C-unwind" fn(*const AnyClass, Sel, *const NSString) -> *mut AnyObject;
    static OLD: OnceLock<Named> = OnceLock::new();
    unsafe extern "C-unwind" fn named(c: *const AnyClass, s: Sel, name: *const NSString) -> *mut AnyObject {
        // SAFETY: the name is an NSString or nil, as the method is declared.
        let find = unsafe { name.as_ref() }.is_some_and(|n| n.isEqualToString(unsafe { NSPasteboardNameFind }));
        let ours = NSString::from_str(FIND);
        let name = if find { Retained::as_ptr(&ours) } else { name };
        // SAFETY: the old implementation, called as it was before.
        unsafe { OLD.get().unwrap()(c, s, name) }
    }
    let sel = objc2::sel!(pasteboardWithName:);
    // SAFETY: the method exists on NSPasteboard, and the new one has its type.
    unsafe {
        let m = class_getClassMethod(<NSPasteboard as objc2::ClassType>::class(), sel);
        assert!(!m.is_null());
        let new: Imp = std::mem::transmute::<Named, Imp>(named);
        let old = method_setImplementation(m, new).unwrap();
        OLD.set(std::mem::transmute::<Imp, Named>(old)).ok();
    }
}

thread_local! {
    /// Answers for the asks still to come: a button, from 1, and words for its field.
    static ANSWERS: RefCell<VecDeque<(isize, String)>> = RefCell::default();
    /// Where to keep a picture of the next ask.
    static ASK_SHOT: RefCell<Option<String>> = RefCell::default();
}

/// Answers an ask from the script: says what it asks, keeps a picture of it
/// if one was asked for, and presses the button the script names.
pub fn answer_ask(a: &NSAlert) -> Option<NSModalResponse> {
    std::env::var_os("CATCHWORD_SCRIPT")?;
    let buttons: Vec<String> = a.buttons().iter().map(|b| b.title().to_string()).collect();
    println!("ASK {:?} | {:?} | {buttons:?}", a.messageText().to_string(), a.informativeText().to_string());
    let (n, words) = ANSWERS.with_borrow_mut(VecDeque::pop_front).unwrap_or_else(|| {
        println!("no answer: the last button");
        (buttons.len().max(1) as isize, String::new())
    });
    if let Some(f) = a.accessoryView().and_then(|v| v.downcast::<NSTextField>().ok())
        && !words.is_empty()
    {
        f.setStringValue(&NSString::from_str(&words));
    }
    if let Some(path) = ASK_SHOT.take() {
        a.layout();
        let win = a.window();
        win.center();
        win.makeKeyAndOrderFront(None);
        win.display();
        if let Some(c) = win.contentView() {
            // SAFETY: the frame view is only read.
            let f = unsafe { c.superview() }.unwrap_or(c);
            let r = f.bounds();
            if let Some(rep) = f.bitmapImageRepForCachingDisplayInRect(r) {
                f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
                // SAFETY: no properties are passed.
                if let Some(d) = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) } {
                    d.writeToFile_atomically(&NSString::from_str(&path), true);
                }
            }
        }
        win.orderOut(None);
    }
    println!("answered {n}");
    Some(NSAlertFirstButtonReturn + n - 1)
}

/// A folder the script chose, in place of the panel.
pub fn answer_folder(prompt: &str) -> Option<Option<std::path::PathBuf>> {
    std::env::var_os("CATCHWORD_SCRIPT")?;
    let (n, words) = ANSWERS.with_borrow_mut(VecDeque::pop_front).unwrap_or((2, String::new()));
    println!("FOLDER {prompt:?} -> {}", if n == 1 { &words } else { "cancelled" });
    Some((n == 1).then(|| words.into()))
}

pub fn start() -> bool {
    tell_exceptions();
    own_find_board();
    let Ok(f) = std::env::var("CATCHWORD_SCRIPT") else { return false };
    let s = std::fs::read_to_string(f).expect("script");
    NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap()).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    STEPS.set(s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned).collect());
    next(0.05);
    true
}

fn next(wait: f64) {
    let b = block2::RcBlock::new(|_: std::ptr::NonNull<NSTimer>| {
        let Some(s) = STEPS.with_borrow_mut(VecDeque::pop_front) else {
            NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap()).terminate(None);
            return;
        };
        let (cmd, rest) = s.split_once(' ').unwrap_or((&s, ""));
        let wait = step(cmd, rest);
        next(wait);
    });
    // SAFETY: main thread only.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(wait, false, &b) };
}

fn mouse(w: &NSWindow, t: NSEventType, p: NSPoint) -> Retained<NSEvent> {
    mouse_n(w, t, p, 1)
}

fn mouse_n(w: &NSWindow, t: NSEventType, p: NSPoint, clicks: isize) -> Retained<NSEvent> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        t,
        p,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        w.windowNumber(),
        None,
        0,
        clicks,
        1.0,
    )
    .unwrap()
}

fn step(cmd: &str, rest: &str) -> f64 {
    let mtm = objc2::MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    let n = || rest.split_whitespace().map(|x| x.parse::<f64>().unwrap()).collect::<Vec<_>>();
    match cmd {
        "open" => {
            let t = Instant::now();
            app::open(Path::new(rest));
            if let Some(p) = pages().last() {
                p.window.displayIfNeeded();
            }
            println!("opened in {:.0?}", t.elapsed());
            return 0.1;
        }
        "help" => {
            // Help > Markdown Sample, or one of its sections by name.
            app::open_sample((!rest.is_empty()).then_some(rest));
            return 0.4;
        }
        "openurl" => {
            crate::fromweb::open_pasted(rest);
            return 0.1;
        }
        // Answers the ask to correct the links to a renamed note, or takes its picture.
        "relink" => {
            crate::relink::answer(rest == "yes");
            return 0.3;
        }
        "relinkshot" => {
            crate::relink::shot(rest);
            return 0.05;
        }
        "agree" => {
            crate::fromweb::answer(true);
            return 0.2;
        }
        "refuse" => {
            crate::fromweb::answer(false);
            return 0.05;
        }
        "askshot" => {
            crate::fromweb::shot(rest);
            return 0.05;
        }
        "each" => {
            each(Path::new(rest));
            return 0.02;
        }
        "new" => app::new_file(if rest == "tab" { app::Place::Tab } else { app::Place::Window }),
        "wait" => return n()[0] / 1000.0,
        "activate" => {
            // Makes the app the active one, so its caret can be drawn. Only for as long as a script needs.
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            if let Some(p) = pages().last() {
                p.window.makeKeyAndOrderFront(None);
            }
            return 0.4;
        }
        "say" => println!("{rest}"),
        "look" => app::appearance(n()[0] as isize),
        "sh" => {
            std::process::Command::new("sh").args(["-c", rest]).status().unwrap();
        }
        _ => {}
    }
    let Some(p) = pages().last().cloned() else { return 0.02 };
    let (w, v) = (&p.window, &p.view);
    let click = |at: NSPoint| {
        v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
        let q = v.convertPoint_toView(at, None);
        app.postEvent_atStart(&mouse(w, NSEventType::LeftMouseUp, q), false);
        v.mouseDown(&mouse(w, NSEventType::LeftMouseDown, q));
    };
    let send = |s: objc2::runtime::Sel| {
        // SAFETY: scripts name commands that text views have.
        unsafe { NSTextInputClient::doCommandBySelector(&***v, s) }
    };
    match cmd {
        "size" => {
            w.setContentSize(NSSize::new(n()[0], n()[1]));
            p.arrange();
        }
        "tick" => {
            let b = v.box_points();
            let (ch, at) = b[n()[0] as usize];
            println!("box {rest} of {} at char {ch}", b.len());
            click(at);
        }
        "click" => click(v.point_of(n()[0] as usize)),
        "clickat" => {
            // A click at a place in the view, as read off a picture of it: `clickat 115 122`.
            // The page is not scrolled to it first.
            let q = v.convertPoint_toView(NSPoint::new(n()[0], n()[1]), None);
            app.postEvent_atStart(&mouse(w, NSEventType::LeftMouseUp, q), false);
            v.mouseDown(&mouse(w, NSEventType::LeftMouseDown, q));
        }
        "spell" => {
            // SAFETY: the view answers this, as the menu does.
            unsafe { v.toggleContinuousSpellChecking(None) };
            println!("spell continuous={}", v.isContinuousSpellCheckingEnabled());
        }
        "rclick" => {
            // Right-click a whole-file place that is in the view, as a spelling menu would.
            let local = view_char(v, n()[0] as usize);
            let at = v.point_of(local);
            v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
            let q = v.convertPoint_toView(at, None);
            let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::RightMouseDown,
                q,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                w.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .unwrap();
            if let Some(m) = v.menuForEvent(&e) {
                fn walk(m: &NSMenu, path: &str) {
                    m.update();
                    for i in m.itemArray() {
                        println!("menu {path}{}", i.title());
                        if let Some(sub) = i.submenu() {
                            walk(&sub, &format!("{path}{}/", i.title()));
                        }
                    }
                }
                walk(&m, "");
            }
            println!("rclick chosen {:?} of {}", v.chosen(), v.units());
        }
        "droptext" => {
            // Drop text at a whole-file place in the view: `droptext 12 DROPPED`.
            let (at, text) = rest.split_once(' ').unwrap();
            let local = view_char(v, at.parse().unwrap());
            let p = v.convertPoint_toView(v.point_of(local), None);
            let info = fake_drag(mtm, w, p, |b| {
                b.clearContents();
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
            });
            let info: &ProtocolObject<dyn NSDraggingInfo> = ProtocolObject::from_ref(&*info);
            let _: NSDragOperation = unsafe { msg_send![&**v, draggingEntered: info] };
            let _: bool = unsafe { msg_send![&**v, prepareForDragOperation: info] };
            let ok: bool = unsafe { msg_send![&**v, performDragOperation: info] };
            println!("droptext {ok} chosen {:?} of {}", v.chosen(), v.units());
        }
        "dropfile" => {
            // Drop a file at a whole-file place in the view: `dropfile 12 /tmp/dot.png`.
            let (at, path) = rest.split_once(' ').unwrap();
            let local = view_char(v, at.parse().unwrap());
            let p = v.convertPoint_toView(v.point_of(local), None);
            let info = fake_drag(mtm, w, p, |b| {
                b.clearContents();
                let url = NSURL::fileURLWithPath(&NSString::from_str(path));
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&url.absoluteString().unwrap(), unsafe { NSPasteboardTypeFileURL });
            });
            let info: &ProtocolObject<dyn NSDraggingInfo> = ProtocolObject::from_ref(&*info);
            let _: NSDragOperation = unsafe { msg_send![&**v, draggingEntered: info] };
            let _: bool = unsafe { msg_send![&**v, prepareForDragOperation: info] };
            let ok: bool = unsafe { msg_send![&**v, performDragOperation: info] };
            println!("dropfile {ok} chosen {:?} of {}", v.chosen(), v.units());
        }
        "held" => {
            let h = v.in_view();
            println!("held view {:?} of {} units, long={}", h, v.units(), v.is_long());
            println!("storage {} here unit {}", v.storage().length(), v.core().here.borrow().unit);
        }
        "drag" => {
            // Drag from one view character to another, with real mouse events.
            // `drag 20 4000` or `drag 20 foot` to the bottom of the view, then
            // keep the button down so a long file can autoscroll.
            let words: Vec<&str> = rest.split_whitespace().collect();
            let from_ch = words[0].parse::<usize>().unwrap();
            let foot = words.get(1) == Some(&"foot");
            let hold = words.get(2).and_then(|s| s.parse().ok()).unwrap_or(if foot { 40 } else { 0 });
            let start = v.point_of(from_ch);
            v.scrollRectToVisible(NSRect::new(NSPoint::new(start.x - 5.0, start.y - 40.0), NSSize::new(10.0, 80.0)));
            let vis = v.visibleRect();
            let end = if foot {
                NSPoint::new(start.x, vis.origin.y + vis.size.height + 24.0)
            } else {
                let to_ch = n()[1] as usize;
                v.point_of(to_ch.min(v.storage().length().saturating_sub(1)))
            };
            let q0 = v.convertPoint_toView(start, None);
            let q1 = v.convertPoint_toView(end, None);
            let steps = 36;
            let mut points = Vec::new();
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                points.push((NSEventType::LeftMouseDragged, NSPoint::new(q0.x + (q1.x - q0.x) * t, q0.y + (q1.y - q0.y) * t)));
            }
            for _ in 0..hold {
                points.push((NSEventType::LeftMouseDragged, q1));
            }
            points.push((NSEventType::LeftMouseUp, q1));
            // Feed the events while mouseDown is tracking, so autoscroll can run.
            let queue = Rc::new(RefCell::new(VecDeque::from(points)));
            let win = (*w).clone();
            let left = queue.clone();
            let b = block2::RcBlock::new(move |_: NonNull<NSTimer>| {
                let Some((kind, p)) = left.borrow_mut().pop_front() else { return };
                NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap()).postEvent_atStart(&mouse(&win, kind, p), false);
            });
            // SAFETY: the timer runs on the main run loop.
            let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(0.004, true, &b) };
            unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            v.mouseDown(&mouse(w, NSEventType::LeftMouseDown, q0));
            timer.invalidate();
            println!("dragged chosen {:?} of {}", v.chosen(), v.units());
        }
        "raise" => {
            // Brings the open file whose name ends so to the front, as the person would.
            if let Some(q) = pages().into_iter().find(|q| q.path().ends_with(rest)) {
                q.window.makeKeyAndOrderFront(None);
                q.window.makeMainWindow();
            }
            println!("front {:?}", crate::app::front().map(|f| f.path()));
        }
        "where" => {
            // Every open file: its place, and whether it is the one in front.
            let front = crate::app::front().map(|f| f.path());
            for q in pages() {
                let v = &q.view;
                let y = v.enclosingScrollView().map_or(0.0, |s| s.contentView().bounds().origin.y);
                let t = v.whole().whole();
                let top: String = t.encode_utf16().skip(v.top_unit()).take(30).map(|c| char::from_u32(c as u32).unwrap_or('?')).collect();
                println!(
                    "where {}{} top={} {:?} y={:.0} chosen={:?}",
                    q.path().display(),
                    if front.as_ref() == Some(&q.path()) { " (front)" } else { "" },
                    v.top_unit(),
                    top.replace('\n', "/"),
                    y,
                    v.chosen()
                );
            }
            println!("history back={} forward={}", crate::app::can_go(true), crate::app::can_go(false));
        }
        "follow" => {
            // Follows a link as a click on it would; a test build only says where it leads.
            crate::editor::Host::follow(&*p, rest);
        }
        "diagramlinks" => {
            // Says each link in the diagrams, and presses the one asked for with Command.
            let all = v.diagram_links();
            for (at, to) in &all {
                println!("diagram link {to} at {:.0},{:.0}", at.x, at.y);
            }
            if let Some((at, _)) = n().first().and_then(|k| all.get(*k as usize)) {
                v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
                let q = v.convertPoint_toView(*at, None);
                let down = |t| {
                    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                        t,
                        q,
                        NSEventModifierFlags::Command,
                        NSProcessInfo::processInfo().systemUptime(),
                        w.windowNumber(),
                        None,
                        0,
                        1,
                        1.0,
                    )
                    .unwrap()
                };
                app.postEvent_atStart(&down(NSEventType::LeftMouseUp), false);
                v.mouseDown(&down(NSEventType::LeftMouseDown));
            }
        }
        "eqlinks" => {
            // Says each reference to a formula, and presses the one asked for, with Command (or plainly with `plain`).
            let all = v.formula_links();
            for (r, to) in &all {
                println!("formula link {to} at {:.0},{:.0} size {:.0}x{:.0}", r.origin.x, r.origin.y, r.size.width, r.size.height);
            }
            let mut words = rest.split_whitespace();
            let k = words.next().and_then(|k| k.parse::<usize>().ok());
            let plain = words.next() == Some("plain");
            if let Some((r, _)) = k.and_then(|k| all.get(k)) {
                let at = NSPoint::new(r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0);
                v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
                let q = v.convertPoint_toView(at, None);
                let down = |t| {
                    let flags = if plain { NSEventModifierFlags::empty() } else { NSEventModifierFlags::Command };
                    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                        t,
                        q,
                        flags,
                        NSProcessInfo::processInfo().systemUptime(),
                        w.windowNumber(),
                        None,
                        0,
                        1,
                        1.0,
                    )
                    .unwrap()
                };
                app.postEvent_atStart(&down(NSEventType::LeftMouseUp), false);
                v.mouseDown(&down(NSEventType::LeftMouseDown));
            }
        }
        "answer" => {
            // The button of the next ask, from 1, and words for its field: `answer 1 new name.png`.
            let (b, words) = rest.split_once(' ').unwrap_or((rest, ""));
            ANSWERS.with_borrow_mut(|a| a.push_back((b.parse().unwrap(), words.to_owned())));
        }
        "uploadwith" => crate::settings::type_command(rest),
        "askpic" => {
            // A picture of the next ask, kept at this path.
            ASK_SHOT.replace(Some(rest.to_owned()));
        }
        "still" => {
            // Reduce Motion for pictures: `on`, `off`, or `mac` to follow the Mac again.
            crate::pictures::set_still(match rest {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            });
            crate::pictures::motion_changed();
            println!("pictures may move: {}", crate::pictures::may_move());
        }
        "contrast" => {
            // Increase Contrast: `on`, `off`, or `mac` to follow the Mac again.
            crate::theme::set_more_contrast(match rest {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            });
            app::contrast_changed();
            println!("more contrast: {}", crate::theme::more_contrast());
        }
        "pinch" => {
            // A pinch of this much, as the trackpad gives it: the view's own step of size takes it from there.
            v.pinched(n()[0]);
            println!("text size {} own {}", v.core().size.get(), p.has_own_size());
        }
        "sizeinfo" => println!("text size {} own {} default {}", v.core().size.get(), p.has_own_size(), app::default_size()),
        "flip" => {
            // Clicks the switch in Settings whose title starts with the words given, as a person would.
            fn find(v: &NSView, words: &str, found: &mut Option<Retained<NSButton>>) {
                for s in v.subviews() {
                    if let Some(b) = s.downcast_ref::<NSButton>()
                        && b.bezelStyle() != NSBezelStyle::HelpButton
                        && b.title().to_string().starts_with(words)
                    {
                        *found = Some(b.retain());
                    }
                    find(&s, words, found);
                }
            }
            let Some(sw) = app.windows().iter().find(|w| w.title().to_string() == "Settings") else {
                println!("no settings window");
                return 0.02;
            };
            let mut b = None;
            find(&sw.contentView().unwrap(), rest, &mut b);
            match b {
                Some(b) => {
                    // SAFETY: a click with no sender.
                    unsafe { b.performClick(None) };
                    println!("clicked {:?}, now on={}", b.title(), b.state() == NSControlStateValueOn);
                }
                None => println!("no switch {rest}"),
            }
        }
        "choose" => {
            // Chooses an item of a popup in Settings, as a click on it would: `choose Width of the text|Wide`.
            let Some((label, item)) = rest.split_once('|') else { return 0.02 };
            let Some(sw) = app.windows().iter().find(|w| w.title().to_string() == "Settings") else {
                println!("no settings window");
                return 0.02;
            };
            let Some(grid) = sw.contentView().and_then(|c| c.subviews().firstObject()).and_then(|g| g.downcast::<NSGridView>().ok()) else { return 0.02 };
            // A popup is named by the label in the cell beside it.
            let found = (0..grid.numberOfRows()).find_map(|r| {
                let row = grid.rowAtIndex(r);
                let name = row.cellAtIndex(0).contentView().and_then(|v| v.downcast::<NSTextField>().ok()).map(|t| t.stringValue().to_string());
                let popup = row.cellAtIndex(1).contentView().and_then(|v| v.downcast::<NSPopUpButton>().ok());
                popup.filter(|_| name.as_deref() == Some(label))
            });
            let Some(b) = found else {
                println!("choose: no popup {label:?}");
                return 0.02;
            };
            if b.indexOfItemWithTitle(&NSString::from_str(item)) < 0 {
                println!("choose: {label:?} has no {item:?}");
                return 0.02;
            }
            b.selectItemWithTitle(&NSString::from_str(item));
            // SAFETY: the popup's own action and target.
            unsafe { b.sendAction_to(b.action(), b.target().as_deref()) };
            println!("chose {item:?} for {label:?}");
        }
        "moving" => {
            // Which pictures of the page move, and whether they are moving now.
            let all = v.whole().whole();
            let dir = v.core().folder.borrow().clone();
            for l in catchword::markdown::parse(&all).lines {
                for o in l.objects {
                    if let catchword::markdown::What::Picture(q) = &o.what
                        && let Some(place) = crate::pictures::place(&q.src, &dir, None)
                    {
                        println!("picture {} moves={} moving={}", q.src, crate::pictures::moves(&place), crate::pictures::moving(&place));
                    }
                }
            }
        }
        "rclickpick" => {
            // Right-clicks a point of the view and chooses the item of that menu with the title given: `rclickpick 100 80 Rename Picture File…`.
            let mut parts = rest.splitn(3, ' ');
            let (x, y, title) = (parts.next().unwrap().parse::<f64>().unwrap(), parts.next().unwrap().parse::<f64>().unwrap(), parts.next().unwrap_or(""));
            let q = v.convertPoint_toView(NSPoint::new(x, y), None);
            let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::RightMouseDown,
                q,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                w.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .unwrap();
            match v.menuForEvent(&e) {
                Some(m) => {
                    m.update();
                    let items: Vec<String> = m.itemArray().iter().map(|i| i.title().to_string()).collect();
                    println!("menu at {x} {y}: {items:?}");
                    match items.iter().position(|t| t == title) {
                        Some(i) if m.itemAtIndex(i as isize).is_some_and(|i| i.isEnabled()) => {
                            println!("chose {title:?}");
                            m.performActionForItemAtIndex(i as isize);
                        }
                        _ => println!("no item {title:?} to choose"),
                    }
                }
                None => println!("no menu"),
            }
        }
        "rclickat" => {
            // Right-clicks a point of the view, and says the items of the menu that comes.
            let q = v.convertPoint_toView(NSPoint::new(n()[0], n()[1]), None);
            let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::RightMouseDown,
                q,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                w.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .unwrap();
            match v.menuForEvent(&e) {
                Some(m) => {
                    m.update();
                    let items: Vec<String> = m.itemArray().iter().map(|i| i.title().to_string()).collect();
                    println!("menu at {:?}: {items:?}", n());
                    // A third number presses the first item.
                    if n().len() > 2 {
                        m.performActionForItemAtIndex(0);
                        println!("board {:?}", crate::commands::board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()));
                    }
                }
                None => println!("no menu"),
            }
        }
        "savediagram" => {
            // Saves the first diagram of the file as `svg` or `png` to a path, as the menu would.
            let (kind, to) = rest.split_once(' ').unwrap();
            let all = v.whole().whole();
            let parsed = catchword::markdown::parse(&all);
            let found = parsed.lines.iter().flat_map(|l| &l.objects).find_map(|o| if let catchword::markdown::What::Diagram(l, s) = &o.what { Some((l.clone(), s.clone())) } else { None });
            match found {
                Some((l, s)) => println!("saved diagram {:?}", p.diagram_to(&l, &s, Path::new(to), kind == "png").map_err(|e| e.to_string())),
                None => println!("no diagram"),
            }
        }
        "corner" => println!("corner {:?}", v.corner_at().map(|(p, size)| ((p.x.round(), p.y.round()), size))),
        "hoveron" => {
            let t = v.text();
            let i = t.find(rest).unwrap();
            let at = v.point_of(t[..i].encode_utf16().count());
            v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
            let q = v.convertPoint_toView(at, None);
            v.mouseMoved(&mouse(w, NSEventType::MouseMoved, q));
            w.displayIfNeeded();
            println!("{} | {}", v.copy_said(), v.peek_said());
        }
        "hover" => {
            let at = NSPoint::new(n()[0], n()[1]);
            let q = v.convertPoint_toView(at, None);
            v.mouseMoved(&mouse(w, NSEventType::MouseMoved, q));
            w.displayIfNeeded();
            println!("{}", v.copy_said());
        }
        "leave" => {
            v.leave_code();
            w.displayIfNeeded();
            println!("{}", v.copy_said());
        }
        "copybtn" => {
            let Some(at) = v.copy_at_point() else {
                println!("no copy button");
                return 0.02;
            };
            click(at);
            w.displayIfNeeded();
            println!("{}", v.copy_said());
        }
        "code" => println!("{}", v.copy_said()),
        // `fold 0` folds here, 1 unfolds here, 2 folds all, 3 unfolds all, 10 + n folds to level n.
        "fold" => {
            v.fold(n()[0] as isize);
            w.displayIfNeeded();
            println!("{}", v.folds_said());
        }
        "folds" => println!("{}", v.folds_said()),
        "nearline" => {
            let at = v.near_line(n()[0] as usize);
            w.displayIfNeeded();
            println!("near {:?} {}", at.map(|p| (p.x.round(), p.y.round())), v.folds_said());
        }
        "foldmark" => {
            let Some(at) = v.near_line(n()[0] as usize) else {
                println!("no fold mark");
                return 0.02;
            };
            click(at);
            w.displayIfNeeded();
            println!("{}", v.folds_said());
        }
        "codes" => println!("{}", v.code_said()),
        "slidecode" => {
            v.slide_code_here(n()[0]);
            println!("{}", v.code_said());
        }
        "dragcorner" => {
            // Presses the corner of the table with the cursor and lets go `dx` and `dy` from it.
            let Some((at, _)) = v.corner_at() else { return 0.0 };
            let d = n();
            let to = v.convertPoint_toView(NSPoint::new(at.x + d[0], at.y + d[1]), None);
            app.postEvent_atStart(&mouse(w, NSEventType::LeftMouseDragged, to), false);
            app.postEvent_atStart(&mouse(w, NSEventType::LeftMouseUp, to), false);
            v.mouseDown(&mouse(w, NSEventType::LeftMouseDown, v.convertPoint_toView(at, None)));
        }
        "clickon" => {
            let t = v.text();
            let i = t.find(rest).unwrap();
            click(v.point_of(t[..i].encode_utf16().count()));
        }
        "cmdclickon" => {
            let t = v.text();
            let i = t.find(rest).unwrap();
            let at = v.point_of(t[..i].encode_utf16().count());
            v.scrollRectToVisible(NSRect::new(NSPoint::new(at.x - 5.0, at.y - 40.0), NSSize::new(10.0, 80.0)));
            let q = v.convertPoint_toView(at, None);
            let down = |kind| {
                NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    kind,
                    q,
                    NSEventModifierFlags::Command,
                    NSProcessInfo::processInfo().systemUptime(),
                    w.windowNumber(),
                    None,
                    0,
                    1,
                    1.0,
                )
                .unwrap()
            };
            app.postEvent_atStart(&down(NSEventType::LeftMouseUp), false);
            v.mouseDown(&down(NSEventType::LeftMouseDown));
        }
        "type" => {
            for c in rest.replace("\\s", " ").chars() {
                let t = Instant::now();
                // SAFETY: a string is a valid thing to insert.
                unsafe { v.insertText_replacementRange(&NSString::from_str(&c.to_string()), NSRange::new(NSNotFound as usize, 0)) };
                w.displayIfNeeded();
                if t.elapsed().as_millis() > 16 {
                    println!("slow key {:?}: {:.1?}", c, t.elapsed());
                }
            }
        }
        "insert" => {
            // As an input method that replaces characters of the view would:
            // `insert é 3 1`.
            let mut w = rest.split_whitespace();
            let s = w.next().unwrap_or_default();
            let r: Vec<usize> = w.map(|x| x.parse().unwrap()).collect();
            // SAFETY: a string is a valid thing to insert.
            unsafe { v.insertText_replacementRange(&NSString::from_str(s), NSRange::new(r[0], r[1])) };
        }
        "compose" => {
            // SAFETY: as an input method would.
            unsafe { v.setMarkedText_selectedRange_replacementRange(&NSString::from_str(rest), NSRange::new(rest.encode_utf16().count(), 0), NSRange::new(NSNotFound as usize, 0)) };
        }
        "key" => {
            // A real key press, with its modifiers: `key opt left`, `key cmd backspace`.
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
                "backspace" => ('\u{7f}', 51, false),
                "delete" => ('\u{F728}', 117, true),
                "escape" => ('\u{1b}', 53, false),
                "return" => ('\r', 36, false),
                "space" => (' ', 49, false),
                "j" => ('j', 38, false),
                "k" => ('k', 40, false),
                "r" => ('r', 15, false),
                "p" => ('p', 35, false),
                "l" => ('l', 37, false),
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
                w.windowNumber(),
                None,
                &c,
                &c,
                false,
                code,
            )
            .unwrap();
            // Command-R, Option-Command-P and Option-Command-L are menu shortcuts, so they go through the app.
            // Option-Command with an arrow folds: it goes through the menu's own matching of shortcuts.
            if (name == "left" || name == "right") && flags.contains(NSEventModifierFlags::Command | NSEventModifierFlags::Option) {
                // The window of a script is never key, so the item the menu matches is sent to it.
                fn find(m: &NSMenu, k: &str, f: NSEventModifierFlags) -> Option<Retained<NSMenuItem>> {
                    m.itemArray().iter().find_map(|i| {
                        let own = i.keyEquivalentModifierMask() & (NSEventModifierFlags::Command | NSEventModifierFlags::Option | NSEventModifierFlags::Shift | NSEventModifierFlags::Control);
                        if i.keyEquivalent().to_string() == k && own == f { Some(i) } else { i.submenu().and_then(|s| find(&s, k, f)) }
                    })
                }
                let mask = flags & (NSEventModifierFlags::Command | NSEventModifierFlags::Option | NSEventModifierFlags::Shift | NSEventModifierFlags::Control);
                let item = app.mainMenu().and_then(|m| find(&m, &ch.to_string(), mask));
                let took = app.mainMenu().is_some_and(|m| m.performKeyEquivalent(&e));
                println!("menu key {rest}: {took} {:?}", item.as_ref().map(|i| (i.title().to_string(), i.tag())));
                if let Some(i) = item.filter(|_| took)
                    && let Some(a) = i.action()
                {
                    // SAFETY: the same as choosing the item, from the window's first responder on.
                    unsafe { w.firstResponder().map(|r| r.tryToPerform_with(a, Some(&i))) };
                }
            } else if (name == "r" || name == "p" || name == "l") && flags.contains(NSEventModifierFlags::Command) {
                app.sendEvent(&e);
            } else {
                v.keyDown(&e);
            }
        }
        "do" => send(objc2::runtime::Sel::register(&std::ffi::CString::new(rest).unwrap())),
        "undo" | "redo" => {
            let t = Instant::now();
            v.step(cmd == "redo");
            println!("{cmd} in {:.1?}", t.elapsed());
        }
        "select" => {
            let (a, k) = (n()[0] as usize, n()[1] as usize);
            v.reach(a..a);
            v.choose(a, a + k);
        }
        "peek" => println!("{}", v.peek_said()),
        "chosen" => println!("chosen {:?} of {} agrees={}", v.chosen(), v.units(), v.agrees()),
        "heads" => println!("{} headings, last {:?}", v.head_count(), v.head(v.head_count().wrapping_sub(1))),
        "goheading" => p.go_to(n()[0] as usize),
        "goline" => p.go_line(n()[0] as usize, "", catchword::pattern::How::default()),
        "scroll" => {
            let t = Instant::now();
            let d = v.enclosingScrollView().and_then(|s| s.documentView()).unwrap();
            let h = d.frame().size.height - v.visibleRect().size.height;
            d.scrollPoint(NSPoint::new(0.0, h * n()[0]));
            p.window.displayIfNeeded();
            println!("scrolled in {:.1?}", t.elapsed());
        }
        "smooth" => {
            // Every frame of a scroll through the whole file.
            let (mut worst, mut slow, mut frames) = (0.0f64, 0, 0);
            let d = v.enclosingScrollView().and_then(|s| s.documentView()).unwrap();
            // From where the page is now.
            let mut y = d.visibleRect().origin.y;
            let rep = v.bitmapImageRepForCachingDisplayInRect(v.visibleRect()).unwrap();
            println!("height {}", d.frame().size.height);
            while y < d.frame().size.height && frames < 3000 {
                let t = Instant::now();
                d.scrollPoint(NSPoint::new(0.0, y));
                let r = v.visibleRect();
                v.cacheDisplayInRect_toBitmapImageRep(r, &rep);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                worst = worst.max(ms);
                slow += usize::from(ms > 16.6);
                frames += 1;
                y += n()[0];
            }
            println!("{frames} frames, worst {worst:.1} ms, {slow} over 16.6 ms");
        }
        "word" => p.count(),
        "source" => {
            let s = &v.core().source;
            s.set(!s.get());
            v.restyle();
        }
        "textsize" => {
            v.core().size.set(n()[0]);
            v.restyle();
            p.arrange();
        }
        "press" => p.press(rest),
        "speak" => {
            let r = NSRange::new(n()[0] as usize, n()[1] as usize);
            // SAFETY: the same call VoiceOver makes.
            let a: Option<Retained<NSString>> = unsafe { objc2::msg_send![&**v, accessibilityStringForRange: r] };
            println!("{:?}", a.unwrap().to_string());
        }
        "ax" => {
            // The attributes VoiceOver reads from a text view.
            let nchars: isize = unsafe { objc2::msg_send![&**v, accessibilityNumberOfCharacters] };
            let value: Option<Retained<AnyObject>> = unsafe { objc2::msg_send![&**v, accessibilityValue] };
            let selected: Option<Retained<NSString>> = unsafe { objc2::msg_send![&**v, accessibilitySelectedText] };
            let sel: NSRange = unsafe { objc2::msg_send![&**v, accessibilitySelectedTextRange] };
            let vis: NSRange = unsafe { objc2::msg_send![&**v, accessibilityVisibleCharacterRange] };
            let text = value.as_ref().and_then(|o| o.downcast_ref::<NSString>()).map(|s| s.to_string()).unwrap_or_else(|| value.as_ref().map(|o| format!("{o:?}")).unwrap_or_default());
            let units: Vec<u16> = text.encode_utf16().collect();
            let head: String = String::from_utf16_lossy(&units[..units.len().min(70)]);
            let tail: String = String::from_utf16_lossy(&units[units.len().saturating_sub(70)..]);
            println!(
                "ax chars={nchars} units={} storage={} here={} value_len={} selected={:?} range={},{} visible={},{}",
                v.units(),
                v.storage().length(),
                v.core().here.borrow().unit,
                units.len(),
                selected.as_ref().map(|s| s.to_string()),
                sel.location,
                sel.length,
                vis.location,
                vis.length
            );
            println!("ax value head {head:?}");
            println!("ax value tail {tail:?}");
            let start: Option<Retained<NSString>> = unsafe { objc2::msg_send![&**v, accessibilityStringForRange: NSRange::new(0, 70.min(nchars.max(0) as usize))] };
            println!("ax string 0 {:?}", start.map(|s| s.to_string()));
            if nchars > 70 {
                let at = (nchars as usize).saturating_sub(70);
                let end: Option<Retained<NSString>> = unsafe { objc2::msg_send![&**v, accessibilityStringForRange: NSRange::new(at, 70)] };
                println!("ax string end {:?}", end.map(|s| s.to_string()));
            }
            if v.units() > 200_000 {
                let far: Option<Retained<NSString>> = unsafe { objc2::msg_send![&**v, accessibilityStringForRange: NSRange::new(200_000, 40)] };
                println!("ax string 200000 {:?}", far.map(|s| s.to_string()));
            }
            let line0: NSRange = unsafe { objc2::msg_send![&**v, accessibilityRangeForLine: 0isize] };
            let index0: isize = unsafe { objc2::msg_send![&**v, accessibilityLineForIndex: 0isize] };
            let index_far: isize = unsafe { objc2::msg_send![&**v, accessibilityLineForIndex: (v.units().saturating_sub(1) as isize)] };
            println!("ax line0 {},{} lineFor0={} lineForEnd={}", line0.location, line0.length, index0, index_far);
        }
        "axset" => {
            let r = NSRange::new(n()[0] as usize, n()[1] as usize);
            // SAFETY: VoiceOver moves the insertion point this way.
            let _: () = unsafe { objc2::msg_send![&**v, setAccessibilitySelectedTextRange: r] };
            println!("axset chosen {:?} of {} agrees={}", v.chosen(), v.units(), v.agrees());
        }
        "brokenlinks" => p.show_broken(),
        // The files that link to this one, as the menu lists them.
        "linkshere" => p.show_backlinks(),
        "clickrow" => p.click_row(n()[0] as isize),
        "gobroken" => p.go_place(n()[0] as usize),
        "headinglink" => {
            println!("heading link {:?}", v.heading_link());
            // SAFETY: the action is the one Copy As > Link to Heading sends.
            let _: () = unsafe { objc2::msg_send![&**v, copyHeadingLink: std::ptr::null::<AnyObject>()] };
            println!("board {:?}", crate::commands::board().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string()));
        }
        "outline" => {
            p.show_outline(rest == "toggle");
            println!("{}", p.shown());
        }
        "highlight" => {
            p.highlight();
            println!("marks {}", p.marks.borrow().marks.len());
        }
        "note" => {
            p.add_note(Some(rest));
            println!("marks {}", p.marks.borrow().marks.len());
        }
        "bookmark" => {
            p.bookmark();
            println!("marks {}", p.marks.borrow().marks.len());
        }
        "marks" => {
            if rest == "show" || rest == "toggle" {
                p.show_marks(rest == "toggle");
            }
            p.settle_marks();
            let text = p.view.whole().whole();
            for (i, m) in p.marks.borrow().marks.iter().enumerate() {
                println!("mark {i} {:?} lost={} start={} len={} quote={:?} shown={:?} note={:?}", m.kind, m.lost, m.start, m.len, m.quote, catchword::marks::shown(&text, m), m.note);
            }
            println!("{}", p.shown());
        }
        "gomark" => p.go_mark(n()[0] as usize),
        "unmark" => {
            if rest.is_empty() {
                p.remove_mark();
            } else {
                p.take_mark(n()[0] as usize);
            }
            println!("marks {}", p.marks.borrow().marks.len());
        }
        "marksmd" => {
            p.export_to("marks-md", Path::new(rest));
        }
        "fuzz" => {
            let (mut seed, times) = (n()[0] as u64 * 7919 + 1, n()[1] as usize);
            let mut rnd = |k: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed % k.max(1) as u64) as usize
            };
            let start = v.whole();
            let parts = ["a", "|", "**", "`", "```", "- [ ] ", "# ", "\n", "> ", "| a | b |", "[x](y)", "नि", "👩🏽‍💻", " ", "| - | - |", "---", "\t", "~~", "1. "];
            let keys = [
                c"insertNewline:",
                c"insertLineBreak:",
                c"insertTab:",
                c"insertBacktab:",
                c"deleteBackward:",
                c"deleteForward:",
                c"moveUp:",
                c"moveDown:",
                c"moveLeft:",
                c"moveRight:",
                c"tickLine:",
                c"deleteWordBackward:",
                c"deleteToBeginningOfLine:",
                c"moveWordLeft:",
                c"moveToEndOfDocument:",
            ];
            let rep = v.bitmapImageRepForCachingDisplayInRect(v.visibleRect()).unwrap();
            // What the text was, in case a step never ends.
            let trail = std::env::var("CATCHWORD_TRAIL").ok();
            let said = |s: String| {
                if let Some(t) = &trail {
                    std::fs::write(format!("{t}.did"), &s).unwrap();
                    use std::io::Write;
                    let mut f = std::fs::OpenOptions::new().append(true).create(true).open(format!("{t}.log")).unwrap();
                    let r = NSTextInputClient::selectedRange(&***v);
                    writeln!(f, "{}", serde_json::json!([s, r.location, r.length, v.whole().whole()])).unwrap();
                }
            };
            for _ in 0..times {
                v.close_step();
                if let Some(t) = &trail {
                    std::fs::write(t, v.whole().whole()).unwrap();
                    let s = NSTextInputClient::selectedRange(&***v);
                    std::fs::write(format!("{t}.sel"), format!("{} {}", s.location, s.length)).unwrap();
                }
                let len = v.units();
                // Often close to what is there, else everywhere in a long file.
                let far = rnd(3) == 0;
                let place = |k: usize| {
                    if v.is_long() && !far {
                        let r = v.in_view();
                        r.start + k % (r.len() + 1)
                    } else {
                        k
                    }
                };
                match rnd(13) {
                    // Any command of the menus.
                    10.. => {
                        let name = v.any(rnd(10_000));
                        said(format!("command {name}"));
                        v.by_name(name);
                    }
                    0..=2 => {
                        let part = parts[rnd(parts.len())];
                        said(format!("type {part}"));
                        // SAFETY: a string is a valid thing to insert.
                        unsafe { v.insertText_replacementRange(&NSString::from_str(part), NSRange::new(NSNotFound as usize, 0)) }
                    }
                    3 | 4 => {
                        let a = rnd(len + 1);
                        said(format!("select {a}"));
                        let a = place(a);
                        v.choose(a, a);
                    }
                    5 => {
                        let a = rnd(len + 1);
                        let a = place(a).min(len);
                        let more = if v.is_long() && rnd(40) == 0 { 300_000 } else { 40 };
                        v.choose(a, a + rnd((len - a).min(more) + 1));
                    }
                    6 => {
                        let b = v.box_points();
                        if !b.is_empty() {
                            v.toggle(b[rnd(b.len())].0, true);
                        }
                    }
                    7 => {
                        said("undo".into());
                        v.step(false);
                    }
                    _ => {
                        let key = keys[rnd(keys.len())];
                        said(format!("do {key:?}"));
                        send(objc2::runtime::Sel::register(key));
                    }
                }
                said("then".into());
                if let Some(t) = &trail {
                    std::fs::write(format!("{t}.now"), v.whole().whole()).unwrap();
                }
                if rnd(4) == 0 {
                    let doc = v.enclosingScrollView().and_then(|s| s.documentView()).unwrap();
                    let h = (doc.frame().size.height - v.visibleRect().size.height).max(0.0);
                    doc.scrollPoint(NSPoint::new(0.0, h * rnd(100) as f64 / 100.0));
                    v.cacheDisplayInRect_toBitmapImageRep(v.visibleRect(), &rep);
                }
                let own = v.storage().length();
                v.point_of(rnd(own + 1));
                v.spoken(NSRange::new(0, own));
                assert!(v.agrees(), "the view shows what the text says");
            }
            while v.step(false) {
                if let Some(t) = &trail {
                    std::fs::write(format!("{t}.now"), v.whole().whole()).unwrap();
                    let s = NSTextInputClient::selectedRange(&***v);
                    std::fs::write(format!("{t}.sel"), format!("{} {}", s.location, s.length)).unwrap();
                }
            }
            println!("fuzz {rest}: back to the start = {}", v.whole() == start);
        }
        "find" => {
            let i = NSMenuItem::new(mtm);
            i.setTag(n()[0] as isize);
            let t = Instant::now();
            // SAFETY: the sender has a tag, which is all that is read from it.
            unsafe { v.performTextFinderAction(Some(&i)) };
            println!("find {} in {:.1?}: {:?} of {}", n()[0], t.elapsed(), v.chosen(), v.units());
        }
        "findhow" => {
            // "case" to match case, and how a match lies in words: contains,
            // starts, word or ends.
            let w: Vec<&str> = rest.split_whitespace().collect();
            let how = ["contains", "starts", "word", "ends"].iter().position(|x| w.contains(x)).unwrap_or(0);
            HOW.set((!w.contains(&"case"), how as i64));
        }
        "findfor" => {
            // The test build's own find pasteboard: see `own_find_board`.
            // SAFETY: the name is a constant exported by AppKit.
            let (b, kind) = (NSPasteboard::pasteboardWithName(&NSString::from_str(FIND)), unsafe { NSPasteboardTypeString });
            b.clearContents();
            b.setString_forType(&NSString::from_str(&rest.replace("\\n", "\n")), kind);
            let (ignore, how) = HOW.get();
            // SAFETY: the keys are constants exported by AppKit.
            unsafe {
                let d = NSDictionary::<NSString, AnyObject>::from_retained_objects(
                    &[NSFindPanelCaseInsensitiveSearch, NSFindPanelSubstringMatch],
                    &[
                        Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_bool(ignore)))),
                        Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_i64(how)))),
                    ],
                );
                b.setPropertyList_forType(&d, NSFindPanelSearchOptionsPboardType);
            }
            p.find.set_query(&rest.replace("\\n", "\n"));
            let act = |tag: isize| {
                let i = NSMenuItem::new(mtm);
                i.setTag(tag);
                let t = Instant::now();
                // SAFETY: the sender has a tag, which is all that is read from it.
                unsafe { v.performTextFinderAction(Some(&i)) };
                println!("find action {tag} in {:.1?}: {:?}", t.elapsed(), v.chosen());
            };
            act(1);
            act(2);
            act(2);
        }
        "findtype" => {
            p.find.set_query(rest);
            p.find.look(v, false, true);
            println!("find {:?} chosen {:?} said {:?}", p.find.query(), v.chosen(), p.find.said());
        }
        "findflags" => {
            // `findflags case,words,regex` or `findflags -` for none.
            let how = catchword::pattern::How { case: rest.contains("case"), words: rest.contains("words"), regex: rest.contains("regex") };
            p.find.set_how(how, v);
            println!("find how {:?} chosen {:?} said {:?}", p.find.how(), v.chosen(), p.find.said());
        }
        "findsaid" => println!("find said {:?}", p.find.said()),
        "findput" => {
            p.find.put(v);
            println!("find put chosen {:?} said {:?}", v.chosen(), p.find.said());
        }
        "findputall" => {
            p.find.put_all(v);
            println!("find put all said {:?}", p.find.said());
        }
        "findescape" => {
            let c = NSString::from_str("\u{1b}");
            let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown,
                NSPoint::ZERO,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                w.windowNumber(),
                None,
                &c,
                &c,
                false,
                53,
            );
            w.sendEvent(&e.unwrap());
            println!("find shown={}", p.find.shown());
        }
        "bar" => {
            fn walk(v: &NSView, depth: usize) {
                let t = v.downcast_ref::<NSTextField>().map(|t| t.stringValue().to_string());
                println!("{}{} {:?}", "  ".repeat(depth), v.class().name().to_string_lossy(), t);
                for s in v.subviews().iter() {
                    walk(&s, depth + 1);
                }
            }
            walk(&p.find.view, 0);
            println!("find shown={} replace={} how={:?} said={:?}", p.find.shown(), p.find.replacing(), p.find.how(), p.find.said());
        }
        "under" => {
            // Where the top of the page sits in the scroll view, under the
            // find bar or not (#78).
            let s = v.enclosingScrollView().unwrap();
            let clip = s.contentView();
            let bar = p.find.shown().then(|| p.find.view.frame());
            let top = v.convertPoint_toView(NSPoint::new(0.0, 0.0), Some(&s)).y;
            println!(
                "under bar={:?} clip.y={} clip.h={} inset={} page top={}",
                bar.map(|b| (b.origin.x, b.origin.y, b.size.width, b.size.height)),
                clip.frame().origin.y,
                clip.frame().size.height,
                clip.contentInsets().top,
                top
            );
        }
        "replacewith" => {
            // The second text field of the find bar is what matches become.
            fn fields(v: &NSView, out: &mut Vec<Retained<NSTextField>>) {
                if let Ok(t) = objc2::Message::retain(v).downcast::<NSTextField>()
                    && t.isEditable()
                {
                    out.push(t);
                }
                for s in v.subviews().iter() {
                    fields(&s, out);
                }
            }
            let _ = fields;
            p.find.set_with(&rest.replace("\\n", "\n"));
        }
        "menu" => {
            // Any menu command, by its action.
            let a = objc2::runtime::Sel::register(&std::ffi::CString::new(rest).unwrap());
            // SAFETY: the same as choosing it in the menu.
            let ok = unsafe { app.sendAction_to_from(a, None, None) || w.tryToPerform_with(a, None) };
            if !ok {
                println!("nobody does {rest}");
            }
        }
        "menus" => {
            fn walk(m: &NSMenu, path: &str) {
                m.update();
                for i in m.itemArray() {
                    let k = i.keyEquivalent().to_string();
                    let f = i.keyEquivalentModifierMask();
                    let mut s = String::new();
                    if !k.is_empty() {
                        for (b, c) in
                            [(NSEventModifierFlags::Control, "ctrl "), (NSEventModifierFlags::Option, "opt "), (NSEventModifierFlags::Shift, "shift "), (NSEventModifierFlags::Command, "cmd ")]
                        {
                            if f.contains(b) || (c == "shift " && k.chars().any(char::is_uppercase)) {
                                s.push_str(c);
                            }
                        }
                        s.push_str(&k.escape_default().to_string().to_lowercase());
                    }
                    if !i.isSeparatorItem() {
                        println!("{path}/{}\t{s}", i.title());
                    }
                    if let Some(sub) = i.submenu() {
                        walk(&sub, &format!("{path}/{}", i.title()));
                    }
                }
            }
            if let Some(m) = app.mainMenu() {
                walk(&m, "");
            }
        }
        "restore" => {
            app::remember();
            // Closing the windows changes the list; quitting would not.
            let store = crate::settings::store();
            let was = (store.objectForKey(&NSString::from_str("Open")), store.objectForKey(&NSString::from_str("Tabs")));
            for p in pages() {
                p.window.close();
            }
            println!("left {}", pages().len());
            // SAFETY: what was read from the settings goes back as it was.
            unsafe {
                store.setObject_forKey(was.0.as_deref(), &NSString::from_str("Open"));
                store.setObject_forKey(was.1.as_deref(), &NSString::from_str("Tabs"));
            }
            app::restore();
            app::open_drafts();
        }
        "opentab" => app::open_at(Path::new(rest), app::Place::Tab),
        "saveto" => println!("saved {}", p.save_to(Path::new(rest))),
        "moveto" => p.move_to(Path::new(rest)),
        "addpic" => {
            let f: Vec<_> = rest.split('|').map(std::path::PathBuf::from).collect();
            p.add_pictures(&f, v.selected().location);
        }
        "web" => p.set_web(rest == "on"),
        "zoom" => {
            let n = n();
            v.size_picture(n[0] as usize, n[1] as usize, n[2] as u32);
        }
        "drop" => println!("dropped {}", p.drop_draft()),
        "export" => {
            let (what, to) = rest.split_once(' ').unwrap();
            let t = Instant::now();
            p.export_to(what, Path::new(to));
            println!("export {what} {:.0?}", t.elapsed());
        }
        "share" => {
            // `share file|pdf|text`: what would be sent, and open the share menu.
            let what = match rest {
                "pdf" => crate::share::Shared::Pdf,
                "text" => crate::share::Shared::Text,
                _ => crate::share::Shared::File,
            };
            p.share(what);
        }
        "sharemenu" => p.choose_share(),
        "shareitem" => {
            let what = match rest {
                "pdf" => crate::share::Shared::Pdf,
                "text" => crate::share::Shared::Text,
                _ => crate::share::Shared::File,
            };
            println!("{:?}", p.share_item(what));
        }
        "present" => {
            crate::present::start(&p);
            println!("{}", crate::present::said());
        }
        "presenting" => println!("{}", crate::present::said()),
        "nextslide" => {
            crate::present::jump(crate::present::Step::Next);
            println!("{}", crate::present::said());
        }
        "prevslide" => {
            crate::present::jump(crate::present::Step::Prev);
            println!("{}", crate::present::said());
        }
        "endpresent" => {
            crate::present::stop();
            println!("{}", crate::present::said());
        }
        "slideshot" => crate::present::shot_slide(rest),
        "clickslide" => {
            crate::present::click_slide();
            println!("{}", crate::present::said());
        }
        "slidekey" => {
            crate::present::key_slide(rest);
            println!("{}", crate::present::said());
        }
        "noteshot" => crate::present::shot_notes(rest),
        "import" => {
            let (a, b) = rest.split_once('|').unwrap();
            crate::export::import(Path::new(a), Path::new(b));
        }
        "tabs" => {
            for p in pages() {
                let t = p.window.tabbedWindows().map_or(1, |t| t.count());
                println!("{:?} title={:?} tabs={t} draft={}", p.path().file_name().unwrap(), p.window.title().to_string(), p.is_draft());
            }
        }
        "side" => match rest {
            "files" => p.show_side(crate::side::Show::Files, true),
            "outline" => p.show_side(crate::side::Show::Outline, true),
            "search" => p.show_side(crate::side::Show::Search, false),
            _ => p.hide_side(),
        },
        "rows" => println!("{:#?}", p.side().map(|s| s.rows())),
        "row" => p.side().unwrap().press_row(rest.parse().unwrap()),
        "seek" => p.side().unwrap().look_for(rest),
        "folder" => {
            // SAFETY: a string is a property list.
            unsafe { crate::settings::store().setObject_forKey(Some(&NSString::from_str(rest)), objc2_foundation::ns_string!("Folder")) };
        }
        "quick" => crate::quick::show(mtm),
        "quickshot" => crate::quick::shot(rest),
        "letters" => println!("{:#?}", crate::quick::test(rest)),
        "hunt" => crate::search::show(mtm),
        "huntfor" => crate::search::look_for(rest),
        "huntflags" => {
            let how = catchword::pattern::How { case: rest.contains("case"), words: rest.contains("words"), regex: rest.contains("regex") };
            crate::search::set_how(how);
            println!("hunt how {:?}", crate::search::how());
        }
        "huntsaid" => println!("hunt said {:?}", crate::search::said()),
        "huntrows" => println!("{:#?}", crate::search::rows()),
        "huntrow" => crate::search::press_row(rest.parse().unwrap()),
        "huntshot" => crate::search::shot(rest),
        // `escape field` or `escape list`: shown before, shown after.
        "escape" => println!("escape on {rest}: {:?}", crate::quick::test_escape(rest)),
        "focus" => {
            app::focus_all(rest == "on");
            println!("focus {rest}: {}", p.shown());
        }
        // Any command of the Format menu, by its name.
        "format" => println!("{rest}: {}", v.by_name(rest)),
        "link" => v.make_link(),
        "copy" => {
            v.copy_as(match rest {
                "md" => crate::commands::Copy::Markdown,
                "html" => crate::commands::Copy::Html,
                "words" => crate::commands::Copy::Words,
                "csv" => crate::commands::Copy::Csv,
                "code" => crate::commands::Copy::Code,
                _ => crate::commands::Copy::Usual,
            });
        }
        "complete" => println!("{:?}", v.completions()),
        // Return on a choice of the list: the word goes in, as one step.
        "takecompletion" => v.take_completion(rest),
        "set" => {
            let (k, x) = rest.split_once(' ').unwrap();
            crate::settings::store().setBool_forKey(x == "on", &NSString::from_str(k));
            app::settings_changed();
            println!("set {k} {x} -> {}", crate::settings::on(k));
        }
        "settings" => crate::settings::show(mtm),
        "save" => println!("saved {}", p.save()),
        "pattern" => {
            // Find with Pattern without its panel: `pattern case,words,regex
            // query` selects the next match, `... query => with` replaces
            // them all; `-` for no switches. `\n` in either is a line break.
            let (flags, q) = rest.split_once(' ').unwrap_or((rest, ""));
            let how = catchword::pattern::How { case: flags.contains("case"), words: flags.contains("words"), regex: flags.contains("regex") };
            let q = q.replace("\\n", "\n");
            match q.split_once(" => ") {
                Some((q, with)) => println!("pattern all {:?}, chosen {:?}", crate::seek::replace_all(v, q, with, how), v.chosen()),
                None => println!("pattern find {:?}, chosen {:?}", crate::seek::find(v, &q, how, false), v.chosen()),
            }
        }
        // `changes opened|git|other|off`, or `changes file|kept PATH`, marks what
        // differs, as View > Show Changes does. `nextchange`, `prevchange` and
        // `takeback` are the other three commands of the View menu; `changeinfo`
        // says what they did, and what an undo or redo would be.
        "changes" => {
            let t = Instant::now();
            match rest.split_once(' ') {
                Some(("file", f)) => p.compare_with_file(Path::new(f), "the file"),
                Some(("kept", f)) => p.compare_with_file(Path::new(f), "the kept version"),
                _ => p.show_changes(rest),
            }
            println!("changes {rest} in {:.0?}", t.elapsed());
        }
        // `pick View/Show Changes/Hide Changes` says whether the item is enabled and
        // ticked, then chooses it when it is, as a click would. `pick View/Show Changes`
        // lists a menu.
        "pick" => {
            let mut at = app.mainMenu().unwrap();
            let mut item = None;
            for name in rest.split('/') {
                at.update();
                let found = at.itemArray().iter().find(|i| i.title().to_string() == name);
                let Some(i) = found else {
                    println!("pick: no {name:?} in {:?}", at.itemArray().iter().map(|i| i.title().to_string()).collect::<Vec<_>>());
                    return 0.02;
                };
                if let Some(sub) = i.submenu() {
                    at = sub;
                }
                item = Some(i);
            }
            let i = item.unwrap();
            if i.submenu().is_some() {
                at.update();
                for j in at.itemArray().iter().filter(|j| !j.isSeparatorItem()) {
                    println!("  {:?} enabled={} on={} key={:?}", j.title().to_string(), j.isEnabled(), j.state() == NSControlStateValueOn, j.keyEquivalent().to_string());
                }
            } else {
                println!("pick {rest}: enabled={} on={}", i.isEnabled(), i.state() == NSControlStateValueOn);
                if i.isEnabled() {
                    let t = Instant::now();
                    // SAFETY: a menu item's target and action are what a click sends.
                    let sent = unsafe { app.sendAction_to_from(i.action().unwrap(), i.target().as_deref(), Some(&i)) };
                    println!("  sent={sent} in {:.0?}", t.elapsed());
                }
            }
        }
        "nextchange" | "prevchange" | "takeback" => {
            let t = Instant::now();
            match cmd {
                "nextchange" => p.go_change(true),
                "prevchange" => p.go_change(false),
                _ => p.take_back_change(),
            }
            println!("{cmd} in {:.0?}", t.elapsed());
        }
        "changeinfo" => {
            let list = v.core().changes.borrow().clone();
            let depth = v.steps();
            println!(
                "changes {} of {:?}: {:?}; chosen {:?}; steps {depth}; undo {:?}; redo {:?}",
                list.len(),
                p.comparing(),
                list.iter().take(6).map(|c| (c.now.clone(), c.was.clone())).collect::<Vec<_>>(),
                v.chosen(),
                v.can_step(false),
                v.can_step(true)
            );
        }
        "dump" => std::fs::write(rest, v.whole().whole()).unwrap(),
        "text" => println!("{:?}", v.whole().whole()),
        "encoding" => {
            // `encoding Name` reopens as that, as the File menu does.
            if !rest.is_empty() {
                p.reopen_as(rest);
            }
            println!("encoding {}", p.encoding().name());
        }
        "paste" => {
            let none = None::<&objc2::runtime::AnyObject>;
            // SAFETY: the view answers both, as it does from the menu.
            let _: () = if rest == "plain" { unsafe { objc2::msg_send![&***v, pastePlain: none] } } else { unsafe { objc2::msg_send![&***v, paste: none] } };
        }
        "slice" => {
            // A stretch of the whole text, in UTF-16 units: a long file is too
            // much to print.
            let (a, k) = (n()[0] as usize, n()[1] as usize);
            let t = v.whole();
            let z = (a + k).min(t.units());
            println!("slice {a} {k}: {:?} of {}", t.string(t.byte_of(a)..t.byte_of(z)), t.units());
        }
        "at" => {
            let s = NSTextInputClient::selectedRange(&***v);
            let u: Vec<u16> = v.text().encode_utf16().collect();
            println!(
                "cursor {} | {:?}^{:?}",
                s.location,
                String::from_utf16_lossy(&u[s.location.saturating_sub(12)..s.location]),
                String::from_utf16_lossy(&u[s.location..(s.location + 12).min(u.len())])
            );
        }
        "caret" => {
            // How high the caret is drawn: the line it stands on, or the extra
            // line after the last character, and the font it would type in.
            w.displayIfNeeded();
            let s = NSTextInputClient::selectedRange(&***v);
            // SAFETY: the view has a layout manager, and it is only read.
            let lm = unsafe { v.layoutManager() }.unwrap();
            let end = s.location >= v.text().encode_utf16().count();
            let at = |c: usize| unsafe { lm.lineFragmentRectForGlyphAtIndex_effectiveRange(lm.glyphIndexForCharacterAtIndex(c), std::ptr::null_mut()) };
            let r = match lm.extraLineFragmentRect() {
                x if end && x.size.height > 0.0 => x,
                _ if end => at(s.location.saturating_sub(1)),
                _ => at(s.location),
            };
            let size = v.typingAttributes().objectForKey(unsafe { NSFontAttributeName }).and_then(|f| f.downcast::<NSFont>().ok()).map_or(0.0, |f| f.pointSize());
            println!("caret {} end={end} line y={} h={} typing font {size}", s.location, r.origin.y, r.size.height);
        }
        "dclickat" => {
            // A double-click at a place in the view: `dclickat 115 122`.
            let q = v.convertPoint_toView(NSPoint::new(n()[0], n()[1]), None);
            for clicks in [1, 2] {
                app.postEvent_atStart(&mouse_n(w, NSEventType::LeftMouseUp, q, clicks), false);
                v.mouseDown(&mouse_n(w, NSEventType::LeftMouseDown, q, clicks));
            }
        }
        "menuitem" => {
            // Chooses a menu item of the bar by its title, `View/Look Closely`, if the menu says it is enabled.
            let mut at = app.mainMenu().unwrap();
            let names: Vec<&str> = rest.split('/').collect();
            for (k, name) in names.iter().enumerate() {
                at.update();
                let Some(i) = at.itemWithTitle(&NSString::from_str(name)) else { panic!("no menu item {name}") };
                if k + 1 == names.len() {
                    println!("{rest}: enabled={}", i.isEnabled());
                    if i.isEnabled() {
                        at.performActionForItemAtIndex(at.indexOfItem(&i));
                    }
                } else {
                    at = i.submenu().unwrap();
                }
            }
        }
        "lookdrag" => crate::zoom::drag_event(rest),
        "lookdclick" => crate::zoom::double_click(rest),
        "lookstate" => println!("{}", crate::zoom::said()),
        "lookhere" => p.look_closely_here(),
        "lookkey" => crate::zoom::key_event(rest),
        "lookwheel" => crate::zoom::wheel_event(rest),
        "lookpinch" => crate::zoom::pinch(n()[0]),
        "lookpress" => println!("pressed {rest}: {}", crate::zoom::press(rest)),
        "lookboard" => println!("{}", crate::zoom::board_said()),
        "lookcopy" => println!("copied {}", crate::zoom::copy_said()),
        "looksave" => println!("save {}", crate::zoom::save_said(rest)),
        "lookpreview" => println!("preview {}", crate::zoom::preview_said(rest == "open")),
        "drawn" => {
            // Where the caret is drawn, as the text system last asked. The window must be the
            // key one, so `activate` first: a window of an app that is not active draws no caret.
            let sel = NSTextInputClient::selectedRange(&***v);
            match v.drawn_caret() {
                Some(r) => println!("drawn caret at sel {} x={:.1} y={:.1} w={:.1} h={:.1}", sel.location, r.origin.x, r.origin.y, r.size.width, r.size.height),
                None => println!("drawn caret at sel {}: none drawn (key window {}, app active {})", sel.location, w.isKeyWindow(), app.isActive()),
            }
        }
        "state" => println!("{} edited={} editable={} reading={}", p.state(), w.isDocumentEdited(), v.isEditable(), p.reading()),
        "same" => println!("same as {rest}: {}", std::fs::read(rest).unwrap() == v.whole().whole().as_bytes()),
        "id" => println!("window {}", w.windowNumber()),
        "table" => println!("{}", v.table_said()),
        "slide" => {
            v.slide_here(n()[0]);
            println!("{}", v.table_said());
        }
        "board" => {
            // SAFETY: the type name is a constant exported by AppKit.
            let s = crate::commands::board().stringForType(unsafe { NSPasteboardTypeString });
            println!("board {:?}", s.map(|s| s.to_string()));
        }
        "pagex" => {
            let clip = v.enclosingScrollView().unwrap().contentView();
            let o = clip.bounds().origin;
            println!("page x={} y={}", o.x, o.y);
        }
        "shot" => {
            w.displayIfNeeded();
            let c = w.contentView().unwrap();
            // SAFETY: the frame view is only read.
            let f = unsafe { c.superview() }.unwrap();
            let r = f.bounds();
            let rep = f.bitmapImageRepForCachingDisplayInRect(r).unwrap();
            f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
            // SAFETY: no properties are passed.
            let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
            d.writeToFile_atomically(&NSString::from_str(rest), true);
        }
        "settingshelp" => {
            // Presses the ? beside the setting whose title starts with the words given.
            fn find(v: &NSView, words: &str, found: &mut Option<Retained<NSButton>>) {
                for s in v.subviews() {
                    if let Some(b) = s.downcast_ref::<NSButton>()
                        && b.title().to_string().starts_with(words)
                    {
                        *found = Some(b.retain());
                    }
                    find(&s, words, found);
                }
            }
            fn helper(v: &NSView, tag: isize, found: &mut Option<Retained<NSButton>>) {
                for s in v.subviews() {
                    if let Some(b) = s.downcast_ref::<NSButton>()
                        && b.bezelStyle() == NSBezelStyle::HelpButton
                        && b.tag() == tag
                    {
                        *found = Some(b.retain());
                    }
                    helper(&s, tag, found);
                }
            }
            let Some(sw) = app.windows().iter().find(|w| w.title().to_string() == "Settings") else {
                println!("no settings window");
                return 0.02;
            };
            let root = sw.contentView().unwrap();
            let (mut check, mut help) = (None, None);
            find(&root, rest, &mut check);
            let Some(check) = check else {
                println!("no setting {rest}");
                return 0.02;
            };
            helper(&root, check.tag(), &mut help);
            match help {
                Some(h) => {
                    println!("pressing ? of {:?}: {:?}", check.title(), h.toolTip());
                    // SAFETY: a click with no sender.
                    unsafe { h.performClick(None) };
                }
                None => println!("{rest} has no ?"),
            }
            return 0.4;
        }
        "pagelayout" => crate::paging::show(mtm),
        "layoutpick" => {
            let n = n();
            crate::paging::dev_set(n[0] as usize, n[1] as usize, "", false);
        }
        "layoutmargin" => {
            let (i, t) = rest.split_once(' ').unwrap();
            crate::paging::dev_set(i.parse().unwrap(), 0, t, true);
        }
        "shotlayout" => {
            let Some(sw) = app.windows().iter().find(|w| w.title().to_string() == "Margins, Header and Footer") else {
                println!("no page layout window");
                return 0.02;
            };
            sw.displayIfNeeded();
            let c = sw.contentView().unwrap();
            // SAFETY: the frame view is only read.
            let f = unsafe { c.superview() }.unwrap();
            let r = f.bounds();
            let rep = f.bitmapImageRepForCachingDisplayInRect(r).unwrap();
            f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
            // SAFETY: no properties are passed.
            let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
            d.writeToFile_atomically(&NSString::from_str(rest), true);
        }
        "shotsettings" => {
            let Some(sw) = app.windows().iter().find(|w| w.title().to_string() == "Settings") else {
                println!("no settings window");
                return 0.02;
            };
            sw.displayIfNeeded();
            let c = sw.contentView().unwrap();
            // SAFETY: the frame view is only read.
            let f = unsafe { c.superview() }.unwrap();
            let r = f.bounds();
            let rep = f.bitmapImageRepForCachingDisplayInRect(r).unwrap();
            f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
            // SAFETY: no properties are passed.
            let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
            d.writeToFile_atomically(&NSString::from_str(rest), true);
        }
        _ => {}
    }
    0.03
}

/// Opens every file of a folder in a real window. Reading it must write
/// nothing; an edit that is undone must give back the same bytes.
fn each(dir: &Path) {
    let (mut files, mut bad, mut boxes, mut slowest) = (0, 0, 0, (0.0f64, String::new()));
    let mut list: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    list.sort();
    for f in list {
        let before = std::fs::read(&f).unwrap();
        let ino = std::fs::metadata(&f).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).unwrap();
        let t = Instant::now();
        app::open(&f);
        let Some(p) = pages().last().cloned() else {
            println!("NOT OPENED {f:?}");
            bad += 1;
            continue;
        };
        p.window.displayIfNeeded();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if ms > slowest.0 {
            slowest = (ms, f.display().to_string());
        }
        files += 1;
        let v = &p.view;
        let mut fail = |why: &str| {
            println!("BAD {why} {f:?}");
            bad += 1;
        };
        p.save();
        if std::fs::metadata(&f).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).unwrap() != ino {
            fail("written without a change");
        }
        if v.isEditable() {
            let b = v.box_points();
            boxes += b.len();
            for (ch, _) in b.iter().take(3) {
                v.toggle(*ch, false);
                p.save();
                let now = std::fs::read(&f).unwrap();
                let differ = now.iter().zip(&before).filter(|(a, b)| a != b).count();
                if now.len() != before.len() || differ != 1 {
                    fail("a tick changed more than one byte");
                }
                v.step(false);
                p.save();
            }
            let n = v.text().encode_utf16().count();
            for at in [0, n / 2, n] {
                v.setSelectedRange(NSRange::new(at, 0));
                // SAFETY: a string is a valid thing to insert.
                unsafe { v.insertText_replacementRange(&NSString::from_str("é*"), NSRange::new(NSNotFound as usize, 0)) };
                p.window.displayIfNeeded();
                p.save();
                if std::fs::read(&f).unwrap().len() != before.len() + 3 {
                    fail("an edit changed more than was typed");
                }
                v.step(false);
                p.save();
            }
        }
        if std::fs::read(&f).unwrap() != before {
            fail("round trip");
        }
        p.window.close();
    }
    println!("{files} files, {boxes} checkboxes, {bad} bad, slowest open {:.0} ms {}", slowest.0, slowest.1);
}
