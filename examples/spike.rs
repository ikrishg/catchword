// Spike: hidden marks and side-by-side table cells as real glyphs, in TextKit 1.
use std::cell::Cell;
use objc2::{define_class, msg_send, rc::Retained, runtime::ProtocolObject, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::ptr::NonNull;

const TEXT: &str = "Some **bold** text here.\n| a | long text that should wrap inside of its own cell नमस्ते दुनिया | c |\n|dd||f|\n| x | | z\nAfter.\n";
#[derive(Default)]
struct I { top: Cell<f64>, bottom: Cell<f64> }
fn cell_of(ci: usize) -> Option<(usize, bool, bool)> {
    // (column, first char of the cell, is newline)
    let t: Vec<u16> = TEXT.encode_utf16().collect();
    let ls = t[..ci].iter().rposition(|c| *c == 10).map_or(0, |p| p + 1);
    if t.get(ls) != Some(&(b'|' as u16)) { return None }
    let pipes = t[ls..ci].iter().filter(|c| **c == b'|' as u16).count();
    let first = ci == ls || t[ci - 1] == b'|' as u16;
    Some((pipes.saturating_sub(1), first, t.get(ci) == Some(&10)))
}
define_class!(
    #[unsafe(super(NSTextContainer))]
    #[name = "SpikeContainer"]
    #[ivars = I]
    struct Container;
    impl Container {
        #[unsafe(method(lineFragmentRectForProposedRect:atIndex:writingDirection:remainingRect:))]
        fn frag(&self, p: NSRect, ci: usize, _d: NSWritingDirection, rem: *mut NSRect) -> NSRect {
            if !rem.is_null() { unsafe { *rem = NSRect::ZERO } }
            let mut r = p;
            r.origin.x += 40.0; r.size.width = 400.0;
            if let Some((col, first, nl)) = cell_of(ci) {
                let v = self.ivars();
                if col == 0 && first && TEXT.as_bytes()[ci.min(24)] != 0 { v.top.set(p.origin.y); v.bottom.set(p.origin.y); }
                r.origin.x = 40.0 + col as f64 * 130.0; r.size.width = 120.0;
                if first { r.origin.y = v.top.get(); }
                if nl { r.size.width = 10.0; r.origin.y = v.top.get(); r.size.height = v.bottom.get() - v.top.get(); }
                else { v.bottom.set(v.bottom.get().max(r.origin.y + r.size.height)); }
            }
            println!("frag ci={ci} proposed={:?} -> {:?}", (p.origin.x, p.origin.y, p.size.width, p.size.height), (r.origin.x, r.origin.y, r.size.width, r.size.height));
            r
        }
        #[unsafe(method(isSimpleRectangularTextContainer))]
        fn simple(&self) -> bool { false }
    }
);
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SpikeDelegate"]
    struct Del;
    unsafe impl NSObjectProtocol for Del {}
    unsafe impl NSLayoutManagerDelegate for Del {
        #[unsafe(method(layoutManager:shouldGenerateGlyphs:properties:characterIndexes:font:forGlyphRange:))]
        fn gen_(&self, lm: &NSLayoutManager, g: NonNull<u16>, p: NonNull<NSGlyphProperty>, c: NonNull<usize>, f: &NSFont, r: NSRange) -> usize {
            let n = r.length;
            let t: Vec<u16> = TEXT.encode_utf16().collect();
            let (props, idx) = unsafe { (std::slice::from_raw_parts(p.as_ptr(), n), std::slice::from_raw_parts(c.as_ptr(), n)) };
            let mut props = props.to_vec();
            for k in 0..n {
                let ch = t[idx[k]];
                if ch == b'*' as u16 || (ch == 32 && idx[k] > 25 && (t[idx[k]-1] == b'|' as u16 || t[idx[k]+1] == b'|' as u16)) { props[k] = NSGlyphProperty::Null }
                if ch == b'|' as u16 { props[k] = if idx[k] == 0 || t[idx[k] - 1] == 10 { NSGlyphProperty::Null } else { NSGlyphProperty::ControlCharacter } }
            }
            unsafe { lm.setGlyphs_properties_characterIndexes_font_forGlyphRange(g, NonNull::new(props.as_mut_ptr()).unwrap(), c, f, r) };
            n
        }
        #[unsafe(method(layoutManager:shouldUseAction:forControlCharacterAtIndex:))]
        fn act(&self, _lm: &NSLayoutManager, a: NSControlCharacterAction, ci: usize) -> NSControlCharacterAction {
            if TEXT.encode_utf16().nth(ci) == Some(b'|' as u16) { NSControlCharacterAction::Whitespace } else { a }
        }
        #[unsafe(method(layoutManager:boundingBoxForControlGlyphAtIndex:forTextContainer:proposedLineFragment:glyphPosition:characterIndex:))]
        fn bb(&self, _lm: &NSLayoutManager, _g: usize, _c: &NSTextContainer, l: NSRect, p: NSPoint, ci: usize) -> NSRect {
            let w = std::env::var("W").map_or(l.size.width - p.x, |w| w.parse().unwrap());
            println!("bb ci={ci} at {} width {w}", p.x);
            NSRect::new(p, NSSize::new(w, 10.0))
        }
    }
);
fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    let _app = NSApplication::sharedApplication(mtm);
    let st = NSTextStorage::new();
    let lm = NSLayoutManager::new();
    let ct = Container::alloc().set_ivars(I::default());
    let ct: Retained<Container> = unsafe { msg_send![super(ct), initWithSize: NSSize::new(600.0, 1e7)] };
    let del: Retained<Del> = unsafe { msg_send![Del::alloc(mtm), init] };
    lm.setDelegate(Some(ProtocolObject::from_ref(&*del)));
    lm.addTextContainer(&ct);
    st.addLayoutManager(&lm);
    let tv = NSTextView::initWithFrame_textContainer(NSTextView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(600.0, 220.0)), Some(&ct));
    tv.setString(&NSString::from_str(TEXT));
    tv.setFont(Some(&NSFont::systemFontOfSize(15.0)));
    lm.ensureLayoutForTextContainer(&ct);
    println!("used {:?}", lm.usedRectForTextContainer(&ct));
    let at = lm.glyphIndexForPoint_inTextContainer(NSPoint::new(180.0, 45.0), &ct);
    println!("hit in second cell -> char {}", lm.characterIndexForGlyphAtIndex(at));
    tv.setSelectedRange(NSRange::new(30, 60));
    let b = tv.bounds();
    let rep = tv.bitmapImageRepForCachingDisplayInRect(b).unwrap();
    tv.cacheDisplayInRect_toBitmapImageRep(b, &rep);
    let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
    d.writeToFile_atomically(&NSString::from_str(&std::env::args().nth(1).unwrap()), true);
}
