//! The application: windows, menus and settings.

use crate::editor::tick_selector;
use crate::commands;
use crate::settings::{on, store as settings};
use crate::theme::{DEFAULT_SIZE, SIZES};
use crate::window::{Page, explain};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

thread_local! {
    static PAGES: RefCell<Vec<Rc<Page>>> = const { RefCell::new(Vec::new()) };
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    /// Files closed since the start, latest last.
    static CLOSED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("window code runs on the main thread")
}

pub fn pages() -> Vec<Rc<Page>> {
    PAGES.with_borrow(Clone::clone)
}

fn front() -> Option<Rc<Page>> {
    let key = NSApplication::sharedApplication(mtm()).mainWindow();
    pages().into_iter().find(|p| Some(&p.window) == key.as_ref()).or_else(|| pages().pop())
}

pub fn next_id() -> usize {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Names a page from another thread without holding on to it.
#[derive(Clone, Copy)]
pub struct Tag(usize);

impl Tag {
    pub fn of(p: &Page) -> Tag {
        Tag(p.id)
    }

    /// Only on the main thread. `None` once the window has closed.
    pub fn page(self) -> Option<Rc<Page>> {
        pages().into_iter().find(|p| p.id == self.0)
    }
}

fn text_size() -> f64 {
    let s = settings().doubleForKey(ns_string!("TextSize"));
    if SIZES.contains(&s) { s } else { DEFAULT_SIZE }
}

/// Everything Catchword keeps for itself. A test build has a place of its own.
fn support() -> PathBuf {
    if cfg!(feature = "dev") {
        return std::env::temp_dir().join("catchword-dev");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Application Support/Catchword")
}

pub fn kept_folder() -> PathBuf {
    support().join("Kept Versions")
}

/// Files that have no name yet live here, so they are saved and come back like
/// any other.
pub fn drafts() -> PathBuf {
    support().join("Drafts")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// As the Mac and the settings say.
    Usual,
    Window,
    Tab,
}

pub fn open(path: &Path) {
    open_at(path, Place::Usual);
}

pub fn open_at(path: &Path, place: Place) {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(p) = pages().into_iter().find(|p| p.path() == real) {
        p.window.makeKeyAndOrderFront(None);
        return;
    }
    let mtm = mtm();
    match Page::new(mtm, path, &kept_folder(), text_size()) {
        Ok(p) => {
            let next_to = front();
            let w = &p.window;
            w.center();
            if let Some(o) = &next_to {
                let f = o.window.frame();
                w.setFrame_display(NSRect::new(NSPoint::new(f.origin.x + 24.0, f.origin.y - 24.0), f.size), false);
            } else {
                w.setFrameUsingName(ns_string!("Page"));
                w.setFrameAutosaveName(ns_string!("Page"));
            }
            PAGES.with_borrow_mut(|v| v.push(p.clone()));
            p.arrange();
            match place {
                Place::Tab => w.setTabbingMode(NSWindowTabbingMode::Preferred),
                Place::Window => w.setTabbingMode(NSWindowTabbingMode::Disallowed),
                Place::Usual if on("OpenInTabs") => w.setTabbingMode(NSWindowTabbingMode::Preferred),
                Place::Usual => {}
            }
            if place == Place::Tab
                && let Some(o) = &next_to
            {
                o.window.addTabbedWindow_ordered(w, NSWindowOrderingMode::Above);
            }
            if cfg!(feature = "dev") {
                // Test windows stay out of the way.
                w.orderBack(None);
            } else {
                w.makeKeyAndOrderFront(None);
            }
            // It decided only where this window starts.
            w.setTabbingMode(NSWindowTabbingMode::Automatic);
            // Once more when the text has been laid out at its final width.
            let q = Rc::downgrade(&p);
            crate::window::later(0.0, move || {
                for p in pages() {
                    p.arrange();
                }
                if let Some(p) = q.upgrade() {
                    p.arrange();
                }
            });
            if !p.is_draft() {
                note_recent(path);
            }
            remember();
        }
        Err(e) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            alert(&format!("“{name}” can’t be opened."), &format!("{}.", explain(&e)));
        }
    }
}

pub fn alert(title: &str, text: &str) {
    let a = NSAlert::new(mtm());
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    a.runModal();
}

pub fn note_recent(path: &Path) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSDocumentController::sharedDocumentController(mtm()).noteNewRecentDocumentURL(&url);
}

/// An empty file without a name.
pub fn new_file(place: Place) {
    let dir = drafts();
    let made = std::fs::create_dir_all(&dir).and_then(|()| {
        for n in 1..10_000 {
            let p = dir.join(if n == 1 { "Untitled.md".into() } else { format!("Untitled {n}.md") });
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                Ok(_) => return Ok(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("too many untitled files"))
    });
    match made {
        Ok(p) => open_at(&p, place),
        Err(e) => alert("A new file can’t be made.", &format!("{}.", explain(&e))),
    }
}

/// A picture was read, or could not be.
pub fn picture_ready(place: &crate::pictures::Place, sized: bool) {
    for p in pages() {
        p.view.picture_ready(place, sized);
    }
}

/// Files whose pictures may come from the web.
pub fn web_allowed(path: &Path) -> bool {
    let s = NSString::from_str(&path.to_string_lossy());
    settings().stringArrayForKey(ns_string!("WebPictures")).is_some_and(|a| a.containsObject(&s))
}

pub fn allow_web(path: &Path, yes: bool) {
    let s = path.to_string_lossy();
    let mut all: Vec<_> = settings().stringArrayForKey(ns_string!("WebPictures")).map(|a| a.to_vec()).unwrap_or_default();
    all.retain(|p| p.to_string() != s);
    if yes {
        all.push(NSString::from_str(&s));
    }
    // SAFETY: an array of strings is a property list.
    unsafe { settings().setObject_forKey(Some(&NSArray::from_retained_slice(&all)), ns_string!("WebPictures")) };
}

pub fn settings_changed() {
    for p in pages() {
        p.view.reread();
        p.arrange();
    }
}

pub fn closed(p: &Rc<Page>) {
    PAGES.with_borrow_mut(|v| v.retain(|o| !Rc::ptr_eq(o, p)));
    if !p.is_draft() {
        CLOSED.with_borrow_mut(|v| v.push(p.path()));
    }
    if !QUITTING.get() {
        remember();
    }
}

/// The open files come back at the next start, in the same tabs.
pub fn remember() {
    let mut groups: Vec<Vec<PathBuf>> = Vec::new();
    let all = pages();
    let mut seen: Vec<usize> = Vec::new();
    for p in &all {
        if seen.contains(&p.id) {
            continue;
        }
        let tabs: Vec<Rc<Page>> = match p.window.tabbedWindows() {
            Some(t) => t.iter().filter_map(|w| all.iter().find(|q| q.window == w).cloned()).collect(),
            None => vec![p.clone()],
        };
        seen.extend(tabs.iter().map(|p| p.id));
        groups.push(tabs.iter().map(|p| p.path()).collect());
    }
    let files: Vec<_> = groups.iter().flatten().map(|p| NSString::from_str(&p.to_string_lossy())).collect();
    let sizes: Vec<_> = groups.iter().map(|g| NSNumber::new_usize(g.len())).collect();
    // SAFETY: arrays of strings and numbers are property lists.
    unsafe {
        settings().setObject_forKey(Some(&NSArray::from_retained_slice(&files)), ns_string!("Open"));
        settings().setObject_forKey(Some(&NSArray::from_retained_slice(&sizes)), ns_string!("Tabs"));
    }
}

fn restore() {
    let files: Vec<PathBuf> = settings()
        .stringArrayForKey(ns_string!("Open"))
        .map(|a| a.iter().map(|s| PathBuf::from(s.to_string())).collect())
        .unwrap_or_default();
    let mut sizes: Vec<usize> = settings()
        .arrayForKey(ns_string!("Tabs"))
        .map(|a| a.iter().filter_map(|n| n.downcast::<NSNumber>().ok().map(|n| n.as_usize())).collect())
        .unwrap_or_default();
    if sizes.iter().sum::<usize>() != files.len() {
        sizes = vec![1; files.len()];
    }
    let mut files = files.into_iter();
    for n in sizes {
        let mut place = Place::Window;
        for p in files.by_ref().take(n).filter(|p| p.is_file()).collect::<Vec<_>>() {
            open_at(&p, place);
            place = Place::Tab;
        }
    }
}

fn choose() {
    let p = NSOpenPanel::openPanel(mtm());
    p.setAllowsMultipleSelection(true);
    p.setCanChooseDirectories(false);
    if p.runModal() == NSModalResponseOK {
        for u in p.URLs() {
            if let Some(s) = u.path() {
                open(Path::new(&s.to_string()));
            }
        }
    }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWApp"]
    pub struct App;

    unsafe impl NSObjectProtocol for App {}

    unsafe impl NSApplicationDelegate for App {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _n: &NSNotification) {
            appearance(settings().integerForKey(ns_string!("Appearance")));
            #[cfg(feature = "dev")]
            if crate::dev::start() {
                return;
            }
            if pages().is_empty() {
                restore();
            }
            if pages().is_empty() {
                choose();
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _a: &NSApplication, urls: &NSArray<NSURL>) {
            for u in urls.iter().filter(|u| u.isFileURL()) {
                if let Some(s) = u.path() {
                    open(Path::new(&s.to_string()));
                }
            }
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _a: &NSApplication, visible: bool) -> bool {
            if !visible && pages().is_empty() {
                choose();
            }
            true
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn quit(&self, _a: &NSApplication) -> NSApplicationTerminateReply {
            QUITTING.set(true);
            remember();
            for p in pages() {
                if !p.may_close(true) {
                    QUITTING.set(false);
                    return NSApplicationTerminateReply::TerminateCancel;
                }
            }
            NSApplicationTerminateReply::TerminateNow
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure(&self, _a: &NSApplication) -> bool {
            true
        }
    }

    unsafe impl NSMenuDelegate for App {
        #[unsafe(method(menuNeedsUpdate:))]
        fn fill_recent(&self, m: &NSMenu) {
            m.removeAllItems();
            let c = NSDocumentController::sharedDocumentController(self.mtm());
            for u in c.recentDocumentURLs() {
                let Some(n) = u.lastPathComponent() else { continue };
                let i = item(&n.to_string(), sel!(openRecent:), "", self.mtm());
                // SAFETY: the URL is what `openRecent:` expects to find; `self` lives as long as the app.
                unsafe {
                    i.setRepresentedObject(Some(&u));
                    i.setTarget(Some(self));
                }
                i.setToolTip(u.path().as_deref());
                m.addItem(&i);
            }
            if m.numberOfItems() > 0 {
                m.addItem(&NSMenuItem::separatorItem(self.mtm()));
            }
            m.addItem(&item("Clear Menu", sel!(clearRecentDocuments:), "", self.mtm()));
        }
    }

    impl App {
        #[unsafe(method(openFile:))]
        fn open_file(&self, _s: Option<&AnyObject>) {
            choose();
        }

        #[unsafe(method(newFile:))]
        fn new_file(&self, _s: Option<&AnyObject>) {
            new_file(Place::Usual);
        }

        #[unsafe(method(newWindow:))]
        fn new_window(&self, _s: Option<&AnyObject>) {
            new_file(Place::Window);
        }

        /// Also what the plus in the tab bar asks for.
        #[unsafe(method(newWindowForTab:))]
        fn new_tab(&self, _s: Option<&AnyObject>) {
            new_file(Place::Tab);
        }

        #[unsafe(method(reopenClosed:))]
        fn reopen_closed(&self, _s: Option<&AnyObject>) {
            while let Some(p) = CLOSED.with_borrow_mut(Vec::pop) {
                if p.is_file() {
                    open(&p);
                    return;
                }
            }
            NSBeep();
        }

        #[unsafe(method(closeAllTabs:))]
        fn close_tabs(&self, _s: Option<&AnyObject>) {
            let Some(p) = front() else { return };
            let all = p.window.tabbedWindows().map_or(vec![p.window.clone()], |t| t.to_vec());
            for w in all {
                w.performClose(None);
            }
        }

        #[unsafe(method(saveAs:))]
        fn save_as(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.save_as();
            }
        }

        #[unsafe(method(duplicateFile:))]
        fn duplicate(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.duplicate();
            }
        }

        #[unsafe(method(renameFile:))]
        fn rename(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.rename();
            }
        }

        #[unsafe(method(moveFile:))]
        fn move_file(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.move_file();
            }
        }

        #[unsafe(method(addPicture:))]
        fn add_picture(&self, _s: Option<&AnyObject>) {
            let Some(p) = front() else { return };
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setAllowsMultipleSelection(true);
            if panel.runModal() == NSModalResponseOK {
                let files: Vec<PathBuf> = panel.URLs().iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect();
                if files.iter().all(|f| crate::pictures::is_picture(f)) {
                    p.add_pictures(&files, p.view.selected().location);
                } else {
                    alert("That isn’t a picture.", "Pictures can be PNG, JPEG, GIF, WebP, HEIC, AVIF, TIFF, BMP or SVG files.");
                }
            }
        }

        #[unsafe(method(webPictures:))]
        fn web_pictures(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.set_web(!p.view.core().web.get());
            }
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _s: Option<&AnyObject>) {
            crate::settings::show(self.mtm());
        }

        #[unsafe(method(printFile:))]
        fn print_file(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.print();
            }
        }

        #[unsafe(method(pageSetup:))]
        fn page_setup(&self, _s: Option<&AnyObject>) {
            // SAFETY: a plain call on the main thread.
            NSPageLayout::pageLayout(self.mtm()).runModal();
        }

        #[unsafe(method(openRecent:))]
        fn open_recent(&self, s: &NSMenuItem) {
            if let Some(p) = s.representedObject().and_then(|o| o.downcast::<NSURL>().ok()).and_then(|u| u.path()) {
                open(Path::new(&p.to_string()));
            }
        }

        #[unsafe(method(clearRecentDocuments:))]
        fn clear_recent(&self, s: Option<&AnyObject>) {
            // SAFETY: the sender may be anything.
            unsafe { NSDocumentController::sharedDocumentController(self.mtm()).clearRecentDocuments(s) };
        }

        #[unsafe(method(saveNow:))]
        fn save_now(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                if p.is_draft() {
                    p.save_as();
                } else {
                    p.look();
                    p.save();
                }
            }
        }

        #[unsafe(method(showInFinder:))]
        fn show_in_finder(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                let u = NSURL::fileURLWithPath(&NSString::from_str(&p.path().to_string_lossy()));
                NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[u]));
            }
        }

        #[unsafe(method(showKept:))]
        fn show_kept(&self, _s: Option<&AnyObject>) {
            let k = kept_folder();
            let _ = std::fs::create_dir_all(&k);
            NSWorkspace::sharedWorkspace().openURL(&NSURL::fileURLWithPath(&NSString::from_str(&k.to_string_lossy())));
        }

        #[unsafe(method(bigger:))]
        fn bigger(&self, _s: Option<&AnyObject>) {
            resize(1);
        }

        #[unsafe(method(smaller:))]
        fn smaller(&self, _s: Option<&AnyObject>) {
            resize(-1);
        }

        #[unsafe(method(actualSize:))]
        fn actual(&self, _s: Option<&AnyObject>) {
            resize(0);
        }

        #[unsafe(method(outline:))]
        fn outline(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_outline();
            }
        }

        #[unsafe(method(countWords:))]
        fn count(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.count();
            }
        }

        #[unsafe(method(showMarks:))]
        fn show_marks(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                let s = &p.view.core().source;
                s.set(!s.get());
                p.view.restyle();
                p.arrange();
            }
        }

        #[unsafe(method(setLook:))]
        fn set_look(&self, s: &NSMenuItem) {
            settings().setInteger_forKey(s.tag(), ns_string!("Appearance"));
            appearance(s.tag());
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, i: &NSMenuItem) -> bool {
            let on = |b: bool| i.setState(if b { NSControlStateValueOn } else { NSControlStateValueOff });
            match i.action() {
                Some(a) if a == sel!(setLook:) => {
                    on(settings().integerForKey(ns_string!("Appearance")) == i.tag());
                    true
                }
                Some(a) if a == sel!(showMarks:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.view.core().source.get()));
                    p.is_some()
                }
                Some(a) if a == sel!(webPictures:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.view.core().web.get()));
                    p.is_some()
                }
                Some(a) if a == sel!(reopenClosed:) => CLOSED.with_borrow(|c| !c.is_empty()),
                Some(a) if [sel!(renameFile:), sel!(moveFile:), sel!(duplicateFile:)].contains(&a) => front().is_some_and(|p| !p.is_draft()),
                Some(a)
                    if [sel!(outline:), sel!(countWords:), sel!(saveNow:), sel!(saveAs:), sel!(addPicture:), sel!(printFile:), sel!(closeAllTabs:), sel!(showInFinder:)].contains(&a) =>
                {
                    front().is_some()
                }
                _ => true,
            }
        }
    }
);

fn resize(step: isize) {
    let now = SIZES.iter().position(|s| *s == text_size()).unwrap_or(3) as isize;
    let new = if step == 0 { DEFAULT_SIZE } else { SIZES[(now + step).clamp(0, SIZES.len() as isize - 1) as usize] };
    settings().setDouble_forKey(new, ns_string!("TextSize"));
    for p in pages() {
        p.view.core().size.set(new);
        p.view.restyle();
        p.arrange();
    }
}

pub fn appearance(tag: isize) {
    // SAFETY: the names are constants exported by AppKit.
    let name = unsafe {
        match tag {
            1 => Some(NSAppearanceNameAqua),
            2 => Some(NSAppearanceNameDarkAqua),
            _ => None,
        }
    };
    let a = name.and_then(NSAppearance::appearanceNamed);
    NSApplication::sharedApplication(mtm()).setAppearance(a.as_deref());
}

fn item(title: &str, action: Sel, key: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    // SAFETY: each action below is implemented by the responder chain or the app delegate.
    unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key)) }
}

fn menus(app: &NSApplication, d: &App, mtm: MainThreadMarker) {
    use NSEventModifierFlags as M;
    let bar = NSMenu::new(mtm);
    let menu = |title: &str| {
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        let i = NSMenuItem::new(mtm);
        i.setTitle(&NSString::from_str(title));
        i.setSubmenu(Some(&m));
        (i, m)
    };
    let add = |m: &NSMenu, t: &str, a: Sel, k: &str| {
        let i = item(t, a, k, mtm);
        m.addItem(&i);
        i
    };
    let line = |m: &NSMenu| m.addItem(&NSMenuItem::separatorItem(mtm));

    let (i, m) = menu("Catchword");
    add(&m, "About Catchword", sel!(orderFrontStandardAboutPanel:), "");
    line(&m);
    add(&m, "Settings…", sel!(showSettings:), ",");
    line(&m);
    add(&m, "Hide Catchword", sel!(hide:), "h");
    add(&m, "Hide Others", sel!(hideOtherApplications:), "h").setKeyEquivalentModifierMask(M::Command | M::Option);
    add(&m, "Show All", sel!(unhideAllApplications:), "");
    line(&m);
    add(&m, "Quit Catchword", sel!(terminate:), "q");
    bar.addItem(&i);

    let (i, m) = menu("File");
    add(&m, "New", sel!(newFile:), "n");
    add(&m, "New Tab", sel!(newWindowForTab:), "t");
    add(&m, "New Window", sel!(newWindow:), "N");
    line(&m);
    add(&m, "Open…", sel!(openFile:), "o");
    let (ri, rm) = menu("Open Recent");
    rm.setDelegate(Some(ProtocolObject::from_ref(d)));
    m.addItem(&ri);
    add(&m, "Reopen Closed File", sel!(reopenClosed:), "T");
    line(&m);
    add(&m, "Close", sel!(performClose:), "w");
    add(&m, "Close Window", sel!(closeAllTabs:), "W");
    line(&m);
    add(&m, "Save", sel!(saveNow:), "s");
    add(&m, "Save As…", sel!(saveAs:), "S");
    add(&m, "Duplicate", sel!(duplicateFile:), "");
    add(&m, "Rename…", sel!(renameFile:), "");
    add(&m, "Move To…", sel!(moveFile:), "");
    line(&m);
    add(&m, "Show in Finder", sel!(showInFinder:), "");
    add(&m, "Kept Versions", sel!(showKept:), "");
    line(&m);
    add(&m, "Page Setup…", sel!(pageSetup:), "P");
    add(&m, "Print…", sel!(printFile:), "p");
    bar.addItem(&i);

    let (i, m) = menu("Edit");
    add(&m, "Undo", sel!(undo:), "z");
    add(&m, "Redo", sel!(redo:), "Z");
    line(&m);
    add(&m, "Cut", sel!(cut:), "x");
    add(&m, "Copy", sel!(copy:), "c");
    add(&m, "Paste", sel!(paste:), "v");
    let (ci, cm) = menu("Copy As");
    add(&cm, "Markdown", sel!(copyMarkdown:), "C");
    add(&cm, "HTML", sel!(copyHTML:), "");
    add(&cm, "Plain Text", sel!(copyWords:), "");
    m.addItem(&ci);
    add(&m, "Paste as Plain Text", sel!(pastePlain:), "V");
    line(&m);
    let (li, lm) = menu("Lines");
    commands::fill(&lm, commands::LINES);
    m.addItem(&li);
    let (ei, em) = menu("Select");
    add(&em, "All", sel!(selectAll:), "a");
    add(&em, "Line", sel!(selectParagraph:), "l");
    add(&em, "Word", sel!(selectWord:), "d");
    add(&em, "Styled Words", sel!(selectStyled:), "e").setKeyEquivalentModifierMask(M::Command | M::Control);
    add(&em, "Show Selection", sel!(centerSelectionInVisibleArea:), "j");
    m.addItem(&ei);
    line(&m);
    let (fi, fm) = menu("Find");
    for (t, tag, k, mask) in [
        ("Find…", NSTextFinderAction::ShowFindInterface, "f", M::Command),
        ("Find and Replace…", NSTextFinderAction::ShowReplaceInterface, "f", M::Command | M::Option),
        ("Find Next", NSTextFinderAction::NextMatch, "g", M::Command),
        ("Find Previous", NSTextFinderAction::PreviousMatch, "g", M::Command | M::Shift),
        ("Use Selection for Find", NSTextFinderAction::SetSearchString, "e", M::Command),
    ] {
        let i = add(&fm, t, sel!(performTextFinderAction:), k);
        i.setTag(tag.0);
        i.setKeyEquivalentModifierMask(mask);
    }
    m.addItem(&fi);
    let (si, sm) = menu("Spelling");
    add(&sm, "Check Spelling While Typing", sel!(toggleContinuousSpellChecking:), "");
    add(&sm, "Check Document Now", sel!(checkSpelling:), ";");
    m.addItem(&si);
    bar.addItem(&i);

    let (i, m) = menu("Format");
    commands::fill(&m, commands::STYLES);
    line(&m);
    for (title, items) in [("Heading", commands::HEADINGS), ("Lists and Blocks", commands::BLOCKS)] {
        let (i, sub) = menu(title);
        commands::fill(&sub, items);
        m.addItem(&i);
    }
    add(&m, "Tick or Untick", tick_selector(), "\r");
    bar.addItem(&i);

    let (i, m) = menu("Insert");
    add(&m, "Link", sel!(makeLink:), "k");
    add(&m, "Picture…", sel!(addPicture:), "i").setKeyEquivalentModifierMask(M::Command | M::Control);
    add(&m, "Table", sel!(newTable:), "t").setKeyEquivalentModifierMask(M::Command | M::Option);
    commands::fill(&m, commands::INSERT);
    let (ai, am) = menu("Callout");
    commands::fill(&am, commands::ALERT);
    m.addItem(&ai);
    add(&m, "Front Matter", sel!(frontMatter:), "");
    line(&m);
    let (ti, tm) = menu("Table");
    commands::fill(&tm, commands::TABLE);
    ti.setTitle(ns_string!("Change Table"));
    m.addItem(&ti);
    bar.addItem(&i);

    let (i, m) = menu("View");
    add(&m, "Outline", sel!(outline:), "O");
    add(&m, "Word Count", sel!(countWords:), "I");
    add(&m, "Show Markdown", sel!(showMarks:), "/");
    add(&m, "Pictures from the Web", sel!(webPictures:), "");
    line(&m);
    add(&m, "Larger Text", sel!(bigger:), "+");
    let same = add(&m, "Larger Text", sel!(bigger:), "=");
    same.setHidden(true);
    same.setAllowsKeyEquivalentWhenHidden(true);
    add(&m, "Smaller Text", sel!(smaller:), "-");
    add(&m, "Actual Size", sel!(actualSize:), "0").setKeyEquivalentModifierMask(M::Command | M::Shift);
    line(&m);
    let (ai, am) = menu("Appearance");
    for (n, t) in ["Like the Mac", "Light", "Dark"].iter().enumerate() {
        add(&am, t, sel!(setLook:), "").setTag(n as isize);
    }
    m.addItem(&ai);
    line(&m);
    add(&m, "Enter Full Screen", sel!(toggleFullScreen:), "f").setKeyEquivalentModifierMask(M::Command | M::Control);
    bar.addItem(&i);

    let (i, m) = menu("Window");
    add(&m, "Minimize", sel!(performMiniaturize:), "m");
    add(&m, "Zoom", sel!(performZoom:), "");
    line(&m);
    add(&m, "Bring All to Front", sel!(arrangeInFront:), "");
    bar.addItem(&i);
    app.setWindowsMenu(Some(&m));
    app.setMainMenu(Some(&bar));
}

pub fn run() {
    let mtm = mtm();
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: a plain initialiser.
    let d: Retained<App> = unsafe { msg_send![App::alloc(mtm), init] };
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    menus(&app, &d, mtm);
    app.run();
}
