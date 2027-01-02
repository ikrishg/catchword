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
use std::rc::Rc;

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
/// once: the style sheet holds the picture, and a script puts it back on each
/// image so Save Image gets the picture rather than an empty stand-in.
fn carry(mut page: String, carried: &[(PathBuf, String, NSSize)]) -> String {
    let mut rules = String::new();
    for (i, (_, data, _)) in carried.iter().enumerate() {
        let used = format!("src=\"{}\"", stand_in(i));
        if page.matches(&used).count() < 2 {
            page = page.replace(&used, &format!("src=\"{data}\""));
            continue;
        }
        page = page.replace(&used, &format!("data-picture=\"{i}\""));
        rules.push_str(&format!("img[data-picture=\"{i}\"] {{ content: url(\"{data}\"); }}\n"));
    }
    if rules.is_empty() {
        return page;
    }
    page = page.replacen("</style>", &format!("{rules}</style>"), 1);
    page = page.replacen("script-src 'none'", &format!("script-src 'sha256-{PICTURE_SCRIPT_HASH}'"), 1);
    page.replacen("</body>", &format!("<script>{PICTURE_SCRIPT}</script>\n</body>"), 1)
}

/// Copies a shared picture from the style sheet onto each image, so it can be saved.
const PICTURE_SCRIPT: &str = r#"for(const img of document.querySelectorAll("img[data-picture]")){const m=getComputedStyle(img).content.match(/url\(["']?(.*?)["']?\)/);if(m)img.src=m[1]}"#;
/// SHA-256 of `PICTURE_SCRIPT`, so the page can allow only that script.
const PICTURE_SCRIPT_HASH: &str = "RXOY+YvfCVcukB1KgpqFbuWHMVOyYWY8S7h13dMLWsE=";

/// How sharp an exported picture is, in pixels to a point.
const SHARP: f64 = 2.0;
/// The most pixels one exported picture is high; a longer text is cut into more.
const TALLEST: f64 = 32_000.0;

/// Where to cut a page `high` points high into pieces no higher than `most`,
/// as each piece's top and height. A cut goes between two blocks of the text
/// (`ink`, each block's top and foot) when one is in reach, half way across
/// the space between them, and through the text only when no block ends in
/// reach.
fn cuts(high: f64, most: f64, ink: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut blocks = ink.to_vec();
    blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut foot: Option<f64> = None;
    for (a, z) in blocks {
        if let Some(f) = foot.filter(|f| a >= *f) {
            gaps.push((f + a) / 2.0);
        }
        foot = Some(foot.map_or(z, |f| f.max(z)));
    }
    let mut pieces = Vec::new();
    let mut top = 0.0;
    while high - top > most {
        let end = top + most;
        let last = gaps.partition_point(|g| *g <= end);
        let cut = gaps[..last].last().copied().filter(|g| *g > top + 1.0).unwrap_or(end);
        pieces.push((top, cut - top));
        top = cut;
    }
    pieces.push((top, high - top));
    pieces
}

/// The file for piece `i` of `n`: the name chosen when there is one piece, and
/// numbered from 1 when there are more, with as many digits each so they sort.
fn numbered(to: &Path, i: usize, n: usize) -> PathBuf {
    if n <= 1 {
        return to.to_owned();
    }
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let digits = n.to_string().len();
    let end = to.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    to.with_file_name(format!("{stem}-{:0digits$}{end}", i + 1))
}

/// The first of several numbered files that is already there. One file is
/// never taken: the Save panel has asked about it.
fn first_taken(names: &[PathBuf]) -> Option<&PathBuf> {
    if names.len() < 2 {
        return None;
    }
    names.iter().find(|n| std::fs::symlink_metadata(n).is_ok())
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
    pub fn heading_title(&self) -> String {
        let name = self.path().file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.view.head(0).map_or(name, |h| h.text)
    }

    /// Pages as they would be printed, with links and bookmarks.
    pub fn pdf(&self, to: &Path) -> io::Result<()> {
        self.view.finish_composing();
        let bytes = self.printed(&self.view.whole(), true)?;
        doc::write_new(to, &bytes, true)
    }

    /// The pages of `body` as a PDF, for a picture of the first.
    pub fn pdf_data(&self, body: &catchword::text::Text) -> Option<Retained<NSData>> {
        self.printed(body, false).ok().map(|b| NSData::with_bytes(&b))
    }

    fn printed(&self, body: &catchword::text::Text, marked: bool) -> io::Result<Vec<u8>> {
        let info = Self::print_info();
        let (v, _d) = self.paper_of(&info, 11.0, false, body);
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
        let marked = (made && marked).then(|| self.mark(&v, &url, &sheets, &info)).flatten();
        let bytes = marked.map_or_else(|| std::fs::read(&raw), Ok);
        let _ = std::fs::remove_file(&raw);
        bytes
    }

    /// One slide to a page, in the look of the paper.
    pub fn pdf_slides(&self, to: &Path) -> io::Result<()> {
        self.view.finish_composing();
        let info = Self::print_info();
        let paper = info.paperSize();
        if paper.height > paper.width {
            info.setPaperSize(NSSize::new(paper.height, paper.width));
        }
        let size = info.paperSize();
        let width = (size.width - info.leftMargin() - info.rightMargin()).max(100.0);
        let height = (size.height - info.topMargin() - info.bottomMargin()).max(100.0);
        let slides = crate::present::fitted(self, catchword::slides::deck(&self.view.whole().whole()), width, height, 18.0, true);
        let n = slides.len().max(1);
        let mtm = self.view.mtm();
        let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(width, height * n as f64)));
        holder.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }).as_deref());
        let mut kept = Vec::new();
        for (i, slide) in slides.iter().enumerate() {
            let (v, d) = crate::present::paper_slide(self, &slide.body, width, false);
            let y = (n - 1 - i) as f64 * height;
            v.setFrameOrigin(NSPoint::new(0.0, y + (height - v.frame().size.height).max(0.0) / 2.0));
            holder.addSubview(&v);
            kept.push((v, d));
        }
        let raw = aside("pdf");
        let url = NSURL::fileURLWithPath(&NSString::from_str(&raw.to_string_lossy()));
        // SAFETY: the keys and values are what NSPrintInfo documents.
        unsafe {
            info.setJobDisposition(NSPrintSaveJob);
            info.dictionary().setObject_forKey(&url, ProtocolObject::from_ref(NSPrintJobSavingURL));
        }
        let op = NSPrintOperation::printOperationWithView_printInfo(&holder, &info);
        op.setShowsPrintPanel(false);
        op.setShowsProgressPanel(false);
        let made = op.runOperation();
        let bytes = std::fs::read(&raw);
        let _ = std::fs::remove_file(&raw);
        drop(kept);
        if !made {
            return Err(io::Error::other("the slides could not be written"));
        }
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
        let links: Vec<_> = v.link_places().into_iter().chain(v.formula_links()).map(|(r, l)| (on(r.origin.y + 1.0), r, l)).collect();
        // Each formula that a reference can lead to, on its page.
        let eqs: Vec<(String, (usize, f64))> = v.formula_heights().into_iter().map(|(n, y)| (n, on(y))).collect();
        for i in 0..sheets.len() {
            // SAFETY: no page has facts of its own.
            unsafe { CGPDFContextBeginPage(Some(&c), None) };
            CGContext::draw_pdf_page(Some(&c), CGPDFDocument::page(Some(&from), i + 1).as_deref());
            for (h, (_, y)) in places.iter().enumerate().filter(|(_, p)| p.0 == i) {
                CGPDFContextAddDestinationAtPoint(Some(&c), &CFString::from_str(&format!("h{h}")), NSPoint::new(left, (y + 8.0).min(size.height)));
            }
            for (name, (_, y)) in eqs.iter().filter(|f| f.1.0 == i) {
                CGPDFContextAddDestinationAtPoint(Some(&c), &CFString::from_str(name), NSPoint::new(left, (y + 8.0).min(size.height)));
            }
            for ((_, y), r, link) in links.iter().filter(|l| l.0.0 == i) {
                let b = NSRect::new(NSPoint::new(left + r.origin.x, y + 1.0 - r.size.height), r.size);
                if let Some(name) = link.strip_prefix('#').filter(|n| eqs.iter().any(|f| f.0 == *n)) {
                    // A reference to a formula.
                    CGPDFContextSetDestinationForRect(Some(&c), &CFString::from_str(name), b);
                } else if let Some(name) = link.strip_prefix('#') {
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
                        let bytes = std::fs::read(&f).ok()?;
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

    /// The whole text as it looks in the window: one picture, or several in
    /// order when it is too long for one. Says how many.
    pub fn picture(&self, to: &Path) -> io::Result<usize> {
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
        let ink: Vec<_> = v.ink().into_iter().map(|(a, z)| (a + pad, z + pad)).collect();
        let pieces = cuts(size.height, TALLEST / SHARP, &ink);
        // The Save panel only asked about the name chosen, so numbered pieces
        // must not replace files of their own names: nothing is written.
        let names: Vec<_> = (0..pieces.len()).map(|i| numbered(to, i, pieces.len())).collect();
        if let Some(t) = first_taken(&names) {
            let name = t.file_name().unwrap_or_default().to_string_lossy();
            return Err(io::Error::other(format!("the text is cut into {} pictures, and “{name}” is already there; nothing was written. Choose another name, or move the old pictures", names.len())));
        }
        for (i, (top, h)) in pieces.iter().enumerate() {
            // The holder counts from its foot; the pieces from the top.
            let rect = NSRect::new(NSPoint::new(0.0, size.height - top - h), NSSize::new(size.width, *h));
            let png = Self::png(&holder, rect)?;
            doc::write_new(&numbered(to, i, pieces.len()), &png, true)?;
        }
        Ok(pieces.len())
    }

    /// Part of a view as a PNG file's contents, twice as sharp as the screen.
    fn png(holder: &NSView, rect: NSRect) -> io::Result<Vec<u8>> {
        // SAFETY: no planes are passed, so the bitmap makes its own.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                (rect.size.width * SHARP).ceil() as isize,
                (rect.size.height * SHARP).ceil() as isize,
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
        rep.setSize(rect.size);
        let c = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep).ok_or_else(|| io::Error::other("the picture can’t be drawn"))?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&c));
        let paper = colors().paper.clone();
        let fill = block2::RcBlock::new(|| {
            paper.setFill();
            NSRectFill(NSRect::new(NSPoint::ZERO, rect.size));
        });
        holder.effectiveAppearance().performAsCurrentDrawingAppearance(&fill);
        NSGraphicsContext::restoreGraphicsState_class();
        holder.cacheDisplayInRect_toBitmapImageRep(rect, &rep);
        // SAFETY: no properties are passed.
        let d = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        Ok(d.ok_or_else(|| io::Error::other("the picture can’t be made"))?.to_vec())
    }

    /// Asks where, then saves the diagram whose menu was opened, as SVG or as PNG.
    pub fn save_diagram(&self, png: bool) {
        let Some((lang, src)) = self.diagram.borrow().clone() else { return };
        let end = if png { "png" } else { "svg" };
        let panel = NSSavePanel::savePanel(self.view.mtm());
        let own = self.path();
        let stem = if self.is_draft() { "Diagram".to_owned() } else { format!("{} diagram", own.file_stem().unwrap_or_default().to_string_lossy()) };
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
        if let Err(e) = self.diagram_to(&lang, &src, Path::new(&to.to_string()), png) {
            app::alert("The diagram can’t be saved.", &format!("{e}."));
        }
    }

    /// A diagram as an SVG file or a PNG one, in the colours of the light look, the file replaced if it is there.
    pub fn diagram_to(&self, lang: &Rc<str>, src: &Rc<str>, to: &Path, png: bool) -> io::Result<()> {
        if !png {
            let (svg, ..) = catchword::diagram::svg(lang, src, &crate::theme::look(), false).map_err(io::Error::other)?;
            return doc::write_new(to, svg.as_bytes(), true);
        }
        let d = draw::diagram(lang, src, false).map_err(io::Error::other)?;
        doc::write_new(to, &Self::diagram_png(&d)?, true)
    }

    /// A diagram as a PNG, twice as sharp as its own points, on the paper of the light look.
    pub(crate) fn diagram_png(d: &draw::Diagram) -> io::Result<Vec<u8>> {
        let size = d.size;
        // SAFETY: no planes are passed, so the bitmap makes its own.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                (size.width * SHARP).ceil() as isize,
                (size.height * SHARP).ceil() as isize,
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
        let hex = look().paper[0].0;
        let part = |shift: u32| f64::from((hex >> shift) & 0xFF) / 255.0;
        NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.0).setFill();
        let all = NSRect::new(NSPoint::ZERO, size);
        NSRectFill(all);
        // SAFETY: no hints are passed.
        unsafe { d.image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(all, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0, true, None) };
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: no properties are passed.
        let out = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        Ok(out.ok_or_else(|| io::Error::other("the picture can’t be made"))?.to_vec())
    }

    /// Asks where, then exports. `what` is an ending, or `html-plain`.
    pub fn export(&self, what: &str) {
        let end = match what {
            "html-plain" => "html",
            "pdf-slides" => "pdf",
            "marks-md" => "md",
            other => other,
        };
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
        let mut said = format!("Exported “{name}”.");
        let done = match what {
            "pdf" => self.pdf(to),
            "pdf-slides" => self.pdf_slides(to),
            "html" => self.html(to, true),
            "html-plain" => self.html(to, false),
            "png" => self.picture(to).map(|n| {
                if n > 1 {
                    let name = |i| numbered(to, i, n).file_name().unwrap_or_default().to_string_lossy().into_owned();
                    said = format!("Exported {n} pictures, “{}” to “{}”.", name(0), name(n - 1));
                }
            }),
            "marks-md" => self.export_marks(to),
            _ => return self.through_pandoc(what, to),
        };
        match done {
            Ok(()) => self.note(&said),
            Err(e) => app::alert("It can’t be exported.", &format!("{}.", explain(&e))),
        }
    }

    fn export_marks(&self, to: &Path) -> io::Result<()> {
        self.settle_marks();
        let title = self.path().file_name().unwrap_or_default().to_string_lossy().into_owned();
        let text = self.view.whole().whole();
        let marks: Vec<_> = self
            .marks
            .borrow()
            .marks
            .iter()
            .map(|m| {
                let mut m = m.clone();
                m.quote = catchword::marks::shown(&text, &m);
                m
            })
            .collect();
        let md = catchword::marks::export_md(&title, &marks);
        doc::write_new(to, md.as_bytes(), true)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_page_is_one_piece() {
        assert_eq!(cuts(500.0, 16_000.0, &[(48.0, 452.0)]), vec![(0.0, 500.0)]);
        assert_eq!(cuts(16_000.0, 16_000.0, &[]), vec![(0.0, 16_000.0)]);
    }

    #[test]
    fn a_long_page_is_cut_between_blocks() {
        // Blocks 40 high with 10 between them, from 0 to 1000.
        let ink: Vec<_> = (0..20).map(|i| (i as f64 * 50.0, i as f64 * 50.0 + 40.0)).collect();
        let p = cuts(1000.0, 300.0, &ink);
        assert_eq!(p, vec![(0.0, 295.0), (295.0, 300.0), (595.0, 300.0), (895.0, 105.0)]);
        // Every piece in reach, in order, and the whole page.
        assert!(p.iter().all(|(_, h)| *h <= 300.0 && *h > 0.0));
        assert!(p.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
        assert_eq!(p.last().map(|l| l.0 + l.1), Some(1000.0));
        // No cut goes through a block.
        assert!(p.iter().skip(1).all(|(t, _)| ink.iter().all(|(a, z)| t <= a || t >= z)));
    }

    #[test]
    fn a_block_taller_than_a_piece_is_cut_through() {
        assert_eq!(cuts(700.0, 300.0, &[(0.0, 700.0)]), vec![(0.0, 300.0), (300.0, 300.0), (600.0, 100.0)]);
        // Blocks that overlap leave no space between them.
        assert_eq!(cuts(500.0, 300.0, &[(0.0, 260.0), (250.0, 500.0)]), vec![(0.0, 300.0), (300.0, 200.0)]);
    }

    #[test]
    fn numbered_pieces_do_not_replace_files_already_there() {
        let dir = std::env::temp_dir().join(format!("catchword-taken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("notes.png");
        let names: Vec<_> = (0..3).map(|i| numbered(&to, i, 3)).collect();
        assert_eq!(first_taken(&names), None);
        std::fs::write(&names[1], b"old").unwrap();
        assert_eq!(first_taken(&names), Some(&names[1]));
        // One picture has the name the Save panel asked about.
        std::fs::write(&to, b"old").unwrap();
        assert_eq!(first_taken(&[to.clone()]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pieces_are_numbered_so_they_sort() {
        let to = Path::new("/a/notes.png");
        assert_eq!(numbered(to, 0, 1), PathBuf::from("/a/notes.png"));
        assert_eq!(numbered(to, 0, 3), PathBuf::from("/a/notes-1.png"));
        assert_eq!(numbered(to, 2, 3), PathBuf::from("/a/notes-3.png"));
        assert_eq!(numbered(to, 0, 12), PathBuf::from("/a/notes-01.png"));
        assert_eq!(numbered(to, 11, 12), PathBuf::from("/a/notes-12.png"));
        assert_eq!(numbered(Path::new("/a/notes"), 1, 2), PathBuf::from("/a/notes-2"));
    }

    #[test]
    fn a_picture_used_twice_is_carried_once() {
        let red = "data:image/png;base64,UkVE";
        let blue = "data:image/png;base64,QkxVRQ==";
        let page = format!(
            "<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'; object-src 'none'; frame-src 'none'\"><style></style></head><body>\
             <img src=\"{0}\" alt=\"red\" /><img src=\"{1}\" alt=\"blue\" />\
             <img src=\"{0}\" alt=\"red\" /><img src=\"{1}\" alt=\"blue\" />\
             </body></html>",
            stand_in(0),
            stand_in(1)
        );
        let carried = [(PathBuf::from("red.png"), red.into(), NSSize::new(8.0, 6.0)), (PathBuf::from("blue.png"), blue.into(), NSSize::new(8.0, 6.0))];
        let out = carry(page, &carried);
        assert_eq!(out.matches(red).count(), 1, "{out}");
        assert_eq!(out.matches(blue).count(), 1, "{out}");
        assert_eq!(out.matches("<img").count(), 4, "{out}");
        assert_eq!(out.matches("data-picture=\"0\" alt=").count(), 2, "{out}");
        assert_eq!(out.matches("data-picture=\"1\" alt=").count(), 2, "{out}");
        assert!(!out.contains("x-catchword-picture"), "{out}");
        // Save Image uses the image source, so a repeated picture must not be an empty SVG.
        assert!(!out.contains("image/svg+xml"), "{out}");
        assert!(out.contains(&format!("script-src 'sha256-{PICTURE_SCRIPT_HASH}'")), "{out}");
        assert!(out.contains(PICTURE_SCRIPT), "{out}");
    }

    #[test]
    fn an_unsized_picture_used_twice_is_carried_once() {
        let red = "data:image/png;base64,UkVE";
        let page = format!(
            "<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'; object-src 'none'; frame-src 'none'\"><style></style></head><body>\
             <img src=\"{0}\" alt=\"red\" /><img src=\"{0}\" alt=\"red\" />\
             </body></html>",
            stand_in(0)
        );
        let out = carry(page, &[(PathBuf::from("red.png"), red.into(), NSSize::ZERO)]);
        assert_eq!(out.matches(red).count(), 1, "{out}");
        assert_eq!(out.matches("<img").count(), 2, "{out}");
        assert_eq!(out.matches("data-picture=\"0\" alt=").count(), 2, "{out}");
        assert!(!out.contains("x-catchword-picture"), "{out}");
    }

    #[test]
    fn a_picture_used_once_keeps_its_bytes_in_the_tag() {
        let red = "data:image/png;base64,UkVE";
        let page = format!(
            "<html><head><meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'; object-src 'none'; frame-src 'none'\"><style></style></head><body><img src=\"{}\" alt=\"red\" /></body></html>",
            stand_in(0)
        );
        let out = carry(page, &[(PathBuf::from("red.png"), red.into(), NSSize::new(8.0, 6.0))]);
        assert!(out.contains(&format!("src=\"{red}\"")), "{out}");
        assert!(!out.contains("data-picture"), "{out}");
        assert_eq!(out.matches(red).count(), 1, "{out}");
        assert!(out.contains("script-src 'none'"), "{out}");
        assert!(!out.contains(PICTURE_SCRIPT), "{out}");
    }
}
