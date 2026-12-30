//! Open a Markdown file from a web address: ask, then fetch, then read.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;
#[cfg(feature = "dev")]
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[cfg(feature = "dev")]
thread_local! {
    /// The ask that a test script still has to answer.
    static WAITING: RefCell<Option<(Retained<NSAlert>, String)>> = const { RefCell::new(None) };
}

#[cfg(feature = "dev")]
fn scripting() -> bool {
    std::env::var_os("CATCHWORD_SCRIPT").is_some()
}

/// File > Open from Address…
pub fn begin() {
    let Some(pasted) = ask_address() else { return };
    open_pasted(&pasted);
}

/// After an address is known: rewrite it, ask, and fetch only if agreed.
pub fn open_pasted(pasted: &str) {
    match catchword::remote::address(pasted) {
        Ok(url) => ask_then_fetch(url),
        Err(why) => crate::app::alert("That address can’t be opened.", &why),
    }
}

/// Answers the ask a test script left open.
#[cfg(feature = "dev")]
pub fn answer(yes: bool) {
    let Some((alert, url)) = WAITING.with_borrow_mut(Option::take) else {
        println!("no ask");
        return;
    };
    alert.window().close();
    if yes {
        fetch_and_open(url);
    }
}

/// A picture of the ask, for the test script.
#[cfg(feature = "dev")]
pub fn shot(path: &str) {
    WAITING.with_borrow(|w| {
        let Some((alert, _)) = w else {
            println!("no ask");
            return;
        };
        alert.layout();
        let win = alert.window();
        win.display();
        let Some(c) = win.contentView() else { return };
        // SAFETY: the frame view is only read.
        let f = unsafe { c.superview() }.unwrap_or(c);
        let r = f.bounds();
        let Some(rep) = f.bitmapImageRepForCachingDisplayInRect(r) else { return };
        f.cacheDisplayInRect_toBitmapImageRep(r, &rep);
        // SAFETY: no properties are passed.
        if let Some(d) = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) } {
            d.writeToFile_atomically(&NSString::from_str(path), true);
        }
    });
}

fn ask_address() -> Option<String> {
    let mtm = objc2::MainThreadMarker::new().expect("window code runs on the main thread");
    let a = NSAlert::new(mtm);
    a.setMessageText(ns_string!("Open from Address"));
    a.setInformativeText(ns_string!("Paste the address of a Markdown file. Catchword will ask before it fetches."));
    a.addButtonWithTitle(ns_string!("Continue"));
    a.addButtonWithTitle(ns_string!("Cancel"));
    let f = NSTextField::textFieldWithString(ns_string!(""), mtm);
    f.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(360.0, 24.0)));
    f.setPlaceholderString(Some(ns_string!("https://")));
    a.setAccessoryView(Some(&f));
    a.window().setInitialFirstResponder(Some(&f));
    if a.runModal() != NSAlertFirstButtonReturn {
        return None;
    }
    let s = f.stringValue().to_string();
    (!s.trim().is_empty()).then_some(s)
}

fn ask_then_fetch(url: String) {
    #[cfg(feature = "dev")]
    if scripting() {
        let site = catchword::remote::from_where(&url);
        println!("ASK Fetch this file from {site}? {url}");
        let alert = make_ask(&url);
        alert.layout();
        alert.window().display();
        alert.window().makeKeyAndOrderFront(None);
        WAITING.replace(Some((alert, url)));
        return;
    }
    if make_ask(&url).runModal() == NSAlertSecondButtonReturn {
        fetch_and_open(url);
    }
}

fn make_ask(url: &str) -> Retained<NSAlert> {
    let mtm = objc2::MainThreadMarker::new().expect("window code runs on the main thread");
    let site = catchword::remote::from_where(url);
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(&format!("Fetch this file from {site}?")));
    a.setInformativeText(&NSString::from_str(&format!("Catchword will download {url} so you can read it. The file on the web is not changed.")));
    a.addButtonWithTitle(ns_string!("Cancel"));
    a.addButtonWithTitle(ns_string!("Fetch"));
    a
}

fn fetch_and_open(url: String) {
    let Some(nsurl) = NSURL::URLWithString(&NSString::from_str(&url)) else {
        crate::app::alert("That address can’t be opened.", "That is not a web address.");
        return;
    };
    let c = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    c.setHTTPShouldSetCookies(false);
    c.setTimeoutIntervalForRequest(20.0);
    let session = NSURLSession::sessionWithConfiguration(&c);
    let back = url.clone();
    let done = RcBlock::new(move |f: *mut NSURL, r: *mut NSURLResponse, e: *mut NSError| {
        // SAFETY: each is null or live for the length of the call.
        let (f, r, e) = unsafe { (f.as_ref(), r.as_ref(), e.as_ref()) };
        let ok = r.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).is_none_or(|r| (200..300).contains(&r.statusCode()));
        let bytes = f.filter(|_| ok).and_then(|f| f.path()).and_then(|p| std::fs::read(p.to_string()).ok());
        let why = e.map(|e| e.localizedDescription().to_string());
        let back = back.clone();
        dispatch2::DispatchQueue::main().exec_async(move || match bytes {
            Some(b) => open_bytes(&back, &b),
            None => crate::app::alert("The file can’t be fetched.", &why.unwrap_or_else(|| "The site did not give the file.".into())),
        });
    });
    // SAFETY: the block takes the three values the call documents.
    unsafe { session.downloadTaskWithURL_completionHandler(&nsurl, &done) }.resume();
    session.finishTasksAndInvalidate();
}

fn open_bytes(url: &str, bytes: &[u8]) {
    let name = catchword::remote::file_name(url);
    match place_for(&name).and_then(|p| catchword::doc::write_new(&p, bytes, false).map(|()| p)) {
        Ok(p) => {
            crate::app::open(&p);
            if let Some(page) = crate::app::pages().into_iter().find(|page| page.path() == std::fs::canonicalize(&p).unwrap_or(p.clone())) {
                page.set_reading(true);
            }
        }
        Err(e) => crate::app::alert("The file can’t be opened.", &format!("{}.", crate::window::explain(&e))),
    }
}

fn place_for(name: &str) -> std::io::Result<PathBuf> {
    let dir = crate::app::drafts();
    std::fs::create_dir_all(&dir)?;
    let n = Path::new(name);
    let (stem, ext) = (n.file_stem().unwrap_or_default().to_string_lossy(), n.extension().unwrap_or_default().to_string_lossy());
    for i in 1..1000 {
        let p = dir.join(if i == 1 { name.to_owned() } else { format!("{stem} {i}.{ext}") });
        if !p.exists() {
            return Ok(p);
        }
    }
    Err(std::io::Error::other("too many files of that name"))
}
