//! Catchword's own tab bar, in place of the Mac's. The Mac still groups the
//! windows into tabs, so Control-Tab, Show Previous and Next Tab, Move Tab to
//! New Window and Merge All Windows work as before; only its bar is never
//! shown. A strip of tabs under the title shows when a window holds two or
//! more files, and a plus in the title bar is always there, outside Focus.

use crate::theme::{TEXT, colors, font};
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::time::Instant;

pub const HEIGHT: f64 = 28.0;
/// The holder of the plus in the title bar.
pub const PLUS_WIDTH: f64 = 28.0;

/// What shows of the tabs.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Shown {
    /// The strip of tabs under the title.
    pub strip: bool,
    /// The plus in the title bar, for a new tab.
    pub plus: bool,
}

/// One tab has nothing to switch to, so its strip goes, but a new tab is
/// always one press away. Focus leaves only the text.
pub fn shown(tabs: usize, focus: bool) -> Shown {
    Shown { strip: !focus && tabs >= 2, plus: !focus }
}

/// How long the Mac's bar takes to go; until then it still reads as shown,
/// and asking again would bring it back.
const SETTLE: f64 = 0.6;

thread_local! {
    /// Groups of tabs whose Mac bar was asked to go, when, and how often in a
    /// row it was found still there.
    static ASKED: RefCell<Vec<(Weak<NSWindowTabGroup>, Instant, u32)>> = const { RefCell::new(Vec::new()) };
}

/// Hides the Mac's own tab bar of a group whenever it shows: after View > Show
/// Tab Bar, a new tab or a merge too. It is looked at again once the bar has
/// had time to go; later tries come with the next change to the tabs.
fn put_away(group: &NSWindowTabGroup, window: &NSWindow) {
    // An app in the back may not change it; the next window to become key asks again.
    if !NSApplication::sharedApplication(window.mtm()).isActive() {
        return;
    }
    let tries = ASKED.with_borrow_mut(|v| {
        v.retain(|(g, ..)| g.load().is_some());
        let at = v.iter().position(|(g, ..)| g.load().is_some_and(|g| std::ptr::eq(&*g, group)));
        match at {
            Some(n) if v[n].1.elapsed().as_secs_f64() < SETTLE => None,
            Some(n) => {
                v[n].1 = Instant::now();
                v[n].2 += 1;
                Some(v[n].2)
            }
            None => {
                v.push((Weak::from(group), Instant::now(), 1));
                Some(1)
            }
        }
    });
    let Some(tries) = tries else { return };
    // Only the tab in front can take its group's bar away.
    group.selectedWindow().as_deref().unwrap_or(window).toggleTabBar(None);
    if tries == 1 {
        crate::window::later(SETTLE + 0.1, || crate::app::pages().iter().for_each(|p| p.retab()));
    }
}

/// The Mac's bar of this group is gone: the next time it shows is a new start.
fn gone(group: &NSWindowTabGroup) {
    ASKED.with_borrow_mut(|v| v.retain(|(g, ..)| g.load().is_some_and(|g| !std::ptr::eq(&*g, group))));
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWTabs"]
    #[ivars = Cell<usize>]
    /// The strip: one part per file in the window's group of tabs.
    pub struct Strip;

    impl Strip {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let c = colors();
            let b = self.bounds();
            c.paper.setFill();
            NSRectFill(b);
            if let Some(row) = self.row()
                && let Some(t) = row.arrangedSubviews().iter().nth(self.ivars().get())
            {
                c.wash.setFill();
                NSRectFill(self.convertRect_fromView(t.bounds(), Some(&t)));
            }
            c.line.setFill();
            NSRectFill(NSRect::new(NSPoint::ZERO, NSSize::new(b.size.width, 1.0)));
        }

        /// A tab was pressed: its window comes to the front of the group.
        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSButton) {
            if let Some(w) = self.tab(sender.tag()) {
                w.makeKeyAndOrderFront(None);
            }
        }

        /// Its close button: the same as Close in the File menu.
        #[unsafe(method(shut:))]
        fn shut(&self, sender: &NSButton) {
            if let Some(w) = self.tab(sender.tag()) {
                w.performClose(None);
            }
        }
    }
);

impl Strip {
    fn new(mtm: MainThreadMarker) -> Retained<Strip> {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(400.0, HEIGHT));
        // SAFETY: the designated initialiser of the superclass.
        let s: Retained<Strip> = unsafe { msg_send![super(Strip::alloc(mtm).set_ivars(Cell::new(0))), initWithFrame: frame] };
        let row = NSStackView::new(mtm);
        row.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        row.setDistribution(NSStackViewDistribution::FillEqually);
        row.setSpacing(0.0);
        row.setFrame(NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(frame.size.width, HEIGHT - 1.0)));
        row.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        s.addSubview(&row);
        s
    }

    fn row(&self) -> Option<Retained<NSStackView>> {
        self.subviews().iter().find_map(|v| v.downcast::<NSStackView>().ok())
    }

    fn tab(&self, n: isize) -> Option<Retained<NSWindow>> {
        let group = self.window()?.tabGroup()?;
        let all = group.windows();
        usize::try_from(n).ok().filter(|&n| n < all.len()).map(|n| all.objectAtIndex(n))
    }

    /// Lays out a part for each window of the group, in its order.
    fn fill(&self, windows: &[Retained<NSWindow>], selected: usize) {
        let Some(row) = self.row() else { return };
        for v in row.arrangedSubviews().iter() {
            row.removeArrangedSubview(&v);
            v.removeFromSuperview();
        }
        let mtm = self.mtm();
        let c = colors();
        for (n, w) in windows.iter().enumerate() {
            let tag = n as isize;
            // SAFETY: the strip outlives its buttons and takes a button as sender.
            let close = unsafe { NSButton::buttonWithTitle_target_action(ns_string!("\u{00d7}"), Some(self), Some(sel!(shut:)), mtm) };
            close.setBordered(false);
            close.setTag(tag);
            close.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            close.setContentTintColor(Some(&c.soft));
            close.setToolTip(Some(ns_string!("Close Tab")));
            // SAFETY: as above.
            let title = unsafe { NSButton::buttonWithTitle_target_action(&w.title(), Some(self), Some(sel!(pick:)), mtm) };
            title.setBordered(false);
            title.setTag(tag);
            title.setFont(Some(&font(12.0, TEXT)));
            title.setContentTintColor(Some(if n == selected { &c.ink } else { &c.soft }));
            title.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
            title.setContentCompressionResistancePriority_forOrientation(1.0, NSLayoutConstraintOrientation::Horizontal);
            let views = NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(close)), Retained::into_super(Retained::into_super(title))]);
            let part = NSStackView::stackViewWithViews(&views, mtm);
            part.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
            part.setSpacing(2.0);
            part.setEdgeInsets(NSEdgeInsets { top: 0.0, left: 8.0, bottom: 0.0, right: 12.0 });
            row.addArrangedSubview(&part);
        }
        self.ivars().set(selected);
        self.setNeedsDisplay(true);
    }
}

/// The strip under the title and the plus beside the outline button, made for
/// one window.
pub struct Bar {
    strip: Retained<Strip>,
    under: Retained<NSTitlebarAccessoryViewController>,
    plus: Retained<NSTitlebarAccessoryViewController>,
}

impl Bar {
    pub fn add(mtm: MainThreadMarker, window: &NSWindow) -> Bar {
        let strip = Strip::new(mtm);
        let under = NSTitlebarAccessoryViewController::new(mtm);
        under.setView(&strip);
        under.setLayoutAttribute(NSLayoutAttribute::Bottom);
        under.setHidden(true);
        window.addTitlebarAccessoryViewController(&under);

        let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("plus"), Some(ns_string!("New Tab")));
        // SAFETY: nil target: the plus asks the app, as New Tab in the File menu does.
        let button = unsafe {
            match &symbol {
                Some(i) => NSButton::buttonWithImage_target_action(i, None, Some(sel!(newWindowForTab:)), mtm),
                None => NSButton::buttonWithTitle_target_action(ns_string!("+"), None, Some(sel!(newWindowForTab:)), mtm),
            }
        };
        button.setBordered(false);
        button.setContentTintColor(Some(&colors().soft));
        button.setToolTip(Some(ns_string!("New Tab")));
        button.setFrame(NSRect::new(NSPoint::new(2.0, 2.0), NSSize::new(24.0, 24.0)));
        let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, NSSize::new(PLUS_WIDTH, 28.0)));
        holder.addSubview(&button);
        let plus = NSTitlebarAccessoryViewController::new(mtm);
        plus.setView(&holder);
        plus.setLayoutAttribute(NSLayoutAttribute::Right);
        window.addTitlebarAccessoryViewController(&plus);
        Bar { strip, under, plus }
    }

    /// Brings the strip in line with the window's group and Focus. The Mac's
    /// own bar is put away whenever it comes back.
    pub fn update(&self, window: &NSWindow, focus: bool) -> Shown {
        let group = window.tabGroup();
        match &group {
            Some(g) if g.isTabBarVisible() => put_away(g, window),
            Some(g) => gone(g),
            None => {}
        }
        let windows: Vec<Retained<NSWindow>> = group.as_ref().map_or_else(Vec::new, |g| g.windows().to_vec());
        let selected = group.as_ref().and_then(|g| g.selectedWindow()).and_then(|s| windows.iter().position(|w| *w == s)).unwrap_or(0);
        let s = shown(windows.len().max(1), focus);
        if s.strip {
            self.strip.fill(&windows, selected);
        }

        self.under.setHidden(!s.strip);
        self.plus.setHidden(!s.plus);
        s
    }

    /// What really shows now.
    pub fn state(&self) -> Shown {
        Shown { strip: !self.under.isHidden(), plus: !self.plus.isHidden() }
    }

    /// One of the two accessories this bar put in the title bar.
    pub fn owns(&self, a: &NSTitlebarAccessoryViewController) -> bool {
        std::ptr::eq(a, &*self.plus) || std::ptr::eq(a, &*self.under)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_tab_hides_the_strip_but_keeps_the_plus() {
        assert_eq!(shown(1, false), Shown { strip: false, plus: true });
    }

    #[test]
    fn two_or_more_tabs_show_the_strip_and_the_plus() {
        assert_eq!(shown(2, false), Shown { strip: true, plus: true });
        assert_eq!(shown(7, false), Shown { strip: true, plus: true });
    }

    #[test]
    fn focus_hides_both_for_any_number_of_tabs() {
        for n in [1, 2, 5] {
            assert_eq!(shown(n, true), Shown { strip: false, plus: false });
        }
    }
}
