//! After a note is renamed: the wiki links that lead to it by its old name,
//! listed, and corrected only when the person says so. Nothing else in those
//! files is touched, and what a file held goes to its kept versions first.

use catchword::find::is_markdown;
use catchword::wiki::{Fix, mended};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::*;
use objc2_foundation::*;
#[cfg(feature = "dev")]
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[cfg(feature = "dev")]
thread_local! {
    /// The ask that a test script still has to answer.
    static WAITING: RefCell<Option<(Retained<NSAlert>, Vec<Fix>)>> = const { RefCell::new(None) };
}

/// The text of a file as it is read for links, if it is text and not huge.
fn read_text(p: &Path) -> Option<String> {
    if std::fs::metadata(p).ok()?.len() > 8 << 20 {
        return None;
    }
    catchword::encoding::detect(&std::fs::read(p).ok()?).map(|x| x.1)
}

/// The links that renaming `old` to `new` would correct. Asks nothing and changes nothing.
pub fn plan(old: &Path, new: &Path) -> Vec<Fix> {
    if !is_markdown(old) || !is_markdown(new) {
        return Vec::new();
    }
    let Some(scope) = old.parent().and_then(|d| crate::app::wiki_scope(d, true)) else { return Vec::new() };
    catchword::wiki::fixes(old, new, &scope, crate::settings::extras(), &read_text)
}

/// The list of changes, a file at a time.
fn listing(fixes: &[Fix], root: &Path) -> String {
    let mut out = String::new();
    let mut last: Option<&Path> = None;
    for f in fixes {
        if last != Some(&f.file) {
            last = Some(&f.file);
            let n = fixes.iter().filter(|g| g.file == f.file).count();
            let shown = f.file.strip_prefix(root).unwrap_or(&f.file);
            out.push_str(&format!("{}{}  ({n})\n", if out.is_empty() { "" } else { "\n" }, shown.display()));
        }
        out.push_str(&format!("  line {}:  {}  →  {}\n", f.line, f.before.replace('\n', " "), f.after.replace('\n', " ")));
    }
    out
}

fn make_ask(old: &Path, new: &Path, fixes: &[Fix]) -> Retained<NSAlert> {
    let mtm = objc2::MainThreadMarker::new().expect("window code runs on the main thread");
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let files = fixes.iter().map(|f| &f.file).collect::<std::collections::BTreeSet<_>>().len();
    let links = fixes.len();
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let root = new.parent().and_then(|d| crate::app::wiki_scope(d, false)).map_or_else(|| new.parent().unwrap_or(Path::new("/")).to_owned(), |s| s.root.clone());
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(&format!("Correct the links to “{}”?", name(old))));
    a.setInformativeText(&NSString::from_str(&format!(
        "It is now “{}”. {} in {} lead to it by its old name. Correcting changes only the name inside each pair of brackets, as listed here, and keeps each file’s earlier text in its versions. Other files are not changed unless you choose this.",
        name(new),
        plural(links, "link", "links"),
        plural(files, "file", "files")
    )));
    a.addButtonWithTitle(ns_string!("Correct Links"));
    a.addButtonWithTitle(ns_string!("Leave Links"));
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(480.0, 170.0)));
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(470.0, 170.0)));
    text.setEditable(false);
    text.setVerticallyResizable(true);
    text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    text.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.0, 0.0)));
    text.setString(&NSString::from_str(&listing(fixes, &root)));
    scroll.setDocumentView(Some(&text));
    a.setAccessoryView(Some(&scroll));
    a
}

/// After `old` became `new`: offer to correct the links that led to it. Says
/// nothing when none did. Until the person agrees, nothing else is changed.
pub fn ask(old: &Path, new: &Path, fixes: Vec<Fix>) {
    crate::app::forget_notes();
    if fixes.is_empty() {
        return;
    }
    #[cfg(feature = "dev")]
    if std::env::var_os("CATCHWORD_SCRIPT").is_some() {
        println!("ASK Correct the links to {:?}? {} links", old.file_name().unwrap_or_default(), fixes.len());
        let root = new.parent().map(Path::to_owned).unwrap_or_default();
        println!("{}", listing(&fixes, &crate::app::wiki_scope(&root, false).map_or(root.clone(), |s| s.root.clone())));
        let alert = make_ask(old, new, &fixes);
        alert.layout();
        alert.window().display();
        alert.window().makeKeyAndOrderFront(None);
        WAITING.replace(Some((alert, fixes)));
        return;
    }
    if make_ask(old, new, &fixes).runModal() == NSAlertFirstButtonReturn {
        apply(&fixes);
    }
}

/// Answers the ask a test script left open.
#[cfg(feature = "dev")]
pub fn answer(yes: bool) {
    let Some((alert, fixes)) = WAITING.with_borrow_mut(Option::take) else {
        println!("no ask");
        return;
    };
    alert.window().close();
    if yes {
        apply(&fixes);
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

/// Puts each correction in its file, in the file's own encoding, and says what was done.
fn apply(fixes: &[Fix]) {
    let mut files: Vec<&PathBuf> = fixes.iter().map(|f| &f.file).collect();
    files.dedup();
    let (mut made, mut failed) = (0, Vec::new());
    for file in files {
        let mine: Vec<&Fix> = fixes.iter().filter(|f| &f.file == file).collect();
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Ok(bytes) = std::fs::read(file) else {
            failed.push(format!("{name} can’t be read"));
            continue;
        };
        let Some((form, text)) = catchword::encoding::detect(&bytes) else {
            failed.push(format!("{name} is not text"));
            continue;
        };
        let (fixed, n) = mended(&text, &mine);
        if n == 0 {
            failed.push(format!("{name} changed since, so its links were left"));
            continue;
        }
        match form.encode(&fixed) {
            Err(c) => failed.push(format!("{name} can’t hold “{c}”")),
            Ok(out) => match catchword::doc::write_over(file, &out, &crate::app::kept_folder()) {
                Ok(()) => made += n,
                Err(e) => failed.push(format!("{name} can’t be written: {}", crate::window::explain(&e))),
            },
        }
    }
    let said = format!("Corrected {made} {}.", if made == 1 { "link" } else { "links" });
    if cfg!(feature = "dev") {
        println!("{said} {failed:?}");
    }
    if failed.is_empty() {
        if let Some(p) = crate::app::front() {
            p.note(&said);
        }
    } else {
        crate::app::alert(&said, &format!("{}.", failed.join("; ")));
    }
}
