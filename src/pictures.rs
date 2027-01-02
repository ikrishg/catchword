//! Pictures: where they are, how large, and their pixels. Sizes are read at
//! once so the text is laid out right the first time; pixels are read on other
//! threads. Nothing is fetched from the web unless the file is allowed to.

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFURL};
use objc2_core_graphics::CGImage;
use objc2_foundation::*;
use objc2_image_io::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The longest side kept in memory, in pixels: enough for a wide column on a
/// sharp screen.
const LARGEST: usize = 2600;
/// The longest side read to look closely at a picture, in pixels.
const LOOKING: f64 = 6000.0;
/// Pixels kept before the ones not used for longest are let go.
const KEEP: usize = 200 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    File(PathBuf),
    Web(String),
    /// Written into the text itself.
    Data(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Coming,
    Missing,
}

struct Entry {
    size: Option<NSSize>,
    image: Option<Retained<NSImage>>,
    asked: bool,
    failed: bool,
    stamp: Option<SystemTime>,
    bytes: usize,
    used: u64,
}

thread_local! {
    static ALL: RefCell<HashMap<Place, Entry>> = RefCell::default();
    static CLOCK: Cell<u64> = const { Cell::new(0) };
    static ALWAYS_WAIT: Cell<bool> = const { Cell::new(false) };
}

/// Every picture is read before it is drawn, as on paper. For a view that no
/// window holds, such as Quick Look's, which nothing tells of a picture that
/// arrives later.
pub fn always_wait() {
    ALWAYS_WAIT.set(true);
}

/// Whether a picture is named by a plain `http:` address, which is never fetched.
pub fn insecure(src: &str) -> bool {
    src.trim().get(..5).is_some_and(|s| s.eq_ignore_ascii_case("http:"))
}

/// Where a picture named in a file is.
pub fn place(src: &str, dir: &Path, root: Option<&str>) -> Option<Place> {
    let src = src.trim();
    let lower = src.get(..8).unwrap_or(src).to_ascii_lowercase();
    if lower.starts_with("https:/") {
        return Some(Place::Web(src.to_owned()));
    }
    // The app allows no plain http (no App Transport Security exception), so it is not tried.
    if insecure(src) {
        return None;
    }
    if let Some(r) = src.strip_prefix("//") {
        return Some(Place::Web(format!("https://{r}")));
    }
    if lower.starts_with("data:") {
        return Some(Place::Data(src.to_owned()));
    }
    let path = src.strip_prefix("file://").unwrap_or(src);
    if path.is_empty() || path.split('/').next().is_some_and(|s| s.contains(':')) {
        return None;
    }
    let real = |p: &str| match (p.strip_prefix('/'), root) {
        (Some(p), Some(root)) if !src.starts_with("file:") => dir.join(home(root)).join(p),
        _ => dir.join(home(p)),
    };
    let whole = real(path);
    if whole.is_file() {
        return Some(Place::File(whole));
    }
    let bare = path.split(['?', '#']).next().unwrap_or(path);
    Some(Place::File(real(&percent_decode(bare))))
}

fn home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(p), Some(h)) => PathBuf::from(h).join(p),
        _ => PathBuf::from(p),
    }
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// A path as it is written between the brackets of a link.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            ' ' | '(' | ')' | '%' | '<' | '>' | '"' | '\\' | '#' | '?' | '*' | '`' | '[' | ']' => {
                out.push_str(&format!("%{:02X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// The way from a folder to a file.
pub fn relative(dir: &Path, to: &Path) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (dir.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let up = a.len() - same;
    if up > 3 || same < 2 {
        return to.to_string_lossy().into_owned();
    }
    let mut p = PathBuf::new();
    (0..up).for_each(|_| p.push(".."));
    b[same..].iter().for_each(|c| p.push(c));
    p.to_string_lossy().into_owned()
}

pub fn is_picture(p: &Path) -> bool {
    let e = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(&*e, "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp" | "svg" | "avif" | "ico")
}

/// Drawn from shapes, so it is not turned into pixels here.
fn shapes(p: &Place, data: Option<&NSData>) -> bool {
    match p {
        Place::File(f) => f.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("pdf")),
        Place::Data(d) => d.starts_with("data:image/svg"),
        Place::Web(_) => data.is_some_and(|d| svg_head(&d.to_vec())),
    }
}

/// Whether the start of a file says it is drawn from shapes.
fn svg_head(head: &[u8]) -> bool {
    String::from_utf8_lossy(&head[..head.len().min(600)]).contains("<svg")
}

fn read(place: &Place) -> Option<Entry> {
    let mut e = Entry { size: None, image: None, asked: false, failed: false, stamp: None, bytes: 0, used: 0 };
    match place {
        Place::Web(_) => return Some(e),
        Place::File(f) => {
            e.stamp = std::fs::metadata(f).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok());
            if e.stamp.is_none() {
                e.failed = true;
                return Some(e);
            }
            if !shapes(place, None) {
                let url = CFURL::from_file_path(f)?;
                // SAFETY: a live address and no options.
                let s = unsafe { CGImageSource::with_url(&url, None) };
                e.size = s.and_then(|s| pixel_size(&s));
                e.failed = e.size.is_none();
                return Some(e);
            }
            let data = NSData::dataWithContentsOfFile(&NSString::from_str(&f.to_string_lossy()));
            take_shapes(&mut e, data);
        }
        Place::Data(d) => {
            let url = NSURL::URLWithString(&NSString::from_str(d));
            let data = url.and_then(|u| NSData::dataWithContentsOfURL(&u));
            if shapes(place, None) {
                take_shapes(&mut e, data);
            } else if let Some((i, n)) = data.and_then(|d| decode(&d)) {
                finish(&mut e, i, n);
            } else {
                e.failed = true;
            }
        }
    }
    Some(e)
}

fn take_shapes(e: &mut Entry, data: Option<Retained<NSData>>) {
    let img = data.and_then(|d| NSImage::initWithData(NSImage::alloc(), &d)).filter(|i| i.size().width > 0.0 && i.size().height > 0.0);
    e.size = img.as_ref().map(|i| i.size());
    e.failed = img.is_none();
    e.asked = true;
    e.image = img;
}

fn pixel_size(s: &CGImageSource) -> Option<NSSize> {
    // SAFETY: the keys are constants; the dictionary holds numbers under them.
    unsafe {
        let d = s.properties_at_index(s.primary_image_index(), None)?;
        let d: &NSDictionary<NSString, NSNumber> = &*(CFRetained::as_ptr(&d).as_ptr() as *const _);
        let get = |k: &CFString| d.objectForKey(&*(k as *const CFString as *const NSString)).map(|n| n.as_f64());
        let (w, h) = (get(kCGImagePropertyPixelWidth)?, get(kCGImagePropertyPixelHeight)?);
        let turned = get(kCGImagePropertyOrientation).is_some_and(|o| o >= 5.0);
        (w >= 1.0 && h >= 1.0).then(|| if turned { NSSize::new(h, w) } else { NSSize::new(w, h) })
    }
}

/// Pixels made ready on another thread.
struct Pixels(CFRetained<CGImage>);
// SAFETY: a CGImage does not change after it is made and may be used from any thread.
unsafe impl Send for Pixels {}

fn pixels(s: &CGImageSource) -> Option<Pixels> {
    pixels_to(s, LARGEST)
}

fn pixels_to(s: &CGImageSource, largest: usize) -> Option<Pixels> {
    let yes = NSNumber::new_bool(true);
    let most = NSNumber::new_usize(largest);
    // SAFETY: the keys are constants and each is given the type it takes.
    unsafe {
        let key = |k: &'static CFString| &*(k as *const CFString as *const NSString);
        let d = NSDictionary::<NSString, NSNumber>::from_slices(
            &[key(kCGImageSourceCreateThumbnailFromImageAlways), key(kCGImageSourceCreateThumbnailWithTransform), key(kCGImageSourceShouldCacheImmediately), key(kCGImageSourceThumbnailMaxPixelSize)],
            &[&*yes, &*yes, &*yes, &*most],
        );
        let d: &CFDictionary = &*(Retained::as_ptr(&d) as *const CFDictionary);
        s.thumbnail_at_index(s.primary_image_index(), Some(d)).map(Pixels)
    }
}

fn decode(d: &NSData) -> Option<(Pixels, NSSize)> {
    // SAFETY: NSData and CFData are the same object.
    let s = unsafe { CGImageSource::with_data(&*(d as *const NSData as *const _), None) }?;
    Some((pixels(&s)?, pixel_size(&s)?))
}

fn finish(e: &mut Entry, p: Pixels, size: NSSize) {
    e.bytes = CGImage::width(Some(&p.0)) * CGImage::height(Some(&p.0)) * 4;
    e.image = Some(NSImage::initWithCGImage_size(NSImage::alloc(), &p.0, size));
    e.size = Some(size);
    e.asked = true;
    e.failed = false;
}

/// The size of a picture in points, one to a pixel as in a browser.
pub fn size(place: &Place) -> (State, NSSize) {
    ALL.with_borrow_mut(|all| {
        if !all.contains_key(place)
            && let Some(e) = read(place)
        {
            all.insert(place.clone(), e);
        }
        match all.get(place) {
            Some(Entry { size: Some(s), .. }) => (State::Ready, *s),
            Some(e) if !e.failed => (State::Coming, NSSize::ZERO),
            _ => (State::Missing, NSSize::ZERO),
        }
    })
}

/// The picture, or nothing while it is being read; `ready` is called then.
pub fn image(place: &Place, wait: bool) -> Option<Retained<NSImage>> {
    size(place);
    let now = CLOCK.replace(CLOCK.get() + 1);
    ALL.with_borrow_mut(|all| {
        let e = all.get_mut(place)?;
        e.used = now;
        if e.image.is_some() || e.failed {
            return e.image.clone();
        }
        let Place::File(f) = place else { return None };
        if wait || ALWAYS_WAIT.get() {
            let s = CFURL::from_file_path(f).and_then(|u| unsafe { CGImageSource::with_url(&u, None) });
            let size = e.size?;
            if let Some(p) = s.and_then(|s| pixels(&s)) {
                finish(e, p, size);
            }
            return e.image.clone();
        }
        if !std::mem::replace(&mut e.asked, true) {
            let f = f.clone();
            dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
                // SAFETY: a live address and no options.
                let p = CFURL::from_file_path(&f).and_then(|u| unsafe { CGImageSource::with_url(&u, None) }).and_then(|s| pixels(&s));
                dispatch2::DispatchQueue::main().exec_async(move || arrived(Place::File(f), p.map(|p| (p, None))));
            });
        }
        None
    })
}

/// A picture to look closely at, and its size in points: read again from its
/// file in its own pixels, up to `LOOKING` on the longest side, so what is
/// small on the page has its detail. Others are as they were kept.
pub fn large(place: &Place) -> Option<(Retained<NSImage>, NSSize)> {
    let (state, size) = self::size(place);
    if state != State::Ready {
        return None;
    }
    if let Place::File(f) = place
        && !shapes(place, None)
    {
        // SAFETY: a live address and no options.
        let s = CFURL::from_file_path(f).and_then(|u| unsafe { CGImageSource::with_url(&u, None) })?;
        let p = pixels_to(&s, size.width.max(size.height).min(LOOKING).ceil() as usize)?;
        return Some((NSImage::initWithCGImage_size(NSImage::alloc(), &p.0, size), size));
    }
    image(place, true).map(|i| (i, size))
}

/// Made of pixels, as a photo is, and not drawn from shapes.
pub fn raster(place: &Place) -> bool {
    matches!(place, Place::File(_) | Place::Data(_)) && !shapes(place, None)
}

/// On the main thread, when pixels are ready or could not be read.
fn arrived(place: Place, got: Option<(Pixels, Option<NSSize>)>) {
    let sized = ALL.with_borrow_mut(|all| {
        let Some(e) = all.get_mut(&place) else { return false };
        let before = e.size;
        match got {
            Some((p, s)) => {
                if let Some(s) = s.or(e.size) {
                    finish(e, p, s);
                }
            }
            None => e.failed = true,
        }
        before != e.size || e.failed
    });
    trim();
    crate::app::picture_ready(&place, sized);
}

/// Lets go of the pictures used longest ago. Only those on disk can be read
/// again; one from the web would have to be asked for again.
fn trim() {
    ALL.with_borrow_mut(|all| {
        let mut total: usize = all.values().map(|e| e.bytes).sum();
        while total > KEEP {
            let Some(e) = all.iter_mut().filter(|(p, e)| e.bytes > 0 && matches!(p, Place::File(_))).map(|(_, e)| e).min_by_key(|e| e.used) else { return };
            total -= e.bytes;
            e.bytes = 0;
            e.image = None;
            e.asked = false;
        }
    });
}

/// Forgets pictures whose file has changed. Says whether any had.
pub fn look_again() -> bool {
    ALL.with_borrow_mut(|all| {
        let n = all.len();
        all.retain(|p, e| match p {
            Place::File(f) => std::fs::metadata(f).ok().and_then(|m| m.modified().ok()) == e.stamp,
            _ => true,
        });
        all.len() != n
    })
}

/// Fetches a picture from the web. Only called for files that may. However
/// large it is, it goes to a file first and only its pixels at screen size are
/// kept, so it never sits whole in memory.
pub fn fetch(place: &Place) {
    let Place::Web(address) = place else { return };
    size(place);
    let first = ALL.with_borrow_mut(|all| all.get_mut(place).is_some_and(|e| !std::mem::replace(&mut e.asked, true)));
    if !first {
        return;
    }
    let url = NSURL::URLWithString(&NSString::from_str(address));
    let Some(url) = url else { return arrived(place.clone(), None) };
    // No cookies, no cache, nothing kept between pictures.
    let c = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    c.setHTTPShouldSetCookies(false);
    c.setTimeoutIntervalForRequest(20.0);
    let session = NSURLSession::sessionWithConfiguration(&c);
    let back = place.clone();
    let done = RcBlock::new(move |f: *mut NSURL, r: *mut NSURLResponse, _e: *mut NSError| {
        // SAFETY: each is null or live for the length of the call.
        let (f, r) = unsafe { (f.as_ref(), r.as_ref()) };
        let ok = r.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).is_none_or(|r| (200..300).contains(&r.statusCode()));
        // The file is taken away when this returns, so it is read now.
        let f = f.filter(|_| ok).and_then(|f| f.path()).map(|p| PathBuf::from(p.to_string()));
        let back = back.clone();
        let head = f.as_ref().and_then(|f| {
            use std::io::Read;
            let mut h = Vec::new();
            std::fs::File::open(f).ok()?.take(600).read_to_end(&mut h).ok()?;
            Some(h)
        });
        match (f, head) {
            (Some(f), Some(h)) if svg_head(&h) => {
                let bytes = std::fs::read(f).ok();
                dispatch2::DispatchQueue::main().exec_async(move || {
                    ALL.with_borrow_mut(|all| {
                        if let Some(e) = all.get_mut(&back) {
                            take_shapes(e, bytes.map(|b| NSData::with_bytes(&b)));
                        }
                    });
                    crate::app::picture_ready(&back, true);
                });
            }
            (f, _) => {
                let got = f.and_then(|f| from_file(&f)).map(|(p, s)| (p, Some(s)));
                dispatch2::DispatchQueue::main().exec_async(move || arrived(back, got));
            }
        }
    });
    // SAFETY: the block takes the three values the call documents.
    unsafe { session.downloadTaskWithURL_completionHandler(&url, &done) }.resume();
    session.finishTasksAndInvalidate();
}

/// A picture in a file, read at screen size, and its whole size.
fn from_file(f: &Path) -> Option<(Pixels, NSSize)> {
    // SAFETY: a live address and no options.
    let s = CFURL::from_file_path(f).and_then(|u| unsafe { CGImageSource::with_url(&u, None) })?;
    Some((pixels(&s)?, pixel_size(&s)?))
}

/// The site a picture is on.
pub fn site(address: &str) -> &str {
    let a = address.split_once("//").map_or(address, |a| a.1);
    a.split(['/', '?', '#']).next().unwrap_or(a)
}

/// A picture on the pasteboard, as a PNG file's contents.
pub fn png(tiff: &NSData) -> Option<Vec<u8>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    let r = NSBitmapImageRep::imageRepWithData(tiff)?;
    // SAFETY: no properties are passed.
    unsafe { r.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.map(|d| d.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_at_a_plain_http_address_is_not_fetched() {
        let d = Path::new("/tmp");
        assert!(matches!(place("https://a.b/c.png", d, None), Some(Place::Web(_))));
        for s in ["http://a.b/c.png", "HTTP://a.b/c.png", " http://a.b/c.png"] {
            assert!(insecure(s) && place(s, d, None).is_none(), "{s}");
        }
        assert!(!insecure("https://a.b/c.png") && !insecure("http.png") && !insecure("httpx:/a"));
    }

    #[test]
    fn a_photo_is_pixels_and_a_drawing_is_not() {
        assert!(raster(&Place::File("a/photo.PNG".into())));
        assert!(raster(&Place::Data("data:image/png;base64,AA".into())));
        assert!(!raster(&Place::File("a/drawing.svg".into())));
        assert!(!raster(&Place::File("a/paper.pdf".into())));
        assert!(!raster(&Place::Data("data:image/svg+xml;utf8,<svg/>".into())));
        assert!(!raster(&Place::Web("https://example.com/a.png".into())));
    }

    #[test]
    fn a_picture_from_the_web_is_known_by_its_start() {
        assert!(svg_head(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\">"));
        assert!(!svg_head(b"\x89PNG\r\n\x1a\n"));
        // Only the start is looked at, however long the file.
        let mut long = vec![b' '; 600];
        long.extend_from_slice(b"<svg>");
        assert!(!svg_head(&long));
    }
}
