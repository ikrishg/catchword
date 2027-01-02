//! One window, one file: saving, outside changes and the strip at the foot.

use crate::editor::{Host, TextDelegate, TextView};
use crate::findbar::FindBar;
use crate::pictures::{is_picture, percent_encode, relative};
use crate::side::{Show, Side};
use crate::theme::{TEXT, colors, font};
use catchword::doc::{Change, Doc, Locked, Saved};
use catchword::encoding::Encoding;
use catchword::markdown::{Marker, front_matter, words, words_in};
use catchword::watch::{Seen, Watch, watch};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

const FOOT: f64 = 34.0;
/// Between the message at the foot and the next heading, and the least room worth a heading.
const FOOT_GAP: f64 = 12.0;
const FOOT_LEAST: f64 = 60.0;

/// Why the file on disk and the window differ and saving has stopped.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stuck {
    Conflict,
    Missing,
    Unreadable,
    Failed,
}

pub struct Page {
    pub window: Retained<NSWindow>,
    pub view: Retained<TextView>,
    scroll: Retained<NSScrollView>,
    foot: Foot,
    outline: Retained<NSButton>,
    /// Opens the share menu, beside the outline button.
    share: Retained<NSButton>,
    /// The headings, as a popover from the outline button.
    popover: RefCell<Option<Retained<NSView>>>,
    /// The files listed in the popover of links to this one.
    backs: RefCell<Vec<catchword::wiki::Back>>,
    /// Highlights, notes and bookmarks of this file. Kept on this Mac.
    pub(crate) marks: RefCell<catchword::marks::Kept>,
    /// Find, as a small overlay in the top right.
    pub(crate) find: FindBar,
    /// The file's name in the title bar, in the page's own type.
    title: Retained<NSTextField>,
    /// The page itself, beside the sidebar.
    main: Retained<NSView>,
    side: RefCell<Option<Retained<Side>>>,
    grip: Retained<Grip>,
    /// Opened from the sidebar and not changed since.
    pub passing: Cell<bool>,
    /// What the file held when it was opened, kept in memory for Show Changes.
    opened: RefCell<Option<catchword::text::Text>>,
    /// What the page is compared with, and the changes found.
    compare: RefCell<Option<(String, String)>>,
    /// The text from just before another program last changed the file.
    before_other: RefCell<Option<catchword::text::Text>>,
    fade: Retained<Fade>,
    low: Retained<Fade>,
    delegate: RefCell<Option<Retained<WindowDelegate>>>,
    _text: Retained<TextDelegate>,
    pub doc: RefCell<Doc>,
    watch: RefCell<Option<Watch>>,
    stuck: Cell<Option<Stuck>>,
    /// The foot strip has no room for the next heading.
    crowded: Cell<bool>,
    /// Focus mode: only the text shows.
    focus: Cell<bool>,
    /// View > Read Only: a writable file is kept from being changed.
    readonly: Cell<bool>,
    /// View > Reading Mode: no caret, marks never show, keys turn pages.
    read_mode: Cell<bool>,
    /// Show Markdown was on when reading began.
    was_source: Cell<bool>,
    /// Words in the file, once counted, for minutes left while reading.
    counted: Cell<Option<usize>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// When the oldest unsaved change was made.
    since: Cell<Option<Instant>>,
    /// A save is writing away from the window.
    saving: Cell<bool>,
    /// Headings and links of a long file are being collected.
    reading: Cell<bool>,
    note_timer: RefCell<Option<Retained<NSTimer>>>,
    look_timer: RefCell<Option<Retained<NSTimer>>>,
    /// Finds the changes again shortly after the last key, in a large file.
    changes_timer: RefCell<Option<Retained<NSTimer>>>,
    next: Cell<Option<usize>>,
    kept: Cell<Option<u64>>,
    /// The picture whose menu is open: its file, line and number there.
    chosen: RefCell<Option<(Option<PathBuf>, usize, usize)>>,
    /// The diagram whose menu is open: its kind and source.
    pub(crate) diagram: RefCell<Option<(Rc<str>, Rc<str>)>>,
    /// A new file the person did not want.
    dropped: Cell<bool>,
    /// The text size was changed in this window, and it keeps it when the usual size changes.
    own_size: Cell<bool>,
    /// Never used again for another window.
    pub id: usize,
    me: Weak<Page>,
}

struct Foot {
    note: Retained<NSTextField>,
    mine: Retained<NSButton>,
    disk: Retained<NSButton>,
    word: Retained<NSButton>,
}

pub struct Ivars {
    page: Weak<Page>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWWindowDelegate"]
    #[ivars = Ivars]
    pub struct WindowDelegate;

    unsafe impl NSObjectProtocol for WindowDelegate {}

    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _w: &NSWindow) -> bool {
            self.page().is_none_or(|p| p.may_close(false))
        }

        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _n: &NSNotification) {
            if let Some(p) = self.page() {
                crate::present::stop_if(&p);
                crate::zoom::stop_if(&p);
                p.keep_place();
                p.last_save();
                p.stop();
                crate::app::closed(&p);
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn became_key(&self, _n: &NSNotification) {
            if let Some(p) = self.page() {
                p.look();
                if crate::pictures::look_again() {
                    crate::app::settings_changed();
                }
            }
        }

        #[unsafe(method(windowDidResignKey:))]
        fn resigned_key(&self, _n: &NSNotification) {
            if let Some(p) = self.page() {
                p.keep_place();
                p.save();
            }
        }

        #[unsafe(method(windowDidResize:))]
        fn resized(&self, _n: &NSNotification) {
            // The sidebar is placed again, so a window made narrower with a
            // wide sidebar still leaves the page its least width.
            if let Some(p) = self.page() {
                p.split();
            }
        }
    }

    impl WindowDelegate {
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _n: &NSNotification) {
            if let Some(p) = self.page() {
                // The page never scrolls sideways: a wide table does that in its own frame.
                if let Some(scroll) = p.view.enclosingScrollView() {
                    let clip = scroll.contentView();
                    let o = clip.bounds().origin;
                    if o.x != 0.0 {
                        clip.setBoundsOrigin(NSPoint::new(0.0, o.y));
                    }
                }
                p.view.follow_page();
                p.view.setNeedsDisplay(true);
                p.catchword();
                if p.reading() {
                    p.show_count();
                }
            }
        }

        #[unsafe(method(keepMine:))]
        fn keep_mine(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.keep_mine();
            }
        }

        #[unsafe(method(useDisk:))]
        fn use_disk(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.use_disk();
            }
        }

        #[unsafe(method(goNext:))]
        fn go_next(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page()
                && let Some(h) = p.next.get()
            {
                p.go_to(h);
            }
        }

        #[unsafe(method(revealPicture:))]
        fn reveal_picture(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.picked(0);
            }
        }

        #[unsafe(method(copyPicture:))]
        fn copy_picture(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.picked(1);
            }
        }

        #[unsafe(method(lookCloser:))]
        fn look_closer(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.look_at_chosen();
            }
        }

        #[unsafe(method(renamePicture:))]
        fn rename_picture(&self, _s: Option<&AnyObject>) {
            self.picture_file(crate::picfiles::Act::Rename);
        }

        #[unsafe(method(movePicture:))]
        fn move_picture(&self, _s: Option<&AnyObject>) {
            self.picture_file(crate::picfiles::Act::Move);
        }

        #[unsafe(method(binPicture:))]
        fn bin_picture(&self, _s: Option<&AnyObject>) {
            self.picture_file(crate::picfiles::Act::Bin);
        }

        #[unsafe(method(uploadPicture:))]
        fn upload_picture(&self, _s: Option<&AnyObject>) {
            self.picture_file(crate::picfiles::Act::Upload);
        }

        #[unsafe(method(saveDiagram:))]
        fn save_diagram(&self, s: &NSMenuItem) {
            if let Some(p) = self.page() {
                p.save_diagram(s.tag() == 1);
            }
        }

        #[unsafe(method(sizePicture:))]
        fn size_picture(&self, s: &NSMenuItem) {
            if let Some(p) = self.page() {
                p.picked(s.tag());
            }
        }

        #[unsafe(method(goHeading:))]
        fn go_heading(&self, s: Option<&AnyObject>) {
            let Some(b) = s.and_then(|s| s.downcast_ref::<NSButton>()) else { return };
            if let Some(p) = self.page() {
                p.hide_outline();
                p.go_to(b.tag() as usize);
            }
        }

        #[unsafe(method(goMark:))]
        fn go_mark(&self, s: Option<&AnyObject>) {
            let Some(b) = s.and_then(|s| s.downcast_ref::<NSButton>()) else { return };
            if let Some(p) = self.page() {
                p.hide_outline();
                p.go_mark(b.tag() as usize);
            }
        }

        #[unsafe(method(goBroken:))]
        fn go_broken(&self, s: Option<&AnyObject>) {
            let Some(b) = s.and_then(|s| s.downcast_ref::<NSButton>()) else { return };
            if let Some(p) = self.page() {
                p.hide_outline();
                p.go_place(b.tag() as usize);
            }
        }

        #[unsafe(method(goBacklink:))]
        fn go_backlink(&self, s: Option<&AnyObject>) {
            let Some(b) = s.and_then(|s| s.downcast_ref::<NSButton>()) else { return };
            let Some(p) = self.page() else { return };
            p.hide_outline();
            let Some(back) = p.backs.borrow().get(b.tag().max(0) as usize).cloned() else { return };
            crate::app::open(&back.file);
            let real = std::fs::canonicalize(&back.file).unwrap_or(back.file);
            if let Some(q) = crate::app::pages().into_iter().find(|q| q.path() == real) {
                q.go_place(back.at);
            }
        }

        #[unsafe(method(takeMark:))]
        fn take_mark(&self, s: Option<&AnyObject>) {
            let Some(b) = s.and_then(|s| s.downcast_ref::<NSButton>()) else { return };
            if let Some(p) = self.page() {
                p.take_mark(b.tag() as usize);
            }
        }

        #[unsafe(method(showShare:))]
        fn show_share(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.choose_share();
            }
        }

        #[unsafe(method(showOutline:))]
        fn show_outline(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.page() {
                p.show_outline(true);
            }
        }
    }
);

define_class!(
    // SAFETY: NSScrollView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSScrollView, NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWScroll"]
    /// The Mac lays the find bar over the page, where the text shows through it
    /// and the first lines can't be reached. Here the page begins under it.
    pub struct Scroll;

    impl Scroll {
        #[unsafe(method(tile))]
        fn tile(&self) {
            // SAFETY: the superclass's own method.
            let _: () = unsafe { msg_send![super(self), tile] };
            let Some(bar) = self.findBarView(self.mtm()).filter(|_| self.isFindBarVisible()) else { return };
            let b = bar.frame();
            let clip = self.contentView();
            let mut f = clip.frame();
            let mut insets = clip.contentInsets();
            let (down, top) = under_bar(b.origin.y + b.size.height, f.origin.y, insets.top);
            if down > 0.0 {
                f.origin.y += down;
                f.size.height -= down;
                clip.setFrame(f);
            }
            if top != insets.top {
                insets.top = top;
                clip.setContentInsets(insets);
            }
        }
    }
);

/// Where the page goes when the find bar is shown, its lower edge at
/// `bar_bottom` (the scroll view is flipped): how far the clip view moves
/// down, and the clip's top inset after that. The clip begins under the bar,
/// so no text scrolls behind it. Newer Macs also put the bar's height in the
/// clip's top inset; that part is taken out, or the bar would be counted twice
/// (#78), and only an inset reaching below the bar is kept.
fn under_bar(bar_bottom: f64, clip_top: f64, inset_top: f64) -> (f64, f64) {
    let down = (bar_bottom - clip_top).max(0.0);
    (down, (clip_top + inset_top - (clip_top + down)).max(0.0))
}

impl Scroll {
    fn make(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSScrollView> {
        let s = Scroll::alloc(mtm).set_ivars(());
        // SAFETY: the designated initialiser of the superclass.
        let s: Retained<Scroll> = unsafe { msg_send![super(s), initWithFrame: frame] };
        s.into_super()
    }
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWFade"]
    #[ivars = bool]
    /// Lets lines of text fade out at the edge of the page instead of being cut.
    pub struct Fade;

    impl Fade {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let c = &colors().paper;
            let g = NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), c, &c.colorWithAlphaComponent(0.0));
            if let Some(g) = g {
                g.drawInRect_angle(self.bounds(), if *self.ivars() { 270.0 } else { 90.0 });
            }
        }

        #[unsafe(method(hitTest:))]
        fn hit(&self, _p: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }
);

impl Fade {
    fn new(mtm: MainThreadMarker, top: bool, frame: NSRect) -> Retained<Fade> {
        // SAFETY: the designated initialiser of the superclass.
        unsafe { msg_send![super(Fade::alloc(mtm).set_ivars(top)), initWithFrame: frame] }
    }
}

/// The most rows, the heading's among them, and columns the size grid offers,
/// and the room each square of it takes.
const GRID: (usize, usize) = (8, 10);
const SQUARE: f64 = 24.0;

/// The size the grid stands for at a point from its top left: rows and
/// columns, at least one of each and no more than it has.
fn grid_at(x: f64, y: f64) -> (usize, usize) {
    let n = |v: f64, most: usize| ((v / SQUARE).floor().max(0.0) as usize + 1).min(most);
    (n(y, GRID.0), n(x, GRID.1))
}

/// The size after an arrow key moves the grid's far corner by `rows` and `columns`.
fn grid_step(size: (usize, usize), rows: isize, columns: isize) -> (usize, usize) {
    let m = |v: usize, by: isize, most: usize| v.saturating_add_signed(by).clamp(1, most);
    (m(size.0, rows, GRID.0), m(size.1, columns, GRID.1))
}

/// What the grid says under its squares.
fn grid_words((rows, columns): (usize, usize)) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!("{columns} column{}, {rows} row{} with the heading", s(columns), s(rows))
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView, NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSizeGrid"]
    #[ivars = Cell<(usize, usize)>]
    /// Squares to choose a new table's size: the pointer or the arrow keys
    /// move its far corner, a click or Return makes it.
    struct SizeGrid;

    impl SizeGrid {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let (rows, columns) = self.ivars().get();
            for r in 0..GRID.0 {
                for k in 0..GRID.1 {
                    if r < rows && k < columns { NSColor::controlAccentColor() } else { NSColor::quaternaryLabelColor() }.setFill();
                    let at = NSRect::new(NSPoint::new(k as f64 * SQUARE, r as f64 * SQUARE), NSSize::new(SQUARE - 4.0, SQUARE - 4.0));
                    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(at, 3.0, 3.0).fill();
                }
            }
            let f = NSFont::systemFontOfSize(12.0);
            // SAFETY: each key is given the class AppKit documents for it.
            unsafe {
                let ink = NSColor::secondaryLabelColor();
                let a = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[&**f, &**ink]);
                NSString::from_str(&grid_words((rows, columns))).drawAtPoint_withAttributes(NSPoint::new(0.0, GRID.0 as f64 * SQUARE + 2.0), Some(&a));
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            self.point(e);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            self.point(e);
            NSApplication::sharedApplication(self.mtm()).stopModalWithCode(NSAlertFirstButtonReturn);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let by = match e.keyCode() {
                123 => (0, -1),
                124 => (0, 1),
                125 => (1, 0),
                126 => (-1, 0),
                // SAFETY: the same call, passed on, so Return and Escape reach the buttons.
                _ => return unsafe { msg_send![super(self), keyDown: e] },
            };
            self.set(grid_step(self.ivars().get(), by.0, by.1));
        }
    }
);

impl SizeGrid {
    fn point(&self, e: &NSEvent) {
        let at = self.convertPoint_fromView(e.locationInWindow(), None);
        if at.y < GRID.0 as f64 * SQUARE {
            self.set(grid_at(at.x, at.y));
        }
    }

    fn set(&self, size: (usize, usize)) {
        if self.ivars().replace(size) != size {
            self.setNeedsDisplay(true);
        }
    }
}

/// Asks the size of a new table: rows, the heading's among them, and columns.
pub fn ask_table_size(mtm: MainThreadMarker) -> Option<(usize, usize)> {
    let a = NSAlert::new(mtm);
    a.setMessageText(ns_string!("Table"));
    a.addButtonWithTitle(ns_string!("Insert"));
    a.addButtonWithTitle(ns_string!("Cancel"));
    let g = SizeGrid::alloc(mtm).set_ivars(Cell::new((3, 3)));
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(GRID.1 as f64 * SQUARE, GRID.0 as f64 * SQUARE + 20.0));
    // SAFETY: the designated initialiser of the superclass.
    let g: Retained<SizeGrid> = unsafe { msg_send![super(g), initWithFrame: frame] };
    let opts = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
    // SAFETY: the grid owns the area and outlives it.
    let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, opts, Some(&g), None) };
    g.addTrackingArea(&area);
    a.setAccessoryView(Some(&g));
    a.window().setInitialFirstResponder(Some(&g));
    (a.runModal() == NSAlertFirstButtonReturn).then(|| g.ivars().get())
}

/// Asks for a new name. One without an ending keeps the old one.
pub fn ask_name(mtm: MainThreadMarker, old: &str, ending: Option<String>) -> Option<String> {
    let a = NSAlert::new(mtm);
    a.setMessageText(ns_string!("Rename"));
    a.addButtonWithTitle(ns_string!("Rename"));
    a.addButtonWithTitle(ns_string!("Cancel"));
    let f = NSTextField::textFieldWithString(&NSString::from_str(old), mtm);
    f.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(260.0, 24.0)));
    a.setAccessoryView(Some(&f));
    a.window().setInitialFirstResponder(Some(&f));
    if run_ask(&a) != NSAlertFirstButtonReturn {
        return None;
    }
    let name = f.stringValue().to_string().trim().replace(['/', ':'], "-");
    if name.is_empty() || name.starts_with('.') || name == old {
        return None;
    }
    Some(match ending {
        Some(e) if Path::new(&name).extension().is_none() => format!("{name}.{e}"),
        _ => name,
    })
}

/// Shows an ask and waits for its answer. A test script answers it in its place.
pub fn run_ask(a: &NSAlert) -> NSModalResponse {
    #[cfg(feature = "dev")]
    if let Some(r) = crate::dev::answer_ask(a) {
        return r;
    }
    a.runModal()
}

/// Asks for a folder, starting in `from`.
pub fn choose_folder(mtm: MainThreadMarker, prompt: &str, from: Option<&Path>) -> Option<PathBuf> {
    #[cfg(feature = "dev")]
    if let Some(r) = crate::dev::answer_folder(prompt) {
        return r;
    }
    let p = NSOpenPanel::openPanel(mtm);
    p.setCanChooseFiles(false);
    p.setCanChooseDirectories(true);
    p.setCanCreateDirectories(true);
    p.setPrompt(Some(&NSString::from_str(prompt)));
    if let Some(f) = from {
        p.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&f.to_string_lossy()))));
    }
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    p.URL().and_then(|u| u.path()).map(|d| PathBuf::from(d.to_string()))
}

/// Asks for the words of a note. Empty is allowed.
pub fn ask_note(mtm: MainThreadMarker, old: &str) -> Option<String> {
    let a = NSAlert::new(mtm);
    a.setMessageText(ns_string!("Note"));
    a.addButtonWithTitle(ns_string!("Add"));
    a.addButtonWithTitle(ns_string!("Cancel"));
    let f = NSTextField::textFieldWithString(&NSString::from_str(old), mtm);
    f.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(260.0, 24.0)));
    a.setAccessoryView(Some(&f));
    a.window().setInitialFirstResponder(Some(&f));
    if a.runModal() != NSAlertFirstButtonReturn {
        return None;
    }
    Some(f.stringValue().to_string())
}

/// What the title bar shows besides the traffic lights.
#[derive(Debug, PartialEq, Eq)]
struct Bar {
    /// The file's name, centred.
    title: bool,
    /// A small dot after the name while there are unsaved changes.
    dot: bool,
    /// The outline button, at the right end.
    outline: bool,
}

/// The name always shows, so a page in Focus still says which file it is;
/// the outline button only when there are headings and Focus is off.
fn bar(focus: bool, heads: usize, edited: bool) -> Bar {
    Bar { title: true, dot: edited, outline: !focus && heads > 0 }
}

/// Room left at each side of the centred title, so it clears the traffic
/// lights at the left and the outline button at the right.
const TITLE_SIDE: f64 = 84.0;
// The traffic lights end near 70 points in; the holder of the share and outline buttons is 66 wide.
const HOLDER: f64 = 66.0;
const _: () = assert!(TITLE_SIDE >= 78.0 && TITLE_SIDE >= HOLDER + 4.0);

/// The foot strip goes in Focus mode, unless a conflict or failure waits for an answer.
fn bare_foot(focus: bool, stuck: bool) -> bool {
    focus && !stuck
}

/// What the next heading may take of a foot strip `measure` wide whose message
/// takes `message`, with a gap between them. None when too little is left.
fn heading_room(measure: f64, message: f64) -> Option<f64> {
    let room = measure - message - FOOT_GAP;
    (room >= FOOT_LEAST).then_some(room)
}

/// The foot's standing word count, such as `12 words`, and not a message.
fn standing_count(s: &str) -> bool {
    let Some((n, rest)) = s.split_once(' ') else { return false };
    n.chars().all(|c| c.is_ascii_digit() || c == ',') && matches!(rest, "word" | "words")
}

/// How far through the page, from the scroll, as a whole percent.
fn how_far(y: f64, doc: f64, view: f64) -> usize {
    let max = (doc - view).max(0.0);
    if max <= 1.0 { 100 } else { ((y / max) * 100.0).round().clamp(0.0, 100.0) as usize }
}

/// Minutes left from the words still ahead, at the usual reading pace.
fn minutes_left(words: usize, far: usize) -> Option<String> {
    let left = words.saturating_mul(100usize.saturating_sub(far.min(100))) / 100;
    if far >= 100 || left == 0 {
        None
    } else if left < 240 {
        Some("less than a minute left".into())
    } else {
        Some(format!("{} left", some((left + 120) / 240, "minute")))
    }
}

/// The reading foot: how far you are, and the minutes left when the words are known.
fn reading_place(far: usize, words: Option<usize>) -> String {
    match words.and_then(|n| minutes_left(n, far)) {
        Some(m) => format!("{far}% · {m}"),
        None => format!("{far}%"),
    }
}

/// A standing foot line, so the next heading can sit beside it.
fn standing_foot(s: &str) -> bool {
    standing_count(s) || s == "Reading" || s == "Read only" || s.ends_with('%') || s.contains("% · ")
}

fn some(n: usize, one: &str) -> String {
    let mut s = n.to_string();
    let mut i = s.len();
    while i > 3 {
        i -= 3;
        s.insert(i, ',');
    }
    format!("{s} {one}{}", if n == 1 { "" } else { "s" })
}

fn side_width() -> f64 {
    stored_width(crate::settings::store().doubleForKey(ns_string!("SideWidth")))
}

/// The sidebar's width as kept in the settings: none yet gives the usual one.
fn stored_width(w: f64) -> f64 {
    if w < 120.0 { 230.0 } else { w.min(600.0) }
}

/// The page keeps at least this much beside the sidebar.
const PAGE_LEAST: f64 = 300.0;

/// Where the sidebar goes in a window `total` wide: its left edge and width.
/// It stands at the right edge, and the page keeps the rest from the left.
fn side_place(total: f64, want: f64) -> (f64, f64) {
    let w = want.min(total - PAGE_LEAST).max(120.0);
    (total - w, w)
}

/// The width a drag of the sidebar's left edge to `x` asks for.
fn dragged_width(total: f64, x: f64) -> f64 {
    (total - x).clamp(140.0, 600.0)
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWGrip"]
    #[ivars = Weak<Page>]
    struct Grip;

    /// The edge of the sidebar, to pull it wider or narrower.
    impl Grip {
        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::columnResizeCursor());
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, _e: &NSEvent) {}

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, e: &NSEvent) {
            let total = self.window().and_then(|w| w.contentView()).map_or(0.0, |v| v.bounds().size.width);
            crate::settings::store().setDouble_forKey(dragged_width(total, e.locationInWindow().x), ns_string!("SideWidth"));
            if let Some(p) = self.ivars().upgrade() {
                p.split();
            }
        }
    }
);

impl Grip {
    fn new(mtm: MainThreadMarker, page: Weak<Page>) -> Retained<Grip> {
        let g = Grip::alloc(mtm).set_ivars(page);
        // SAFETY: the designated initialiser.
        let g: Retained<Grip> = unsafe { msg_send![super(g), initWithFrame: NSRect::ZERO] };
        g.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable | NSAutoresizingMaskOptions::ViewMinXMargin);
        g
    }
}

impl WindowDelegate {
    fn page(&self) -> Option<Rc<Page>> {
        self.ivars().page.upgrade()
    }

    /// The picture whose menu was opened, on disk, is renamed, moved, put in the Bin or uploaded.
    fn picture_file(&self, what: crate::picfiles::Act) {
        if let Some(p) = self.page()
            && let Some((Some(f), _, _)) = p.chosen.take()
        {
            crate::picfiles::act(&p, f, what);
        }
    }
}

impl Host for Page {
    fn resize(&self, step: isize) {
        Page::resize(self, step);
    }

    fn step(&self) {
        let me = self.me.clone();
        later(0.0, move || {
            if let Some(p) = me.upgrade() {
                p.view.close_step();
            }
        });
    }

    fn changed(&self) {
        self.passing.set(false);
        self.read_soon();
        self.settle_marks();
        self.set_edited(self.doc.borrow().changed(&self.view.whole()));
        self.catchword();
        self.show_count();
        self.show_changes_again();
        match self.stuck.get() {
            None => self.save_soon(0.5),
            // What stopped the save may be over, such as a full disk.
            Some(Stuck::Failed) => self.save_soon(2.0),
            Some(_) => self.keep_soon(),
        }
    }

    fn follow(&self, link: &str) {
        use catchword::link::{Target, look_with, target_in};
        let dir = self.path().parent().unwrap_or(Path::new("/")).to_path_buf();
        let home = PathBuf::from(NSHomeDirectory().to_string());
        let ws = NSWorkspace::sharedWorkspace();
        // Aliases are followed as the Mac would follow them on opening, and
        // the Mac says which folders are apps and other packages.
        let seen = |p: &Path| look_with(p, resolve_alias, |d| ws.isFilePackageAtPath(&NSString::from_str(&d.to_string_lossy())));
        // A name in double brackets is looked for in the notes of the folder, listed afresh.
        let notes = catchword::wiki::dest(link).and_then(|_| crate::app::wiki_scope(&dir, 0));
        let to = target_in(link, &dir, &home, seen, notes.as_deref());
        if cfg!(feature = "dev") {
            // A test build says where the link leads and opens nothing, but goes
            // to a place in this file, which touches nothing outside it.
            println!("follow {link} -> {to:?}");
            if !matches!(to, Target::Heading(_) | Target::Markdown(..)) {
                return;
            }
        }
        let open = |u: Option<Retained<NSURL>>| {
            if !u.is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u)) {
                self.note("That link can’t be opened.");
            }
        };
        let file_url = |p: &Path| Some(NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy())));
        match to {
            Target::Web(s) => open(NSURL::URLWithString(&NSString::from_str(&s))),
            Target::Heading(name) => {
                crate::app::leave(self);
                self.go_name(&name)
            }
            Target::Markdown(path, name) => {
                crate::app::leave(self);
                crate::app::open(&path);
                let real = std::fs::canonicalize(&path).unwrap_or(path);
                if let Some(p) = crate::app::pages().iter().find(|p| p.path() == real && !name.is_empty()) {
                    p.go_name(&name);
                }
            }
            Target::NewMarkdown(path) => self.offer(&path),
            // A folder opens in a Finder window; a file in the app the Mac has for its kind.
            Target::Folder(path) | Target::File(path) => open(file_url(&path)),
            Target::Program(path, what) => {
                if ask_to_run(self.view.mtm(), &path, what) {
                    open(file_url(&path));
                }
            }
            Target::Missing(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let place = path.parent().map(|d| crate::app::tilde(&clear(d))).unwrap_or_default();
                self.note(&format!("“{name}” isn’t there. The link leads to it in {place}."));
            }
            Target::Refused => self.note("That link can’t be opened."),
            Target::NoFolder => self.note("A name in double brackets leads to a note in this file’s folder. Save the file in a folder first."),
        }
    }

    fn go_heading(&self, h: usize) {
        self.go_to(h);
    }

    fn contents(&self) {
        self.show_outline(false);
    }

    fn find(&self, tag: isize) {
        self.find_action(tag);
    }

    fn find_shown(&self) -> bool {
        self.find.shown()
    }

    fn hide_find(&self) {
        self.find.hide(&self.window, &self.view);
    }

    fn drop_files(&self, urls: Vec<Retained<NSURL>>, at: usize) {
        let all: Vec<PathBuf> = urls.iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect();
        let (pictures, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| is_picture(p));
        if !pictures.is_empty() {
            self.add_pictures(&pictures, at);
        }
        for p in others {
            crate::app::open(&p);
        }
    }

    fn paste_picture(&self, png: Vec<u8>) {
        if !self.named_first() {
            return;
        }
        let day = NSDateFormatter::new();
        day.setDateFormat(Some(ns_string!("yyyy-MM-dd 'at' HH.mm.ss")));
        let name = format!("Picture {}.png", day.stringFromDate(&NSDate::now()));
        let made = self.picture_folder(true).and_then(|d| put(&d, &name, &png));
        match made {
            Ok(p) => self.insert_pictures(&[p], self.view.selected().location),
            Err(e) => self.note(&format!("The picture can’t be saved. {}.", reason(&e))),
        }
    }

    fn allow_web(&self) {
        let a = NSAlert::new(self.view.mtm());
        a.setMessageText(ns_string!("Show pictures and video from the web in this file?"));
        a.setInformativeText(ns_string!("The sites they are on can see that someone opened it."));
        a.addButtonWithTitle(ns_string!("Show Them"));
        a.addButtonWithTitle(ns_string!("Cancel"));
        if a.runModal() == NSAlertFirstButtonReturn {
            self.set_web(true);
        }
    }

    fn picture_menu(&self, file: Option<PathBuf>, line: usize, object: usize) -> Retained<NSMenu> {
        let mtm = self.view.mtm();
        self.chosen.replace(Some((file.clone(), line, object)));
        let m = NSMenu::new(mtm);
        let add = |m: &NSMenu, title: &str, action, tag: isize| {
            // SAFETY: the delegate implements these actions and lives as long as the window.
            unsafe {
                let i = m.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(action), ns_string!(""));
                i.setTarget(self.delegate.borrow().as_deref().map(|d| d as &AnyObject));
                i.setTag(tag);
            }
        };
        add(&m, "Look Closely", sel!(lookCloser:), 0);
        if file.is_some() {
            add(&m, "Show in Finder", sel!(revealPicture:), 0);
            add(&m, "Copy Picture", sel!(copyPicture:), 0);
        }
        if self.view.isEditable() && file.is_some() {
            m.addItem(&NSMenuItem::separatorItem(mtm));
            add(&m, "Rename Picture File…", sel!(renamePicture:), 0);
            add(&m, "Move Picture File To…", sel!(movePicture:), 0);
            add(&m, "Move Picture File to Bin…", sel!(binPicture:), 0);
            add(&m, "Upload Picture…", sel!(uploadPicture:), 0);
            m.addItem(&NSMenuItem::separatorItem(mtm));
        }
        if self.view.isEditable() {
            let sizes = NSMenu::new(mtm);
            for z in [25, 33, 50, 67, 80, 100, 150, 200] {
                add(&sizes, &format!("{z}%"), sel!(sizePicture:), z);
            }
            let i = NSMenuItem::new(mtm);
            i.setTitle(ns_string!("Size"));
            i.setSubmenu(Some(&sizes));
            m.addItem(&i);
        }
        m
    }

    fn diagram_menu(&self, lang: Rc<str>, src: Rc<str>, line: usize, object: usize) -> Retained<NSMenu> {
        self.diagram.replace(Some((lang, src)));
        self.chosen.replace(Some((None, line, object)));
        let m = NSMenu::new(self.view.mtm());
        for (title, action, tag) in [("Look Closely", sel!(lookCloser:), 0), ("Save Diagram as SVG…", sel!(saveDiagram:), 0), ("Save Diagram as PNG…", sel!(saveDiagram:), 1)] {
            // SAFETY: the delegate implements the action and lives as long as the window.
            unsafe {
                let i = m.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(action), ns_string!(""));
                i.setTarget(self.delegate.borrow().as_deref().map(|d| d as &AnyObject));
                i.setTag(tag);
            }
        }
        m
    }

    fn look_closely(&self, line: usize, object: usize) {
        if let Some(p) = self.me.upgrade() {
            crate::zoom::start(&p, line, object);
        }
    }

    fn may_tick(&self) -> bool {
        !self.readonly.get() && self.doc.borrow_mut().check_lock().is_none()
    }

    fn changed_view(&self) {
        if self.read_mode.get() {
            self.show_count();
        }
    }
}

pub fn later(seconds: f64, f: impl Fn() + 'static) -> Retained<NSTimer> {
    let b = block2::RcBlock::new(move |_: NonNull<NSTimer>| f());
    // SAFETY: the timer runs on the main run loop, the only thread that uses the block.
    unsafe {
        let t = NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &b);
        NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes);
        t
    }
}

/// Where a Finder alias leads; any other path as it is.
fn resolve_alias(p: &Path) -> PathBuf {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
    let how = NSURLBookmarkResolutionOptions::WithoutUI | NSURLBookmarkResolutionOptions::WithoutMounting;
    NSURL::URLByResolvingAliasFileAtURL_options_error(&url, how).ok().and_then(|u| u.path()).map_or_else(|| p.to_path_buf(), |s| PathBuf::from(s.to_string()))
}

/// Asks before opening a file that runs, saying what it is. Cancel is the
/// default, so Return does not run it.
fn ask_to_run(mtm: MainThreadMarker, path: &Path, what: &str) -> bool {
    let a = NSAlert::new(mtm);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    a.setMessageText(&NSString::from_str(&format!("Open “{name}”?")));
    a.setInformativeText(&NSString::from_str(&format!("It is {what}. Opening it may run it, and it can do anything you can on this Mac. Open it only if you trust where it came from.")));
    a.setAlertStyle(NSAlertStyle::Warning);
    a.addButtonWithTitle(ns_string!("Cancel"));
    a.addButtonWithTitle(ns_string!("Open"));
    a.runModal() == NSAlertSecondButtonReturn
}

/// A path without its `.` and `..`, so that it says where it leads.
fn clear(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// Writes a new file with a name like this one that is still free.
fn put(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let n = Path::new(name);
    let (stem, ext) = (n.file_stem().unwrap_or_default().to_string_lossy(), n.extension().unwrap_or_default().to_string_lossy());
    for i in 1..1000 {
        let p = dir.join(if i == 1 { name.to_owned() } else { format!("{stem} {i}.{ext}") });
        if std::fs::read(&p).is_ok_and(|b| b == bytes) {
            return Ok(p);
        }
        match catchword::doc::write_new(&p, bytes, false) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            r => return r.map(|()| p),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

impl Page {
    /// Goes to a heading by its name in a link, or to a footnote.
    fn go_name(&self, name: &str) {
        if let Some(at) = name.strip_prefix("fn-").and_then(|n| self.view.far_note(n)) {
            self.view.reach(at..at);
            self.view.choose(at, at);
            return;
        }
        // A formula by the name the exports give it, before a heading that happens to be named alike.
        if name.starts_with("eq-")
            && let Some(at) = self.view.formula_start(name)
        {
            self.view.reach(at..at);
            self.view.choose(at, at);
            return;
        }
        let p = self.view.parsed();
        if let Some(n) = name.strip_prefix("fn-") {
            if let Some(i) = p.lines.iter().position(|l| matches!(&l.marker, Some(Marker::Note(m)) if m == n)) {
                self.view.setSelectedRange(NSRange::new(p.starts[i] + p.lines[i].prefix, 0));
                self.view.scrollRangeToVisible(NSRange::new(p.starts[i], 0));
                return;
            }
        }
        let low = name.to_lowercase();
        match self.view.slugs().iter().position(|s| *s == low) {
            Some(h) => self.go_to(h),
            None if name.starts_with("fn-") => self.note("That footnote has no text."),
            None => self.note("No heading has that name."),
        }
    }

    /// A link to a file that is not there yet.
    fn offer(&self, path: &Path) {
        let a = NSAlert::new(self.view.mtm());
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        a.setMessageText(&NSString::from_str(&format!("Make “{name}”?")));
        let place = path.parent().map(|d| crate::app::tilde(&clear(d))).unwrap_or_default();
        a.setInformativeText(&NSString::from_str(&format!("The link leads to a file that isn’t there. It would go in {place}.")));
        a.addButtonWithTitle(ns_string!("Make File"));
        a.addButtonWithTitle(ns_string!("Cancel"));
        if a.runModal() != NSAlertFirstButtonReturn {
            return;
        }
        let made = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| catchword::doc::write_new(path, b"", false));
        match made {
            Ok(()) => crate::app::open(path),
            Err(e) => self.note(&format!("It can’t be made. {}.", reason(&e))),
        }
    }

    /// Pictures are named from the file's folder, so the file needs one.
    fn named_first(&self) -> bool {
        if !self.is_draft() {
            return true;
        }
        let a = NSAlert::new(self.view.mtm());
        a.setMessageText(ns_string!("Save the file first"));
        a.setInformativeText(ns_string!("Its pictures are kept near it."));
        a.addButtonWithTitle(ns_string!("Save…"));
        a.addButtonWithTitle(ns_string!("Cancel"));
        a.runModal() == NSAlertFirstButtonReturn && self.save_as()
    }

    /// Where pictures added to this file go; an error means they stay.
    fn picture_folder(&self, must: bool) -> std::io::Result<PathBuf> {
        let path = self.path();
        let dir = path.parent().unwrap_or(Path::new("/")).to_owned();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(to) = front_matter(&self.view.opening(), "typora-copy-images-to") {
            let to = dir.join(to.replace("${filename}", &stem));
            // The file may name a folder of its own. Elsewhere, only one that exists.
            if !clear(&to).starts_with(clear(&dir)) && !to.is_dir() {
                return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "The folder this file names for pictures isn’t there"));
            }
            return Ok(to);
        }
        match crate::settings::picture_folder() {
            1 => Ok(dir.join(format!("{stem}.assets"))),
            2 => Ok(dir),
            3 if !must => Err(std::io::ErrorKind::Unsupported.into()),
            _ => Ok(dir.join("assets")),
        }
    }

    pub fn add_pictures(&self, files: &[PathBuf], at: usize) {
        if !self.view.isEditable() || !self.named_first() {
            return;
        }
        let dir = self.path().parent().map(Path::to_owned).unwrap_or_default();
        let mut out = Vec::new();
        for f in files {
            let real = std::fs::canonicalize(f).unwrap_or_else(|_| f.clone());
            // One that is already near the file is only linked to.
            let near = real.starts_with(&dir);
            match self.picture_folder(false) {
                Ok(d) if !near => {
                    let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    match std::fs::read(&real).and_then(|b| put(&d, &name, &b)) {
                        Ok(p) => out.push(p),
                        Err(e) => self.note(&format!("“{name}” can’t be copied. {}.", reason(&e))),
                    }
                }
                _ => out.push(real),
            }
        }
        self.insert_pictures(&out, at);
    }

    fn insert_pictures(&self, files: &[PathBuf], at: usize) {
        let at = if self.view.core().wide.get().is_some() && at == self.view.selected().location {
            // Paste or a menu command: the picture goes to the selection, not
            // to the caret the view shows while that selection is away.
            if !self.view.gather_whole() {
                self.view.gather(false);
            }
            self.view.selected().location
        } else {
            at
        };
        if files.is_empty() {
            return;
        }
        let dir = self.path().parent().map(Path::to_owned).unwrap_or_default();
        let mut s = files
            .iter()
            .map(|p| {
                let alt = p.file_stem().unwrap_or_default().to_string_lossy().replace(['[', ']'], "");
                format!("![{alt}]({})", percent_encode(&relative(&dir, p)))
            })
            .collect::<Vec<_>>()
            .join(" ");
        let sel = self.view.selected();
        let r = if sel.location == at { sel } else { NSRange::new(at, 0) };
        if self.view.in_code(at) {
            s = files.iter().map(|p| relative(&dir, p)).collect::<Vec<_>>().join(" ");
        }
        self.view.edit(r, &s, Some("Add Picture"));
    }

    pub fn set_web(&self, yes: bool) {
        crate::app::allow_web(&self.path(), yes);
        self.view.core().web.set(yes);
        self.view.restyle();
    }

    /// Tells the view where the file is.
    fn settle_folder(&self) {
        let p = self.path();
        let c = self.view.core();
        c.folder.replace(p.parent().map(Path::to_owned).unwrap_or_default());
        c.web.set(crate::app::web_allowed(&p));
    }

    /// Fills the window with the picture or diagram whose menu was opened.
    fn look_at_chosen(&self) {
        let chosen = self.chosen.borrow().clone();
        if let Some((_, line, object)) = chosen {
            self.look_closely(line, object);
        }
    }

    /// View > Look Closely: at the one the caret is on, or the first in view.
    pub fn look_closely_here(&self) {
        if let Some(p) = self.me.upgrade() {
            crate::zoom::start_here(&p);
        }
    }

    fn picked(&self, a: isize) {
        let Some((file, line, n)) = self.chosen.take() else { return };
        match (a, file) {
            (0, Some(f)) => {
                let u = NSURL::fileURLWithPath(&NSString::from_str(&f.to_string_lossy()));
                NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[u]));
            }
            (1, Some(f)) => {
                let b = crate::commands::board();
                b.clearContents();
                let place = crate::pictures::Place::File(f.clone());
                if let Some(i) = crate::pictures::image(&place, true) {
                    b.writeObjects(&NSArray::from_retained_slice(&[ProtocolObject::from_retained(i)]));
                }
            }
            (z, _) if z > 1 => self.view.size_picture(line, n, z as u32),
            _ => {}
        }
    }

    pub fn new(mtm: MainThreadMarker, path: &Path, kept: &Path, size: f64) -> std::io::Result<Rc<Page>> {
        let (doc, text) = Doc::open(path, kept)?;
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(860.0, 820.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
        // SAFETY: the designated initialiser; the window is kept by `Retained`, not released on close.
        let window = unsafe {
            let w = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false);
            w.setReleasedWhenClosed(false);
            w
        };
        let c = colors();
        // The title bar is the page's paper, with no line under it; the Mac's
        // own title and document icon give way to Catchword's (`title` below).
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        window.setBackgroundColor(Some(&c.paper));
        window.setContentMinSize(NSSize::new(340.0, 260.0));
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        let content = window.contentView().expect("a new window has a content view");
        let b = content.bounds();
        let main = NSView::initWithFrame(NSView::alloc(mtm), b);
        main.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        content.addSubview(&main);
        let content = main.clone();

        let scroll = Scroll::make(mtm, NSRect::new(NSPoint::new(0.0, FOOT), NSSize::new(b.size.width, b.size.height - FOOT)));
        scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scroll.setHasVerticalScroller(true);
        scroll.setHasHorizontalScroller(false);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setBackgroundColor(&c.paper);
        scroll.contentView().setPostsBoundsChangedNotifications(true);

        let note = NSTextField::labelWithString(ns_string!(""), mtm);
        note.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        note.setTextColor(Some(&c.soft));
        note.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        note.setSelectable(false);
        let button = |title: &str| {
            // SAFETY: the target and action are set below, before the button can be pressed.
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm) };
            b.setControlSize(NSControlSize::Small);
            b.setFont(Some(&NSFont::systemFontOfSize(11.0)));
            b.setHidden(true);
            b
        };
        let foot = Foot { note, mine: button("Keep Mine"), disk: button("Use File on Disk"), word: button("") };
        foot.word.setBordered(false);
        foot.word.setAlignment(NSTextAlignment::Right);
        let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("list.bullet.indent"), Some(ns_string!("Outline")));
        // SAFETY: as above.
        let outline = match &symbol {
            Some(i) => unsafe { NSButton::buttonWithImage_target_action(i, None, None, mtm) },
            None => button("Outline"),
        };
        outline.setBordered(false);
        outline.setContentTintColor(Some(&c.soft));
        outline.setToolTip(Some(ns_string!("Outline")));
        let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("square.and.arrow.up"), Some(ns_string!("Share")));
        // SAFETY: as above.
        let share = match &symbol {
            Some(i) => unsafe { NSButton::buttonWithImage_target_action(i, None, None, mtm) },
            None => button("Share"),
        };
        share.setBordered(false);
        share.setContentTintColor(Some(&c.soft));
        share.setToolTip(Some(ns_string!("Share")));
        share.setHidden(false);
        let title = NSTextField::labelWithString(ns_string!(""), mtm);
        title.setAlignment(NSTextAlignment::Center);
        title.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        title.setUsesSingleLineMode(true);
        title.setSelectable(false);

        let low = Fade::new(mtm, false, NSRect::new(NSPoint::new(0.0, FOOT), NSSize::new(b.size.width, 18.0)));
        let page = Rc::new_cyclic(|me: &Weak<Page>| {
            let host: Weak<dyn Host> = me.clone();
            let (view, text) = TextView::new(mtm, size, host);
            Page {
                window,
                view,
                scroll,
                foot,
                outline,
                share,
                popover: RefCell::new(None),
                backs: RefCell::new(Vec::new()),
                marks: RefCell::new(catchword::marks::Kept { dev: 0, ino: 0, path: String::new(), marks: Vec::new() }),
                find: FindBar::new(mtm, me.clone()),
                title,
                main: main.clone(),
                side: RefCell::new(None),
                grip: Grip::new(mtm, me.clone()),
                passing: Cell::new(false),
                opened: RefCell::new(None),
                compare: RefCell::new(None),
                before_other: RefCell::new(None),
                fade: Fade::new(mtm, true, NSRect::new(NSPoint::new(0.0, b.size.height - 18.0), NSSize::new(b.size.width, 18.0))),
                low: low.clone(),
                delegate: RefCell::new(None),
                _text: text,
                doc: RefCell::new(doc),
                watch: RefCell::new(None),
                stuck: Cell::new(None),
                crowded: Cell::new(false),
                focus: Cell::new(false),
                readonly: Cell::new(false),
                read_mode: Cell::new(false),
                was_source: Cell::new(false),
                counted: Cell::new(None),
                timer: RefCell::new(None),
                since: Cell::new(None),
                saving: Cell::new(false),
                reading: Cell::new(false),
                note_timer: RefCell::new(None),
                look_timer: RefCell::new(None),
                changes_timer: RefCell::new(None),
                id: crate::app::next_id(),
                next: Cell::new(None),
                kept: Cell::new(None),
                dropped: Cell::new(false),
                own_size: Cell::new(false),
                chosen: RefCell::default(),
                diagram: RefCell::default(),
                me: me.clone(),
            }
        });

        let d = WindowDelegate::alloc(mtm).set_ivars(Ivars { page: Rc::downgrade(&page) });
        // SAFETY: a plain initialiser of the superclass.
        let d: Retained<WindowDelegate> = unsafe { msg_send![super(d), init] };
        page.window.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        let aim = |b: &NSButton, action: Sel| {
            // SAFETY: the delegate implements the action and lives as long as the page.
            unsafe {
                b.setTarget(Some(&d));
                b.setAction(Some(action));
            }
        };
        aim(&page.foot.mine, sel!(keepMine:));
        aim(&page.foot.disk, sel!(useDisk:));
        aim(&page.foot.word, sel!(goNext:));
        aim(&page.outline, sel!(showOutline:));
        aim(&page.share, sel!(showShare:));
        // SAFETY: the observer takes a notification and is removed in `stop`.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&d, sel!(scrolled:), Some(NSViewBoundsDidChangeNotification), Some(&page.scroll.contentView()));
        }
        *page.delegate.borrow_mut() = Some(d);

        page.scroll.setDocumentView(Some(&page.view));
        let w = page.scroll.contentSize();
        page.view.setFrame(NSRect::new(NSPoint::ZERO, w));
        content.addSubview(&page.scroll);
        content.addSubview(&page.find.view);
        for v in [&page.foot.mine, &page.foot.disk, &page.foot.word] {
            content.addSubview(v);
        }
        content.addSubview(&page.foot.note);
        low.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMaxYMargin);
        page.fade.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin);
        content.addSubview(&low);
        content.addSubview(&page.fade);

        let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(HOLDER, 28.0)));
        page.share.setFrame(NSRect::new(NSPoint::new(2.0, 2.0), NSSize::new(26.0, 24.0)));
        page.outline.setFrame(NSRect::new(NSPoint::new(34.0, 2.0), NSSize::new(26.0, 24.0)));
        holder.addSubview(&page.share);
        holder.addSubview(&page.outline);
        let side = NSTitlebarAccessoryViewController::new(mtm);
        side.setView(&holder);
        side.setLayoutAttribute(NSLayoutAttribute::Right);
        page.window.addTitlebarAccessoryViewController(&side);

        // The name goes in the title bar beside the traffic lights, centred
        // across the whole bar and kept clear of the buttons at each end.
        // SAFETY: the title bar view is only read, and given one more subview.
        if let Some(top) = page.window.standardWindowButton(NSWindowButton::CloseButton).and_then(|b| unsafe { b.superview() }) {
            let r = top.bounds();
            let h = 18.0;
            page.title.setFrame(NSRect::new(NSPoint::new(TITLE_SIDE, ((r.size.height - h) / 2.0).round()), NSSize::new((r.size.width - 2.0 * TITLE_SIDE).max(0.0), h)));
            page.title.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin);
            top.addSubview(&page.title);
        }
        page.name();
        page.settle_folder();
        *page.opened.borrow_mut() = Some(text.clone());
        page.view.load(&text);
        page.load_marks();
        page.show_bar();
        page.show_lock();
        page.start_watch();
        page.window.makeFirstResponder(Some(&page.view));
        page.arrange();
        page.read_soon();
        page.doc.borrow().changed(&page.view.whole());
        page.show_count();
        Ok(page)
    }

    pub(crate) fn share_button(&self) -> Retained<NSButton> {
        self.share.clone()
    }

    pub fn path(&self) -> PathBuf {
        self.doc.borrow().path().to_owned()
    }

    fn name(&self) {
        let p = self.path();
        if self.is_draft() {
            self.window.setTitle(&NSString::from_str(&p.file_stem().unwrap_or_default().to_string_lossy()));
            self.window.setRepresentedURL(None);
        } else {
            self.window.setTitle(&NSString::from_str(&p.file_name().unwrap_or_default().to_string_lossy()));
            self.window.setRepresentedURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))));
        }
        self.show_bar();
    }

    /// Marks the page as changed since it was saved, or not, in the close
    /// button and in the title.
    fn set_edited(&self, on: bool) {
        self.window.setDocumentEdited(on);
        self.show_bar();
    }

    /// Shows the title bar's parts as `bar` says: the name in the page's type
    /// and soft ink, a dot in the second ink after it while edited, and the
    /// outline button.
    fn show_bar(&self) {
        let b = bar(self.focus.get(), self.view.head_count(), self.window.isDocumentEdited());
        self.outline.setHidden(!b.outline);
        self.title.setHidden(!b.title);
        let c = colors();
        let f = font(13.0, TEXT);
        let style = NSMutableParagraphStyle::new();
        style.setAlignment(NSTextAlignment::Center);
        style.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        let name = self.window.title().to_string();
        let parts: Vec<(String, &NSColor)> = if b.dot { vec![(name, &c.soft), ("\u{2009}\u{2022}".into(), &c.red)] } else { vec![(name, &c.soft)] };
        let whole = NSMutableAttributedString::new();
        for (s, color) in parts {
            // SAFETY: each key is given the class AppKit documents for it.
            let a = unsafe {
                NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[&***f, &***color, &***style])
            };
            // SAFETY: the attributes are a dictionary of string keys.
            let part = unsafe { NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(&s), Some(&a)) };
            whole.appendAttributedString(&part);
        }
        self.title.setAttributedStringValue(&whole);
    }

    /// It has no name of its own yet.
    pub fn is_draft(&self) -> bool {
        let dir = crate::app::drafts();
        self.path().parent().is_some_and(|p| p == dir || std::fs::canonicalize(&dir).is_ok_and(|d| p == d))
    }

    /// After the file got another name or place.
    fn renamed(&self) {
        self.free();
        let _ = catchword::marks::moved(&crate::app::marks_dir(), &self.path());
        self.load_marks();
        self.name();
        self.settle_folder();
        self.view.restyle();
        self.start_watch();
        self.show_lock();
        self.since.set(None);
        self.set_edited(self.doc.borrow().changed(&self.view.whole()));
        if !self.is_draft() {
            crate::app::note_recent(&self.path());
        }
        crate::app::remember();
    }

    /// True when the file has the name the person chose.
    pub fn save_as(&self) -> bool {
        self.view.finish_composing();
        let old = self.path();
        let draft = self.is_draft();
        let panel = NSSavePanel::savePanel(self.view.mtm());
        let name = if draft { self.first_words() } else { old.file_name().unwrap_or_default().to_string_lossy().into_owned() };
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        panel.setCanCreateDirectories(true);
        panel.setExtensionHidden(false);
        if !draft && let Some(d) = old.parent() {
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&d.to_string_lossy()))));
        }
        if panel.runModal() != NSModalResponseOK {
            return false;
        }
        let Some(to) = panel.URL().and_then(|u| u.path()) else { return false };
        self.save_to(Path::new(&to.to_string()))
    }

    pub fn save_to(&self, to: &Path) -> bool {
        let mut to = to.to_owned();
        if to.extension().is_none() {
            to.set_extension("md");
        }
        let old = self.path();
        let draft = self.is_draft();
        let real = std::fs::canonicalize(&to).unwrap_or_else(|_| to.clone());
        if real == old {
            self.look();
            return self.save();
        }
        if crate::app::pages().iter().any(|p| p.path() == real) {
            crate::app::alert("That file is open in another window.", "Close it first, or choose another name.");
            return false;
        }
        let r = self.doc.borrow_mut().save_as(self.view.whole(), &to);
        if let Err(e) = r {
            crate::app::alert("The file can’t be saved there.", &format!("{}.", reason(&e)));
            return false;
        }
        let _ = catchword::marks::rekey(&crate::app::marks_dir(), &old, &self.path());
        self.renamed();
        if draft {
            // Its text is now in the file with a name.
            let _ = std::fs::remove_file(&old);
        }
        true
    }

    /// A name for a new file, from its first line.
    pub fn first_words(&self) -> String {
        let t = self.view.opening();
        let line = t.lines().map(|l| l.trim_start_matches(['#', '-', '*', '>', ' ', '[', ']'])).find(|l| !l.trim().is_empty()).unwrap_or("Untitled");
        let s: String = line.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '\'' | ',')).take(48).collect();
        format!("{}.md", if s.trim().is_empty() { "Untitled" } else { s.trim() })
    }

    pub fn duplicate(&self) {
        self.view.finish_composing();
        let r = self.doc.borrow().duplicate(self.view.whole(), None);
        match r {
            Ok(p) => crate::app::open(&p),
            Err(e) => crate::app::alert("The file can’t be duplicated.", &format!("{}.", reason(&e))),
        }
    }

    pub fn rename(&self) {
        let old = self.path();
        let name = old.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(n) = ask_name(self.view.mtm(), &name, old.extension().map(|e| e.to_string_lossy().into_owned())) {
            self.move_to(&old.with_file_name(n));
        }
    }

    pub fn move_file(&self) {
        let p = NSOpenPanel::openPanel(self.view.mtm());
        p.setCanChooseFiles(false);
        p.setCanChooseDirectories(true);
        p.setCanCreateDirectories(true);
        p.setPrompt(Some(ns_string!("Move")));
        if p.runModal() != NSModalResponseOK {
            return;
        }
        if let Some(d) = p.URL().and_then(|u| u.path()) {
            self.move_to(&Path::new(&d.to_string()).join(self.path().file_name().unwrap_or_default()));
        }
    }

    pub fn move_to(&self, to: &Path) {
        if to == self.path() {
            return;
        }
        self.look();
        self.save();
        let old = self.path();
        // What links to this file by its name is found before the name goes.
        let real_dir = |p: &Path| p.parent().and_then(|d| std::fs::canonicalize(d).ok());
        let fixes = if !self.is_draft() && real_dir(to) == real_dir(&old) { crate::relink::plan(&old, &old.with_file_name(to.file_name().unwrap_or_default())) } else { Vec::new() };
        // The watcher would take the move for someone else's.
        self.watch.borrow_mut().take();
        let r = self.doc.borrow_mut().move_to(to);
        match r {
            Ok(()) => {
                self.renamed();
                crate::relink::ask(&old, &self.path(), fixes);
            }
            Err(e) => {
                self.start_watch();
                let why = if e.kind() == std::io::ErrorKind::AlreadyExists { "A file with that name is already there".into() } else { reason(&e) };
                crate::app::alert("The file can’t be moved there.", &format!("{why}."));
            }
        }
    }

    /// The text on paper, without the window's margins: light, unless `night`.
    pub fn paper(&self, info: &NSPrintInfo, text: f64, night: bool) -> (Retained<TextView>, Retained<TextDelegate>) {
        self.paper_of(info, text, night, &self.view.whole())
    }

    /// The same for some other text, such as the start of the file.
    pub fn paper_of(&self, info: &NSPrintInfo, text: f64, night: bool, body: &catchword::text::Text) -> (Retained<TextView>, Retained<TextDelegate>) {
        let mtm = self.view.mtm();
        let none: Weak<Page> = Weak::new();
        let size = info.imageablePageBounds().size;
        let p = info.paperSize();
        let width = (p.width - info.leftMargin() - info.rightMargin()).min(size.width).max(100.0);
        let (v, d) = TextView::new(mtm, text, none);
        v.core().paper.set(true);
        v.core().night.set(night);
        v.core().folder.replace(self.view.core().folder.borrow().clone());
        v.core().web.set(self.view.core().web.get());
        v.setDrawsBackground(false);
        // SAFETY: the name is a constant exported by AppKit.
        v.setAppearance(NSAppearance::appearanceNamed(unsafe { if night { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } }).as_deref());
        v.setTextContainerInset(NSSize::ZERO);
        v.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width, 100.0)));
        v.load(body);
        v.fit();
        let name = self.path().file_name().unwrap_or_default().to_string_lossy().into_owned();
        v.core().pages.borrow_mut().dress(crate::paging::saved(), self.heading_title(), name);
        (v, d)
    }

    pub fn print_info() -> Retained<NSPrintInfo> {
        let shared = NSPrintInfo::sharedPrintInfo();
        // SAFETY: copying a print info gives a print info.
        let info: Retained<NSPrintInfo> = unsafe { msg_send![&*shared, copy] };
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
        info.setHorizontallyCentered(false);
        info.setVerticallyCentered(false);
        crate::paging::margins_to(&info, &crate::paging::saved());
        info
    }

    pub fn print(&self) {
        self.view.finish_composing();
        let info = Self::print_info();
        let (v, _d) = self.paper(&info, 11.0, false);
        let op = NSPrintOperation::printOperationWithView_printInfo(&v, &info);
        op.setJobTitle(Some(&self.window.title()));
        op.runOperation();
    }

    fn start_watch(&self) {
        let (path, me) = (self.path(), crate::app::Tag::of(self));
        *self.watch.borrow_mut() = Some(watch(&path, move |s| {
            dispatch2::DispatchQueue::main().exec_async(move || {
                if let Some(p) = me.page() {
                    p.seen(s);
                }
            });
        }));
    }

    fn seen(&self, s: Seen) {
        match s {
            Seen::Changed => self.look(),
            Seen::Moved(to) => {
                self.doc.borrow_mut().moved(&to);
                self.name();
                self.start_watch();
                self.look();
            }
        }
    }

    fn stop(&self) {
        self.watch.borrow_mut().take();
        for t in [&self.timer, &self.note_timer, &self.look_timer, &self.changes_timer] {
            if let Some(t) = t.borrow_mut().take() {
                t.invalidate();
            }
        }
        if let Some(d) = self.delegate.borrow().as_ref() {
            // SAFETY: removes what `new` added.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(d) };
        }
    }

    // Saving.

    fn save_soon(&self, seconds: f64) {
        // Someone who types without a pause is still saved every few seconds.
        let since = self.since.get().unwrap_or_else(Instant::now);
        self.since.set(Some(since));
        self.save_in(if since.elapsed() > Duration::from_secs(4) { 0.0 } else { seconds });
    }

    fn save_in(&self, wait: f64) {
        if let Some(t) = self.timer.borrow_mut().take() {
            t.invalidate();
        }
        let me = self.me.clone();
        *self.timer.borrow_mut() = Some(later(wait, move || {
            if let Some(p) = me.upgrade() {
                p.autosave();
            }
        }));
    }

    /// Writes the change to the file. True when nothing is left unsaved.
    pub fn save(&self) -> bool {
        self.wait_save();
        self.write_now()
    }

    /// Autosave: the disk work runs away from the window, so typing is not held up.
    fn autosave(&self) {
        if self.saving.get() {
            self.save_in(0.2);
            return;
        }
        let text = self.view.whole();
        if self.view.composing() {
            self.save_in(0.5);
            return;
        }
        if self.stuck.get() == Some(Stuck::Failed) {
            self.stuck.set(None);
        }
        if self.stuck.get().is_some() {
            return;
        }
        if !self.doc.borrow().changed(&text) {
            self.since.set(None);
            return;
        }
        match self.doc.borrow_mut().prepare_save(text) {
            Ok(Err(s)) => {
                let _ = self.take_saved(Ok(s), false);
            }
            Ok(Ok(work)) => {
                self.saving.set(true);
                let tag = crate::app::Tag::of(self);
                dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::Utility)).exec_async(move || {
                    let r = work.run();
                    let text = work.text().clone();
                    dispatch2::DispatchQueue::main().exec_async(move || {
                        if let Some(p) = tag.page() {
                            p.saving.set(false);
                            let saved = r.map(|done| p.doc.borrow_mut().finish_save(text, done));
                            let _ = p.take_saved(saved, true);
                        }
                    });
                });
            }
            Err(e) => {
                let _ = self.take_saved(Err(e), false);
            }
        }
    }

    fn wait_save(&self) {
        // The finish of a save is queued on the main thread, so the loop must run.
        while self.saving.get() {
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
        }
    }

    fn write_now(&self) -> bool {
        let text = self.view.whole();
        if self.view.composing() {
            self.save_in(0.5);
            return false;
        }
        let failed = self.stuck.get() == Some(Stuck::Failed);
        if failed {
            self.stuck.set(None);
        }
        if self.stuck.get().is_some() {
            return !self.doc.borrow().changed(&text);
        }
        if !self.doc.borrow().changed(&text) {
            self.since.set(None);
            return true;
        }
        let r = self.doc.borrow_mut().save(&text);
        self.take_saved(r, failed)
    }

    fn take_saved(&self, r: std::io::Result<Saved>, failed: bool) -> bool {
        match r {
            Ok(Saved::Written | Saved::Unchanged) => {
                let left = self.doc.borrow().changed(&self.view.whole());
                if left {
                    self.set_edited(true);
                    self.save_soon(0.5);
                    return false;
                }
                self.since.set(None);
                if failed {
                    self.show("");
                }
                self.retie_marks();
                self.doc.borrow().changed(&self.view.whole());
                self.set_edited(false);
                self.foot.mine.setHidden(true);
                true
            }
            Ok(Saved::DiskChanged | Saved::Missing) => {
                self.look();
                let left = self.doc.borrow().changed(&self.view.whole());
                if left && self.stuck.get().is_none() {
                    self.save_in(0.5);
                }
                !left
            }
            Ok(Saved::Locked) => {
                self.show_lock();
                self.hold(Stuck::Failed, "This file is read only, so your change isn’t saved.");
                false
            }
            Ok(Saved::Unencodable(c)) => {
                self.hold(Stuck::Failed, &self.cannot_hold(c));
                false
            }
            Err(e) => {
                self.hold(Stuck::Failed, &format!("Not saved. {}.", reason(&e)));
                false
            }
        }
    }

    /// Compares with the disk, and takes in what another program changed.
    /// This window's text `step` sizes larger or smaller, at once; `0` gives it the usual size back.
    pub fn resize(&self, step: isize) {
        let now = crate::theme::SIZES.iter().position(|s| *s == self.view.core().size.get()).unwrap_or(3) as isize;
        let new = if step == 0 { crate::app::default_size() } else { crate::theme::SIZES[(now + step).clamp(0, crate::theme::SIZES.len() as isize - 1) as usize] };
        self.own_size.set(step != 0);
        self.show_size(new);
    }

    /// A change of the usual size reaches a window that was not given its own.
    pub fn follow_size(&self) {
        if !self.own_size.get() {
            self.show_size(crate::app::default_size());
        }
    }

    /// Whether this window's size is its own.
    pub fn has_own_size(&self) -> bool {
        self.own_size.get()
    }

    fn show_size(&self, size: f64) {
        self.view.core().size.set(size);
        self.view.restyle();
        self.arrange();
    }

    pub fn look(&self) {
        // Text must not move under a pressed mouse button or an input method,
        // and a file that is still being written is not read.
        if self.saving.get() || self.view.busy() || self.doc.borrow().settling() {
            let me = self.me.clone();
            if let Some(t) = self.look_timer.borrow_mut().replace(later(0.2, move || {
                if let Some(p) = me.upgrade() {
                    p.look();
                }
            })) {
                t.invalidate();
            }
            return;
        }
        let text = self.view.whole();
        let r = self.doc.borrow_mut().check(&text);
        match r {
            Ok(Change::None) => {
                if self.stuck.get().is_some() {
                    self.free();
                    self.save();
                }
            }
            Ok(Change::Reload(t)) => {
                self.free();
                *self.before_other.borrow_mut() = Some(text.clone());
                self.view.take(&t.into());
                self.after_take();
            }
            Ok(Change::Replaced(t)) => {
                self.free();
                *self.before_other.borrow_mut() = Some(text.clone());
                self.view.take(&t.into());
                self.after_take();
                self.note("Another program undid your last change. Your version is in File > Kept Versions.");
            }
            Ok(Change::Merged(t)) => {
                self.free();
                *self.before_other.borrow_mut() = Some(text.clone());
                self.view.take(&t.into());
                self.after_take();
                self.note("Merged with a change from another program.");
                self.save();
            }
            Ok(Change::Conflict) => self.hold(Stuck::Conflict, "This file also changed on disk, in the same place."),
            Ok(Change::Missing) => self.hold(Stuck::Missing, "This file was moved or deleted."),
            Ok(Change::Unreadable) => self.hold(Stuck::Unreadable, "The file on disk is no longer plain text."),
            Err(e) => self.hold(Stuck::Failed, &format!("The file can’t be read. {}.", reason(&e))),
        }
        self.show_lock();
    }

    /// Collects what the rest of a long file says, away from the window.
    fn read_soon(&self) {
        if !self.view.is_long() || self.reading.replace(true) {
            return;
        }
        let tag = crate::app::Tag::of(self);
        later(0.3, move || {
            if let Some(p) = tag.page() {
                p.read_ahead();
            }
        });
    }

    fn read_ahead(&self) {
        let Some(job) = self.view.job() else {
            self.reading.set(false);
            self.view.read_again();
            self.show_bar();
            self.catchword();
            if let Some(s) = self.side().filter(|s| s.showing() == Show::Outline) {
                s.refresh();
            }
            return;
        };
        let tag = crate::app::Tag::of(self);
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::Utility)).exec_async(move || {
            let d = job.run();
            dispatch2::DispatchQueue::main().exec_async(move || {
                if let Some(p) = tag.page() {
                    p.view.job_done(d);
                    p.read_ahead();
                }
            });
        });
    }

    fn cannot_hold(&self, c: char) -> String {
        let name = self.doc.borrow().encoding().name();
        format!("Not saved: {name} can’t hold “{c}” (U+{:04X}). Take it out to save; nothing else is lost.", c as u32)
    }

    /// Marks what differs from an earlier copy: `how` is `opened`, `git`,
    /// `other` (before another program changed the file) or `off`.
    /// Only the look of the page changes, never its text or its steps.
    pub fn show_changes(&self, how: &str) {
        let found = match how {
            "opened" => self.opened.borrow().as_ref().map(|t| ("the file as opened".to_owned(), t.whole())),
            "other" => {
                let kept = self.before_other.borrow().as_ref().map(|t| ("the file before another program changed it".to_owned(), t.whole()));
                if kept.is_none() {
                    self.note("No other program has changed this file while it was open.");
                    return;
                }
                kept
            }
            "git" => match git_copy(&self.path()) {
                Ok(t) => Some(("the last Git commit".to_owned(), t)),
                Err(why) => {
                    crate::app::alert("The last Git commit can’t be compared.", &why);
                    return;
                }
            },
            _ => None,
        };
        match found {
            Some((label, was)) => self.compare_with(label, was),
            None => {
                self.compare.take();
                self.view.set_changes(Vec::new());
                self.note("Changes are hidden.");
            }
        }
    }

    /// Marks what differs from `was`, a copy that is called `label`.
    pub fn compare_with(&self, label: String, was: String) {
        let now = self.view.whole().whole();
        // A file with Windows line endings may be in Git with the other kind.
        let was = match (now.contains("\r\n"), was.contains("\r\n")) {
            (true, false) => was.replace('\n', "\r\n"),
            (false, true) => was.replace("\r\n", "\n"),
            _ => was,
        };
        let list = catchword::changes::between(&was, &now);
        let n = list.len();
        *self.compare.borrow_mut() = Some((label.clone(), was));
        self.view.set_changes(list);
        self.note(&match n {
            0 => format!("No changes from {label}."),
            1 => format!("1 change from {label}."),
            n => format!("{n} changes from {label}."),
        });
    }

    /// Compares with a file chosen in a panel, a kept version or any other.
    pub fn compare_with_file(&self, file: &Path, what: &str) {
        match read_copy(file) {
            Ok(t) => {
                let name = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.compare_with(format!("{what} {name}"), t);
            }
            Err(why) => crate::app::alert(&format!("{} can’t be compared.", file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())), &why),
        }
    }

    /// What the page is compared with, if changes are shown.
    pub fn comparing(&self) -> Option<String> {
        self.compare.borrow().as_ref().map(|c| c.0.clone())
    }

    /// Whether another program has changed the file, so its earlier text is kept.
    pub fn has_other(&self) -> bool {
        self.before_other.borrow().is_some()
    }

    /// How many changes are shown.
    pub fn change_count(&self) -> usize {
        self.view.core().changes.borrow().len()
    }

    /// After an edit or a change from another program. In a large file the
    /// comparison takes longer than a key should, so it waits for a pause in
    /// the typing; until then the marks are not drawn, for they could be in the
    /// wrong place.
    fn show_changes_again(&self) {
        if self.compare.borrow().is_none() {
            return;
        }
        if self.view.units() < LARGE_COMPARE {
            self.find_changes();
            return;
        }
        self.view.mark_changes_stale();
        let me = self.me.clone();
        if let Some(t) = self.changes_timer.borrow_mut().replace(later(0.25, move || {
            if let Some(p) = me.upgrade() {
                p.changes_timer.borrow_mut().take();
                p.find_changes();
            }
        })) {
            t.invalidate();
        }
    }

    /// A comparison that is waiting for a pause is made now.
    fn settle_changes(&self) {
        if let Some(t) = self.changes_timer.borrow_mut().take() {
            t.invalidate();
            self.find_changes();
        }
    }

    fn find_changes(&self) {
        let Some((_, was)) = self.compare.borrow().clone() else { return };
        let now = self.view.whole().whole();
        self.view.set_changes(catchword::changes::between(&was, &now));
    }

    /// Goes to the next change, or the one before, and selects it. It goes
    /// round to the other end when there is none further on.
    pub fn go_change(&self, forward: bool) {
        self.settle_changes();
        let list = self.view.core().changes.borrow().clone();
        if list.is_empty() {
            self.note(if self.compare.borrow().is_some() { "No changes." } else { "Changes are not shown. View > Show Changes." });
            return;
        }
        let at = self.view.chosen().start;
        let found = if forward { list.iter().position(|c| c.now.start > at) } else { list.iter().rposition(|c| c.now.start < at) };
        let (i, round) = match found {
            Some(i) => (i, false),
            None => (if forward { 0 } else { list.len() - 1 }, list.len() > 1),
        };
        let c = &list[i];
        self.view.reach(c.now.clone());
        self.view.choose(c.now.start, c.now.end);
        let of = format!("Change {} of {}", i + 1, list.len());
        let was = if c.was.is_empty() { "Added.".to_owned() } else { format!("Was “{}”.", catchword::changes::shown(&c.was).trim()) };
        self.note(&if round { format!("{of}, from the {}. {was}", if forward { "start" } else { "end" }) } else { format!("{of}. {was}") });
    }

    /// Puts the words of an earlier copy back where the change is that the
    /// cursor is in or the selection is. It is one step to undo.
    pub fn take_back_change(&self) {
        self.settle_changes();
        let list = self.view.core().changes.borrow().clone();
        let sel = self.view.chosen();
        let Some(c) = list.iter().find(|c| c.now.start <= sel.start && sel.end <= c.now.end).cloned() else {
            self.note("Put the cursor in a change first. Next Change goes to one.");
            return;
        };
        if !self.view.change(c.now, &c.was, Some("Take Back Change")) {
            self.note("This page can’t be changed.");
            return;
        }
        // The page is marked again by the change itself.
        let left = self.change_count();
        self.note(&match left {
            0 => "Change taken back. No changes are left.".to_owned(),
            1 => "Change taken back. 1 is left.".to_owned(),
            n => format!("Change taken back. {n} are left."),
        });
    }

    /// Reads the file again in another encoding, when the guess was wrong.
    pub fn reopen_as(&self, name: &str) {
        let Some(enc) = Encoding::from_name(name) else { return };
        self.view.finish_composing();
        self.look();
        if self.stuck.get().is_some() || self.doc.borrow().changed(&self.view.whole()) {
            crate::app::alert("Save your changes first.", "Reopening reads the file again from the disk, and would replace them.");
            return;
        }
        let t = self.doc.borrow_mut().reopen_as(enc);
        match t {
            Some(t) => {
                self.view.take(&t.into());
                self.after_take();
                self.show_lock();
                self.note(&format!("Reopened as {}.", enc.name()));
            }
            None => {
                crate::app::alert(&format!("The file can’t be read as {}.", enc.name()), "Some of its bytes aren’t text in that encoding, or wouldn’t be saved back the same. It is left as it was.")
            }
        }
    }

    pub fn encoding(&self) -> Encoding {
        self.doc.borrow().encoding()
    }

    fn after_take(&self) {
        self.read_soon();
        self.settle_marks();
        self.set_edited(self.doc.borrow().changed(&self.view.whole()));
        self.catchword();
        self.show_count();
        self.show_changes_again();
    }

    fn show_lock(&self) {
        let lock = self.doc.borrow_mut().check_lock();
        let edit = lock.is_none() && !self.readonly.get() && !self.read_mode.get();
        if self.view.isEditable() != edit {
            self.view.setEditable(edit);
            self.view.setSelectable(true);
        }
        if self.stuck.get().is_none() {
            match lock {
                Some(Locked::Permission) => self.show("Read only"),
                Some(Locked::NotText) => self.show("Read only: not text in an encoding Catchword knows. File > Reopen with Encoding can try one."),
                None if self.read_mode.get() => self.show_reading(),
                None if self.readonly.get() => self.show("Read only"),
                None => {
                    let n = self.foot.note.stringValue().to_string();
                    if n.starts_with("Read only") || n == "Reading" || standing_foot(&n) && n.contains('%') {
                        self.show_count();
                    }
                }
            }
        }
    }

    /// View > Read Only keeps a writable file from being changed.
    pub fn set_read_only(&self, on: bool) {
        self.readonly.set(on);
        self.show_lock();
        if !on {
            self.show_count();
        }
    }

    pub fn read_only(&self) -> bool {
        self.readonly.get()
    }

    /// View > Reading Mode: read without a cursor. Nothing changes, marks never
    /// show, and the keys turn pages.
    pub fn set_reading(&self, on: bool) {
        if on == self.read_mode.get() {
            return;
        }
        self.read_mode.set(on);
        if on {
            self.was_source.set(self.view.core().source.get());
            self.view.core().source.set(false);
        } else if self.was_source.replace(false) {
            self.view.core().source.set(true);
        }
        self.show_lock();
        self.view.set_reading(on);
        self.show_count();
        self.arrange();
    }

    pub fn reading(&self) -> bool {
        self.read_mode.get()
    }

    fn hold(&self, s: Stuck, why: &str) {
        let new = self.stuck.replace(Some(s)) != Some(s);
        let said = self.foot.note.stringValue().to_string() == why;
        if let Some(t) = self.note_timer.borrow_mut().take() {
            t.invalidate();
        }
        self.foot.mine.setTitle(&NSString::from_str(match s {
            Stuck::Missing => "Save It Again",
            Stuck::Failed => "Try Again",
            _ => "Keep Mine",
        }));
        self.foot.mine.setHidden(false);
        self.foot.disk.setHidden(s != Stuck::Conflict);
        self.show(why);
        self.set_edited(self.doc.borrow().changed(&self.view.whole()) || s == Stuck::Missing);
        if new {
            if !said {
                self.view.announce(why);
            }
            self.keep_soon();
        }
    }

    fn free(&self) {
        self.stuck.set(None);
        self.foot.mine.setHidden(true);
        self.foot.disk.setHidden(true);
        self.show("");
    }

    /// While saving is stopped, unsaved text still gets a copy on disk.
    fn keep_soon(&self) {
        let me = self.me.clone();
        if let Some(t) = self.timer.borrow_mut().take() {
            t.invalidate();
        }
        *self.timer.borrow_mut() = Some(later(if self.stuck.get() == Some(Stuck::Failed) { 5.0 } else { 1.5 }, move || {
            let Some(p) = me.upgrade() else { return };
            if p.stuck.get().is_none() || p.view.composing() {
                return;
            }
            // The edit that was in the way may have been undone.
            p.look();
            if p.stuck.get().is_none() {
                return;
            }
            let _ = p.keep_copy();
            if p.stuck.get() == Some(Stuck::Failed) {
                p.keep_soon();
            }
        }));
    }

    /// Puts the window's text in Kept Versions, once for each version.
    fn keep_copy(&self) -> std::io::Result<()> {
        let text = self.view.whole();
        if !self.doc.borrow().changed(&text) && self.stuck.get() != Some(Stuck::Missing) {
            return Ok(());
        }
        let mut h = std::hash::DefaultHasher::new();
        text.pieces().for_each(|p| std::hash::Hasher::write(&mut h, p));
        let h = std::hash::Hasher::finish(&h);
        if self.kept.get() != Some(h) {
            self.doc.borrow().keep_text(&text)?;
            self.kept.set(Some(h));
        }
        Ok(())
    }

    /// The window is going away, asked or not.
    fn last_save(&self) {
        self.view.finish_composing();
        if self.dropped.get() || (self.is_draft() && self.view.is_blank()) {
            return;
        }
        if !self.save() || self.stuck.get() == Some(Stuck::Missing) {
            let _ = self.keep_copy();
        }
    }

    fn keep_mine(&self) {
        if self.stuck.get() == Some(Stuck::Failed) {
            self.free();
            self.look();
            self.save();
            return;
        }
        let r = self.doc.borrow_mut().keep_mine(self.view.whole());
        match r {
            Ok(Saved::Written | Saved::Unchanged) => {
                self.free();
                self.set_edited(false);
                self.start_watch();
                self.since.set(None);
            }
            Ok(Saved::DiskChanged | Saved::Missing) => self.look(),
            Ok(Saved::Locked) => self.hold(Stuck::Failed, "This file is read only, so your change isn’t saved."),
            Ok(Saved::Unencodable(c)) => self.hold(Stuck::Failed, &self.cannot_hold(c)),
            Err(e) => self.hold(Stuck::Failed, &format!("Not saved. {}.", reason(&e))),
        }
        self.window.makeFirstResponder(Some(&self.view));
    }

    fn use_disk(&self) {
        self.view.finish_composing();
        let r = self.doc.borrow_mut().use_disk(self.view.whole());
        match r {
            Ok(Some(t)) => {
                self.free();
                self.view.take(&t.into());
                self.after_take();
                self.since.set(None);
                self.note("Your version is in File > Kept Versions.");
            }
            Ok(None) => self.hold(Stuck::Unreadable, "The file on disk is no longer plain text."),
            Err(e) => self.hold(Stuck::Failed, &format!("The file can’t be read. {}.", reason(&e))),
        }
        self.window.makeFirstResponder(Some(&self.view));
    }

    /// Saves before closing. Asks only when that is not possible.
    pub fn may_close(&self, quitting: bool) -> bool {
        self.view.finish_composing();
        if self.is_draft() && self.stuck.get().is_none() {
            if self.view.is_blank() {
                let _ = std::fs::remove_file(self.path());
                return true;
            }
            // At quit it stays as it is and comes back at the next start.
            if !quitting {
                return self.close_draft();
            }
        }
        for _ in 0..100 {
            if !self.doc.borrow().settling() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.look();
        // The file is gone from the disk, so this text may be the last there is.
        if quitting && self.stuck.get() == Some(Stuck::Missing) {
            let _ = self.keep_copy();
        }
        if self.save() || !self.doc.borrow().changed(&self.view.whole()) {
            return true;
        }
        let a = NSAlert::new(self.view.mtm());
        a.setMessageText(&NSString::from_str(&format!("“{}” has a change that isn’t saved.", self.window.title())));
        a.setInformativeText(&NSString::from_str(&format!("{} If you close it, your version goes to File > Kept Versions.", self.foot.note.stringValue())));
        a.addButtonWithTitle(ns_string!("Cancel"));
        a.addButtonWithTitle(ns_string!("Close"));
        if a.runModal() == NSAlertFirstButtonReturn {
            return false;
        }
        match self.keep_copy() {
            Ok(()) => true,
            Err(e) => {
                self.show(&format!("No copy could be made, so the window stays open. {}.", reason(&e)));
                false
            }
        }
    }

    fn close_draft(&self) -> bool {
        self.save();
        let a = NSAlert::new(self.view.mtm());
        a.setMessageText(ns_string!("Keep this new file?"));
        a.setInformativeText(ns_string!("If you don’t, its text goes to File > Kept Versions."));
        a.addButtonWithTitle(ns_string!("Save…"));
        a.addButtonWithTitle(ns_string!("Cancel"));
        a.addButtonWithTitle(ns_string!("Don’t Keep"));
        match a.runModal() {
            r if r == NSAlertFirstButtonReturn => self.save_as(),
            r if r == NSAlertThirdButtonReturn => self.drop_draft(),
            _ => false,
        }
    }

    pub fn drop_draft(&self) -> bool {
        // The copy comes first; without it nothing is removed.
        if self.doc.borrow().keep_text(self.view.whole()).is_err() {
            self.note("No copy could be made, so the file stays.");
            return false;
        }
        self.watch.borrow_mut().take();
        self.dropped.set(true);
        let _ = std::fs::remove_file(self.path());
        true
    }

    // The foot of the page.

    fn show(&self, s: &str) {
        self.foot.note.setStringValue(&NSString::from_str(s));
        self.arrange();
    }

    /// A line that goes away by itself.
    pub fn note(&self, s: &str) {
        if self.stuck.get().is_some() {
            return;
        }
        self.show(s);
        self.view.announce(s);
        let me = self.me.clone();
        if let Some(t) = self.note_timer.borrow_mut().replace(later(5.0, move || {
            if let Some(p) = me.upgrade()
                && p.stuck.get().is_none()
            {
                p.note_timer.borrow_mut().take();
                p.show_count();
                p.show_lock();
            }
        })) {
            t.invalidate();
        }
    }

    /// The word count stays at the foot, without a shortcut.
    pub(crate) fn show_count(&self) {
        if self.stuck.get().is_some() || self.note_timer.borrow().is_some() {
            return;
        }
        if self.read_mode.get() {
            self.show_reading();
            return;
        }
        if self.readonly.get() {
            if self.foot.note.stringValue().to_string() != "Read only" {
                self.show("Read only");
            }
            return;
        }
        if self.doc.borrow_mut().check_lock().is_some() {
            return;
        }
        if self.view.is_long() {
            return self.count_long_into_foot();
        }
        let core = self.view.core();
        let text = core.text.borrow().clone();
        let n = words(&text, &core.parsed.borrow());
        self.counted.set(Some(n));
        self.show(&some(n, "word"));
    }

    /// The foot while reading: Reading, or how far you are if that is wanted.
    fn show_reading(&self) {
        if !crate::settings::on("ReadPlace") {
            if self.foot.note.stringValue().to_string() != "Reading" {
                self.show("Reading");
            }
            return;
        }
        if self.counted.get().is_none() {
            if self.view.is_long() {
                self.count_long_into_foot();
            } else {
                let core = self.view.core();
                let text = core.text.borrow().clone();
                self.counted.set(Some(words(&text, &core.parsed.borrow())));
            }
        }
        let y = self.scroll.contentView().bounds().origin.y;
        let doc = self.view.frame().size.height;
        let view = self.scroll.contentSize().height;
        let s = reading_place(how_far(y, doc, view), self.counted.get());
        if self.foot.note.stringValue().to_string() != s {
            self.show(&s);
        }
    }

    /// A long file is counted away from the window, and by its words and lines.
    fn count_long(&self) {
        let (text, sel) = (self.view.whole(), self.view.chosen());
        let all = sel.is_empty();
        let extras = crate::settings::extras();
        let tag = crate::app::Tag::of(self);
        self.note("Counting…");
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let r = if all { 0..text.len() } else { text.byte_of(sel.start)..text.byte_of(sel.end) };
            let (mut n, mut at) = (0, 0);
            let part = text.part(r);
            for p in catchword::book::Book::new(part.clone(), extras).parts() {
                let s = part.string(at..at + p.len);
                at += p.len;
                n += words(&s, &catchword::markdown::parse_part(&s, &if at > s.len() && p.lead().is_empty() { "\n".into() } else { p.lead().to_owned() }, extras));
            }
            let mut s = format!("{}, {}", some(n, "word"), some(part.lines() + 1, "line"));
            if n >= 240 {
                s.push_str(&format!(", {} to read", some((n + 120) / 240, "minute")));
            }
            dispatch2::DispatchQueue::main().exec_async(move || {
                if let Some(p) = tag.page() {
                    p.note(&if all { s } else { format!("Selected: {s}") });
                }
            });
        });
    }

    fn count_long_into_foot(&self) {
        let text = self.view.whole();
        let extras = crate::settings::extras();
        let tag = crate::app::Tag::of(self);
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let part = text.part(0..text.len());
            let (mut n, mut at) = (0, 0);
            for p in catchword::book::Book::new(part.clone(), extras).parts() {
                let s = part.string(at..at + p.len);
                at += p.len;
                n += words(&s, &catchword::markdown::parse_part(&s, &if at > s.len() && p.lead().is_empty() { "\n".into() } else { p.lead().to_owned() }, extras));
            }
            dispatch2::DispatchQueue::main().exec_async(move || {
                if let Some(p) = tag.page()
                    && p.stuck.get().is_none()
                    && p.note_timer.borrow().is_none()
                {
                    p.counted.set(Some(n));
                    if p.read_mode.get() {
                        p.show_reading();
                    } else if !p.readonly.get() {
                        p.show(&some(n, "word"));
                    }
                }
            });
        });
    }

    pub fn count(&self) {
        if self.view.is_long() {
            return self.count_long();
        }
        let core = self.view.core();
        let (text, sel) = (core.text.borrow().clone(), self.view.selected());
        let all = sel.length == 0;
        let shown = self.view.shown(if all { NSRange::new(0, text.encode_utf16().count()) } else { sel });
        let n = if all { words(&text, &core.parsed.borrow()) } else { words_in(&shown) };
        let letters = shown.chars().filter(|c| !matches!(c, '\n' | '\r')).count();
        let lines = shown.trim_end().lines().count();
        // As many words a minute as most people read.
        let mut s = format!("{}, {}, {}", some(n, "word"), some(letters, "character"), some(lines, "line"));
        if n >= 240 {
            s.push_str(&format!(", {} to read", some((n + 120) / 240, "minute")));
        }
        self.note(&if all { s } else { format!("Selected: {s}") });
    }

    /// The next heading, set at the foot of the page as printers did.
    fn catchword(&self) {
        self.fade.setHidden(false);
        let (_, below) = self.view.around();
        if let Some(s) = self.side.borrow().as_ref()
            && s.showing() == Show::Outline
        {
            s.follow();
        }
        if self.next.replace(below) == below && below.is_none() {
            return;
        }
        let note = self.foot.note.stringValue().to_string();
        let busy = !note.is_empty() && !standing_foot(&note);
        let word = &self.foot.word;
        let Some(h) = below else {
            word.setHidden(true);
            return;
        };
        let Some(text) = self.view.head(h).map(|h| h.text) else { return };
        let c = colors();
        let f = font(13.0, crate::theme::Face { italic: true, ..TEXT });
        let style = NSMutableParagraphStyle::new();
        style.setAlignment(NSTextAlignment::Right);
        style.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // SAFETY: each key is given the class AppKit documents for it.
        let title = unsafe {
            let a =
                NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[&***f, &***c.soft, &***style]);
            NSAttributedString::new_with_attributes(&NSString::from_str(&text), &a)
        };
        word.setAttributedTitle(&title);
        self.place_heading();
        word.setAccessibilityLabel(Some(&NSString::from_str(&format!("Next heading: {text}"))));
        let narrow = self.main.frame().size.width < 620.0;
        word.setHidden(busy && narrow || self.stuck.get().is_some() || self.crowded.get() || self.bare());
    }

    pub fn arrange(&self) {
        let bare = self.bare();
        self.foot.note.setHidden(bare);
        self.low.setHidden(bare);
        let width = self.main.bounds().size.width;
        let (left, measure) = self.view.core().column(self.scroll.contentSize().width);
        let buttons: Vec<_> = [&self.foot.disk, &self.foot.mine].into_iter().filter(|b| !b.isHidden()).collect();
        let mut taken = 0.0;
        let mut tall = 0.0f64;
        for b in &buttons {
            b.sizeToFit();
            taken += b.frame().size.width + 6.0;
            tall = tall.max(b.frame().size.height);
        }
        // The message has the line beside the buttons, or the next heading. One
        // too long for that is read whole, on lines of its own above the buttons.
        let beside = if self.stuck.get().is_some() {
            measure - taken - 2.0
        } else if width < 620.0 {
            measure
        } else {
            measure * 0.55
        };
        let note = &self.foot.note;
        let folds = note.attributedStringValue().size().width + 6.0 > beside;
        note.setUsesSingleLineMode(!folds);
        note.setLineBreakMode(if folds { NSLineBreakMode::ByWordWrapping } else { NSLineBreakMode::ByTruncatingTail });
        note.setMaximumNumberOfLines(if folds { 0 } else { 1 });
        let (wide, high) = match note.cell() {
            Some(c) if folds => (measure + 4.0, c.cellSizeForBounds(NSRect::new(NSPoint::ZERO, NSSize::new(measure + 4.0, 200.0))).height.ceil()),
            _ => ((note.attributedStringValue().size().width + 6.0).min(beside).max(40.0), 16.0),
        };
        let under = if folds && !buttons.is_empty() { tall + 6.0 } else { 0.0 };
        let foot = if bare {
            0.0
        } else if folds {
            (high + under + 14.0).max(FOOT)
        } else {
            FOOT
        };
        let size = self.main.bounds().size;
        self.scroll.setFrame(NSRect::new(NSPoint::new(0.0, foot), NSSize::new(size.width, size.height - foot)));
        self.low.setFrameOrigin(NSPoint::new(0.0, foot));
        // The middle of the row of buttons, or of a message that stands alone.
        let row = if under > 0.0 { 8.0 + tall / 2.0 } else { foot / 2.0 + 2.0 };
        let place = |v: &NSView, x: f64, w: f64, y: f64, h: f64| v.setFrame(NSRect::new(NSPoint::new(x, (y - h / 2.0).round()), NSSize::new(w.max(0.0), h)));
        let mut right = left + measure;
        for b in &buttons {
            let s = b.frame().size;
            right -= s.width;
            place(b, right, s.width, row, s.height);
            right -= 6.0;
        }
        let up = if under > 0.0 { 6.0 + under + high / 2.0 } else { row };
        place(note, left - 2.0, wide.max(40.0), up, high);
        self.place_heading();
        self.find.wear();
        self.find.place(self.main.bounds());
        self.catchword();
    }

    /// The message keeps its room; the next heading takes what is left of the
    /// line, cut short with an ellipsis, or is left out when little is.
    fn place_heading(&self) {
        let (left, measure) = self.view.core().column(self.scroll.contentSize().width);
        let note = &self.foot.note;
        let folds = note.maximumNumberOfLines() == 0;
        let room = if folds { None } else { heading_room(measure, note.frame().size.width) };
        self.crowded.set(room.is_none());
        let word = &self.foot.word;
        let wide = (word.attributedTitle().size().width + 8.0).min(room.unwrap_or(0.0));
        let foot = self.low.frame().origin.y;
        word.setFrame(NSRect::new(NSPoint::new((left + measure - wide).round(), (foot / 2.0 + 2.0 - 10.0).round()), NSSize::new(wide.max(0.0), 20.0)));
        if room.is_none() {
            word.setHidden(true);
        }
    }

    pub fn side(&self) -> Option<Retained<Side>> {
        self.side.borrow().clone()
    }

    /// Focus mode leaves only the text: no sidebar, outline button or
    /// foot strip. Nothing is dimmed.
    pub fn set_focus(&self, on: bool) {
        let was = self.focus.replace(on);
        if on {
            self.hide_side();
            self.hide_outline();
        }
        for a in self.window.titlebarAccessoryViewControllers().iter() {
            a.setHidden(on);
        }
        self.show_bar();
        self.arrange();
        // Only when Focus really turns off, not for each new window.
        if was && !on {
            self.view.scrollRangeToVisible(self.view.selected());
        }
    }

    pub fn focused(&self) -> bool {
        self.focus.get()
    }

    /// What shows, for the test script.
    pub fn shown(&self) -> String {
        let hidden = self.window.titlebarAccessoryViewControllers().iter().filter(|a| a.isHidden()).count();
        let tabs = self.window.tabGroup().is_some_and(|t| t.isTabBarVisible());
        format!(
            "side={} accessories_hidden={hidden} tab_bar={tabs} foot_note_hidden={} scroll_y={} bare={} popover={}",
            self.side().is_some(),
            self.foot.note.isHidden(),
            self.scroll.frame().origin.y,
            self.bare(),
            self.popover.borrow().is_some()
        )
    }

    /// Whether the foot strip is left out: in Focus mode, unless it holds a
    /// message that needs an answer.
    fn bare(&self) -> bool {
        bare_foot(self.focus.get(), self.stuck.get().is_some())
    }

    /// Catchword has no sidebar. Files, outline and search stay in menus
    /// and the heading popover.
    pub fn show_side(&self, _what: Show, _toggle: bool) {}

    pub fn hide_side(&self) {
        if let Some(s) = self.side.take() {
            s.removeFromSuperview();
            self.grip.removeFromSuperview();
            self.split();
            self.window.makeFirstResponder(Some(&self.view));
        }
    }

    /// Gives the sidebar and the page their widths: the page on the left,
    /// the sidebar at the right edge.
    pub(crate) fn split(&self) {
        let Some(b) = self.window.contentView().map(|v| v.bounds().size) else { return };
        let (x, w) = self.side().map_or((b.width, 0.0), |s| {
            let (x, w) = side_place(b.width, side_width());
            s.setFrame(NSRect::new(NSPoint::new(x, 0.0), NSSize::new(w, b.height)));
            (x, w)
        });
        self.grip.setFrame(NSRect::new(NSPoint::new(x - 4.0, 0.0), NSSize::new(8.0, b.height)));
        self.view.holding(|| {
            self.main.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(b.width - w, b.height)));
            self.arrange();
        });
    }

    pub fn go_line(&self, line: usize, words: &str, how: catchword::pattern::How) {
        self.view.go_line(line, words, how);
        self.window.makeFirstResponder(Some(&self.view));
    }

    pub fn go_to(&self, h: usize) {
        self.view.go_to(h);
        self.window.makeFirstResponder(Some(&self.view));
    }

    /// Command-F, Option-Command-F, and the other Find menu items.
    pub fn find_action(&self, tag: isize) {
        match tag {
            1 => self.find.show(&self.window, &self.view, false),
            12 => self.find.show(&self.window, &self.view, true),
            11 | 13 => self.hide_find(),
            2 => {
                if !self.find.shown() {
                    self.find.show(&self.window, &self.view, self.find.replacing());
                }
                self.find.look(&self.view, false, false);
            }
            3 => {
                if !self.find.shown() {
                    self.find.show(&self.window, &self.view, self.find.replacing());
                }
                self.find.look(&self.view, true, false);
            }
            7 => self.find.take_selection(&self.view),
            5 | 6 => self.find.put(&self.view),
            4 | 8 => self.find.put_all(&self.view),
            _ => {}
        }
        self.arrange();
    }

    fn marks_dir() -> PathBuf {
        crate::app::marks_dir()
    }

    /// Reads the marks of this file, finds them again in the text, and draws them.
    pub fn load_marks(&self) {
        let path = self.path();
        let mut kept = catchword::marks::load(&Self::marks_dir(), &path);
        kept.path = path.to_string_lossy().into_owned();
        if let Some((dev, ino)) = catchword::marks::id_of(&path) {
            kept.dev = dev;
            kept.ino = ino;
        }
        self.marks.replace(kept);
        self.settle_marks();
        if self.marks.borrow().marks.iter().any(|m| m.lost) {
            self.note("A mark lost its place.");
        }
    }

    /// Puts each mark back on its words, or says it lost its place. Writes
    /// only Catchword's own store, never the Markdown file.
    pub(crate) fn settle_marks(&self) {
        let text = self.view.whole().whole();
        {
            let mut k = self.marks.borrow_mut();
            catchword::marks::relocate(&mut k.marks, &text);
            let _ = catchword::marks::save(&Self::marks_dir(), &k);
        }
        self.draw_marks();
    }

    /// After the Markdown is saved, the file may have a new inode.
    fn retie_marks(&self) {
        let path = self.path();
        let mut k = self.marks.borrow_mut();
        let _ = catchword::marks::retie(&Self::marks_dir(), &mut k, &path);
    }

    fn draw_marks(&self) {
        let ranges = self.marks.borrow().marks.iter().filter(|m| !m.lost && m.len > 0).map(|m| (m.start, m.len)).collect();
        self.view.set_reader(ranges);
    }

    fn keep_mark(&self, m: catchword::marks::Mark) {
        self.marks.borrow_mut().marks.push(m);
        self.settle_marks();
    }

    fn span_or_note(&self) -> Option<(usize, usize)> {
        let r = self.view.chosen();
        (r.start < r.end).then_some((r.start, r.end - r.start))
    }

    /// Marks the selected passage. The file is not changed.
    pub fn highlight(&self) {
        let Some((start, len)) = self.span_or_note() else {
            self.note("Select a passage to mark.");
            return;
        };
        let text = self.view.whole().whole();
        self.keep_mark(catchword::marks::Mark::span(catchword::marks::Kind::Highlight, &text, start, len, ""));
    }

    /// Marks the selected passage and keeps a note with it.
    pub fn add_note(&self, words: Option<&str>) {
        let Some((start, len)) = self.span_or_note() else {
            self.note("Select a passage to mark.");
            return;
        };
        let note = match words {
            Some(s) => s.to_owned(),
            None => match ask_note(self.view.mtm(), "") {
                Some(s) => s,
                None => return,
            },
        };
        let text = self.view.whole().whole();
        self.keep_mark(catchword::marks::Mark::span(catchword::marks::Kind::Note, &text, start, len, &note));
    }

    /// Marks this place in the file.
    pub fn bookmark(&self) {
        let at = self.view.chosen().start;
        let text = self.view.whole().whole();
        self.keep_mark(catchword::marks::Mark::bookmark(&text, at));
    }

    /// Where the top of the view is, as words, for Back and for the next opening.
    pub fn spot(&self) -> Option<catchword::place::Spot> {
        let text = self.view.whole().whole();
        Some(catchword::place::Spot { path: self.path(), mark: catchword::place::anchor(&text, self.view.top_unit())? })
    }

    /// Goes to a place kept as words, or says its words are gone.
    pub fn go_spot(&self, m: &catchword::marks::Mark) {
        let text = self.view.whole().whole();
        match catchword::place::find(m, &text) {
            Some(at) => self.show_top(at),
            None => self.note("That place has changed too much to find."),
        }
    }

    fn show_top(&self, at: usize) {
        self.view.go_unit(at, 0.0);
        self.view.choose(at, at);
        self.window.makeFirstResponder(Some(&self.view));
    }

    /// Keeps where the top of the view is, for the next opening of this file.
    /// The Markdown is not changed.
    pub fn keep_place(&self) {
        if !crate::settings::on("RememberPlace") || self.view.is_blank() {
            return;
        }
        let text = self.view.whole().whole();
        let _ = catchword::place::keep(&crate::app::places_dir(), &self.path(), &text, self.view.top_unit());
    }

    /// A file just opened goes to the place it was left at, when nothing has
    /// taken it elsewhere already (a link to a heading, a line asked for).
    pub fn restore_place(&self) {
        if !crate::settings::on("RememberPlace") || self.view.chosen() != (0..0) || self.scroll.contentView().bounds().origin.y > 0.0 {
            return;
        }
        let text = self.view.whole().whole();
        if let Some(at) = catchword::place::kept(&crate::app::places_dir(), &self.path(), &text).filter(|at| *at > 0) {
            self.show_top(at);
            // A long page is laid out as it is shown, so the first jump can land
            // a little off. Once more, unless the person has moved in the meantime.
            let me = self.me.clone();
            let _ = later(0.3, move || {
                if let Some(p) = me.upgrade()
                    && p.view.chosen() == (at..at)
                    && p.view.top_unit() != at
                {
                    p.show_top(at);
                }
            });
        }
    }

    pub fn go_mark(&self, i: usize) {
        let Some(m) = self.marks.borrow().marks.get(i).cloned() else { return };
        if m.lost {
            self.note("This mark lost its place.");
            return;
        }
        self.view.go_unit(m.start, self.view.visibleRect().size.height * 0.3);
        self.view.choose(m.start, m.start + m.len);
        self.window.makeFirstResponder(Some(&self.view));
    }

    /// Takes a mark off. The Markdown file is not changed.
    pub fn take_mark(&self, i: usize) {
        let open = self.popover.borrow().is_some();
        {
            let mut k = self.marks.borrow_mut();
            if !catchword::marks::take_off(&mut k.marks, i) {
                return;
            }
            let _ = catchword::marks::save(&Self::marks_dir(), &k);
        }
        self.draw_marks();
        self.hide_outline();
        if open {
            self.show_marks(false);
        }
    }

    /// Takes off the mark on the caret or selection.
    pub fn remove_mark(&self) {
        self.settle_marks();
        let r = self.view.chosen();
        let i = catchword::marks::on_passage(&self.marks.borrow().marks, r.start, r.end.saturating_sub(r.start));
        let Some(i) = i else {
            self.note("This passage has no mark.");
            return;
        };
        self.take_mark(i);
    }

    /// The marks, as a popover. Same kind of place as the outline.
    pub fn show_marks(&self, toggle: bool) {
        if self.focus.get() {
            return;
        }
        if self.popover.borrow().is_some() {
            self.hide_outline();
            if toggle {
                return;
            }
        }
        self.settle_marks();
        let marks = self.marks.borrow().marks.clone();
        if marks.is_empty() {
            self.note("This file has no marks.");
            return;
        }
        let mtm = self.view.mtm();
        let row = 24.0;
        let wide = 280.0;
        let tall = (marks.len() as f64 * row + 12.0).min(320.0);
        let doc_h = marks.len() as f64 * row + 12.0;
        let doc = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, doc_h.max(tall))));
        let d = self.delegate.borrow();
        let c = colors();
        let text = self.view.whole().whole();
        for (i, m) in marks.iter().enumerate() {
            let words = catchword::marks::shown(&text, m);
            let mut t: String = if m.lost {
                format!("Lost its place: {}", words.chars().take(40).collect::<String>())
            } else if !m.note.is_empty() {
                format!("{} — {}", words.chars().take(28).collect::<String>(), m.note.chars().take(24).collect::<String>())
            } else if m.kind == catchword::marks::Kind::Bookmark {
                format!("Bookmark: {}", words.chars().take(40).collect::<String>())
            } else {
                words.chars().take(48).collect()
            };
            if t.trim().is_empty() {
                t = "Untitled".into();
            }
            // SAFETY: the target and action are set below, before the button can be pressed.
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(&t), None, None, mtm) };
            b.setBordered(false);
            b.setAlignment(NSTextAlignment::Left);
            b.setFont(Some(&font(13.0, TEXT)));
            b.setContentTintColor(Some(if m.lost { &c.soft } else { &c.ink }));
            b.setTag(i as isize);
            // SAFETY: the delegate implements the action and lives as long as the page.
            unsafe {
                b.setTarget(d.as_deref().map(|d| -> &AnyObject { d }));
                b.setAction(Some(sel!(goMark:)));
            }
            let y = doc_h - 6.0 - (i as f64 + 1.0) * row;
            b.setFrame(NSRect::new(NSPoint::new(8.0, y), NSSize::new(wide - 40.0, row)));
            doc.addSubview(&b);
            // SAFETY: the target and action are set below, before the button can be pressed.
            let x = unsafe { NSButton::buttonWithTitle_target_action(ns_string!("×"), None, None, mtm) };
            x.setBordered(false);
            x.setFont(Some(&font(13.0, TEXT)));
            x.setContentTintColor(Some(&c.soft));
            x.setTag(i as isize);
            x.setToolTip(Some(ns_string!("Remove")));
            // SAFETY: the delegate implements the action and lives as long as the page.
            unsafe {
                x.setTarget(d.as_deref().map(|d| -> &AnyObject { d }));
                x.setAction(Some(sel!(takeMark:)));
            }
            x.setFrame(NSRect::new(NSPoint::new(wide - 28.0, y), NSSize::new(22.0, row)));
            doc.addSubview(&x);
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, tall)));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDrawsBackground(true);
        scroll.setBackgroundColor(&c.wash);
        scroll.setDocumentView(Some(&doc));
        let Some(all) = self.window.contentView() else { return };
        let b = all.bounds();
        scroll.setFrame(NSRect::new(NSPoint::new((b.size.width - wide - 10.0).max(8.0), (b.size.height - tall - 8.0).max(8.0)), NSSize::new(wide, tall)));
        all.addSubview(&scroll);
        self.popover.replace(Some(scroll.into_super()));
    }

    /// Goes to a place in the text, counted in units from its start, and selects a word there.
    pub fn go_place(&self, at: usize) {
        self.view.go_unit(at, self.view.visibleRect().size.height * 0.3);
        self.view.choose(at, at);
        self.window.makeFirstResponder(Some(&self.view));
    }

    /// The links in this file that lead nowhere, as a popover: nothing is
    /// fetched, so a web address is never among them.
    pub fn broken_links(&self) -> Vec<catchword::link::Broken> {
        use catchword::link::{broken_in, look_with};
        let dir = self.path().parent().unwrap_or(Path::new("/")).to_path_buf();
        let notes = crate::app::wiki_scope(&dir, 0);
        let home = PathBuf::from(NSHomeDirectory().to_string());
        let ws = NSWorkspace::sharedWorkspace();
        let seen = |p: &Path| look_with(p, resolve_alias, |d| ws.isFilePackageAtPath(&NSString::from_str(&d.to_string_lossy())));
        let read = |f: &Path| std::fs::read_to_string(f).ok();
        broken_in(&self.view.whole().whole(), &dir, &home, &seen, &read, notes.as_deref())
    }

    pub fn show_broken(&self) {
        if self.focus.get() {
            return;
        }
        if self.popover.borrow().is_some() {
            self.hide_outline();
        }
        let list = self.broken_links();
        if cfg!(feature = "dev") {
            for b in &list {
                println!("broken line {} {:?} -> {:?}: {}", b.line, b.words, b.link, b.why);
            }
        }
        if list.is_empty() {
            self.note("No link in this file leads nowhere.");
            return;
        }
        let rows: Vec<(String, isize)> = list.iter().map(|k| (format!("Line {}: {}\n{}", k.line, k.words.chars().take(30).collect::<String>(), k.why), k.at as isize)).collect();
        self.show_rows(&rows, sel!(goBroken:));
    }

    /// Rows of two lines in a popover, each a button that does `action` with the number beside it as its tag.
    fn show_rows(&self, rows: &[(String, isize)], action: objc2::runtime::Sel) {
        let mtm = self.view.mtm();
        let row = 40.0;
        let wide = 360.0;
        let doc_h = rows.len() as f64 * row + 12.0;
        let tall = doc_h.min(320.0);
        let doc = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, doc_h)));
        let d = self.delegate.borrow();
        let c = colors();
        for (i, (t, tag)) in rows.iter().enumerate() {
            // SAFETY: the target and action are set below, before the button can be pressed.
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(t), None, None, mtm) };
            b.setBordered(false);
            b.setAlignment(NSTextAlignment::Left);
            b.setFont(Some(&font(12.0, TEXT)));
            b.setContentTintColor(Some(&c.ink));
            b.setTag(*tag);
            // SAFETY: the delegate implements the action and lives as long as the page.
            unsafe {
                b.setTarget(d.as_deref().map(|d| -> &AnyObject { d }));
                b.setAction(Some(action));
            }
            let y = doc_h - 6.0 - (i as f64 + 1.0) * row;
            b.setFrame(NSRect::new(NSPoint::new(8.0, y), NSSize::new(wide - 16.0, row)));
            doc.addSubview(&b);
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, tall)));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDrawsBackground(true);
        scroll.setBackgroundColor(&c.wash);
        scroll.setDocumentView(Some(&doc));
        let Some(all) = self.window.contentView() else { return };
        let b = all.bounds();
        scroll.setFrame(NSRect::new(NSPoint::new((b.size.width - wide - 10.0).max(8.0), (b.size.height - tall - 8.0).max(8.0)), NSSize::new(wide, tall)));
        all.addSubview(&scroll);
        self.popover.replace(Some(scroll.into_super()));
    }

    /// The files that link to this one, by a name in double brackets or by an
    /// ordinary link, as a popover. A file is only read, never changed.
    pub fn links_here(&self) -> Vec<catchword::wiki::Back> {
        let me = self.path();
        let dir = me.parent().unwrap_or(Path::new("/")).to_path_buf();
        let Some(scope) = crate::app::wiki_scope(&dir, 0) else { return Vec::new() };
        let home = PathBuf::from(NSHomeDirectory().to_string());
        let read = |f: &Path| std::fs::metadata(f).ok().filter(|m| m.len() < 8 << 20).and_then(|_| std::fs::read_to_string(f).ok());
        catchword::wiki::backlinks(&me, &scope, &home, &read)
    }

    pub fn show_backlinks(&self) {
        if self.focus.get() {
            return;
        }
        if self.popover.borrow().is_some() {
            self.hide_outline();
        }
        if self.is_draft() || crate::app::wiki_scope(self.path().parent().unwrap_or(Path::new("/")), 30).is_none() {
            self.note("Links to a file are found among the files of its folder. Save the file in a folder first, and turn on Links by name in Settings.");
            return;
        }
        let list = self.links_here();
        if cfg!(feature = "dev") {
            for b in &list {
                println!("links here {} line {} at {}: {}", b.file.display(), b.line, b.at, b.words);
            }
        }
        if list.is_empty() {
            self.note("No other file in this folder links to this one.");
            return;
        }
        let root = crate::app::wiki_scope(self.path().parent().unwrap_or(Path::new("/")), 30).map(|s| s.root.clone()).unwrap_or_default();
        let rows: Vec<(String, isize)> = list
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let file = b.file.strip_prefix(&root).unwrap_or(&b.file).to_string_lossy().into_owned();
                (format!("{file}, line {}\n{}", b.line, b.words), i as isize)
            })
            .collect();
        self.backs.replace(list);
        self.show_rows(&rows, sel!(goBacklink:));
    }

    /// The headings, as a popover. The button toggles it; Go to Heading
    /// (Control-Command-J) only shows it.
    pub fn show_outline(&self, toggle: bool) {
        if self.focus.get() {
            return;
        }
        if self.popover.borrow().is_some() {
            self.hide_outline();
            if toggle {
                return;
            }
        }
        let heads = self.view.heads();
        if heads.is_empty() {
            self.note("This file has no headings.");
            return;
        }
        let mtm = self.view.mtm();
        let least = heads.iter().map(|h| h.level).min().unwrap_or(1);
        let here = self.view.around().0;
        let row = 24.0;
        let wide = 260.0;
        let tall = (heads.len() as f64 * row + 12.0).min(320.0);
        let doc_h = heads.len() as f64 * row + 12.0;
        let doc = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, doc_h.max(tall))));
        let d = self.delegate.borrow();
        let c = colors();
        for (i, h) in heads.iter().enumerate() {
            let mut t: String = h.text.chars().take(70).collect();
            if t.trim().is_empty() {
                t = "Untitled".into();
            }
            let pad = "    ".repeat(usize::from(h.level.saturating_sub(least)));
            // SAFETY: the target and action are set below, before the button can be pressed.
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(&format!("{pad}{t}")), None, None, mtm) };
            b.setBordered(false);
            b.setAlignment(NSTextAlignment::Left);
            b.setFont(Some(&font(13.0, TEXT)));
            b.setContentTintColor(Some(if here == Some(i) { &c.ink } else { &c.soft }));
            b.setTag(i as isize);
            // SAFETY: the delegate implements the action and lives as long as the page.
            unsafe {
                b.setTarget(d.as_deref().map(|d| -> &AnyObject { d }));
                b.setAction(Some(sel!(goHeading:)));
            }
            let y = doc_h - 6.0 - (i as f64 + 1.0) * row;
            b.setFrame(NSRect::new(NSPoint::new(8.0, y), NSSize::new(wide - 16.0, row)));
            doc.addSubview(&b);
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(wide, tall)));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDrawsBackground(true);
        scroll.setBackgroundColor(&c.wash);
        scroll.setDocumentView(Some(&doc));
        let Some(all) = self.window.contentView() else { return };
        let b = all.bounds();
        scroll.setFrame(NSRect::new(NSPoint::new((b.size.width - wide - 10.0).max(8.0), (b.size.height - tall - 8.0).max(8.0)), NSSize::new(wide, tall)));
        all.addSubview(&scroll);
        self.popover.replace(Some(scroll.into_super()));
    }

    fn hide_outline(&self) {
        if let Some(p) = self.popover.borrow_mut().take() {
            p.removeFromSuperview();
        }
    }

    #[cfg(feature = "dev")]
    pub fn state(&self) -> String {
        format!(
            "y={} note={:?} stuck={} next={:?} reading={} editable={}",
            self.scroll.contentView().bounds().origin.y,
            self.foot.note.stringValue().to_string(),
            self.stuck.get().is_some(),
            self.next.get(),
            self.read_mode.get(),
            self.view.isEditable()
        )
    }

    /// Clicks a row of the list in the popover, as a click would: the row whose button has this number.
    #[cfg(feature = "dev")]
    pub fn click_row(&self, tag: isize) {
        let rows = self.popover.borrow().as_ref().and_then(|p| p.downcast_ref::<NSScrollView>().and_then(|s| s.documentView())).map(|d| d.subviews());
        match rows.and_then(|r| r.iter().find_map(|v| v.downcast::<NSButton>().ok().filter(|b| b.tag() == tag))) {
            // SAFETY: the same as a click.
            Some(b) => unsafe { b.performClick(None) },
            None => println!("no row {tag}"),
        }
    }

    #[cfg(feature = "dev")]
    pub fn press(&self, which: &str) {
        let b = if which == "mine" { &self.foot.mine } else { &self.foot.disk };
        // SAFETY: the same as a click.
        unsafe { b.performClick(None) };
    }
}

fn reason(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied => "Catchword isn’t allowed to use this folder".into(),
        StorageFull => "The disk is full".into(),
        OutOfMemory => "There is not enough memory".into(),
        NotFound => "It isn’t there any more".into(),
        InvalidInput => "It isn’t a text file".into(),
        _ => e.to_string(),
    }
}

pub fn explain(e: &std::io::Error) -> String {
    reason(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_grid_follows_the_pointer_and_the_keys_within_its_squares() {
        assert_eq!(grid_at(0.0, 0.0), (1, 1));
        assert_eq!(grid_at(SQUARE * 2.5, SQUARE * 0.5), (1, 3));
        assert_eq!(grid_at(-5.0, 1e4), (GRID.0, 1));
        assert_eq!(grid_step((1, 1), -1, -1), (1, 1));
        assert_eq!(grid_step((3, 3), 1, -1), (4, 2));
        assert_eq!(grid_step(GRID, 1, 1), GRID);
        assert_eq!(grid_words((1, 1)), "1 column, 1 row with the heading");
        assert_eq!(grid_words((3, 4)), "4 columns, 3 rows with the heading");
    }

    #[test]
    fn the_sidebar_stands_at_the_right_edge() {
        let (x, w) = side_place(1200.0, 230.0);
        assert_eq!((x, w), (970.0, 230.0));
        assert_eq!(x + w, 1200.0);
        // A narrow window keeps room for the page, then for the sidebar.
        assert_eq!(side_place(600.0, 400.0), (300.0, 300.0));
        assert_eq!(side_place(380.0, 230.0), (260.0, 120.0));
        for total in [200.0, 420.0, 800.0, 2000.0] {
            for want in [120.0, 230.0, 600.0] {
                let (x, w) = side_place(total, want);
                assert_eq!(x + w, total);
                assert!(w >= 120.0 && w <= want.max(120.0));
            }
        }
    }

    #[test]
    fn the_sidebar_width_is_held_in_bounds() {
        assert_eq!(stored_width(0.0), 230.0);
        assert_eq!(stored_width(119.0), 230.0);
        assert_eq!(stored_width(300.0), 300.0);
        assert_eq!(stored_width(900.0), 600.0);
        // Pulling the left edge leftwards widens it.
        assert_eq!(dragged_width(1000.0, 700.0), 300.0);
        assert_eq!(dragged_width(1000.0, 100.0), 600.0);
        assert_eq!(dragged_width(1000.0, 990.0), 140.0);
    }

    #[test]
    fn focus_leaves_out_the_foot_unless_a_message_waits_for_an_answer() {
        assert!(bare_foot(true, false));
        assert!(!bare_foot(true, true));
        assert!(!bare_foot(false, false));
        assert!(!bare_foot(false, true));
    }

    #[test]
    fn the_title_bar_names_the_file_and_dots_it_only_while_edited() {
        assert_eq!(bar(false, 3, false), Bar { title: true, dot: false, outline: true });
        assert_eq!(bar(false, 3, true), Bar { title: true, dot: true, outline: true });
        assert!(bar(true, 3, true).title);
        assert!(bar(true, 3, true).dot);
    }

    #[test]
    fn the_outline_button_needs_headings_and_goes_in_focus() {
        assert!(!bar(false, 0, false).outline);
        assert!(bar(false, 1, false).outline);
        assert!(!bar(true, 1, false).outline);
        assert!(!bar(true, 0, false).outline);
    }

    #[test]
    fn the_next_heading_never_overlaps_the_message() {
        for measure in [200.0, 320.0, 640.0, 1000.0] {
            for message in [0.0, 40.0, 150.0, 300.0, measure * 0.55, measure] {
                if let Some(room) = heading_room(measure, message) {
                    assert!(message + FOOT_GAP + room <= measure, "{measure} {message}");
                    assert!(room >= FOOT_LEAST);
                }
            }
        }
    }

    #[test]
    fn the_heading_is_left_out_when_the_message_needs_the_room() {
        assert_eq!(heading_room(640.0, 100.0), Some(528.0));
        assert_eq!(heading_room(320.0, 250.0), None);
        assert_eq!(heading_room(320.0, 320.0), None);
    }

    #[test]
    fn page_moves_under_the_find_bar_once() {
        // The Mac insets the page by the bar's height: the clip moves under
        // the bar and that inset goes, so the bar counts once.
        assert_eq!(under_bar(32.0, 0.0, 32.0), (32.0, 0.0));
        // No inset: the clip moves down by the bar's height.
        assert_eq!(under_bar(32.0, 0.0, 0.0), (32.0, 0.0));
        // Already moved, as on a second tile: nothing more.
        assert_eq!(under_bar(32.0, 32.0, 0.0), (0.0, 0.0));
        // An inset of the page's own below the bar is kept.
        assert_eq!(under_bar(32.0, 0.0, 40.0), (32.0, 8.0));
    }

    #[test]
    fn page_follows_the_find_bar_height() {
        // Find and Replace makes the bar taller, Find alone shorter again.
        assert_eq!(under_bar(58.0, 0.0, 58.0), (58.0, 0.0));
        assert_eq!(under_bar(58.0, 32.0, 0.0), (26.0, 0.0));
        assert_eq!(under_bar(32.0, 0.0, 32.0), (32.0, 0.0));
    }

    #[test]
    fn page_is_at_the_top_without_the_bar() {
        // A hidden bar is not asked about; one with no height moves nothing.
        assert_eq!(under_bar(0.0, 0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn the_standing_word_count_is_not_a_message() {
        assert!(standing_count("1 word"));
        assert!(standing_count("12 words"));
        assert!(standing_count("1,200 words"));
        assert!(!standing_count(""));
        assert!(!standing_count("Counting…"));
        assert!(!standing_count("Read only"));
        assert!(!standing_count("Reading"));
        assert!(!standing_count("12 words, 40 characters, 3 lines"));
    }

    #[test]
    fn reading_progress_is_how_far_and_the_minutes_left() {
        assert_eq!(how_far(0.0, 2000.0, 800.0), 0);
        assert_eq!(how_far(600.0, 2000.0, 800.0), 50);
        assert_eq!(how_far(1200.0, 2000.0, 800.0), 100);
        assert_eq!(how_far(0.0, 400.0, 800.0), 100);
        assert_eq!(minutes_left(960, 0).as_deref(), Some("4 minutes left"));
        assert_eq!(minutes_left(960, 50).as_deref(), Some("2 minutes left"));
        assert_eq!(minutes_left(960, 90).as_deref(), Some("less than a minute left"));
        assert_eq!(minutes_left(960, 100), None);
        assert_eq!(reading_place(0, Some(960)), "0% · 4 minutes left");
        assert_eq!(reading_place(50, Some(960)), "50% · 2 minutes left");
        assert_eq!(reading_place(100, Some(960)), "100%");
        assert_eq!(reading_place(42, None), "42%");
        assert!(standing_foot("Reading"));
        assert!(standing_foot("42% · 3 minutes left"));
        assert!(standing_foot("100%"));
        assert!(!standing_foot("Counting…"));
    }
}

/// Longer than this (UTF-16 units), the changes are found after a pause in typing, not at each key.
const LARGE_COMPARE: usize = 60_000;

/// The file as the last Git commit has it. It asks `xcode-select` first, so the
/// Mac's offer to install developer tools never opens, and it uses no network.
fn git_copy(path: &Path) -> Result<String, String> {
    use std::process::Command;
    let tools = Command::new("/usr/bin/xcode-select").arg("-p").output().is_ok_and(|o| o.status.success());
    if !tools {
        return Err("Git is part of the Mac’s developer tools, which are not installed. Catchword does not start their installation.".into());
    }
    let (dir, name) = (path.parent().unwrap_or(Path::new("/")), path.file_name().unwrap_or_default());
    let mut at = std::ffi::OsString::from("HEAD:./");
    at.push(name);
    let out = Command::new("/usr/bin/git")
        .args(["-c", "core.fsmonitor=false", "show"])
        .arg(&at)
        .current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("This file is not in a Git folder, or has not been committed.".into());
    }
    catchword::changes::committed_text(out.stdout)
}

/// A file to compare with, as text. Only a file that reads as text is taken.
fn read_copy(file: &Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("It can’t be read. {}.", reason(&e)))?;
    catchword::encoding::detect(&bytes).map(|(_, t)| t).ok_or_else(|| "It is not text in an encoding Catchword knows.".to_owned())
}
