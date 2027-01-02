//! Quick Look: Space on a Markdown file in Finder shows the page as Catchword
//! shows it, and the file's icon shows its first lines.
//!
//! The app's own program runs inside two extensions in the app, one for each
//! (see scripts/build.sh), and knows by the bundle it was started from. It
//! draws with the same view as a window, in Reading Mode. The extensions are
//! sandboxed with no network, and pictures from the web are never asked for.

use crate::editor::{TextDelegate, TextView};
use crate::pictures;
use catchword::glance;
use catchword::text::Text;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGContext, CGImage};
use objc2_foundation::*;
use objc2_quick_look_thumbnailing::{QLFileThumbnailRequest, QLThumbnailProvider, QLThumbnailReply};
use objc2_quick_look_ui::QLPreviewingController;
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int};
use std::path::{Path, PathBuf};

/// Laid out whole before the preview shows, so a very long file is cut.
const MOST: usize = crate::long::WHOLE;
/// The first lines are all an icon shows.
const FIRST: usize = 16 << 10;
/// An icon is a page of this size, in points, before it is made smaller.
const PAGE: (f64, f64) = (340.0, 440.0);
const PAGE_MARGIN: f64 = 26.0;

unsafe extern "C" {
    /// Foundation's start for an app extension: it runs the principal class
    /// that the bundle's Info.plist names.
    fn NSExtensionMain(argc: c_int, argv: *const *const c_char) -> c_int;
}

/// Whether this program was started as one of the Quick Look extensions.
pub fn inside() -> bool {
    NSBundle::mainBundle().bundlePath().to_string().ends_with(".appex")
}

pub fn run() -> ! {
    // The classes must exist before the extension looks them up by name.
    let _ = (Preview::class(), Thumbnail::class());
    pictures::always_wait();
    let args: Vec<CString> = std::env::args_os().filter_map(|a| CString::new(a.into_encoded_bytes()).ok()).collect();
    let mut argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    argv.push(std::ptr::null());
    // SAFETY: the strings and the array live until the process ends.
    let code = unsafe { NSExtensionMain(args.len() as c_int, argv.as_ptr()) };
    std::process::exit(code)
}

/// The text of a file as Quick Look shows it.
fn read(path: &Path, most: usize) -> std::io::Result<Text> {
    let bytes = std::fs::read(path)?;
    let (mut t, cut) = glance::text(&bytes, most);
    if cut {
        t.push_str(glance::CUT);
    }
    Ok(Text::from(t))
}

/// A view of the file that no window holds: Reading Mode, pictures read at
/// once, and nothing from the web.
fn view(mtm: MainThreadMarker, path: &Path, text: &Text, size: f64, paper: bool) -> (Retained<TextView>, Retained<TextDelegate>) {
    let none: std::rc::Weak<crate::window::Page> = std::rc::Weak::new();
    let (v, d) = TextView::new(mtm, size, none);
    let c = v.core();
    c.paper.set(paper);
    c.folder.replace(path.parent().map(Path::to_owned).unwrap_or_default());
    c.web.set(false);
    v.set_reading(true);
    v.setEditable(false);
    v.setSelectable(true);
    v.load(text);
    (v, d)
}

fn path_of(url: &NSURL) -> Option<PathBuf> {
    url.path().map(|p| PathBuf::from(p.to_string()))
}

fn failed(why: &str) -> Retained<NSError> {
    // SAFETY: the key is a constant exported by Foundation.
    let info = NSDictionary::<NSString, AnyObject>::from_slices(&[unsafe { NSLocalizedDescriptionKey }], &[&*NSString::from_str(why) as &AnyObject]);
    // SAFETY: a domain and a dictionary of strings.
    unsafe { NSError::errorWithDomain_code_userInfo(NSCocoaErrorDomain, NSFileReadUnknownError, Some(&info)) }
}

pub struct Shown {
    view: RefCell<Option<(Retained<TextView>, Retained<TextDelegate>)>>,
}

define_class!(
    // SAFETY: NSViewController may be subclassed; no Drop is implemented.
    #[unsafe(super(NSViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWQuickLookPreview"]
    #[ivars = Shown]
    pub struct Preview;

    impl Preview {
        #[unsafe(method_id(init))]
        fn init(this: objc2::rc::Allocated<Self>) -> Option<Retained<Self>> {
            let this = this.set_ivars(Shown { view: RefCell::new(None) });
            // SAFETY: NSViewController's designated initialiser; with no nib, loadView is ours.
            unsafe { msg_send![super(this), initWithNibName: None::<&NSString>, bundle: None::<&NSBundle>] }
        }

        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init_nib(this: objc2::rc::Allocated<Self>, _n: Option<&NSString>, _b: Option<&NSBundle>) -> Option<Retained<Self>> {
            let this = this.set_ivars(Shown { view: RefCell::new(None) });
            // SAFETY: as above.
            unsafe { msg_send![super(this), initWithNibName: None::<&NSString>, bundle: None::<&NSBundle>] }
        }

        #[unsafe(method(loadView))]
        fn load_view(&self) {
            let mtm = self.mtm();
            let c = crate::theme::colors();
            let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(760.0, 900.0)));
            scroll.setHasVerticalScroller(true);
            scroll.setHasHorizontalScroller(false);
            scroll.setAutohidesScrollers(true);
            scroll.setBorderType(NSBorderType::NoBorder);
            scroll.setBackgroundColor(&c.paper);
            scroll.setDrawsBackground(true);
            self.setView(&scroll);
            self.setPreferredContentSize(NSSize::new(760.0, 900.0));
        }
    }

    unsafe impl NSObjectProtocol for Preview {}

    unsafe impl QLPreviewingController for Preview {
        #[unsafe(method(preparePreviewOfFileAtURL:completionHandler:))]
        fn prepare(&self, url: &NSURL, handler: &block2::DynBlock<dyn Fn(*mut NSError)>) {
            let done = self.show(url);
            match done {
                Ok(()) => handler.call((std::ptr::null_mut(),)),
                Err(e) => handler.call((Retained::as_ptr(&failed(&e.to_string())).cast_mut(),)),
            }
        }
    }
);

impl Preview {
    fn show(&self, url: &NSURL) -> std::io::Result<()> {
        let path = path_of(url).ok_or_else(|| std::io::Error::other("not a file"))?;
        let text = read(&path, MOST)?;
        let scroll: Retained<NSScrollView> = self.view().downcast().map_err(|_| std::io::Error::other("no view"))?;
        let size = crate::theme::DEFAULT_SIZE;
        let (v, d) = view(self.mtm(), &path, &text, size, false);
        let w = scroll.contentSize();
        v.setFrame(NSRect::new(NSPoint::ZERO, w));
        scroll.setDocumentView(Some(&v));
        v.fit();
        self.ivars().view.replace(Some((v, d)));
        Ok(())
    }
}

define_class!(
    // SAFETY: QLThumbnailProvider may be subclassed; no Drop is implemented.
    #[unsafe(super(QLThumbnailProvider))]
    #[name = "CWQuickLookThumbnail"]
    pub struct Thumbnail;

    unsafe impl NSObjectProtocol for Thumbnail {}

    impl Thumbnail {
        #[unsafe(method(provideThumbnailForFileRequest:completionHandler:))]
        fn provide(&self, request: &QLFileThumbnailRequest, handler: &block2::DynBlock<dyn Fn(*mut QLThumbnailReply, *mut NSError)>) {
            // SAFETY: plain getters of the request.
            let (url, most, scale) = unsafe { (request.fileURL(), request.maximumSize(), request.scale()) };
            let handler = Handler(handler.copy());
            let path = path_of(&url);
            // The view is AppKit's, so it is drawn on the main thread.
            dispatch2::DispatchQueue::main().exec_async(move || {
                let handler = handler.take();
                let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
                let drawn = path.as_deref().ok_or_else(|| std::io::Error::other("not a file")).and_then(|p| first_page(mtm, p, scale.max(1.0) * 2.0));
                match drawn {
                    Ok(image) => {
                        let fit = (most.width / PAGE.0).min(most.height / PAGE.1);
                        let size = CGSize::new((PAGE.0 * fit).floor(), (PAGE.1 * fit).floor());
                        let draw = block2::RcBlock::new(move |c: std::ptr::NonNull<CGContext>| -> objc2::runtime::Bool {
                            // SAFETY: Quick Look passes a live context for the length of the call.
                            let c = unsafe { c.as_ref() };
                            CGContext::draw_image(Some(c), CGRect::new(CGPoint::ZERO, size), Some(&image));
                            objc2::runtime::Bool::YES
                        });
                        // SAFETY: a size and a block that draws into the context it is given.
                        let reply = unsafe { QLThumbnailReply::replyWithContextSize_drawingBlock(size, &draw) };
                        handler.call((Retained::as_ptr(&reply).cast_mut(), std::ptr::null_mut()));
                    }
                    Err(e) => handler.call((std::ptr::null_mut(), Retained::as_ptr(&failed(&e.to_string())).cast_mut())),
                }
            });
        }
    }
);

/// Quick Look's completion handler, which may be called on any thread.
struct Handler(block2::RcBlock<dyn Fn(*mut QLThumbnailReply, *mut NSError)>);
// SAFETY: Quick Look documents that the handler may be called from any thread.
unsafe impl Send for Handler {}

impl Handler {
    fn take(self) -> block2::RcBlock<dyn Fn(*mut QLThumbnailReply, *mut NSError)> {
        self.0
    }
}

/// The top of the file on a light page, as pixels `sharp` times the points.
fn first_page(mtm: MainThreadMarker, path: &Path, sharp: f64) -> std::io::Result<Retained<CGImage>> {
    let text = read(path, FIRST)?;
    let (v, _d) = view(mtm, path, &text, 11.0, true);
    // An icon is a page of paper, light whatever the Mac's appearance.
    // SAFETY: the name is a constant exported by AppKit.
    let light = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua });
    v.setAppearance(light.as_deref());
    v.setDrawsBackground(false);
    v.setTextContainerInset(NSSize::ZERO);
    let inner = PAGE.0 - 2.0 * PAGE_MARGIN;
    v.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(inner, 100.0)));
    v.fit();
    let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(PAGE.0, PAGE.1)));
    holder.setAppearance(light.as_deref());
    // The holder counts from its foot: the text hangs from the top margin.
    let high = v.frame().size.height;
    v.setFrameOrigin(NSPoint::new(PAGE_MARGIN, PAGE.1 - PAGE_MARGIN - high));
    holder.addSubview(&v);
    let rect = holder.bounds();
    // SAFETY: no planes are passed, so the bitmap makes its own.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            (rect.size.width * sharp).ceil() as isize,
            (rect.size.height * sharp).ceil() as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .ok_or_else(|| std::io::Error::other("there is not enough memory"))?;
    rep.setSize(rect.size);
    let g = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep).ok_or_else(|| std::io::Error::other("the picture can’t be drawn"))?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&g));
    let paper = crate::theme::colors().paper.clone();
    let fill = block2::RcBlock::new(move || {
        paper.setFill();
        NSRectFill(rect);
    });
    holder.effectiveAppearance().performAsCurrentDrawingAppearance(&fill);
    NSGraphicsContext::restoreGraphicsState_class();
    holder.cacheDisplayInRect_toBitmapImageRep(rect, &rep);
    rep.CGImage().ok_or_else(|| std::io::Error::other("the picture can’t be made"))
}
