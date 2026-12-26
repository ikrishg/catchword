//! Draws the app icon: the word at the foot of one page, and the same word
//! opening the next. `cargo run --example icon -- out.png`
use objc2::AnyThread;
use objc2_app_kit::*;
use objc2_foundation::*;

const N: f64 = 1024.0;

fn color(hex: u32, a: f64) {
    let c = |s: u32| f64::from((hex >> s) & 255) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), a).setFill();
}

/// Measured from the top left.
fn rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> objc2::rc::Retained<NSBezierPath> {
    let f = NSRect::new(NSPoint::new(x, N - y - h), NSSize::new(w, h));
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(f, r, r)
}

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    // SAFETY: null planes ask the class to allocate its own memory.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            1024,
            1024,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .expect("bitmap");
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep).expect("context");
    NSGraphicsContext::setCurrentContext(Some(&ctx));

    let tile = rect(100.0, 100.0, 824.0, 824.0, 186.0);
    NSGraphicsContext::saveGraphicsState_class();
    let shade = NSShadow::new();
    shade.setShadowOffset(NSSize::new(0.0, -12.0));
    shade.setShadowBlurRadius(26.0);
    shade.setShadowColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.32)));
    shade.set();
    color(0x2B2B30, 1.0);
    tile.fill();
    NSGraphicsContext::restoreGraphicsState_class();

    tile.addClip();
    color(0xFAFAF8, 1.0);
    rect(40.0, 40.0, 460.0, 574.0, 16.0).fill();
    rect(524.0, 410.0, 460.0, 574.0, 16.0).fill();
    let line = |x: f64, y: f64, w: f64| rect(x, y - 19.0, w, 38.0, 19.0).fill();
    color(0x2B2B30, 0.24);
    for y in [192.0, 290.0, 388.0] {
        line(186.0, y, 254.0);
    }
    for (y, w) in [(636.0, 254.0), (734.0, 254.0), (832.0, 176.0)] {
        line(584.0, y, w);
    }
    color(0xD0432A, 1.0);
    let word = |x: f64| rect(x, 512.0 - 27.0, 136.0, 54.0, 27.0).fill();
    word(304.0);
    word(584.0);

    ctx.flushGraphics();
    // SAFETY: no properties are passed.
    let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.expect("png");
    assert!(d.writeToFile_atomically(&NSString::from_str(&out), true));
}
