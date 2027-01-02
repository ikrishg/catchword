//! Type, colour and measure. Everything scales from the text size.

use block2::RcBlock;
use catchword::look::Look;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

pub const SIZES: [f64; 9] = [13.0, 14.0, 15.5, 17.0, 18.5, 20.0, 22.0, 25.0, 29.0];
pub const DEFAULT_SIZE: f64 = 17.0;

pub struct Colors {
    pub paper: Retained<NSColor>,
    pub ink: Retained<NSColor>,
    pub soft: Retained<NSColor>,
    pub line: Retained<NSColor>,
    pub wash: Retained<NSColor>,
    /// The red of a printer's second ink: ticks, links and the caret.
    pub red: Retained<NSColor>,
    pub red_soft: Retained<NSColor>,
    pub select: Retained<NSColor>,
    /// A highlighter, and strings in code.
    pub mark: Retained<NSColor>,
    pub leaf: Retained<NSColor>,
}

fn rgb(hex: u32, alpha: f64) -> Retained<NSColor> {
    let c = |s: u32| f64::from((hex >> s) & 255) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), alpha)
}

/// A colour for light and dark, and the stronger pair it is drawn as while
/// Increase Contrast is on. It is asked each time it is drawn, so a change of
/// that setting shows at the next draw.
fn pair(light: (u32, f64), dark: (u32, f64), strong: [(u32, f64); 2]) -> Retained<NSColor> {
    let (l, d) = (rgb(light.0, light.1), rgb(dark.0, dark.1));
    let (ls, ds) = (rgb(strong[0].0, strong[0].1), rgb(strong[1].0, strong[1].1));
    let pick = RcBlock::new(move |a: NonNull<NSAppearance>| -> NonNull<NSColor> {
        // SAFETY: AppKit passes a live appearance for the length of the call.
        let a = unsafe { a.as_ref() };
        // SAFETY: the two names are constants exported by AppKit.
        let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        // SAFETY: as above.
        let dark = a.bestMatchFromAppearancesWithNames(&names).is_some_and(|n| *n == *unsafe { NSAppearanceNameDarkAqua });
        // The block owns the four colours for as long as the dynamic colour lives.
        NonNull::from(match (dark, more_contrast()) {
            (false, false) => &*l,
            (true, false) => &*d,
            (false, true) => &*ls,
            (true, true) => &*ds,
        })
    });
    // SAFETY: the block returns a pointer to a colour that it keeps alive.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &pick) }
}

/// Whether what is being drawn now is drawn on a dark ground.
pub fn dark() -> bool {
    // SAFETY: the two names are constants exported by AppKit.
    let (a, d) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    NSAppearance::currentDrawingAppearance().bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[a, d])).is_some_and(|n| *n == *d)
}

thread_local! {
    /// Increase Contrast as a test script sets it, in place of the Mac's.
    static CONTRAST_TEST: Cell<Option<bool>> = const { Cell::new(None) };
    /// What the Mac said when last asked: it is asked again only when it says it changed.
    static CONTRAST_MAC: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether text is drawn with more contrast: Increase Contrast in the Mac's
/// Accessibility settings (System Settings > Accessibility > Display), read
/// as `NSWorkspace.accessibilityDisplayShouldIncreaseContrast`.
pub fn more_contrast() -> bool {
    CONTRAST_TEST.get().unwrap_or_else(|| {
        CONTRAST_MAC.get().unwrap_or_else(|| {
            let v = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast();
            CONTRAST_MAC.set(Some(v));
            v
        })
    })
}

/// The Mac's Accessibility settings changed: ask again at the next draw.
pub fn contrast_changed() {
    CONTRAST_MAC.set(None);
}

/// Increase Contrast as a test sets it; `None` follows the Mac again.
#[cfg(feature = "dev")]
pub fn set_more_contrast(on: Option<bool>) {
    CONTRAST_TEST.set(on);
}

impl Colors {
    fn new(l: &Look) -> Colors {
        let s = l.stronger();
        let p = |c: &[(u32, f64); 2], s: &[(u32, f64); 2]| pair(c[0], c[1], *s);
        let thin = |l: &Look| [(l.accent[0].0, 0.42), (l.accent[1].0, 0.5)];
        Colors {
            paper: p(&l.paper, &s.paper),
            ink: p(&l.ink, &s.ink),
            soft: p(&l.soft, &s.soft),
            line: p(&l.line, &s.line),
            wash: p(&l.wash, &s.wash),
            red: p(&l.accent, &s.accent),
            red_soft: p(&thin(l), &[(s.accent[0].0, 0.6), (s.accent[1].0, 0.7)]),
            select: p(&l.select, &s.select),
            mark: p(&l.mark, &s.mark),
            leaf: p(&l.leaf, &s.leaf),
        }
    }
}

thread_local! {
    /// The family the person chose for reading text, when it has been asked for; `Some(None)` is New York.
    static FAMILY: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
    static LOOK: RefCell<Rc<Look>> = RefCell::new(Rc::new(Look::default()));
    static COLORS: RefCell<Rc<Colors>> = RefCell::new(Rc::new(Colors::new(&Look::default())));
    static FONTS: RefCell<HashMap<(u32, Face), Retained<NSFont>>> = RefCell::default();
}

pub fn look() -> Rc<Look> {
    LOOK.with_borrow(Rc::clone)
}

pub fn colors() -> Rc<Colors> {
    COLORS.with_borrow(Rc::clone)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face {
    pub mono: bool,
    pub bold: bool,
    pub italic: bool,
}

pub const TEXT: Face = Face { mono: false, bold: false, italic: false };
pub const MONO: Face = Face { mono: true, bold: false, italic: false };

/// The font family chosen in Settings for reading text, if one was.
pub fn reading_family() -> Option<String> {
    if let Some(f) = FAMILY.with_borrow(Clone::clone) {
        return f;
    }
    let f = crate::settings::store().stringForKey(ns_string!("ReadingFont")).map(|s| s.to_string()).filter(|s| !s.is_empty());
    FAMILY.with_borrow_mut(|v| *v = Some(f.clone()));
    f
}

/// What was kept of fonts and of the family is asked again: after a change in Settings.
pub fn forget_fonts() {
    FONTS.with_borrow_mut(HashMap::clear);
    FAMILY.with_borrow_mut(|f| *f = None);
}

/// `family` in this size and face, or `None` when the Mac has no such family (it was taken away since it was chosen).
fn chosen(family: &str, size: f64, face: Face) -> Option<Retained<NSFont>> {
    let mut traits = NSFontTraitMask::empty();
    if face.bold {
        traits |= NSFontTraitMask::BoldFontMask;
    }
    if face.italic {
        traits |= NSFontTraitMask::ItalicFontMask;
    }
    let mtm = MainThreadMarker::new()?;
    NSFontManager::sharedFontManager(mtm).fontWithFamily_traits_weight_size(&NSString::from_str(family), traits, if face.bold { 9 } else { 5 }, size)
}

/// New York for reading, or the family chosen in Settings, and SF Mono for
/// code: all come with the Mac. A family that is gone falls back to New York.
pub fn font(size: f64, face: Face) -> Retained<NSFont> {
    let key = ((size * 8.0) as u32, face);
    if let Some(f) = FONTS.with_borrow(|m| m.get(&key).cloned()) {
        return f;
    }
    if !face.mono
        && let Some(f) = reading_family().and_then(|family| chosen(&family, size, face))
    {
        FONTS.with_borrow_mut(|m| m.insert(key, f.clone()));
        return f;
    }
    // SAFETY: the weights and designs are constants exported by AppKit.
    let base = unsafe {
        let weight = if face.bold { NSFontWeightSemibold } else { NSFontWeightRegular };
        if face.mono {
            NSFont::monospacedSystemFontOfSize_weight(size, weight)
        } else {
            let f = NSFont::systemFontOfSize_weight(size, weight);
            f.fontDescriptor().fontDescriptorWithDesign(NSFontDescriptorSystemDesignSerif).and_then(|d| NSFont::fontWithDescriptor_size(&d, size)).unwrap_or(f)
        }
    };
    let f = if face.italic {
        let d = base.fontDescriptor();
        let d = d.fontDescriptorWithSymbolicTraits(d.symbolicTraits() | NSFontDescriptorSymbolicTraits::TraitItalic);
        NSFont::fontWithDescriptor_size(&d, size).unwrap_or(base)
    } else {
        base
    };
    FONTS.with_borrow_mut(|m| m.insert(key, f.clone()));
    f
}

/// As tall as `font`, with letters too narrow to see.
pub fn no_width(size: f64, face: Face) -> Retained<NSFont> {
    let t = NSAffineTransform::transform();
    t.scaleXBy_yBy(1e-4, 1.0);
    let f = font(size, face);
    NSFont::fontWithDescriptor_textTransform(&f.fontDescriptor(), Some(&t)).unwrap_or(f)
}

/// Width of plain text, good enough to size a table column.
pub fn text_width(s: &NSString, font: &NSFont) -> f64 {
    // SAFETY: the font attribute takes an NSFont.
    unsafe {
        let a = NSDictionary::from_slices(&[NSFontAttributeName], &[font as &objc2::runtime::AnyObject]);
        s.sizeWithAttributes(Some(&a)).width
    }
}
