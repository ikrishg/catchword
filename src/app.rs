//! The application: windows, menus and settings.

use crate::commands;
use crate::editor::folds as fold;
use crate::editor::tick_selector;
use crate::settings::{on, store as settings};
use crate::side::Show;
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
    /// Where links were followed from, for Back and Forward across files.
    static HISTORY: RefCell<catchword::place::History> = RefCell::new(catchword::place::History::default());
    /// Files closed since the start, latest last.
    static CLOSED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// Until launch restore has read Open, opening a file must not rewrite it.
    static LAUNCHING: Cell<bool> = const { Cell::new(true) };
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("window code runs on the main thread")
}

/// Turns Focus mode on or off in every window.
pub fn focus_all(on: bool) {
    pages().iter().for_each(|p| p.set_focus(on));
}

pub fn pages() -> Vec<Rc<Page>> {
    PAGES.with_borrow(Clone::clone)
}

pub fn front() -> Option<Rc<Page>> {
    let key = NSApplication::sharedApplication(mtm()).mainWindow();
    crate::present::page().or_else(|| pages().into_iter().find(|p| Some(&p.window) == key.as_ref()).or_else(|| pages().pop()))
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

/// The text size of a window that was not given its own.
pub fn default_size() -> f64 {
    let s = settings().doubleForKey(ns_string!("TextSize"));
    if SIZES.contains(&s) { s } else { DEFAULT_SIZE }
}

fn text_size() -> f64 {
    default_size()
}

/// Everything Catchword keeps for itself. A test build has a place of its own.
pub(crate) fn support() -> PathBuf {
    if cfg!(feature = "dev") {
        return std::env::temp_dir().join("catchword-dev");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("Library/Application Support/Catchword")
}

/// The person's snippets: a plain file, read again at each expansion, so it
/// can be edited anywhere and be a link into a synced folder.
pub fn snippets_file() -> PathBuf {
    support().join("Snippets.txt")
}

/// Highlights, notes and bookmarks, kept on this Mac.
pub fn marks_dir() -> PathBuf {
    catchword::marks::folder(&support())
}

/// The place kept for each file, so it opens where it was left.
pub fn places_dir() -> PathBuf {
    support().join("Places")
}

/// A link is being followed from here: Back comes back to this place.
pub fn leave(p: &Page) {
    if let Some(s) = p.spot() {
        HISTORY.with_borrow_mut(|h| h.leave(s));
    }
}

/// Back or Forward from the front file, to a place that may be in another file.
pub fn go_history(back: bool) {
    let Some(here) = front().and_then(|p| p.spot()) else { return };
    let to = HISTORY.with_borrow_mut(|h| if back { h.back(here) } else { h.forward(here) });
    let Some(to) = to else { return };
    if !to.path.is_file() {
        if let Some(p) = front() {
            p.note("That file isn’t there any more.");
        }
        return;
    }
    open(&to.path);
    let real = std::fs::canonicalize(&to.path).unwrap_or_else(|_| to.path.clone());
    if let Some(p) = pages().into_iter().find(|p| p.path() == real) {
        p.go_spot(&to.mark);
    }
}

pub fn can_go(back: bool) -> bool {
    HISTORY.with_borrow(|h| if back { h.can_back() } else { h.can_forward() })
}

pub fn kept_folder() -> PathBuf {
    support().join("Kept Versions")
}

/// Files that have no name yet live here, so they are saved and come back like
/// any other.
pub fn drafts() -> PathBuf {
    support().join("Drafts")
}

/// Files fetched from a web address live here. They are not drafts, so they
/// never come back as unnamed files.
pub fn fetched() -> PathBuf {
    support().join("Fetched")
}

/// The window's copy of the Markdown Sample lives here. It is written afresh
/// each time Help opens it, so it is never the page that came with the app.
pub fn help_folder() -> PathBuf {
    support().join("Help")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// A window of its own.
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
            p.set_focus(on("Focus"));
            if on("ReadOpen") {
                p.set_reading(true);
            }
            p.arrange();
            // Every file is its own window, whatever the caller asked.
            let _ = place;
            w.setTabbingMode(NSWindowTabbingMode::Disallowed);
            if cfg!(feature = "dev") {
                // Test windows stay out of the way.
                w.orderBack(None);
            } else {
                w.makeKeyAndOrderFront(None);
            }
            // Once more when the text has been laid out at its final width.
            let q = Rc::downgrade(&p);
            crate::window::later(0.0, move || {
                for p in pages() {
                    p.arrange();
                }
                if let Some(p) = q.upgrade() {
                    p.arrange();
                    p.restore_place();
                }
            });
            if !p.is_draft() && !is_help(path) {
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

/// What the Mac hands over to open: a file, or a folder to work in.
fn open_path(path: &Path) {
    if path.is_dir() {
        choose_folder(path);
    } else {
        open(path);
    }
}

/// Makes a folder the one Open Quickly and Search in Folder look in, as File > Open Folder does.
fn choose_folder(dir: &Path) {
    // SAFETY: a string is a property list.
    unsafe { settings().setObject_forKey(Some(&NSString::from_str(&dir.to_string_lossy())), ns_string!("Folder")) };
    crate::quick::show(mtm());
}

/// A `catchword://open?path=…&line=20` link. It shows a file that is there and
/// never makes, changes or removes one.
pub fn open_link(url: &str) {
    let shown = catchword::appurl::parse(url).and_then(|s| catchword::appurl::allowed(&s.path).map(|real| (real, s.line)));
    match shown {
        Ok((real, line)) => {
            open(&real);
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm()).activateIgnoringOtherApps(true);
            if let Some(n) = line {
                // The window is laid out at its final width a moment after it opens.
                crate::window::later(0.05, move || {
                    if let Some(p) = pages().into_iter().find(|p| p.path() == real) {
                        p.go_line(n - 1, "", catchword::pattern::How::default());
                    }
                });
            }
        }
        Err(why) => alert("That link can’t be opened.", &why),
    }
}

/// The folder the sidebar shows: the one that was chosen, or the front file's.
pub fn folder() -> Option<PathBuf> {
    let chosen = settings().stringForKey(ns_string!("Folder")).map(|s| PathBuf::from(s.to_string())).filter(|p| p.is_dir());
    chosen.or_else(|| {
        let p = front().or_else(|| pages().last().cloned())?;
        (!p.is_draft()).then(|| p.path().parent().map(Path::to_owned)).flatten()
    })
}

thread_local! {
    /// The notes found for names in double brackets, kept for a few seconds so that pointing at links and typing do not list the folder each time.
    static NOTES: RefCell<Option<(PathBuf, std::time::Instant, Rc<catchword::wiki::Scope>)>> = const { RefCell::new(None) };
}

/// The notes a name in double brackets may lead to from a file in `dir`: those
/// under the folder chosen with Open Folder when the file is inside it, else
/// under the file's own folder. `None` when the switch is off, and for a file
/// with no name yet, which is in no folder. A list found less than `age` seconds ago is used again; 0 lists the folder afresh.
pub fn wiki_scope(dir: &Path, age: u64) -> Option<Rc<catchword::wiki::Scope>> {
    if !crate::settings::on("Wiki") || dir == drafts() || std::fs::canonicalize(drafts()).is_ok_and(|d| d == dir) {
        return None;
    }
    let chosen = settings().stringForKey(ns_string!("Folder")).map(|s| PathBuf::from(s.to_string())).and_then(|p| std::fs::canonicalize(p).ok());
    let root = catchword::wiki::root_for(dir, chosen.as_deref());
    let held = NOTES.with_borrow(|n| n.as_ref().filter(|(r, at, _)| *r == root && at.elapsed().as_secs() < age).map(|n| n.2.clone()));
    held.or_else(|| {
        let scope = Rc::new(catchword::wiki::scope(&root));
        NOTES.set(Some((root, std::time::Instant::now(), scope.clone())));
        Some(scope)
    })
}

/// Forgets the notes that were found, after a file was made, renamed or moved.
pub fn forget_notes() {
    NOTES.set(None);
}

pub fn recent() -> Vec<PathBuf> {
    let c = NSDocumentController::sharedDocumentController(mtm());
    c.recentDocumentURLs().iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).filter(|p| p.is_file()).collect()
}

/// A path as people write it, from the home folder.
pub fn tilde(p: &Path) -> String {
    match std::env::var_os("HOME").and_then(|h| p.strip_prefix(h).ok()) {
        Some(r) if r.as_os_str().is_empty() => "~".to_owned(),
        Some(r) => format!("~/{}", r.display()),
        None => p.to_string_lossy().into_owned(),
    }
}

/// Opens a file from the sidebar of a window. The file opened that way before
/// makes room if nothing was changed in it.
pub fn open_beside(path: &Path, from: Option<&Page>) {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let was = pages().iter().any(|p| p.path() == real);
    let show = from.and_then(|p| p.side()).map(|s| s.showing());
    let words = from.and_then(|p| p.side()).map(|s| s.words());
    open_at(path, Place::Window);
    let Some(new) = pages().into_iter().find(|p| p.path() == real) else { return };
    if was {
        return;
    }
    new.passing.set(true);
    if let Some(s) = show {
        new.show_side(s, false);
        if let (Some(w), Some(side)) = (words.filter(|w| !w.is_empty()), new.side()) {
            side.look_for(&w);
        }
    }
    if let Some(p) = from
        && p.passing.get()
        && p.id != new.id
    {
        p.window.performClose(None);
    }
}

pub fn make_in(dir: &Path) {
    for n in 1..1000 {
        let p = dir.join(if n == 1 { "Untitled.md".into() } else { format!("Untitled {n}.md") });
        match catchword::doc::write_new(&p, b"", false) {
            Ok(()) => return open_beside(&p, front().as_deref()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return alert("A new file can’t be made there.", &format!("{}.", explain(&e))),
        }
    }
}

/// Asks for a new name for a file or a folder.
pub fn rename(path: &Path) {
    // Windows know the real path; the sidebar may have come through a link.
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(p) = pages().into_iter().find(|p| p.path() == real) {
        p.rename();
        return;
    }
    let old = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(name) = crate::window::ask_name(mtm(), &old, path.extension().filter(|_| path.is_file()).map(|e| e.to_string_lossy().into_owned())) else { return };
    // Files that are open would lose their folder.
    if path.is_dir() && pages().iter().any(|p| p.path().starts_with(&real)) {
        return alert("Files in that folder are open.", "Close them first.");
    }
    let to = path.with_file_name(&name);
    let fixes = crate::relink::plan(&real, &real.with_file_name(&name));
    match catchword::doc::move_file(path, &to) {
        Ok(()) => crate::relink::ask(&real, &real.with_file_name(&name), fixes),
        Err(e) => alert("It can’t be renamed.", &format!("{}.", explain(&e))),
    }
}

pub fn copy_file(path: &Path) {
    if path.is_dir() {
        NSBeep();
        return;
    }
    if let Err(e) = catchword::doc::copy_beside(path) {
        alert("The file can’t be duplicated.", &format!("{}.", explain(&e)));
    }
}

pub fn trash(path: &Path) {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if pages().iter().any(|p| p.path().starts_with(&real)) {
        return alert("That is open in a window.", "Close it first.");
    }
    let u = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    if let Err(e) = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&u, None) {
        alert("It can’t be moved to the Bin.", &e.localizedDescription().to_string());
    }
}

pub fn alert(title: &str, text: &str) {
    if cfg!(feature = "dev") {
        println!("ALERT {title} {text}");
        return;
    }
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
    new_draft(place, "");
}

/// A file without a name yet, holding `text`.
pub fn new_draft(place: Place, text: &str) {
    let dir = drafts();
    let made = std::fs::create_dir_all(&dir).and_then(|()| {
        for n in 1..10_000 {
            let p = dir.join(if n == 1 { "Untitled.md".into() } else { format!("Untitled {n}.md") });
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                Ok(mut f) => {
                    std::io::Write::write_all(&mut f, text.as_bytes())?;
                    return Ok(p);
                }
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
/// Reduce Motion turned on or off: pictures that move stop or start again.
fn watch_motion() {
    let b = block2::RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
        crate::pictures::motion_changed();
        contrast_changed();
    });
    let c = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the name is AppKit's constant; the block is copied and kept by the centre, and runs on the main queue.
    unsafe {
        let _kept = c.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification), None, Some(&NSOperationQueue::mainQueue()), &b);
    }
}

/// Increase Contrast turned on or off: every page and window is drawn again with the colours it gives.
pub fn contrast_changed() {
    crate::theme::contrast_changed();
    redraw_all();
    for p in pages() {
        p.window.contentView().map(|v| v.setNeedsDisplay(true));
        p.window.displayIfNeeded();
    }
}

/// Every page is drawn again.
pub fn redraw_all() {
    for p in pages() {
        p.view.redraw();
    }
}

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
    crate::settings::reread();
    for p in pages() {
        p.view.reread();
        p.show_count();
        p.arrange();
    }
}

pub fn closed(p: &Rc<Page>) {
    PAGES.with_borrow_mut(|v| v.retain(|o| !Rc::ptr_eq(o, p)));
    if !p.is_draft() && !is_help(&p.path()) {
        CLOSED.with_borrow_mut(|v| v.push(p.path()));
    }
    if !QUITTING.get() {
        remember();
    }
}

/// The open files come back at the next start, each in its own window.
pub fn remember() {
    // Launch may open a file before restore reads Open. Writing then would
    // keep only that file and lose the last saved windows.
    if LAUNCHING.get() {
        return;
    }
    let files: Vec<_> = pages().iter().map(|p| NSString::from_str(&p.path().to_string_lossy())).collect();
    let sizes: Vec<_> = files.iter().map(|_| NSNumber::new_usize(1)).collect();
    // SAFETY: arrays of strings and numbers are property lists.
    unsafe {
        settings().setObject_forKey(Some(&NSArray::from_retained_slice(&files)), ns_string!("Open"));
        settings().setObject_forKey(Some(&NSArray::from_retained_slice(&sizes)), ns_string!("Tabs"));
    }
}

pub fn restore() {
    let files: Vec<PathBuf> = settings().stringArrayForKey(ns_string!("Open")).map(|a| a.iter().map(|s| PathBuf::from(s.to_string())).collect()).unwrap_or_default();
    let kept = fetched();
    // The Markdown Sample is a copy for the moment; Help makes a new one.
    for p in files.into_iter().filter(|p| p.is_file() && !is_help(p)) {
        open_at(&p, Place::Window);
        // A file from the web comes back for reading, as it first opened.
        if catchword::remote::is_inside(&kept, &p) {
            read_only(&p);
        }
    }
}

/// Puts the window of an open file in Reading Mode.
pub fn read_only(path: &Path) {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(page) = pages().into_iter().find(|page| page.path() == real) {
        page.set_reading(true);
    }
}

/// Whether `path` is the window's copy of the Markdown Sample.
fn is_help(path: &Path) -> bool {
    catchword::remote::is_inside(&help_folder(), path)
}

/// The Markdown Sample: the file in the app's Resources, or the same page as it
/// was when the program was built, when there is none (`cargo run`).
fn sample_text() -> String {
    let bundled = NSBundle::mainBundle().resourcePath().map(|r| PathBuf::from(r.to_string()).join(catchword::help::NAME));
    bundled.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| catchword::help::SAMPLE.to_owned())
}

/// Help > Markdown Sample, or one of its sections: a copy of the page, new
/// each time it is not already open, for reading. Nothing written to it can
/// reach the page that came with the app.
pub fn open_sample(section: Option<&str>) {
    let text = sample_text();
    let copy = help_folder().join(catchword::help::NAME);
    let real = std::fs::canonicalize(&copy).unwrap_or_else(|_| copy.clone());
    let fresh = !pages().iter().any(|p| p.path() == real);
    if fresh {
        let made = std::fs::create_dir_all(help_folder()).and_then(|()| {
            let _ = std::fs::remove_file(&copy);
            std::fs::write(&copy, &text)
        });
        if let Err(e) = made {
            alert("The Markdown Sample can’t be opened.", &format!("{}.", explain(&e)));
            return;
        }
        open(&copy);
    }
    let real = std::fs::canonicalize(&copy).unwrap_or(copy);
    let Some(page) = pages().into_iter().find(|p| p.path() == real) else { return };
    page.window.makeKeyAndOrderFront(None);
    if fresh {
        page.set_read_only(true);
    }
    if let Some(line) = section.and_then(|s| catchword::help::line_of(&text, s)) {
        let go = move || {
            if let Some(page) = pages().into_iter().find(|p| p.path() == real) {
                page.go_line(line, "", catchword::pattern::How::default());
            }
        };
        if fresh {
            // After the window has found the place it was left at.
            crate::window::later(0.15, go);
        } else {
            go();
        }
    }
}

/// A new file that was never given a name comes back even when the app starts
/// with some other file, or did not end well.
pub fn open_drafts() {
    let front = front();
    let mut left: Vec<PathBuf> = std::fs::read_dir(drafts()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "md")).collect();
    left.sort();
    for p in left {
        let empty = std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() == 0);
        if pages().iter().any(|q| q.path() == p) {
            continue;
        } else if empty {
            let _ = std::fs::remove_file(&p);
        } else {
            open_at(&p, Place::Window);
        }
    }
    if let Some(p) = front {
        p.window.makeKeyAndOrderFront(None);
    }
}

/// The `catchword` command inside this app.
fn command_script() -> Option<PathBuf> {
    if cfg!(feature = "dev")
        && let Some(p) = std::env::var_os("CATCHWORD_CLI")
    {
        return Some(PathBuf::from(p));
    }
    catchword::cmdline::script_in(&std::env::current_exe().ok()?)
}

/// Whether the person's shell files already put `~/.local/bin` on the path.
fn path_already(home: &Path) -> bool {
    [".zshenv", ".zprofile", ".zshrc", ".bash_profile", ".bashrc", ".profile"].iter().any(|f| std::fs::read_to_string(home.join(f)).is_ok_and(|t| t.contains(".local/bin")))
}

/// Catchword > Install Command in Terminal… puts the command in place, or
/// takes it away again when it is there.
fn terminal_command() {
    use catchword::cmdline::{State, install, remove, state, unsettled};
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return alert("The command can’t be installed.", "This Mac has no home folder for it.") };
    let Some(script) = command_script() else { return alert("This copy of Catchword has no command to install.", "The command comes with the app from the download or from Homebrew.") };
    let at = catchword::cmdline::place(&home);
    match state(&home, &script) {
        State::Installed => match remove(&home) {
            Ok(_) => alert("The command is taken away.", &format!("{} is gone. Catchword.app itself is untouched.", tilde(&at))),
            Err(e) => alert("The command can’t be taken away.", &format!("{}.", explain(&e))),
        },
        State::Taken => alert("Something else is in the way.", &format!("{} is not Catchword’s, so it was left as it is. Move it, and try again.", tilde(&at))),
        _ => {
            if let Some(why) = unsettled(&script) {
                return alert("The command can’t be installed from here.", why);
            }
            match install(&home, &script) {
                Ok(State::Taken) => alert("Something else is in the way.", &format!("{} is not Catchword’s, so it was left as it is.", tilde(&at))),
                Ok(_) => {
                    let hint = if path_already(&home) {
                        "Open a new Terminal window and type: catchword notes.md".to_owned()
                    } else {
                        "Open a new Terminal window and type: catchword notes.md\n\nIf it says “command not found”, ~/.local/bin is not on the path yet. Add it with:\necho 'export PATH=\"$HOME/.local/bin:$PATH\"' >> ~/.zshrc".to_owned()
                    };
                    alert(&format!("The command is installed at {}.", tilde(&at)), &hint);
                }
                Err(e) => alert("The command can’t be installed.", &format!("{}.", explain(&e))),
            }
        }
    }
}

/// The files a Service was given.
fn files_on(board: &NSPasteboard) -> Vec<PathBuf> {
    let Some(items) = board.pasteboardItems() else { return Vec::new() };
    // SAFETY: the type name is a constant exported by AppKit.
    let kind = unsafe { NSPasteboardTypeFileURL };
    items.iter().filter_map(|i| i.stringForType(kind)).filter_map(|s| NSURL::URLWithString(&s)).filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect()
}

fn choose() {
    let p = NSOpenPanel::openPanel(mtm());
    p.setAllowsMultipleSelection(true);
    p.setCanChooseDirectories(false);
    let types: Vec<_> = catchword::find::MARKDOWN.iter().map(|e| NSString::from_str(e)).collect();
    #[allow(deprecated)]
    p.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
    if p.runModal() == NSModalResponseOK {
        for u in p.URLs() {
            if let Some(s) = u.path() {
                open(Path::new(&s.to_string()));
            }
        }
    }
}

/// Asks for a file, in a panel, to compare the front page with.
fn compare_with_chosen(p: &Page, folder: Option<PathBuf>, what: &str) {
    let panel = NSOpenPanel::openPanel(mtm());
    panel.setAllowsMultipleSelection(false);
    panel.setCanChooseDirectories(false);
    panel.setMessage(Some(&NSString::from_str(&format!("Choose {what} to compare this page with. The page is not changed."))));
    if let Some(f) = folder {
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&f.to_string_lossy()))));
    }
    if panel.runModal() == NSModalResponseOK
        && let Some(path) = panel.URL().and_then(|u| u.path())
    {
        p.compare_with_file(Path::new(&path.to_string()), what);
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
            watch_motion();
            #[cfg(feature = "dev")]
            if crate::dev::start() {
                LAUNCHING.set(false);
                return;
            }
            // A file opened at start still opens; the last saved files come
            // back as well, each in its own window. Restore used to run only
            // when no page was open yet, so a start by opening a file dropped
            // the others.
            let started = front();
            restore();
            open_drafts();
            LAUNCHING.set(false);
            remember();
            if !cfg!(feature = "dev")
                && let Some(p) = started
            {
                p.window.makeKeyAndOrderFront(None);
            }
            if pages().is_empty() {
                choose();
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _a: &NSApplication, urls: &NSArray<NSURL>) {
            for u in urls.iter() {
                if u.isFileURL() {
                    if let Some(s) = u.path() {
                        open_path(Path::new(&s.to_string()));
                    }
                } else if let Some(s) = u.absoluteString() {
                    open_link(&s.to_string());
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
                p.keep_place();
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
        /// File > Share, and the Share button's menu: `tag` says what.
        #[unsafe(method(shareThis:))]
        fn share_this(&self, i: &NSMenuItem) {
            if let (Some(p), Some(what)) = (front(), crate::share::Shared::from_tag(i.tag())) {
                p.share(what);
            }
        }

        /// Services > Open in Catchword, for files in Finder and other apps.
        #[unsafe(method(openFiles:userData:error:))]
        fn service_open(&self, board: &NSPasteboard, _data: &NSString, _error: *mut *mut NSString) {
            for p in files_on(board) {
                open_path(&p);
            }
        }

        /// Services > New Catchword File with Selection, for text in any app.
        #[unsafe(method(newFromText:userData:error:))]
        fn service_text(&self, board: &NSPasteboard, _data: &NSString, _error: *mut *mut NSString) {
            // SAFETY: the type name is a constant exported by AppKit.
            if let Some(t) = board.stringForType(unsafe { NSPasteboardTypeString }).filter(|t| t.length() > 0) {
                new_draft(Place::Window, &t.to_string());
            }
        }

        #[unsafe(method(installCommand:))]
        fn install_command(&self, _s: Option<&AnyObject>) {
            terminal_command();
        }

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

        /// The Mac still asks for this; a new file is its own window.
        #[unsafe(method(newWindowForTab:))]
        fn new_tab(&self, _s: Option<&AnyObject>) {
            new_file(Place::Window);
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
            if let Some(p) = front() {
                p.window.performClose(None);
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

        #[unsafe(method(openQuickly:))]
        fn open_quickly(&self, _s: Option<&AnyObject>) {
            crate::quick::show(self.mtm());
        }

        #[unsafe(method(openAddress:))]
        fn open_address(&self, _s: Option<&AnyObject>) {
            crate::fromweb::begin();
        }

        #[unsafe(method(openFolder:))]
        fn open_folder(&self, _s: Option<&AnyObject>) {
            let p = NSOpenPanel::openPanel(self.mtm());
            p.setCanChooseFiles(false);
            p.setCanChooseDirectories(true);
            if p.runModal() != NSModalResponseOK {
                return;
            }
            if let Some(d) = p.URL().and_then(|u| u.path()) {
                // SAFETY: a string is a property list.
                unsafe { settings().setObject_forKey(Some(&d), ns_string!("Folder")) };
                if front().is_none() {
                    new_file(Place::Usual);
                }
            }
        }

        #[unsafe(method(sideFiles:))]
        fn side_files(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_side(Show::Files, true);
            }
        }

        #[unsafe(method(sideOutline:))]
        fn side_outline(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_outline(true);
            }
        }

        #[unsafe(method(sideSearch:))]
        fn side_search(&self, _s: Option<&AnyObject>) {
            crate::search::show(self.mtm());
        }

        #[unsafe(method(sideToggle:))]
        fn side_toggle(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                match p.side() {
                    Some(_) => p.hide_side(),
                    None => p.show_side(Show::Files, false),
                }
            }
        }

        #[unsafe(method(focusMode:))]
        fn focus_mode(&self, _s: Option<&AnyObject>) {
            let yes = !on("Focus");
            settings().setBool_forKey(yes, ns_string!("Focus"));
            focus_all(yes);
        }

        #[unsafe(method(onTop:))]
        fn on_top(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                let up = p.window.level() != NSNormalWindowLevel;
                p.window.setLevel(if up { NSNormalWindowLevel } else { NSFloatingWindowLevel });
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

        #[unsafe(method(showSample:))]
        fn show_sample(&self, i: &NSMenuItem) {
            let section = i.representedObject().and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string());
            open_sample(section.as_deref());
        }

        #[unsafe(method(exportFile:))]
        fn export_file(&self, i: &NSMenuItem) {
            let what = i.representedObject().and_then(|o| o.downcast::<NSString>().ok());
            if let (Some(p), Some(w)) = (front(), what) {
                p.export(&w.to_string());
            }
        }

        #[unsafe(method(reopenEncoding:))]
        fn reopen_encoding(&self, i: &NSMenuItem) {
            let what = i.representedObject().and_then(|o| o.downcast::<NSString>().ok());
            if let (Some(p), Some(w)) = (front(), what) {
                p.reopen_as(&w.to_string());
            }
        }

        #[unsafe(method(importFile:))]
        fn import_file(&self, _s: Option<&AnyObject>) {
            let p = NSOpenPanel::openPanel(self.mtm());
            p.setMessage(Some(ns_string!("Word, OpenDocument, EPUB, HTML, LaTeX and other files become Markdown.")));
            if p.runModal() != NSModalResponseOK {
                return;
            }
            let Some(from) = p.URL().and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string())) else { return };
            let s = NSSavePanel::savePanel(self.mtm());
            s.setNameFieldStringValue(&NSString::from_str(&format!("{}.md", from.file_stem().unwrap_or_default().to_string_lossy())));
            s.setDirectoryURL(from.parent().map(|d| NSURL::fileURLWithPath(&NSString::from_str(&d.to_string_lossy()))).as_deref());
            if s.runModal() == NSModalResponseOK
                && let Some(to) = s.URL().and_then(|u| u.path())
            {
                crate::export::import(&from, Path::new(&to.to_string()));
            }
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

        #[unsafe(method(pageLayout:))]
        fn page_layout(&self, _s: Option<&AnyObject>) {
            crate::paging::show(self.mtm());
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

        #[unsafe(method(about:))]
        fn about(&self, _s: Option<&AnyObject>) {
            let text = NSMutableAttributedString::new();
            let middle = NSMutableParagraphStyle::new();
            middle.setAlignment(NSTextAlignment::Center);
            for (words, link) in [
                ("Free software under the ", ""),
                ("GNU GPL, version 3", "https://www.gnu.org/licenses/gpl-3.0.html"),
                ("\n", ""),
                ("Source code", "https://github.com/ikrishg/catchword"),
                ("\u{2003}", ""),
                ("What it is built with", "https://github.com/ikrishg/catchword/blob/main/THIRD-PARTY.md"),
            ] {
                // SAFETY: each key gets the kind of value it takes.
                let part = unsafe {
                    let part = NSMutableAttributedString::from_nsstring(&NSString::from_str(words));
                    let all = NSRange::new(0, part.length());
                    part.addAttribute_value_range(NSFontAttributeName, &NSFont::systemFontOfSize(11.0), all);
                    part.addAttribute_value_range(NSForegroundColorAttributeName, &NSColor::secondaryLabelColor(), all);
                    part.addAttribute_value_range(NSParagraphStyleAttributeName, &middle, all);
                    if !link.is_empty() {
                        part.addAttribute_value_range(NSLinkAttributeName, &NSString::from_str(link), all);
                    }
                    part
                };
                text.appendAttributedString(&part);
            }
            // The second number of the usual panel only says the same again.
            // SAFETY: each option has the kind of value it takes.
            unsafe {
                let with: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(&[NSAboutPanelOptionCredits, NSAboutPanelOptionVersion], &[&*text as &AnyObject, &*NSString::new() as &AnyObject]);
                NSApplication::sharedApplication(self.mtm()).orderFrontStandardAboutPanelWithOptions(&with);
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

        #[unsafe(method(editSnippets:))]
        fn edit_snippets(&self, _s: Option<&AnyObject>) {
            let f = snippets_file();
            if !f.exists() {
                let made = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&f, catchword::snippets::FIRST));
                if let Err(e) = made {
                    alert("The snippets file can’t be made.", &e.to_string());
                    return;
                }
            }
            NSWorkspace::sharedWorkspace().openURL(&NSURL::fileURLWithPath(&NSString::from_str(&f.to_string_lossy())));
        }

        #[unsafe(method(bigger:))]
        fn bigger(&self, _s: Option<&AnyObject>) {
            resize(1);
        }

        #[unsafe(method(smaller:))]
        fn smaller(&self, _s: Option<&AnyObject>) {
            resize(-1);
        }

        #[unsafe(method(defaultSize:))]
        fn default_size_now(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                set_default_size(p.view.core().size.get());
                p.resize(0);
            }
        }

        #[unsafe(method(actualSize:))]
        fn actual(&self, _s: Option<&AnyObject>) {
            resize(0);
        }

        #[unsafe(method(outline:))]
        fn outline(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_outline(false);
            }
        }

        #[unsafe(method(performTextFinderAction:))]
        fn find_action(&self, s: &NSMenuItem) {
            if let Some(p) = front() {
                p.find_action(s.tag());
            }
        }

        #[unsafe(method(countWords:))]
        fn count(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.count();
            }
        }

        #[unsafe(method(readOnly:))]
        fn read_only(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.set_read_only(!p.read_only());
            }
        }

        #[unsafe(method(readingMode:))]
        fn reading_mode(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.set_reading(!p.reading());
            }
        }

        #[unsafe(method(lookClosely:))]
        fn look_closely(&self, _s: Option<&AnyObject>) {
            if crate::zoom::showing() {
                crate::zoom::stop();
            } else if let Some(p) = front() {
                p.look_closely_here();
            }
        }

        #[unsafe(method(presentSlides:))]
        fn present_slides(&self, _s: Option<&AnyObject>) {
            if crate::present::showing() {
                crate::present::stop();
            } else if let Some(p) = front() {
                crate::present::start(&p);
            }
        }

        #[unsafe(method(highlight:))]
        fn highlight(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.highlight();
            }
        }

        #[unsafe(method(addNote:))]
        fn add_note(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.add_note(None);
            }
        }

        #[unsafe(method(bookmark:))]
        fn bookmark(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.bookmark();
            }
        }

        #[unsafe(method(removeMark:))]
        fn remove_mark(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.remove_mark();
            }
        }

        #[unsafe(method(goBack:))]
        fn go_back(&self, _s: Option<&AnyObject>) {
            go_history(true);
        }

        #[unsafe(method(goForward:))]
        fn go_forward(&self, _s: Option<&AnyObject>) {
            go_history(false);
        }

        /// Find > Broken Links…, the list of links in the front file that lead nowhere.
        #[unsafe(method(brokenLinks:))]
        fn broken_links_menu(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_broken();
            }
        }

        /// Find > Links to This File…, the files that link to the front file.
        #[unsafe(method(linksHere:))]
        fn links_here_menu(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_backlinks();
            }
        }

        /// View > Show Changes: the tag says what the page is compared with.
        #[unsafe(method(showChanges:))]
        fn show_changes(&self, s: &NSMenuItem) {
            let Some(p) = front() else { return };
            match s.tag() {
                0 => p.show_changes("opened"),
                1 => p.show_changes("git"),
                2 => compare_with_chosen(&p, None, "the file"),
                3 => {
                    let k = kept_folder();
                    compare_with_chosen(&p, k.is_dir().then_some(k), "the kept version")
                }
                4 => p.show_changes("other"),
                _ => p.show_changes("off"),
            }
        }

        #[unsafe(method(nextChange:))]
        fn next_change(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.go_change(true);
            }
        }

        #[unsafe(method(previousChange:))]
        fn previous_change(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.go_change(false);
            }
        }

        #[unsafe(method(takeBackChange:))]
        fn take_back_change(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.take_back_change();
            }
        }

        #[unsafe(method(showMarkList:))]
        fn show_mark_list(&self, _s: Option<&AnyObject>) {
            if let Some(p) = front() {
                p.show_marks(true);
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
                    p.as_ref().is_some_and(|p| !p.reading())
                }
                Some(a) if a == sel!(showChanges:) => {
                    let p = front();
                    let (label, tag) = (p.as_ref().and_then(|p| p.comparing()), i.tag());
                    on(match tag {
                        0 => label.as_deref() == Some("the file as opened"),
                        1 => label.as_deref() == Some("the last Git commit"),
                        4 => label.as_deref() == Some("the file before another program changed it"),
                        _ => false,
                    });
                    match tag {
                        4 => p.is_some_and(|p| p.has_other()),
                        5 => label.is_some(),
                        _ => p.is_some(),
                    }
                }
                Some(a) if [sel!(nextChange:), sel!(previousChange:)].contains(&a) => front().is_some_and(|p| p.change_count() > 0),
                Some(a) if a == sel!(takeBackChange:) => front().is_some_and(|p| p.change_count() > 0 && p.view.isEditable()),
                Some(a) if a == sel!(goBack:) => can_go(true),
                Some(a) if a == sel!(goForward:) => can_go(false),
                Some(a) if a == sel!(readOnly:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.read_only()));
                    p.is_some()
                }
                Some(a) if a == sel!(readingMode:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.reading()));
                    p.is_some()
                }
                Some(a) if a == sel!(lookClosely:) => front().is_some_and(|p| !p.view.drawings().0.is_empty()) || crate::zoom::showing(),
                Some(a) if a == sel!(presentSlides:) => {
                    on(crate::present::showing());
                    front().is_some()
                }
                Some(a) if a == sel!(exportFile:) => {
                    let what = i.representedObject().and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_default();
                    front().is_some() && (matches!(&*what, "pdf" | "pdf-slides" | "html" | "html-plain" | "png" | "marks-md") || catchword::pandoc::find().is_some())
                }
                Some(a) if [sel!(highlight:), sel!(addNote:), sel!(bookmark:), sel!(removeMark:), sel!(showMarkList:)].contains(&a) => front().is_some(),
                Some(a) if a == sel!(importFile:) => catchword::pandoc::find().is_some(),
                Some(a) if a == sel!(focusMode:) => {
                    on(crate::settings::on("Focus"));
                    true
                }
                Some(a) if a == sel!(onTop:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.window.level() != NSNormalWindowLevel));
                    p.is_some()
                }
                Some(a) if a == sel!(sideOutline:) => {
                    let p = front();
                    p.is_some_and(|p| !p.focused())
                }
                Some(a) if a == sel!(webPictures:) => {
                    let p = front();
                    on(p.as_ref().is_some_and(|p| p.view.core().web.get()));
                    p.is_some()
                }
                Some(a) if a == sel!(shareThis:) => {
                    let p = front();
                    crate::share::Shared::from_tag(i.tag()).is_some_and(|w| p.is_some_and(|p| p.can_share(w)))
                }
                Some(a) if a == sel!(installCommand:) => {
                    let installed = std::env::var_os("HOME").zip(command_script()).is_some_and(|(h, s)| catchword::cmdline::state(Path::new(&h), &s) == catchword::cmdline::State::Installed);
                    i.setTitle(&NSString::from_str(if installed { "Remove Command from Terminal" } else { "Install Command in Terminal…" }));
                    true
                }
                Some(a) if a == sel!(reopenClosed:) => CLOSED.with_borrow(|c| !c.is_empty()),
                Some(a) if a == sel!(reopenEncoding:) => {
                    let p = front().filter(|p| !p.is_draft());
                    let what = i.representedObject().and_then(|o| o.downcast::<NSString>().ok()).map(|w| w.to_string());
                    on(p.as_ref().is_some_and(|p| what.as_deref() == Some(p.encoding().name())));
                    p.is_some()
                }
                Some(a) if [sel!(renameFile:), sel!(moveFile:), sel!(duplicateFile:)].contains(&a) => front().is_some_and(|p| !p.is_draft()),
                Some(a) if a == sel!(linksHere:) => front().is_some_and(|p| !p.is_draft() && crate::settings::on("Wiki")),
                Some(a)
                    if [sel!(outline:), sel!(defaultSize:), sel!(countWords:), sel!(saveNow:), sel!(saveAs:), sel!(addPicture:), sel!(printFile:), sel!(closeAllTabs:), sel!(showInFinder:)].contains(&a) =>
                {
                    front().is_some()
                }
                _ => true,
            }
        }
    }
);

/// The front window's text is `step` sizes larger or smaller; `0` is the size windows have unless given their own.
/// Only that window changes, and it is its own from then on.
fn resize(step: isize) {
    if let Some(p) = front() {
        p.resize(step);
    }
}

/// Every window that has no size of its own takes this one, and new windows open at it.
pub fn set_default_size(size: f64) {
    settings().setDouble_forKey(size, ns_string!("TextSize"));
    for p in pages() {
        p.follow_size();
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
    add(&m, "About Catchword", sel!(about:), "");
    line(&m);
    add(&m, "Settings…", sel!(showSettings:), ",");
    add(&m, "Install Command in Terminal…", sel!(installCommand:), "");
    line(&m);
    add(&m, "Hide Catchword", sel!(hide:), "h");
    add(&m, "Hide Others", sel!(hideOtherApplications:), "h").setKeyEquivalentModifierMask(M::Command | M::Option);
    add(&m, "Show All", sel!(unhideAllApplications:), "");
    line(&m);
    add(&m, "Quit Catchword", sel!(terminate:), "q");
    bar.addItem(&i);

    let (i, m) = menu("File");
    add(&m, "New", sel!(newFile:), "n");
    add(&m, "New Window", sel!(newWindow:), "N");
    line(&m);
    add(&m, "Open…", sel!(openFile:), "o");
    add(&m, "Open Folder…", sel!(openFolder:), "o").setKeyEquivalentModifierMask(M::Command | M::Control);
    add(&m, "Open Quickly…", sel!(openQuickly:), "O");
    add(&m, "Open from Address…", sel!(openAddress:), "l").setKeyEquivalentModifierMask(M::Command | M::Option);
    let (ri, rm) = menu("Open Recent");
    rm.setDelegate(Some(ProtocolObject::from_ref(d)));
    m.addItem(&ri);
    add(&m, "Reopen Closed File", sel!(reopenClosed:), "T");
    line(&m);
    add(&m, "Close", sel!(performClose:), "w");
    add(&m, "Close Window", sel!(closeAllTabs:), "W");
    add(&m, "Close All", sel!(closeAll:), "w").setKeyEquivalentModifierMask(M::Command | M::Option);
    line(&m);
    add(&m, "Save", sel!(saveNow:), "s");
    add(&m, "Save As…", sel!(saveAs:), "S");
    add(&m, "Duplicate", sel!(duplicateFile:), "");
    add(&m, "Rename…", sel!(renameFile:), "");
    add(&m, "Move To…", sel!(moveFile:), "");
    line(&m);
    let (ci, cm) = menu("Reopen with Encoding");
    for e in catchword::encoding::ALL {
        let i = add(&cm, e.name(), sel!(reopenEncoding:), "");
        // SAFETY: a string, as `reopenEncoding:` expects.
        unsafe { i.setRepresentedObject(Some(&NSString::from_str(e.name()))) };
    }
    m.addItem(&ci);
    line(&m);
    add(&m, "Show in Finder", sel!(showInFinder:), "");
    add(&m, "Kept Versions", sel!(showKept:), "");
    line(&m);
    let (ei, em) = menu("Export");
    for (n, t) in [("PDF…", "pdf"), ("Slides as PDF…", "pdf-slides"), ("HTML…", "html"), ("HTML without Styles…", "html-plain"), ("Picture…", "png"), ("Marks as Markdown…", "marks-md")] {
        let i = add(&em, n, sel!(exportFile:), "");
        // SAFETY: a string, as `exportFile:` expects.
        unsafe { i.setRepresentedObject(Some(&NSString::from_str(t))) };
    }
    line(&em);
    for (n, t, _) in catchword::pandoc::OUT {
        let i = add(&em, &format!("{n}…"), sel!(exportFile:), "");
        // SAFETY: as above.
        unsafe { i.setRepresentedObject(Some(&NSString::from_str(t))) };
        i.setToolTip(Some(ns_string!("Through Pandoc, which has to be on this Mac")));
    }
    m.addItem(&ei);
    add(&m, "Import…", sel!(importFile:), "");
    let (si, sm) = menu("Share");
    for (what, title) in crate::share::Shared::ALL {
        add(&sm, title, sel!(shareThis:), "").setTag(what.tag());
    }
    m.addItem(&si);
    line(&m);
    add(&m, "Page Setup…", sel!(pageSetup:), "P");
    add(&m, "Margins, Header and Footer…", sel!(pageLayout:), "");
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
    add(&cm, "Code Block", sel!(copyCode:), "");
    add(&cm, "Table as CSV", sel!(copyCSV:), "");
    add(&cm, "Link to Heading", sel!(copyHeadingLink:), "");
    m.addItem(&ci);
    add(&m, "Paste as Plain Text", sel!(pastePlain:), "V");
    line(&m);
    add(&m, "Highlight", sel!(highlight:), "");
    add(&m, "Add Note…", sel!(addNote:), "");
    add(&m, "Bookmark", sel!(bookmark:), "");
    add(&m, "Remove Mark", sel!(removeMark:), "");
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
    let (ni, nm) = menu("Snippets");
    add(&nm, "Expand Snippet", sel!(expandSnippet:), "s").setKeyEquivalentModifierMask(M::Command | M::Control | M::Option);
    add(&nm, "Edit Snippets…", sel!(editSnippets:), "");
    m.addItem(&ni);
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
        // SAFETY: the app implements the action and lives as long as the menu.
        unsafe { i.setTarget(Some(d)) };
    }
    line(&fm);
    add(&fm, "Find with Pattern…", sel!(findPattern:), "f").setKeyEquivalentModifierMask(M::Command | M::Control | M::Option);
    add(&fm, "Next Pattern Match", sel!(findPatternNext:), "g").setKeyEquivalentModifierMask(M::Command | M::Control | M::Option);
    line(&fm);
    add(&fm, "Search in Folder…", sel!(sideSearch:), "F");
    add(&fm, "Broken Links…", sel!(brokenLinks:), "");
    add(&fm, "Links to This File…", sel!(linksHere:), "");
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
    let cc = M::Command | M::Control;
    add(&m, "Outline", sel!(sideOutline:), "1").setKeyEquivalentModifierMask(cc);
    add(&m, "Go to Heading", sel!(outline:), "j").setKeyEquivalentModifierMask(cc);
    add(&m, "Marks", sel!(showMarkList:), "2").setKeyEquivalentModifierMask(cc);
    add(&m, "Back", sel!(goBack:), "[").setKeyEquivalentModifierMask(cc);
    add(&m, "Forward", sel!(goForward:), "]").setKeyEquivalentModifierMask(cc);
    line(&m);
    let (ci, cm) = menu("Show Changes");
    for (n, t) in [("Since Opening", 0), ("Last Git Commit", 1), ("File…", 2), ("Kept Version…", 3), ("Before Another Program’s Change", 4)] {
        add(&cm, n, sel!(showChanges:), "").setTag(t);
    }
    line(&cm);
    add(&cm, "Hide Changes", sel!(showChanges:), "").setTag(5);
    m.addItem(&ci);
    let oc = M::Command | M::Option;
    add(&m, "Next Change", sel!(nextChange:), "\u{F701}").setKeyEquivalentModifierMask(oc);
    add(&m, "Previous Change", sel!(previousChange:), "\u{F700}").setKeyEquivalentModifierMask(oc);
    add(&m, "Take Back Change", sel!(takeBackChange:), "");
    line(&m);
    let (fi, fm) = menu("Folding");
    for (t, tag, k, mask) in [
        ("Fold", fold::HERE, "\u{F702}", oc),
        ("Unfold", fold::OPEN_HERE, "\u{F703}", oc),
        ("Fold All", fold::ALL, "\u{F702}", oc | M::Shift),
        ("Unfold All", fold::OPEN_ALL, "\u{F703}", oc | M::Shift),
    ] {
        let i = add(&fm, t, sel!(fold:), k);
        i.setKeyEquivalentModifierMask(mask);
        i.setTag(tag);
    }
    let (li, lm) = menu("Fold to Level");
    for n in 1..=6 {
        add(&lm, &format!("Heading {n}"), sel!(fold:), "").setTag(fold::LEVEL + n);
    }
    fm.addItem(&li);
    m.addItem(&fi);
    line(&m);
    add(&m, "Focus Mode", sel!(focusMode:), "\u{F70B}").setKeyEquivalentModifierMask(M::empty());
    add(&m, "Word Count", sel!(countWords:), "I");
    add(&m, "Show Markdown", sel!(showMarks:), "/");
    add(&m, "Read Only", sel!(readOnly:), "");
    add(&m, "Reading Mode", sel!(readingMode:), "r");
    add(&m, "Present", sel!(presentSlides:), "p").setKeyEquivalentModifierMask(M::Command | M::Option);
    add(&m, "Pictures from the Web", sel!(webPictures:), "");
    add(&m, "Look Closely", sel!(lookClosely:), "y").setKeyEquivalentModifierMask(M::Command | M::Option);
    line(&m);
    add(&m, "Larger Text", sel!(bigger:), "+");
    let same = add(&m, "Larger Text", sel!(bigger:), "=");
    same.setHidden(true);
    same.setAllowsKeyEquivalentWhenHidden(true);
    add(&m, "Smaller Text", sel!(smaller:), "-");
    add(&m, "Actual Size", sel!(actualSize:), "0").setKeyEquivalentModifierMask(M::Command | M::Shift);
    add(&m, "Make This Text Size the Usual", sel!(defaultSize:), "");
    line(&m);
    let (ai, am) = menu("Appearance");
    for (n, t) in ["Like the Mac", "Light", "Dark"].iter().enumerate() {
        add(&am, t, sel!(setLook:), "").setTag(n as isize);
    }
    m.addItem(&ai);
    line(&m);
    add(&m, "Keep on Top", sel!(onTop:), "");
    add(&m, "Enter Full Screen", sel!(toggleFullScreen:), "f").setKeyEquivalentModifierMask(M::Command | M::Control);
    bar.addItem(&i);

    let (i, m) = menu("Window");
    add(&m, "Minimize", sel!(performMiniaturize:), "m");
    add(&m, "Zoom", sel!(performZoom:), "");
    line(&m);
    add(&m, "Bring All to Front", sel!(arrangeInFront:), "");
    bar.addItem(&i);
    app.setWindowsMenu(Some(&m));

    // Help: the sample page, and the kinds of Markdown it shows one by one. The
    // Mac's search field in this menu finds them, and every other menu item.
    let (i, m) = menu("Help");
    add(&m, "Markdown Sample", sel!(showSample:), "?").setKeyEquivalentModifierMask(M::Command);
    line(&m);
    let sections = catchword::help::sections(catchword::help::SAMPLE);
    let section = |m: &NSMenu, title: &str, shown: &str| {
        let i = add(m, shown, sel!(showSample:), "");
        // SAFETY: a string, as `showSample:` expects.
        unsafe { i.setRepresentedObject(Some(&NSString::from_str(title))) };
    };
    for (title, shown) in catchword::help::FIRST {
        section(&m, title, shown);
    }
    let (ai, am) = menu("All Kinds of Markdown");
    for s in sections.iter().filter(|s| !catchword::help::FIRST.iter().any(|f| f.0 == s.title)) {
        section(&am, &s.title, &s.title);
    }
    m.addItem(&ai);
    bar.addItem(&i);
    app.setHelpMenu(Some(&m));
    app.setMainMenu(Some(&bar));
}

pub fn run() {
    let mtm = mtm();
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: a plain initialiser.
    let d: Retained<App> = unsafe { msg_send![App::alloc(mtm), init] };
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    // The provider of the Services in Info.plist: Open in Catchword, and New File with Selection.
    // SAFETY: `d` answers the messages the Services name, and lives as long as the app.
    unsafe { app.setServicesProvider(Some(&d)) };
    menus(&app, &d, mtm);
    app.run();
}
