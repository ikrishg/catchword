//! Type, colour and measure. Everything scales from the text size.

use block2::RcBlock;
use catchword::look::Look;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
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

fn pair(light: (u32, f64), dark: (u32, f64)) -> Retained<NSColor> {
    let (l, d) = (rgb(light.0, light.1), rgb(dark.0, dark.1));
    let pick = RcBlock::new(move |a: NonNull<NSAppearance>| -> NonNull<NSColor> {
        // SAFETY: AppKit passes a live appearance for the length of the call.
        let a = unsafe { a.as_ref() };
        // SAFETY: the two names are constants exported by AppKit.
        let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        // SAFETY: as above.
        let dark = a.bestMatchFromAppearancesWithNames(&names).is_some_and(|n| *n == *unsafe { NSAppearanceNameDarkAqua });
        // The block owns both colours for as long as the dynamic colour lives.
        NonNull::from(if dark { &*d } else { &*l })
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

impl Colors {
    fn new(l: &Look) -> Colors {
        let p = |c: &[(u32, f64); 2]| pair(c[0], c[1]);
        let thin = [(l.accent[0].0, 0.42), (l.accent[1].0, 0.5)];
        Colors {
            paper: p(&l.paper),
            ink: p(&l.ink),
            soft: p(&l.soft),
            line: p(&l.line),
            wash: p(&l.wash),
            red: p(&l.accent),
            red_soft: p(&thin),
            select: p(&l.select),
            mark: p(&l.mark),
            leaf: p(&l.leaf),
        }
    }
}

thread_local! {
    static LOOK: RefCell<Rc<Look>> = RefCell::new(Rc::new(Look::default()));
    static COLORS: RefCell<Rc<Colors>> = RefCell::new(Rc::new(Colors::new(&Look::default())));
    static FONTS: RefCell<HashMap<(u32, Face), Retained<NSFont>>> = RefCell::default();
}

pub fn look() -> Rc<Look> {
    LOOK.with_borrow(Rc::clone)
}

/// Changes the look. Windows have to be told to draw again.
pub fn wear(l: Look) {
    COLORS.set(Rc::new(Colors::new(&l)));
    FONTS.with_borrow_mut(HashMap::clear);
    LOOK.set(Rc::new(l));
    crate::draw::forget();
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

/// New York for reading, SF Mono for code: both come with the Mac.
pub fn font(size: f64, face: Face) -> Retained<NSFont> {
    let key = ((size * 8.0) as u32, face);
    if let Some(f) = FONTS.with_borrow(|m| m.get(&key).cloned()) {
        return f;
    }
    let l = look();
    let named = if face.mono { &l.code_font } else { &l.font };
    let own = (!named.is_empty() && named != "system")
        .then(|| {
            // SAFETY: constants exported by AppKit, each with the value it takes.
            let d =
                unsafe { NSFontDescriptor::fontDescriptorWithFontAttributes(Some(&NSDictionary::from_slices(&[NSFontFamilyAttribute], &[&*NSString::from_str(named) as &objc2::runtime::AnyObject]))) };
            let d = if face.bold { d.fontDescriptorWithSymbolicTraits(NSFontDescriptorSymbolicTraits::TraitBold) } else { d };
            NSFont::fontWithDescriptor_size(&d, size).filter(|f| f.familyName().is_some_and(|n| n.to_string().eq_ignore_ascii_case(named)))
        })
        .flatten();
    // SAFETY: the weights and designs are constants exported by AppKit.
    let base = unsafe {
        if let Some(f) = own {
            f
        } else if !face.mono && named == "system" {
            NSFont::systemFontOfSize_weight(size, if face.bold { NSFontWeightSemibold } else { NSFontWeightRegular })
        } else if face.mono {
            NSFont::monospacedSystemFontOfSize_weight(size, if face.bold { NSFontWeightSemibold } else { NSFontWeightRegular })
        } else {
            let f = NSFont::systemFontOfSize_weight(size, if face.bold { NSFontWeightSemibold } else { NSFontWeightRegular });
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
