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
    /// The section of the Markdown Sample that shows what it does, if it is a kind of Markdown.
    about: Option<&'static str>,
}

const fn switch(key: &'static str, title: &'static str, on: bool) -> Switch {
    Switch { key, title, on, about: None }
}

impl Switch {
    const fn about(mut self, section: &'static str) -> Switch {
        self.about = Some(section);
        self
    }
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
    ("On GitHub", &[switch("Emoji", "Emoji names, such as :tada:", true).about("Emoji"), switch("Maths", "Maths between dollar signs", true).about("Maths")]),
    (
        "Not on GitHub",
        &[
            switch("Highlight", "==Highlight==", true).about("Highlight"),
            switch("Scripts", "x^2^ and H~2~O", false).about("Superscript and subscript"),
            switch("Definitions", "Definition lists: a term, then : its meaning", true).about("Definition lists"),
            switch("Abbreviations", "Abbreviations: *[HTML]: Hyper Text Markup Language", true).about("Abbreviations"),
            switch("InlineNotes", "Notes in the line: ^[like this]", true).about("Notes in the line"),
            switch("Comments", "Comments: %% not shown in export %%", true).about("Comments"),
            switch("FoldCallouts", "Callouts that fold: > [!NOTE]-", true).about("Callouts that fold"),
            switch("Wiki", "Links by name: [[Note]], [[Note#Heading]], [[Note|words]]", true).about("Wiki links"),
        ],
    ),
    ("Opening", &[switch("RememberPlace", "Open each file where you left it", true)]),
    ("Code", &[switch(NUMBERS, "Line numbers in code blocks", false).about("Code blocks"), switch(SCROLL, "Long lines in code blocks scroll", false).about("Code blocks")]),
    ("Maths", &[switch(FORMULA_NUMBERS, "Number every formula block", false).about("Maths")]),
    (
        "Reading",
        &[switch("ReadOpen", "Open files in reading mode", false), switch("ReadTick", "Tick boxes while reading", false), switch("ReadPlace", "Show how far you are and the minutes left", false)],
    ),
    // The choices of size, width, space and font follow these two, in `make`.
    (
        "Page",
        &[
            switch(JUSTIFY, "Straight edges on both sides of the text", false).about(PAGE_SECTION),
            switch(HYPHENATE, "Break long words at the end of a line, with a hyphen", false).about(PAGE_SECTION),
        ],
    ),
];

/// What the first choice of font is called: the Mac's own reading font.
const USUAL_FONT: &str = "New York, as it comes";

/// The section of the Markdown Sample that shows the page's width, spacing and fonts.
pub const PAGE_SECTION: &str = "Page, spacing and fonts";

/// Straight edges on both sides of paragraphs.
const JUSTIFY: &str = "Justify";

/// Long words broken with a hyphen at the end of a line.
const HYPHENATE: &str = "Hyphenate";

/// Which of the widths of the text, as its number in `WIDTHS`.
const WIDTH: &str = "PageWidth";

/// Which of the spaces between lines, as its number in `SPACES`.
const SPACE: &str = "LineSpace";

/// The font family of reading text; none is New York.
pub const FONT: &str = "ReadingFont";


/// Numbers beside every formula that stands on its own, not only those with a
/// `\label`: drawn and exported, never part of the text.
const FORMULA_NUMBERS: &str = "FormulaNumbers";

/// Numbers beside lines of code: drawn only, never part of the text.
const NUMBERS: &str = "LineNumbers";

/// Long lines of code scroll sideways in the block, instead of wrapping.
const SCROLL: &str = "CodeScroll";

thread_local! {
    /// Asked for at each line laid out, so kept here until changed.
    static JUSTIFIED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static HYPHENATED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static WIDTH_OF: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
    static SPACE_OF: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
    static LINE_NUMBERS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static ALL_FORMULAS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static CODE_SCROLL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn choice(key: &str, of: &[(&str, f64)], usual: usize) -> usize {
    let k = NSString::from_str(key);
    let n = if store().objectForKey(&k).is_some() { store().integerForKey(&k) } else { usual as isize };
    n.clamp(0, of.len() as isize - 1) as usize
}

/// Width of the text, in text sizes.
pub fn width_chars() -> f64 {
    WIDTH_OF.get().unwrap_or_else(|| {
        let v = catchword::look::WIDTHS[choice(WIDTH, &catchword::look::WIDTHS, catchword::look::DEFAULT_WIDTH)].1;
        WIDTH_OF.set(Some(v));
        v
    })
}

/// How tall a line of text is, against the usual.
pub fn line_space() -> f64 {
    SPACE_OF.get().unwrap_or_else(|| {
        let v = catchword::look::SPACES[choice(SPACE, &catchword::look::SPACES, catchword::look::DEFAULT_SPACE)].1;
        SPACE_OF.set(Some(v));
        v
    })
}

pub fn justified() -> bool {
    JUSTIFIED.get().unwrap_or_else(|| {
        let v = on(JUSTIFY);
        JUSTIFIED.set(Some(v));
        v
    })
}

pub fn hyphenated() -> bool {
    HYPHENATED.get().unwrap_or_else(|| {
        let v = on(HYPHENATE);
        HYPHENATED.set(Some(v));
        v
    })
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
    JUSTIFIED.set(None);
    HYPHENATED.set(None);
    WIDTH_OF.set(None);
    SPACE_OF.set(None);
    crate::theme::forget_fonts();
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
        wiki: on("Wiki"),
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
        /// The upload command, kept as it was written; empty is none.
        #[unsafe(method(command:))]
        fn command(&self, f: &NSTextField) {
            let s = f.stringValue().to_string();
            // SAFETY: a string is a property list.
            unsafe { store().setObject_forKey(Some(&NSString::from_str(s.trim())), &NSString::from_str(crate::picfiles::COMMAND)) };
        }

        #[unsafe(method(pick:))]
        fn pick(&self, b: &NSPopUpButton) {
            store().setInteger_forKey(b.indexOfSelectedItem(), &NSString::from_str(PICTURES));
        }

        /// The ? beside a kind of Markdown: its place in the Markdown Sample.
        #[unsafe(method(learn:))]
        fn learn(&self, b: &NSButton) {
            if let Some(s) = all().nth(b.tag().max(0) as usize).and_then(|s| s.about) {
                crate::app::open_sample(Some(s));
            }
        }

        /// The ? beside a choice of the page: its place in the Markdown Sample.
        #[unsafe(method(learnPage:))]
        fn learn_page(&self, _b: &NSButton) {
            crate::app::open_sample(Some(PAGE_SECTION));
        }

        /// A choice of the page's size, width, space or font, by the popup's tag.
        #[unsafe(method(chose:))]
        fn chose(&self, b: &NSPopUpButton) {
            let i = b.indexOfSelectedItem();
            match b.tag() {
                0 => store().setInteger_forKey(i, &NSString::from_str(WIDTH)),
                1 => store().setInteger_forKey(i, &NSString::from_str(SPACE)),
                2 if i == 0 => store().removeObjectForKey(&NSString::from_str(FONT)),
                // SAFETY: a string is a property list.
                2 => unsafe { store().setObject_forKey(b.titleOfSelectedItem().as_deref().map(|t| &**t as &objc2::runtime::AnyObject), &NSString::from_str(FONT)) },
                _ => {
                    crate::app::set_default_size(crate::theme::SIZES[i.max(0) as usize % crate::theme::SIZES.len()]);
                    return;
                }
            }
            crate::app::settings_changed();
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
    let grid = NSGridView::gridViewWithNumberOfColumns_rows(3, 0, mtm);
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
            // The ? beside a kind of Markdown opens its place in the Markdown Sample.
            let help: Retained<NSView> = match s.about {
                Some(section) => {
                    // SAFETY: the target implements the action and is kept with the window.
                    let h = unsafe { NSButton::buttonWithTitle_target_action(ns_string!(""), Some(&target), Some(sel!(learn:)), mtm) };
                    h.setBezelStyle(NSBezelStyle::HelpButton);
                    h.setControlSize(NSControlSize::Small);
                    h.setTag(n);
                    h.setToolTip(Some(&NSString::from_str(&format!("Show “{section}” in the Markdown Sample"))));
                    b.setToolTip(Some(&NSString::from_str(&format!("Shown in the Markdown Sample, under “{section}”"))));
                    Retained::into_super(Retained::into_super(h))
                }
                None => NSView::new(mtm),
            };
            n += 1;
            let views: [Retained<NSView>; 3] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(b)), help];
            let row = grid.addRowWithViews(&NSArray::from_retained_slice(&views));
            if i == 0 && g > 0 {
                row.setTopPadding(12.0);
            }
        }
    }
    // The page: the size of text for windows that have none of their own, the width, the space and the font.
    let mut add_choice = |label: &str, tag: isize, items: &[String], now: usize| {
        let label = NSTextField::labelWithString(&NSString::from_str(label), mtm);
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        // SAFETY: the target implements the action and is kept with the window.
        let b = unsafe { NSPopUpButton::popUpButtonWithMenu_target_action(&NSMenu::new(mtm), Some(&target), Some(sel!(chose:))) };
        items.iter().for_each(|p| b.addItemWithTitle(&NSString::from_str(p)));
        b.selectItemAtIndex(now as isize);
        b.setTag(tag);
        b.setToolTip(Some(&NSString::from_str(&format!("Shown in the Markdown Sample, under “{PAGE_SECTION}”"))));
        // SAFETY: the target implements the action and is kept with the window.
        let h = unsafe { NSButton::buttonWithTitle_target_action(ns_string!(""), Some(&target), Some(sel!(learnPage:)), mtm) };
        h.setBezelStyle(NSBezelStyle::HelpButton);
        h.setControlSize(NSControlSize::Small);
        h.setToolTip(Some(&NSString::from_str(&format!("Show “{PAGE_SECTION}” in the Markdown Sample"))));
        let views: [Retained<NSView>; 3] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(Retained::into_super(b))), Retained::into_super(Retained::into_super(h))];
        grid.addRowWithViews(&NSArray::from_retained_slice(&views))
    };
    let sizes: Vec<String> = crate::theme::SIZES.iter().map(|s| if *s == crate::theme::DEFAULT_SIZE { format!("{s} points, as it comes") } else { format!("{s} points") }).collect();
    let size_now = crate::theme::SIZES.iter().position(|s| *s == crate::app::default_size()).unwrap_or(3);
    add_choice("Text size", 3, &sizes, size_now).setTopPadding(12.0);
    let widths: Vec<String> = catchword::look::WIDTHS.iter().map(|w| w.0.to_owned()).collect();
    add_choice("Width of the text", 0, &widths, choice(WIDTH, &catchword::look::WIDTHS, catchword::look::DEFAULT_WIDTH));
    let spaces: Vec<String> = catchword::look::SPACES.iter().map(|w| w.0.to_owned()).collect();
    add_choice("Space between lines", 1, &spaces, choice(SPACE, &catchword::look::SPACES, catchword::look::DEFAULT_SPACE));
    let mut fonts = vec![USUAL_FONT.to_owned()];
    fonts.extend(NSFontManager::sharedFontManager(mtm).availableFontFamilies().iter().map(|f| f.to_string()).filter(|f| !f.starts_with('.')));
    let family = crate::theme::reading_family();
    let font_now = family.and_then(|f| fonts.iter().position(|x| *x == f)).unwrap_or(0);
    add_choice("Font for text", 2, &fonts, font_now);
    let label = NSTextField::labelWithString(ns_string!("Pictures you add"), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    // SAFETY: the target implements the action and is kept with the window.
    let b = unsafe { NSPopUpButton::popUpButtonWithMenu_target_action(&NSMenu::new(mtm), Some(&target), Some(sel!(pick:))) };
    PLACES.iter().for_each(|p| b.addItemWithTitle(&NSString::from_str(p)));
    b.selectItemAtIndex(picture_folder().clamp(0, PLACES.len() as isize - 1));
    let views: [Retained<NSView>; 3] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(Retained::into_super(b))), NSView::new(mtm)];
    grid.addRowWithViews(&NSArray::from_retained_slice(&views)).setTopPadding(12.0);
    let label = NSTextField::labelWithString(ns_string!("Upload pictures with"), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let now = store().stringForKey(&NSString::from_str(crate::picfiles::COMMAND)).unwrap_or_default();
    let f = NSTextField::textFieldWithString(&now, mtm);
    f.setPlaceholderString(Some(ns_string!("No command: nothing is sent")));
    f.setToolTip(Some(ns_string!(
        "A program and its words, such as /usr/local/bin/upload --public. It is run with the picture’s path added at the end, from a picture’s menu, after you agree to it. The https address it prints last takes the picture’s place."
    )));
    f.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(280.0, 22.0)));
    f.widthAnchor().constraintEqualToConstant(280.0).setActive(true);
    // SAFETY: the target implements the action and is kept with the window.
    unsafe {
        f.setTarget(Some(&target));
        f.setAction(Some(sel!(command:)));
    }
    if let Some(c) = f.cell() {
        c.setSendsActionOnEndEditing(true);
    }
    let views: [Retained<NSView>; 3] = [Retained::into_super(Retained::into_super(label)), Retained::into_super(Retained::into_super(f)), NSView::new(mtm)];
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

/// Types a command into the upload field of Settings and presses Return, as a person would.
#[cfg(feature = "dev")]
pub fn type_command(words: &str) {
    let mtm = MainThreadMarker::new().expect("main thread");
    show(mtm);
    WINDOW.with_borrow(|w| {
        let Some((w, _)) = w else { return };
        let Some(grid) = w.contentView().and_then(|c| c.subviews().firstObject()).and_then(|g| g.downcast::<NSGridView>().ok()) else { return };
        let row = grid.rowAtIndex(grid.numberOfRows() - 1);
        let Some(f) = row.cellAtIndex(1).contentView().and_then(|v| v.downcast::<NSTextField>().ok()) else { return };
        f.setStringValue(&NSString::from_str(words));
        // SAFETY: the field's own action and target.
        unsafe { f.sendAction_to(f.action(), f.target().as_deref()) };
        let c = w.contentView().unwrap();
        // SAFETY: the frame view is only read.
        let frame = unsafe { c.superview() }.unwrap_or(c);
        w.display();
        let r = frame.bounds();
        if let Some(rep) = frame.bitmapImageRepForCachingDisplayInRect(r) {
            frame.cacheDisplayInRect_toBitmapImageRep(r, &rep);
            // SAFETY: no properties are passed.
            if let Some(d) = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
                && let Ok(p) = std::env::var("CATCHWORD_SETTINGS_SHOT")
            {
                d.writeToFile_atomically(&NSString::from_str(&p), true);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_markdown_with_a_switch_points_at_its_section() {
        let titles: Vec<String> = catchword::help::sections(catchword::help::SAMPLE).into_iter().map(|s| s.title).collect();
        for s in all() {
            if let Some(about) = s.about {
                assert!(titles.iter().any(|t| t == about), "{} points at “{about}”, which the Markdown Sample does not have", s.key);
            }
        }
        // Every switch of the reader has its section.
        for key in ["Emoji", "Maths", "Highlight", "Scripts", "Definitions", "Abbreviations", "InlineNotes", "Comments", "FoldCallouts", "Wiki", NUMBERS, SCROLL, FORMULA_NUMBERS] {
            assert!(all().find(|s| s.key == key).is_some_and(|s| s.about.is_some()), "{key} has no section");
        }
    }
}
