//! Printing and PDF: where each page ends, what the header and the foot say,
//! and the window where the margins, the header and the foot are chosen.

use crate::editor::TextView;
use crate::window::Page;
use catchword::markdown::Kind;
use catchword::sheet::{self, Band, Facts, ITEMS, Item, STANDARD, Setup};
use catchword::text::Text;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// What a print job says about its file, and where its pages end.
#[derive(Default)]
pub struct Job {
    dress: Option<Dress>,
    pages: Vec<(f64, f64)>,
}

struct Dress {
    setup: Setup,
    title: String,
    name: String,
    date: String,
}

impl Job {
    /// The file a view is to print is known, and so what goes in its header.
    pub fn dress(&mut self, setup: Setup, title: String, name: String) {
        let f = NSDateFormatter::new();
        f.setDateStyle(NSDateFormatterStyle::MediumStyle);
        f.setTimeStyle(NSDateFormatterStyle::NoStyle);
        self.dress = Some(Dress { setup, title, name, date: f.stringFromDate(&NSDate::now()).to_string() });
    }
}

const KEYS: [&str; 4] = ["PageMarginTop", "PageMarginRight", "PageMarginBottom", "PageMarginLeft"];
const BANDS: [[&str; 3]; 2] = [["PageHeadLeft", "PageHeadMiddle", "PageHeadRight"], ["PageFootLeft", "PageFootMiddle", "PageFootRight"]];

/// The margins, the header and the foot the person has chosen, else the standard.
pub fn saved() -> Setup {
    let s = crate::settings::store();
    let mut setup = STANDARD;
    for (m, k) in setup.margins.iter_mut().zip(KEYS) {
        let k = NSString::from_str(k);
        if s.objectForKey(&k).is_some() {
            *m = s.doubleForKey(&k);
        }
    }
    let band = |keys: &[&str; 3]| {
        let mut b = Band::default();
        for (i, k) in keys.iter().enumerate() {
            b.0[i] = Item::from_index(s.integerForKey(&NSString::from_str(k)).max(0) as usize);
        }
        b
    };
    setup.head = band(&BANDS[0]);
    setup.foot = band(&BANDS[1]);
    setup
}

fn save(setup: &Setup) {
    let s = crate::settings::store();
    for (m, k) in setup.margins.iter().zip(KEYS) {
        s.setDouble_forKey(*m, &NSString::from_str(k));
    }
    for (b, keys) in [&setup.head, &setup.foot].into_iter().zip(&BANDS) {
        for (i, k) in keys.iter().enumerate() {
            s.setInteger_forKey(b.0[i].index() as isize, &NSString::from_str(k));
        }
    }
}

/// The margins of `setup` on a print job, as they will be printed.
pub fn margins_to(info: &NSPrintInfo, setup: &Setup) {
    let m = setup.margins();
    for (set, v) in [(sel!(setTopMargin:), m[0]), (sel!(setRightMargin:), m[1]), (sel!(setBottomMargin:), m[2]), (sel!(setLeftMargin:), m[3])] {
        // SAFETY: each takes one CGFloat.
        let _: () = unsafe { objc2::runtime::MessageReceiver::send_message(info, set, (v,)) };
    }
}

/// Lays out the pages of a view being printed, and says how many.
pub fn plan(v: &TextView, range: *mut NSRange) -> bool {
    if !v.core().paper.get() || range.is_null() {
        return false;
    }
    let Some(op) = NSPrintOperation::currentOperation(v.mtm()) else { return false };
    let info = op.printInfo();
    let room = info.paperSize().height - info.topMargin() - info.bottomMargin();
    let (p, rows) = (v.parsed(), v.line_rows());
    let text = v.text();
    let units: Vec<u16> = text.encode_utf16().collect();
    let lines: Vec<_> = p
        .lines
        .iter()
        .zip(&rows)
        .enumerate()
        .map(|(i, (l, rows))| {
            let (a, z) = (p.starts[i], p.starts.get(i + 1).copied().unwrap_or(units.len()));
            // Only a short line of a kind that can be a comment or a command is looked at.
            let asks = matches!(l.kind, Kind::Html | Kind::Para) && z.saturating_sub(a) < 64 && sheet::is_page_break(&String::from_utf16_lossy(&units[a.min(units.len())..z.min(units.len())]));
            sheet::Line { kind: l.kind, rows, breaks: asks }
        })
        .collect();
    let pages = sheet::pages(&lines, v.frame().size.height, room);
    // SAFETY: AppKit passes a place for the range.
    unsafe { *range = NSRange::new(1, pages.len()) };
    v.core().pages.borrow_mut().pages = pages;
    true
}

/// The part of the view on page `page`, counted from 1.
pub fn rect(v: &TextView, page: isize) -> NSRect {
    let job = v.core().pages.borrow();
    let at = usize::try_from(page - 1).ok().and_then(|i| job.pages.get(i));
    at.map_or(NSRect::ZERO, |(a, z)| NSRect::new(NSPoint::new(0.0, *a), NSSize::new(v.bounds().size.width, z - a)))
}

/// The header and the foot of the page being printed, in the margins.
pub fn border(v: &TextView, size: NSSize) {
    let job = v.core().pages.borrow();
    let Some(d) = &job.dress else { return };
    let Some(op) = NSPrintOperation::currentOperation(v.mtm()) else { return };
    let (page, pages) = (usize::try_from(op.currentPage()).unwrap_or(1).max(1), job.pages.len().max(1));
    let m = d.setup.margins();
    let facts = Facts { title: &d.title, name: &d.name, date: &d.date };
    let font = NSFont::systemFontOfSize(9.0);
    let ink = NSColor::colorWithCalibratedWhite_alpha(0.35, 1.0);
    // SAFETY: each key is given the class AppKit documents for it.
    let attrs = unsafe { NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[&*font, &**ink]) };
    let line = font.ascender() - font.descender();
    let (left, right) = (m[3], size.width - m[1]);
    let width = (right - left).max(1.0);
    for (band, y) in [(&d.setup.head, size.height - m[0] / 2.0 - line / 2.0), (&d.setup.foot, m[2] / 2.0 - line / 2.0)] {
        // Each item has the third of the line, or more when its neighbours are empty.
        let used = band.0.iter().filter(|i| **i != Item::Nothing).count().max(1) as f64;
        for (slot, item) in band.0.iter().enumerate() {
            let text = sheet::words(*item, page, pages, &facts);
            if text.is_empty() {
                continue;
            }
            let room = if used > 1.0 { width / 3.0 - 8.0 } else { width };
            let shown = shorten(&text, room, &attrs);
            let w = width_of(&shown, &attrs);
            let x = match slot {
                0 => left,
                1 => left + (width - w) / 2.0,
                _ => right - w,
            };
            // SAFETY: the attributes are valid ones for a string.
            unsafe { shown.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&attrs)) };
        }
    }
}

fn width_of(s: &NSString, attrs: &NSDictionary<NSAttributedStringKey, AnyObject>) -> f64 {
    // SAFETY: the attributes are valid ones for a string.
    unsafe { s.sizeWithAttributes(Some(attrs)).width }
}

/// `text` cut short, with an ellipsis, to fit in `room`.
fn shorten(text: &str, room: f64, attrs: &NSDictionary<NSAttributedStringKey, AnyObject>) -> Retained<NSString> {
    let whole = NSString::from_str(text);
    if width_of(&whole, attrs) <= room {
        return whole;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if width_of(&NSString::from_str(&t), attrs) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    NSString::from_str(&(chars[..lo].iter().collect::<String>() + "…"))
}

// The window.

const POINTS_TO: [(&str, f64); 2] = [("in", 72.0), ("cm", 72.0 / 2.54)];

/// Centimetres where the Mac is set to metric, else inches.
fn unit() -> (&'static str, f64) {
    POINTS_TO[usize::from(NSLocale::currentLocale().usesMetricSystem())]
}

fn shown(points: f64) -> String {
    let n = points / unit().1;
    format!("{:.2}", n).trim_end_matches('0').trim_end_matches('.').to_owned()
}

struct Panel {
    window: Retained<NSWindow>,
    fields: Vec<Retained<NSTextField>>,
    bands: Vec<Retained<NSPopUpButton>>,
    preview: Retained<NSImageView>,
    page: Weak<Page>,
    _target: Retained<Target>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWPageLayout"]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(changed:))]
        fn changed(&self, _s: Option<&AnyObject>) {
            read();
        }

        #[unsafe(method(paper:))]
        fn paper(&self, _s: Option<&AnyObject>) {
            NSPageLayout::pageLayout(self.mtm()).runModal();
            preview();
        }

        #[unsafe(method(standard:))]
        fn standard(&self, _s: Option<&AnyObject>) {
            save(&STANDARD);
            fill(&STANDARD);
            preview();
        }
    }
);

/// Takes what the controls say, keeps it, and draws the page again.
fn read() {
    let mut setup = saved();
    PANEL.with_borrow(|p| {
        let Some(p) = p else { return };
        for (m, f) in setup.margins.iter_mut().zip(&p.fields) {
            let typed = f.stringValue().to_string().replace(',', ".");
            if let Ok(v) = typed.trim().parse::<f64>() {
                *m = (v * unit().1).clamp(0.0, sheet::WIDEST);
            }
        }
        for (i, b) in p.bands.iter().enumerate() {
            let band = if i < 3 { &mut setup.head } else { &mut setup.foot };
            band.0[i % 3] = Item::from_index(b.indexOfSelectedItem().max(0) as usize);
        }
    });
    save(&setup);
    fill(&setup);
    preview();
}

/// Shows `setup` in the controls, the margins as they will be printed.
fn fill(setup: &Setup) {
    let m = setup.margins();
    PANEL.with_borrow(|p| {
        let Some(p) = p else { return };
        for (f, v) in p.fields.iter().zip(m) {
            f.setStringValue(&NSString::from_str(&shown(v)));
        }
        for (i, b) in p.bands.iter().enumerate() {
            b.selectItemAtIndex(if i < 3 { setup.head } else { setup.foot }.0[i % 3].index() as isize);
        }
    });
}

/// The first page of the file as it would be printed, as a picture.
fn preview() {
    let Some((page, view)) = PANEL.with_borrow(|p| p.as_ref().and_then(|p| Some((p.page.upgrade()?, p.preview.clone())))) else { return };
    let image = page.sample();
    view.setImage(image.as_deref());
    // The view is the shape of the paper, at the top of the window.
    let (wide, edge) = (260.0, 24.0);
    // SAFETY: the superview is only read.
    if let (Some(image), Some(up)) = (image, unsafe { view.superview() }) {
        let size = image.size();
        let high = (wide * size.height / size.width.max(1.0)).clamp(100.0, up.bounds().size.height - 2.0 * edge);
        view.setFrame(NSRect::new(NSPoint::new(view.frame().origin.x, up.bounds().size.height - edge - high), NSSize::new(wide, high)));
    }
}

pub fn show(mtm: MainThreadMarker) {
    let Some(page) = crate::app::front() else { return };
    let made = PANEL.with_borrow_mut(|p| {
        if let Some(p) = p {
            p.page = Rc::downgrade(&page);
        }
        p.is_some()
    });
    if !made {
        let p = make(mtm, &page);
        PANEL.set(Some(p));
    }
    fill(&saved());
    preview();
    PANEL.with_borrow(|p| {
        if let Some(p) = p {
            p.window.makeKeyAndOrderFront(None);
        }
    });
}

fn label(s: &str, mtm: MainThreadMarker) -> Retained<NSView> {
    let l = NSTextField::labelWithString(&NSString::from_str(s), mtm);
    l.setTextColor(Some(&NSColor::secondaryLabelColor()));
    Retained::into_super(Retained::into_super(l))
}

fn make(mtm: MainThreadMarker, page: &Rc<Page>) -> Panel {
    // SAFETY: a plain initialiser.
    let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
    let grid = NSGridView::gridViewWithNumberOfColumns_rows(2, 0, mtm);
    grid.setRowSpacing(8.0);
    grid.setColumnSpacing(12.0);
    let (name, _) = unit();
    let mut fields = Vec::new();
    for (i, what) in ["Top", "Right", "Bottom", "Left"].iter().enumerate() {
        let f = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        f.setAlignment(NSTextAlignment::Right);
        // SAFETY: the target implements the action and is kept with the window.
        unsafe {
            f.setTarget(Some(&target));
            f.setAction(Some(sel!(changed:)));
        }
        f.setFrameSize(NSSize::new(64.0, 22.0));
        f.widthAnchor().constraintEqualToConstant(64.0).setActive(true);
        let unit = NSTextField::labelWithString(&NSString::from_str(name), mtm);
        unit.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let row = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(f.clone())), Retained::into_super(Retained::into_super(unit))]), mtm);
        row.setSpacing(6.0);
        let views: [Retained<NSView>; 2] = [label(&format!("{what} margin"), mtm), Retained::into_super(row)];
        let r = grid.addRowWithViews(&NSArray::from_retained_slice(&views));
        if i == 0 {
            r.setTopPadding(0.0);
        }
        fields.push(f);
    }
    let mut bands = Vec::new();
    for (row, what) in ["Header", "Footer"].iter().enumerate() {
        let mut pops: Vec<Retained<NSView>> = Vec::new();
        for slot in ["Left", "Middle", "Right"] {
            // SAFETY: the target implements the action and is kept with the window.
            let b = unsafe { NSPopUpButton::popUpButtonWithMenu_target_action(&NSMenu::new(mtm), Some(&target), Some(sel!(changed:))) };
            ITEMS.iter().for_each(|i| b.addItemWithTitle(&NSString::from_str(i.label())));
            b.setToolTip(Some(&NSString::from_str(&format!("{what}, {}", slot.to_lowercase()))));
            b.setFrameSize(NSSize::new(110.0, 22.0));
            b.widthAnchor().constraintEqualToConstant(110.0).setActive(true);
            pops.push(Retained::into_super(Retained::into_super(Retained::into_super(b.clone()))));
            bands.push(b);
        }
        let stack = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&pops), mtm);
        stack.setSpacing(6.0);
        let views: [Retained<NSView>; 2] = [label(what, mtm), Retained::into_super(stack)];
        grid.addRowWithViews(&NSArray::from_retained_slice(&views)).setTopPadding(if row == 0 { 14.0 } else { 0.0 });
    }
    // SAFETY: the target implements the action and is kept with the window.
    let (paper, standard) = unsafe {
        (
            NSButton::buttonWithTitle_target_action(ns_string!("Paper…"), Some(&target), Some(sel!(paper:)), mtm),
            NSButton::buttonWithTitle_target_action(ns_string!("Standard"), Some(&target), Some(sel!(standard:)), mtm),
        )
    };
    standard.setToolTip(Some(ns_string!("The margins printing has always had, and no header or foot")));
    let buttons = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(paper)), Retained::into_super(Retained::into_super(standard))]), mtm);
    buttons.setSpacing(8.0);
    let views: [Retained<NSView>; 2] = [label("", mtm), Retained::into_super(buttons)];
    grid.addRowWithViews(&NSArray::from_retained_slice(&views)).setTopPadding(14.0);
    grid.columnAtIndex(0).setXPlacement(NSGridCellPlacement::Trailing);
    grid.setRowAlignment(NSGridRowAlignment::FirstBaseline);
    let size = grid.fittingSize();
    let edge = 24.0;
    let paper_size = crate::window::Page::print_info().paperSize();
    let wide = 260.0;
    let high = (wide * paper_size.height / paper_size.width.max(1.0)).clamp(200.0, 420.0);
    let body = size.height.max(high);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(3.0 * edge + size.width + wide, body + 2.0 * edge));
    // SAFETY: the designated initialiser; the window is kept by `Retained`, not released on close.
    let w = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, NSWindowStyleMask::Titled | NSWindowStyleMask::Closable, NSBackingStoreType::Buffered, false);
        w.setReleasedWhenClosed(false);
        w
    };
    w.setTitle(ns_string!("Margins, Header and Footer"));
    w.setTabbingMode(NSWindowTabbingMode::Disallowed);
    grid.setFrame(NSRect::new(NSPoint::new(edge, frame.size.height - edge - size.height), size));
    let preview = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::new(NSPoint::new(2.0 * edge + size.width, edge), NSSize::new(wide, body)));
    preview.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
    preview.setImageAlignment(NSImageAlignment::AlignTop);
    preview.setAccessibilityLabel(Some(ns_string!("Preview of the first page")));
    if let Some(v) = w.contentView() {
        v.addSubview(&grid);
        v.addSubview(&preview);
    }
    w.center();
    Panel { window: w, fields, bands, preview, page: Rc::downgrade(page), _target: target }
}

impl Page {
    /// The first page as it would print, from the start of the file, for the preview.
    pub fn sample(&self) -> Option<Retained<NSImage>> {
        let all = self.view.whole().whole();
        let mut end = all.len().min(6000);
        while !all.is_char_boundary(end) {
            end -= 1;
        }
        // Whole lines, so that a block is not cut in two.
        let cut = if end < all.len() { all[..end].rfind('\n').map_or(end, |i| i + 1) } else { end };
        let sample = Text::from_bytes(all.as_bytes()[..cut].to_vec());
        let data = self.pdf_data(&sample)?;
        let rep = NSPDFImageRep::imageRepWithData(&data)?;
        let size = rep.bounds().size;
        // A white page with a thin edge, whatever the window looks like.
        let draw = block2::RcBlock::new(move |r: NSRect| {
            NSColor::whiteColor().setFill();
            NSRectFill(r);
            rep.drawInRect(r);
            NSColor::grayColor().setStroke();
            NSBezierPath::strokeRect(r);
            objc2::runtime::Bool::YES
        });
        let image = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
        Some(image)
    }
}

/// For the script that drives the window: choose item `i` in popup `n`, or type `text` in margin field `n`.
#[cfg(feature = "dev")]
pub fn dev_set(n: usize, i: usize, text: &str, margin: bool) {
    PANEL.with_borrow(|p| {
        let Some(p) = p else { return };
        if margin {
            if let Some(f) = p.fields.get(n) {
                f.setStringValue(&NSString::from_str(text));
            }
        } else if let Some(b) = p.bands.get(n) {
            b.selectItemAtIndex(i as isize);
        }
    });
    read();
}

#[cfg(test)]
mod tests {
    use super::*;
    use catchword::sheet::{Band, Item};

    #[test]
    fn a_print_job_takes_the_margins_and_widens_them_for_a_header() {
        let info = NSPrintInfo::sharedPrintInfo();
        let plain = Setup { margins: [10.0, 20.0, 30.0, 40.0], ..STANDARD };
        margins_to(&info, &plain);
        assert_eq!((info.topMargin(), info.rightMargin(), info.bottomMargin(), info.leftMargin()), (10.0, 20.0, 30.0, 40.0));
        let headed = Setup { head: Band([Item::Title, Item::Nothing, Item::Nothing]), ..plain };
        margins_to(&info, &headed);
        assert_eq!((info.topMargin(), info.bottomMargin()), (sheet::BAND_MARGIN, 30.0));
        margins_to(&info, &STANDARD);
    }

    #[test]
    fn a_long_word_in_a_header_is_cut_to_fit() {
        let font = NSFont::systemFontOfSize(9.0);
        // SAFETY: the font attribute takes an NSFont.
        let attrs = unsafe { NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName], &[&*font]) };
        assert_eq!(shorten("Short", 200.0, &attrs).to_string(), "Short");
        let cut = shorten(&"A very long title indeed ".repeat(10), 100.0, &attrs).to_string();
        assert!(cut.ends_with('…') && cut.chars().count() < 40, "{cut}");
        assert!(width_of(&NSString::from_str(&cut), &attrs) <= 100.0);
        assert_eq!(shorten("anything", 0.0, &attrs).to_string(), "…");
    }

    #[test]
    fn the_unit_is_read_as_points() {
        assert_eq!(shown(72.0 * if unit().0 == "in" { 1.0 } else { 1.0 / 2.54 }), "1");
    }
}
