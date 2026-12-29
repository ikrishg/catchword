//! Out of the app: PDF, HTML, a picture, and other formats through Pandoc.

use crate::app;
use crate::draw;
use crate::pictures::{self, Place};
use crate::theme::{colors, look};
use crate::window::{Page, explain};
use catchword::markdown::DIAGRAMS;
use catchword::{doc, html, pandoc};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFDictionary, CFMutableData, CFString, CFURL};
use objc2_core_graphics::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

fn kind_of(p: &Path) -> &'static str {
    match &*p.extension().unwrap_or_default().to_string_lossy().to_lowercase() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
}

fn data_address(kind: &str, bytes: &[u8]) -> String {
    let b = NSData::with_bytes(bytes).base64EncodedStringWithOptions(NSDataBase64EncodingOptions::empty());
    format!("data:{kind};base64,{b}")
}

/// Stands for a carried picture until the page is written.
fn stand_in(i: usize) -> String {
    format!("data:x-catchword-picture,{i}")
}

/// Puts the pictures into a page. One that is shown more than once is carried
/// once: each of its places gets an empty picture of the same size, and the
/// style sheet puts the real one behind it.
fn carry(mut page: String, carried: &[(PathBuf, String, NSSize)]) -> String {
    let mut rules = String::new();
    for (i, (_, data, size)) in carried.iter().enumerate() {
        let used = format!("src=\"{}\"", stand_in(i));
        if size.width <= 0.0 || page.matches(&used).count() < 2 {
            page = page.replace(&used, &format!("src=\"{data}\""));
            continue;
        }
        let empty = format!("data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='{}'%20height='{}'/%3E", size.width, size.height);
        page = page.replace(&used, &format!("src=\"{empty}\" data-picture=\"{i}\""));
        rules.push_str(&format!("img[data-picture=\"{i}\"] {{ background: url(\"{data}\") center / 100% 100% no-repeat; }}\n"));
    }
    if rules.is_empty() {
        return page;
    }
    // A browser leaves backgrounds off paper unless it is told not to.
    page.replacen("</style>", &format!("{rules}img[data-picture] {{ -webkit-print-color-adjust: exact; print-color-adjust: exact; }}\n</style>"), 1)
}

/// Somewhere for a file on its way to its real place.
fn aside(end: &str) -> PathBuf {
    std::env::temp_dir().join(format!("catchword-{}-{}.{end}", std::process::id(), app::next_id()))
}

fn key(s: &'static CFString) -> &'static NSString {
    // SAFETY: the two string types are the same object.
    unsafe { &*std::ptr::from_ref(s).cast::<NSString>() }
}

impl Page {
    fn heading_title(&self) -> String {
        let name = self.path().file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.view.head(0).map_or(name, |h| h.text)
    }

    /// Pages as they would be printed, with links and bookmarks.
    pub fn pdf(&self, to: &Path) -> io::Result<()> {
        self.view.finish_composing();
        let info = Self::print_info();
        let (v, _d) = self.paper(&info, 11.0, false);
        let raw = aside("pdf");
        let url = NSURL::fileURLWithPath(&NSString::from_str(&raw.to_string_lossy()));
        // SAFETY: the keys and values are what NSPrintInfo documents.
        unsafe {
            info.setJobDisposition(NSPrintSaveJob);
            info.dictionary().setObject_forKey(&url, ProtocolObject::from_ref(NSPrintJobSavingURL));
        }
        let op = NSPrintOperation::printOperationWithView_printInfo(&v, &info);
        op.setShowsPrintPanel(false);
        op.setShowsProgressPanel(false);
        v.core().sheets.borrow_mut().clear();
        let made = op.runOperation();
        let sheets = v.core().sheets.take();
        let marked = made.then(|| self.mark(&v, &url, &sheets, &info)).flatten();
        let bytes = marked.map_or_else(|| std::fs::read(&raw), Ok);
        let _ = std::fs::remove_file(&raw);
        doc::write_new(to, &bytes?, true)
    }

    /// Writes a PDF that was just made once more, with bookmarks and links.
    fn mark(&self, v: &crate::editor::TextView, raw: &NSURL, sheets: &[(NSRect, NSPoint)], info: &NSPrintInfo) -> Option<Vec<u8>> {
        // SAFETY: Foundation's and Core Foundation's types are the same objects.
        let (url, data) = unsafe { (&*std::ptr::from_ref(raw).cast::<CFURL>(), NSMutableData::new()) };
        let from = CGPDFDocument::with_url(Some(url))?;
        if CGPDFDocument::number_of_pages(Some(&from)) != sheets.len() {
            return None;
        }
        // SAFETY: as above.
        let sink = CGDataConsumer::with_cf_data(Some(unsafe { &*Retained::as_ptr(&data).cast::<CFMutableData>() }))?;
        let title = NSString::from_str(&self.heading_title());
        let size = info.paperSize();
        let media = NSRect::new(NSPoint::ZERO, size);
        // SAFETY: the keys take strings, and the rectangle lives through the call.
        let c = unsafe {
            let facts = NSDictionary::<NSString, NSString>::from_slices(&[key(kCGPDFContextTitle), key(kCGPDFContextCreator)], &[&*title, ns_string!("Catchword")]);
            CGPDFContextCreate(Some(&sink), &media, Some(&*Retained::as_ptr(&facts).cast::<CFDictionary>()))?
        };
        let (high, left) = (size.height - info.topMargin(), info.leftMargin());
        // AppKit can start a page for the space under the last line (#55).
        let spans: Vec<_> = sheets.iter().map(|s| (s.0.origin.y, s.0.size.height)).collect();
        let sheets = &sheets[..catchword::pdf::pages_with_ink(&spans, &v.ink())];
        // Which page a height is on, and where on it, counted from the foot.
        let on = |y: f64| {
            let i = sheets.iter().position(|s| y < s.0.origin.y + s.0.size.height - 0.5).unwrap_or(sheets.len().saturating_sub(1));
            (i, high - (y - sheets.get(i).map_or(0.0, |s| s.0.origin.y)))
        };
        let p = v.parsed();
        let places: Vec<(usize, f64)> = p.headings.iter().map(|h| on(v.heading_y(h.line))).collect();
        let slugs: HashMap<String, usize> = html::slugs(&p.headings).into_iter().enumerate().map(|(i, s)| (s, i)).collect();
        let links: Vec<_> = v.link_places().into_iter().map(|(r, l)| (on(r.origin.y + 1.0), r, l)).collect();
        for i in 0..sheets.len() {
            // SAFETY: no page has facts of its own.
            unsafe { CGPDFContextBeginPage(Some(&c), None) };
            CGContext::draw_pdf_page(Some(&c), CGPDFDocument::page(Some(&from), i + 1).as_deref());
            for (h, (_, y)) in places.iter().enumerate().filter(|(_, p)| p.0 == i) {
                CGPDFContextAddDestinationAtPoint(Some(&c), &CFString::from_str(&format!("h{h}")), NSPoint::new(left, (y + 8.0).min(size.height)));
            }
            for ((_, y), r, link) in links.iter().filter(|l| l.0.0 == i) {
                let b = NSRect::new(NSPoint::new(left + r.origin.x, y + 1.0 - r.size.height), r.size);
                if let Some(name) = link.strip_prefix('#') {
                    let h = match name.strip_prefix('\0') {
                        Some(n) => n.parse().ok(),
                        None => slugs.get(&pictures::percent_decode(name).to_lowercase()).copied(),
                    };
                    if let Some(h) = h {
                        CGPDFContextSetDestinationForRect(Some(&c), &CFString::from_str(&format!("h{h}")), b);
                    }
                } else if ["http://", "https://", "mailto:"].iter().any(|s| link.to_ascii_lowercase().starts_with(s))
                    && let Some(u) = NSURL::URLWithString(&NSString::from_str(link))
                {
                    // SAFETY: as above.
                    CGPDFContextSetURLForRect(Some(&c), unsafe { &*Retained::as_ptr(&u).cast::<CFURL>() }, b);
                }
            }
            CGPDFContextEndPage(Some(&c));
        }
        CGPDFContextClose(Some(&c));
        drop(c);
        let bytes = data.to_vec();
        let marks: Vec<_> =
            p.headings.iter().zip(&places).map(|(h, (page, y))| catchword::pdf::Mark { level: h.level, text: h.text.clone(), page: *page, x: left, y: (y + 8.0).min(size.height) }).collect();
        Some(catchword::pdf::with_bookmarks(&bytes, &marks).unwrap_or(bytes))
    }

    pub fn html(&self, to: &Path, styled: bool) -> io::Result<()> {
        self.view.finish_composing();
        let text = self.view.whole().whole();
        let own = self.path();
        let dir = own.parent().unwrap_or(Path::new("/")).to_owned();
        let there = to.parent().unwrap_or(Path::new("/")).to_owned();
        let root = catchword::markdown::front_matter(&text, "typora-root-url");
        let carried: RefCell<Vec<(PathBuf, String, NSSize)>> = RefCell::default();
        let picture = |s: &str| match pictures::place(s, &dir, root.as_deref()) {
            // A styled page carries its pictures; a plain one says where they are.
            // Only a picture: any other file named here must not travel with the page.
            Some(Place::File(f)) if styled && pictures::is_picture(&f) => {
                let mut all = carried.borrow_mut();
                let i = match all.iter().position(|c| c.0 == f) {
                    Some(i) => i,
                    None => {
                        let bytes = std::fs::read(&f).ok().filter(|b| b.len() < 60 << 20)?;
                        let size = pictures::size(&Place::File(f.clone())).1;
                        all.push((f.clone(), data_address(kind_of(&f), &bytes), size));
                        all.len() - 1
                    }
                };
                Some(stand_in(i))
            }
            Some(Place::File(f)) if there != dir || root.is_some() => Some(pictures::percent_encode(&pictures::relative(&there, &f))),
            _ => None,
        };
        let math = |t: &str, display: bool| draw::formula(&t.into(), display).ok().map(|f| f.svg(t, display));
        let look = look();
        let diagram = |lang: &str, t: &str| {
            let lang = &*lang.to_ascii_lowercase();
            if !DIAGRAMS.contains(&lang) {
                return None;
            }
            let (light, w, h) = catchword::diagram::svg(lang, t, &look, false).ok()?;
            let dark = catchword::diagram::svg(lang, t, &look, true).ok().filter(|_| styled);
            let data = |s: &str| format!("data:image/svg+xml;base64,{}", NSData::with_bytes(s.as_bytes()).base64EncodedStringWithOptions(NSDataBase64EncodingOptions(0)));
            let dark = dark.map_or(String::new(), |d| format!("<source media=\"(prefers-color-scheme: dark)\" srcset=\"{}\">", data(&d.0)));
            Some(format!("<picture>{dark}<img src=\"{}\" width=\"{w:.0}\" height=\"{h:.0}\" alt=\"{}\"></picture>", data(&light), html::escape(t.trim()).replace('\n', "&#10;")))
        };
        let hooks = html::Hooks { picture: &picture, math: &math, diagram: &diagram };
        let body = html::body(&text, crate::settings::extras(), &hooks);
        let page = html::page(&self.heading_title(), &body, styled.then_some(&*look));
        doc::write_new(to, carry(page, &carried.borrow()).as_bytes(), true)
    }

    /// The whole text as one picture, as it looks in the window.
    pub fn picture(&self, to: &Path) -> io::Result<()> {
        self.view.finish_composing();
        let info = Self::print_info();
        // SAFETY: the two names are constants exported by AppKit.
        let (aqua, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
        let night = self.window.effectiveAppearance().bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[aqua, dark])).is_some_and(|n| *n == *dark);
        let (v, _d) = self.paper(&info, self.view.core().size.get(), night);
        let pad = 48.0;
        let width = 680.0;
        v.setAppearance(Some(&self.window.effectiveAppearance()));
        v.setFrameSize(NSSize::new(width, 100.0));
        v.fit();
        let high = v.frame().size.height;
        let holder = NSView::initWithFrame(NSView::alloc(v.mtm()), NSRect::new(NSPoint::ZERO, NSSize::new(width + 2.0 * pad, high + 2.0 * pad)));
        holder.setAppearance(Some(&self.window.effectiveAppearance()));
        v.setFrameOrigin(NSPoint::new(pad, pad));
        holder.addSubview(&v);
        let size = holder.bounds().size;
        // Twice as sharp, unless that makes more than a picture can hold.
        let most = 32_000.0;
        if size.height > most {
            return Err(io::Error::other("the text is too long for one picture; a PDF will hold it"));
        }
        let scale = (most / size.height).min(2.0);
        // SAFETY: no planes are passed, so the bitmap makes its own.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                (size.width * scale) as isize,
                (size.height * scale) as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )
        }
        .ok_or_else(|| io::Error::other("there is not enough memory"))?;
        rep.setSize(size);
        let c = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep).ok_or_else(|| io::Error::other("the picture can’t be drawn"))?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&c));
        let paper = colors().paper.clone();
        let fill = block2::RcBlock::new(|| {
            paper.setFill();
            NSRectFill(holder.bounds());
        });
        holder.effectiveAppearance().performAsCurrentDrawingAppearance(&fill);
        NSGraphicsContext::restoreGraphicsState_class();
        holder.cacheDisplayInRect_toBitmapImageRep(holder.bounds(), &rep);
        // SAFETY: no properties are passed.
        let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        doc::write_new(to, &d.ok_or_else(|| io::Error::other("the picture can’t be made"))?.to_vec(), true)
    }

    /// Asks where, then exports. `what` is an ending, or `html-plain`.
    pub fn export(&self, what: &str) {
        let end = if what == "html-plain" { "html" } else { what };
        let panel = NSSavePanel::savePanel(self.view.mtm());
        let own = self.path();
        let stem = if self.is_draft() { self.first_words() } else { own.file_name().unwrap_or_default().to_string_lossy().into_owned() };
        let stem = Path::new(&stem).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        panel.setNameFieldStringValue(&NSString::from_str(&format!("{stem}.{end}")));
        panel.setCanCreateDirectories(true);
        panel.setExtensionHidden(false);
        if !self.is_draft()
            && let Some(d) = own.parent()
        {
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&d.to_string_lossy()))));
        }
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(to) = panel.URL().and_then(|u| u.path()) else { return };
        let to = PathBuf::from(to.to_string());
        // The text itself must not be replaced by its own export.
        if std::fs::canonicalize(&to).is_ok_and(|t| app::pages().iter().any(|p| p.path() == t)) {
            return app::alert("That file is open here.", "Choose another name.");
        }
        self.export_to(what, &to);
    }

    pub fn export_to(&self, what: &str, to: &Path) {
        let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let done = match what {
            "pdf" => self.pdf(to),
            "html" => self.html(to, true),
            "html-plain" => self.html(to, false),
            "png" => self.picture(to),
            _ => return self.through_pandoc(what, to),
        };
        match done {
            Ok(()) => self.note(&format!("Exported “{name}”.")),
            Err(e) => app::alert("It can’t be exported.", &format!("{}.", explain(&e))),
        }
    }

    fn through_pandoc(&self, what: &str, to: &Path) {
        let (Some(bin), Some(f)) = (pandoc::find(), pandoc::OUT.iter().find(|o| o.1 == what)) else {
            return app::alert("Pandoc isn’t on this Mac.", "Catchword uses it for this format. It is free, from pandoc.org.");
        };
        self.view.finish_composing();
        let (text, title, web) = (self.view.whole().whole(), self.heading_title(), self.view.core().web.get());
        let dir = self.path().parent().unwrap_or(Path::new("/")).to_owned();
        let (to, me) = (to.to_owned(), app::Tag::of(self));
        self.note(&format!("Making the {} file…", f.0));
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let done = pandoc::export(&bin, &text, &title, &dir, f.2, web).and_then(|b| doc::write_new(&to, &b, true));
            let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
            dispatch2::DispatchQueue::main().exec_async(move || match (done, me.page()) {
                (Ok(()), Some(p)) => p.note(&format!("Exported “{name}”.")),
                (Ok(()), None) => {}
                (Err(e), p) => {
                    if let Some(p) = p {
                        p.note("");
                    }
                    app::alert("It can’t be exported.", &format!("{}.", explain(&e)));
                }
            });
        });
    }
}

/// Makes a Markdown file out of another kind of file.
pub fn import(file: &Path, to: &Path) {
    let Some(bin) = pandoc::find() else {
        return app::alert("Pandoc isn’t on this Mac.", "Catchword uses it to read other formats. It is free, from pandoc.org.");
    };
    let (file, to) = (file.to_owned(), to.to_owned());
    dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
        let made = pandoc::import(&bin, &file, &to, &app::kept_folder());
        dispatch2::DispatchQueue::main().exec_async(move || match made {
            Ok(()) => app::open(&to),
            Err(e) => app::alert("It can’t be imported.", &format!("{}.", explain(&e))),
        });
    });
}
