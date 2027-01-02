//! Share: the file, a PDF of it or the selected text, sent with the Mac's
//! share menu. What to share is chosen first, then the menu opens.

use crate::app;
use crate::window::Page;
use catchword::doc;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;
use std::path::PathBuf;

/// What can be shared, chosen before the share menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    /// The Markdown file.
    File,
    /// A PDF of the page, as File > Export > PDF makes it.
    Pdf,
    /// The selected text, as Markdown.
    Text,
}

impl Shared {
    pub const ALL: [(Shared, &'static str); 3] = [(Shared::File, "Markdown File"), (Shared::Pdf, "PDF"), (Shared::Text, "Selected Text")];

    pub fn tag(self) -> isize {
        Self::ALL.iter().position(|(s, _)| *s == self).unwrap_or(0) as isize
    }

    pub fn from_tag(t: isize) -> Option<Shared> {
        Self::ALL.get(usize::try_from(t).ok()?).map(|(s, _)| *s)
    }
}

/// What goes to the share menu.
#[derive(Debug, PartialEq, Eq)]
pub enum Item {
    File(PathBuf),
    Text(String),
}

thread_local! {
    /// The open menu, kept until the next one.
    static PICKER: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
}

/// A new folder for what is about to be shared. Folders older than a day are removed.
fn share_dir() -> std::io::Result<PathBuf> {
    let root = std::env::temp_dir().join("Catchword Share");
    std::fs::create_dir_all(&root)?;
    let now = std::time::SystemTime::now();
    for e in std::fs::read_dir(&root)?.flatten() {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d.as_secs() > 86_400)) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let stamp = now.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = root.join(format!("{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A name that is safe to give a file: no folder marks.
fn safe(name: &str) -> String {
    let n: String = name.chars().map(|c| if matches!(c, '/' | ':' | '\0') { '-' } else { c }).collect();
    let n = n.trim().trim_start_matches('.').to_owned();
    if n.is_empty() { "Untitled".into() } else { n }
}

impl Page {
    /// What to send for `what`, or why there is nothing to send.
    pub fn share_item(&self, what: Shared) -> Result<Item, String> {
        self.view.finish_composing();
        let said = |e: std::io::Error| format!("{}.", crate::window::explain(&e));
        let stem = if self.is_draft() { self.first_words() } else { self.path().file_stem().unwrap_or_default().to_string_lossy().into_owned() };
        match what {
            Shared::File => {
                let text = self.view.whole().whole();
                // A file as it is on disk goes as it is. One with changes not yet
                // saved, or without a name, goes as a copy of the text you see.
                if !self.is_draft() && !self.doc.borrow().dirty(&text) {
                    return Ok(Item::File(self.path()));
                }
                let name = if self.is_draft() { format!("{}.md", safe(&stem)) } else { safe(&self.path().file_name().unwrap_or_default().to_string_lossy()) };
                let to = share_dir().map_err(said)?.join(name);
                doc::write_new(&to, text.as_bytes(), true).map_err(said)?;
                Ok(Item::File(to))
            }
            Shared::Pdf => {
                let to = share_dir().map_err(said)?.join(format!("{}.pdf", safe(&stem)));
                self.pdf(&to).map_err(said)?;
                Ok(Item::File(to))
            }
            Shared::Text => {
                let t = self.view.selected_markdown();
                if t.trim().is_empty() { Err("Select some text first, then share it.".into()) } else { Ok(Item::Text(t)) }
            }
        }
    }

    /// Whether there is something to share as `what`.
    pub fn can_share(&self, what: Shared) -> bool {
        what != Shared::Text || self.view.selected().length > 0
    }

    /// Opens the share menu for `what`, from the Share button, or from the top of the window.
    pub fn share(&self, what: Shared) {
        let item = match self.share_item(what) {
            Ok(i) => i,
            Err(e) => return app::alert("It can’t be shared.", &e),
        };
        if cfg!(feature = "dev") {
            println!("SHARE {item:?}");
        }
        let obj: Retained<AnyObject> = match &item {
            Item::File(p) => {
                // SAFETY: an NSURL is an object, as the array wants.
                unsafe { Retained::cast_unchecked(NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))) }
            }
            // SAFETY: as above.
            Item::Text(t) => unsafe { Retained::cast_unchecked(NSString::from_str(t)) },
        };
        let items = NSArray::from_retained_slice(&[obj]);
        // SAFETY: the designated initialiser, given an array of objects.
        let picker = unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
        let (view, rect) = self.share_anchor();
        picker.showRelativeToRect_ofView_preferredEdge(rect, &view, NSRectEdge::MinY);
        PICKER.with_borrow_mut(|p| *p = Some(picker));
    }

    /// The Share button, or the top right of the page when that is hidden.
    fn share_anchor(&self) -> (Retained<NSView>, NSRect) {
        if self.share_button().window().is_some() && !self.window.titlebarAccessoryViewControllers().iter().any(|a| a.isHidden()) {
            let b = self.share_button();
            let r = b.bounds();
            return (b.into_super().into_super(), r);
        }
        let v = self.window.contentView().expect("a window has a content view");
        let b = v.bounds();
        (v, NSRect::new(NSPoint::new(b.size.width - 40.0, b.size.height - 1.0), NSSize::new(1.0, 1.0)))
    }

    /// Asks what to share, at the Share button: the menu the button opens.
    pub fn choose_share(&self) {
        let m = NSMenu::new(self.view.mtm());
        for (s, title) in Shared::ALL {
            let i = NSMenuItem::new(self.view.mtm());
            i.setTitle(&NSString::from_str(title));
            i.setTag(s.tag());
            // SAFETY: the app answers `shareThis:`, found through the responder chain as for the menu bar.
            unsafe { i.setAction(Some(objc2::sel!(shareThis:))) };
            m.addItem(&i);
        }
        let b = self.share_button();
        m.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, b.bounds().size.height + 2.0), Some(&b));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formats_are_chosen_by_number() {
        for (s, _) in Shared::ALL {
            assert_eq!(Shared::from_tag(s.tag()), Some(s));
        }
        assert_eq!(Shared::from_tag(-1), None);
        assert_eq!(Shared::from_tag(3), None);
    }

    #[test]
    fn a_name_has_no_folder_marks() {
        assert_eq!(safe("a/b:c.md"), "a-b-c.md");
        assert_eq!(safe(".hidden"), "hidden");
        assert_eq!(safe("  "), "Untitled");
    }
}
