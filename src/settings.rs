//! What the person can change, and the window to change it in.

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;

pub struct Switch {
    pub key: &'static str,
    title: &'static str,
    on: bool,
}

const fn switch(key: &'static str, title: &'static str, on: bool) -> Switch {
    Switch { key, title, on }
}

/// A choice of one, kept as its number.
pub const PICTURES: &str = "PictureFolder";
const PLACES: [&str; 4] = ["Copy to a folder named “assets”", "Copy to a folder named after the file", "Copy next to the file", "Link to them where they are"];

pub fn picture_folder() -> isize {
    store().integerForKey(&NSString::from_str(PICTURES))
}

/// Each group, and its switches with what they are until changed.
const GROUPS: &[(&str, &[Switch])] = &[
    ("Writing", &[switch("Pairs", "Close brackets and quotes", true), switch("Smart", "Curly quotes, dashes and dots", false), switch("RichPaste", "Paste rich text as Markdown", true)]),
    // What GitHub shows as Markdown, and then what it shows as plain text.
    ("On GitHub", &[switch("Emoji", "Emoji names, such as :tada:", true), switch("Maths", "Maths between dollar signs", true)]),
    (
        "Not on GitHub",
        &[
            switch("Highlight", "==Highlight==", true),
            switch("Scripts", "x^2^ and H~2~O", false),
            switch("Definitions", "Definition lists: a term, then : its meaning", true),
            switch("Abbreviations", "Abbreviations: *[HTML]: Hyper Text Markup Language", true),
            switch("InlineNotes", "Notes in the line: ^[like this]", true),
            switch("Comments", "Comments: %% not shown in export %%", true),
            switch("FoldCallouts", "Callouts that fold: > [!NOTE]-", true),
        ],
    ),
    ("Opening", &[switch("RememberPlace", "Open each file where you left it", true)]),
    ("Code", &[switch(NUMBERS, "Line numbers in code blocks", false), switch(SCROLL, "Long lines in code blocks scroll", false)]),
    ("Maths", &[switch(FORMULA_NUMBERS, "Number every formula block", false)]),
    (
        "Reading",
        &[switch("ReadOpen", "Open files in reading mode", false), switch("ReadTick", "Tick boxes while reading", false), switch("ReadPlace", "Show how far you are and the minutes left", false)],
    ),
];

/// Numbers beside every formula that stands on its own, not only those with a
/// `\label`: drawn and exported, never part of the text.
const FORMULA_NUMBERS: &str = "FormulaNumbers";

/// Numbers beside lines of code: drawn only, never part of the text.
const NUMBERS: &str = "LineNumbers";

/// Long lines of code scroll sideways in the block, instead of wrapping.
const SCROLL: &str = "CodeScroll";

thread_local! {
    /// Asked for at each line laid out, so kept here until changed.
    static LINE_NUMBERS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static ALL_FORMULAS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static CODE_SCROLL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub fn formula_numbers() -> bool {
    ALL_FORMULAS.get().unwrap_or_else(|| {
        let v = on(FORMULA_NUMBERS);
        ALL_FORMULAS.set(Some(v));
        v
    })
}

pub fn line_numbers() -> bool {
    LINE_NUMBERS.get().unwrap_or_else(|| {
        let v = on(NUMBERS);
        LINE_NUMBERS.set(Some(v));
        v
    })
}

pub fn code_scrolls() -> bool {
    CODE_SCROLL.get().unwrap_or_else(|| {
        let v = on(SCROLL);
        CODE_SCROLL.set(Some(v));
        v
    })
}

/// Forgets what was kept, after a setting changes.
pub fn reread() {
    LINE_NUMBERS.set(None);
    ALL_FORMULAS.set(None);
    CODE_SCROLL.set(None);
}

fn all() -> impl Iterator<Item = &'static Switch> {
    GROUPS.iter().flat_map(|g| g.1)
}

pub fn store() -> Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

pub fn extras() -> catchword::markdown::Extras {
    catchword::markdown::Extras {
        highlight: on("Highlight"),
        scripts: on("Scripts"),
        emoji: on("Emoji"),
        math: on("Maths"),
        numbers: formula_numbers(),
        definitions: on("Definitions"),
        abbreviations: on("Abbreviations"),
        notes: on("InlineNotes"),
        comments: on("Comments"),
        callouts: on("FoldCallouts"),
    }
}

pub fn on(key: &str) -> bool {
    let k = NSString::from_str(key);
    match store().objectForKey(&k) {
        Some(_) => store().boolForKey(&k),
        None => all().find(|s| s.key == key).is_some_and(|s| s.on),
    }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSettings"]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(pick:))]
        fn pick(&self, b: &NSPopUpButton) {
            store().setInteger_forKey(b.indexOfSelectedItem(), &NSString::from_str(PICTURES));
        }

        #[unsafe(method(flip:))]
        fn flip(&self, b: &NSButton) {
            if let Some(s) = all().nth(b.tag().max(0) as usize) {
                store().setBool_forKey(b.state() == NSControlStateValueOn, &NSString::from_str(s.key));
                crate::app::settings_changed();
            }
        }
    }
);

thread_local! {
    static WINDOW: RefCell<Option<(Retained<NSWindow>, Retained<Target>)>> = const { RefCell::new(None) };
}

pub fn show(mtm: MainThreadMarker) {
    let made = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.0.clone()));
    let w = made.unwrap_or_else(|| {
        let (w, t) = make(mtm);
        WINDOW.set(Some((w.clone(), t)));
        w
    });
    w.makeKeyAndOrderFront(None);
}

fn make(mtm: MainThreadMarker) -> (Retained<NSWindow>, Retained<Target>) {
    // SAFETY: a plain initialiser.
    let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
    let grid = NSGridView::gridViewWithNumberOfColumns_rows(2, 0, mtm);
    grid.setRowSpacing(8.0);
    grid.setColumnSpacing(14.0);
    let mut n = 0;
    for (g, (name, switches)) in GROUPS.iter().enumerate() {
        for (i, s) in switches.iter().enumerate() {
            let label = NSTextField::labelWithString(&NSString::from_str(if i == 0 { name } else { "" }), mtm);
            label.setTextColor(Some(&NSColor::secondaryLabelColor()));
            // SAFETY: the target implements the action and is kept with the window.
            let b = unsafe { NSButton::checkboxWithTitle_target_action(&NSString::from_str(s.title), Some(&target), Some(sel!(flip:)), mtm) };
            b.setTag(n);
            b.setState(if on(s.key) { NSControlStateValueOn } else { NSControlStateValueOff });
            n += 1;
            let views: [Retained<NSView>; 2] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(b))];
            let row = grid.addRowWithViews(&NSArray::from_retained_slice(&views));
            if i == 0 && g > 0 {
                row.setTopPadding(12.0);
            }
        }
    }
    let label = NSTextField::labelWithString(ns_string!("Pictures you add"), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    // SAFETY: the target implements the action and is kept with the window.
    let b = unsafe { NSPopUpButton::popUpButtonWithMenu_target_action(&NSMenu::new(mtm), Some(&target), Some(sel!(pick:))) };
    PLACES.iter().for_each(|p| b.addItemWithTitle(&NSString::from_str(p)));
    b.selectItemAtIndex(picture_folder().clamp(0, PLACES.len() as isize - 1));
    let views: [Retained<NSView>; 2] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(Retained::into_super(b)))];
    grid.addRowWithViews(&NSArray::from_retained_slice(&views)).setTopPadding(12.0);
    grid.columnAtIndex(0).setXPlacement(NSGridCellPlacement::Trailing);
    grid.setRowAlignment(NSGridRowAlignment::FirstBaseline);
    let size = grid.fittingSize();
    let edge = 24.0;
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new((size.width + 2.0 * edge).max(380.0), size.height + 2.0 * edge));
    // SAFETY: the designated initialiser; the window is kept by `Retained`, not released on close.
    let w = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, NSWindowStyleMask::Titled | NSWindowStyleMask::Closable, NSBackingStoreType::Buffered, false);
        w.setReleasedWhenClosed(false);
        w
    };
    w.setTitle(ns_string!("Settings"));
    w.setTabbingMode(NSWindowTabbingMode::Disallowed);
    grid.setFrame(NSRect::new(NSPoint::new(edge, edge), NSSize::new(frame.size.width - 2.0 * edge, size.height)));
    if let Some(v) = w.contentView() {
        v.addSubview(&grid);
    }
    w.center();
    (w, target)
}
