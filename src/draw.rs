//! Maths, laid out by RaTeX with KaTeX's fonts and drawn as shapes, and
//! diagrams, which naiad turns into pictures.

use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSColor, NSGraphicsContext, NSImage};
use objc2_core_foundation::{CFData, CFRange, CFRetained, CFString, CGAffineTransform, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGContext, CGMutablePath, CGPath, CGPathElement, CGPathElementType};
use objc2_core_text::*;
use objc2_foundation::{NSData, NSPoint, NSSize};
use ratex_types::display_item::{DisplayItem, DisplayList};
use ratex_types::path_command::PathCommand;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::ptr::NonNull;
use std::rc::Rc;

/// Fonts are opened at this size and scaled down from it.
const EM: f64 = 1000.0;

struct Shape {
    path: CFRetained<CGMutablePath>,
    /// As in `\color`; otherwise the ink of the text around it.
    colour: Option<[f64; 4]>,
}

/// A formula in ems, with y down from its top.
pub struct Formula {
    shapes: Vec<Shape>,
    pub width: f64,
    /// Above and below the line it stands on.
    pub height: f64,
    pub depth: f64,
}

type Made = Result<Rc<Formula>, String>;

/// A diagram at its own size, where words are 14 points.
pub struct Diagram {
    pub image: Retained<NSImage>,
    pub size: NSSize,
}

type Seen = Result<Rc<Diagram>, String>;

thread_local! {
    static DIAGRAMS: RefCell<HashMap<(Rc<str>, Rc<str>, bool), Seen>> = RefCell::default();
    static MADE: RefCell<HashMap<(Rc<str>, bool), Made>> = RefCell::default();
    static FONTS: RefCell<HashMap<String, Option<CFRetained<CTFont>>>> = RefCell::default();
}

/// Colours changed: diagrams have to be made again.
pub fn forget() {
    DIAGRAMS.with_borrow_mut(HashMap::clear);
}

pub fn diagram(lang: &Rc<str>, src: &Rc<str>, dark: bool) -> Seen {
    let key = (lang.clone(), src.clone(), dark);
    if let Some(d) = DIAGRAMS.with_borrow(|m| m.get(&key).cloned()) {
        return d;
    }
    let made = catchword::diagram::svg(lang, src, &crate::theme::look(), dark).and_then(|(s, w, h)| {
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(s.as_bytes())).ok_or("the Mac cannot draw it")?;
        Ok(Rc::new(Diagram { image, size: NSSize::new(w, h) }))
    });
    DIAGRAMS.with_borrow_mut(|m| {
        if m.len() > 200 {
            m.clear();
        }
        m.insert(key, made.clone());
    });
    made
}

pub fn formula(src: &Rc<str>, display: bool) -> Made {
    let key = (src.clone(), display);
    if let Some(m) = MADE.with_borrow(|m| m.get(&key).cloned()) {
        return m;
    }
    let list = std::panic::catch_unwind(|| list(src, display)).unwrap_or_else(|_| Err("it is too much to lay out".into()));
    let made = list.map(|l| Rc::new(shapes(&l)));
    MADE.with_borrow_mut(|m| {
        // Every version of a formula that was typed is in here.
        if m.len() > 2000 {
            m.clear();
        }
        m.insert(key, made.clone());
    });
    made
}

fn list(src: &str, display: bool) -> Result<DisplayList, String> {
    use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
    use ratex_types::math_style::MathStyle;
    let nodes = ratex_parser::parse(src).map_err(|e| e.to_string().split_once(": ").map_or(e.to_string(), |x| x.1.to_owned()))?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let b = layout(&nodes, &LayoutOptions::default().with_style(style));
    validate_layout(&b).map_err(|e| e.to_string())?;
    let l = to_display_list(&b);
    let good = |x: f64| x.is_finite() && x.abs() < 5000.0;
    if good(l.width) && good(l.height) && good(l.depth) { Ok(l) } else { Err("it is too large".into()) }
}

fn font(name: &str) -> Option<CFRetained<CTFont>> {
    if let Some(f) = FONTS.with_borrow(|f| f.get(name).cloned()) {
        return f;
    }
    let f = ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{name}.ttf")).and_then(|b| {
        // SAFETY: the data is copied; no matrix is passed.
        unsafe {
            let d = CTFontManagerCreateFontDescriptorFromData(&CFData::from_bytes(&b))?;
            Some(CTFont::with_font_descriptor(&d, EM, std::ptr::null()))
        }
    });
    FONTS.with_borrow_mut(|all| all.insert(name.to_owned(), f.clone()));
    f
}

fn glyph(f: &CTFont, c: char) -> Option<u16> {
    let mut u = [0u16; 2];
    let n = c.encode_utf16(&mut u).len();
    let mut g = [0u16; 2];
    // SAFETY: both arrays hold `n` values.
    let ok = unsafe { f.glyphs_for_characters(NonNull::from(&mut u[0]), NonNull::from(&mut g[0]), n as isize) };
    (ok && g[0] != 0).then_some(g[0])
}

fn shapes(l: &DisplayList) -> Formula {
    let mut out: Vec<Shape> = Vec::new();
    let mut add = |c: &ratex_types::color::Color, draw: &dyn Fn(&CGMutablePath)| {
        let v = [c.r, c.g, c.b, c.a].map(f64::from);
        // Black is what RaTeX gives everything that has no colour of its own.
        let colour = (v != [0.0, 0.0, 0.0, 1.0]).then_some(v);
        // One shape for all that follow each other in one colour.
        if out.last().is_none_or(|s| s.colour != colour) {
            out.push(Shape { path: CGMutablePath::new(), colour });
        }
        if let Some(s) = out.last() {
            draw(&s.path);
        }
    };
    for i in &l.items {
        match i {
            DisplayItem::GlyphPath { x, y, scale, font: name, char_code, color } => {
                let Some(c) = char::from_u32(*char_code) else { continue };
                let own = font(name).and_then(|f| glyph(&f, c).map(|g| (f, g)));
                let found = own.or_else(|| {
                    // Letters KaTeX has no shape for come from the Mac's fonts.
                    let s = CFString::from_str(&c.to_string());
                    // SAFETY: the range covers the string; no matrix is passed.
                    let f = unsafe {
                        let base = CTFont::with_name(&CFString::from_str("Times New Roman"), EM, std::ptr::null());
                        base.for_string(&s, CFRange { location: 0, length: c.len_utf16() as isize })
                    };
                    glyph(&f, c).map(|g| (f, g))
                });
                let Some((f, g)) = found else { continue };
                let k = scale / EM;
                let t = CGAffineTransform { a: k, b: 0.0, c: 0.0, d: -k, tx: *x, ty: *y };
                // SAFETY: the transform lives through each call.
                add(color, &|p| unsafe {
                    if let Some(q) = f.path_for_glyph(g, std::ptr::null()) {
                        CGMutablePath::add_path(Some(p), &t, Some(&q));
                    }
                });
            }
            DisplayItem::Line { x, y, width, thickness, color, dashed } => {
                let r = |x: f64, w: f64| CGRect::new(CGPoint::new(x, y - thickness / 2.0), CGSize::new(w, *thickness));
                // SAFETY: no transform is passed.
                add(color, &|p| unsafe {
                    if *dashed {
                        let mut a = 0.0;
                        while a < *width {
                            CGMutablePath::add_rect(Some(p), std::ptr::null(), r(x + a, 0.15f64.min(width - a)));
                            a += 0.3;
                        }
                    } else {
                        CGMutablePath::add_rect(Some(p), std::ptr::null(), r(*x, *width));
                    }
                });
            }
            DisplayItem::Rect { x, y, width, height, color } => {
                // SAFETY: no transform is passed.
                add(color, &|p| unsafe { CGMutablePath::add_rect(Some(p), std::ptr::null(), CGRect::new(CGPoint::new(*x, *y), CGSize::new(*width, *height))) });
            }
            DisplayItem::Path { x, y, commands, fill, color } => {
                let draw = |p: &CGMutablePath| {
                    let mut open = false;
                    for c in commands {
                        let none = std::ptr::null();
                        // SAFETY: no transform is passed, and nothing is added before a first move.
                        unsafe {
                            match *c {
                                PathCommand::MoveTo { x: a, y: b } => {
                                    CGMutablePath::move_to_point(Some(p), none, x + a, y + b);
                                    open = true;
                                }
                                _ if !open => {}
                                PathCommand::LineTo { x: a, y: b } => CGMutablePath::add_line_to_point(Some(p), none, x + a, y + b),
                                PathCommand::QuadTo { x1, y1, x: a, y: b } => CGMutablePath::add_quad_curve_to_point(Some(p), none, x + x1, y + y1, x + a, y + b),
                                PathCommand::CubicTo { x1, y1, x2, y2, x: a, y: b } => CGMutablePath::add_curve_to_point(Some(p), none, x + x1, y + y1, x + x2, y + y2, x + a, y + b),
                                PathCommand::Close => CGMutablePath::close_subpath(Some(p)),
                            }
                        }
                    }
                };
                if *fill {
                    add(color, &draw);
                } else {
                    let line = CGMutablePath::new();
                    draw(&line);
                    // SAFETY: no transform is passed.
                    let edge = unsafe { CGPath::new_copy_by_stroking_path(Some(&line), std::ptr::null(), 0.04, objc2_core_graphics::CGLineCap::Butt, objc2_core_graphics::CGLineJoin::Miter, 10.0) };
                    // SAFETY: as above.
                    add(color, &|p| unsafe { CGMutablePath::add_path(Some(p), std::ptr::null(), edge.as_deref()) });
                }
            }
        }
    }
    Formula { shapes: out, width: l.width, height: l.height, depth: l.depth }
}

impl Formula {
    /// Draws at a top left corner, `s` points to the em, in a view with y down.
    pub fn draw(&self, at: NSPoint, s: f64, ink: &NSColor) {
        let Some(c) = NSGraphicsContext::currentContext().map(|c| c.CGContext()) else { return };
        let c = Some(&*c);
        CGContext::save_g_state(c);
        CGContext::translate_ctm(c, at.x, at.y);
        CGContext::scale_ctm(c, s, s);
        for q in &self.shapes {
            match q.colour {
                None => ink.setFill(),
                Some([r, g, b, a]) => {
                    let own: Retained<NSColor> = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
                    own.setFill();
                }
            }
            CGContext::begin_path(c);
            CGContext::add_path(c, Some(&q.path));
            CGContext::fill_path(c);
        }
        CGContext::restore_g_state(c);
    }

    /// The same shapes for a web page, in the ink of the text there.
    pub fn svg(&self, src: &str, display: bool) -> String {
        const K: f64 = 1000.0;
        let mut s = format!(
            "<svg role=\"img\" aria-label=\"{}\" viewBox=\"0 0 {:.0} {:.0}\" style=\"width:{:.3}em;height:{:.3}em;vertical-align:{:.3}em{}\" fill=\"currentColor\">",
            catchword::html::escape(src),
            self.width * K,
            (self.height + self.depth) * K,
            self.width,
            self.height + self.depth,
            -self.depth,
            if display { ";display:block;margin:.4em auto;max-width:100%" } else { "" },
        );
        for q in &self.shapes {
            s.push_str("<path");
            if let Some([r, g, b, a]) = q.colour {
                let h = |v: f64| (v * 255.0).round() as u8;
                let _ = write!(s, " fill=\"#{:02x}{:02x}{:02x}{:02x}\"", h(r), h(g), h(b), h(a));
            }
            s.push_str(" d=\"");
            let d = Rc::new(RefCell::new(String::new()));
            let sink = d.clone();
            let each = block2::RcBlock::new(move |e: NonNull<CGPathElement>| {
                // SAFETY: Core Graphics passes an element with as many points as its kind has.
                let (kind, p) = unsafe { (e.as_ref().r#type, e.as_ref().points) };
                let at = |i: usize| {
                    // SAFETY: as above.
                    let p = unsafe { *p.as_ptr().add(i) };
                    format!("{:.0} {:.0}", p.x * K, p.y * K)
                };
                let mut o = sink.borrow_mut();
                let _ = match kind {
                    CGPathElementType::MoveToPoint => write!(o, "M{}", at(0)),
                    CGPathElementType::AddLineToPoint => write!(o, "L{}", at(0)),
                    CGPathElementType::AddQuadCurveToPoint => write!(o, "Q{} {}", at(0), at(1)),
                    CGPathElementType::AddCurveToPoint => write!(o, "C{} {} {}", at(0), at(1), at(2)),
                    _ => write!(o, "Z"),
                };
            });
            // SAFETY: the block outlives the call and takes what it documents.
            unsafe { q.path.apply_with_block(block2::RcBlock::as_ptr(&each).cast()) };
            s.push_str(&d.borrow());
            s.push_str("\"/>");
        }
        s.push_str("</svg>");
        s
    }
}
