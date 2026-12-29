//! Find > Find with Pattern…: find and replace with case, whole words and
//! regular expressions as switches. The matching is in `catchword::pattern`.

use crate::editor::TextView;
use catchword::pattern::{self, How};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::RefCell;

thread_local! {
    /// What was asked last time: the words, the replacement and the switches.
    static LAST: RefCell<(String, String, How)> = RefCell::default();
}

/// Selects the next match after the selection, or the one before it, going
/// round. False if there is none.
pub fn find(v: &TextView, query: &str, how: How, back: bool) -> Result<bool, String> {
    let re = pattern::compile(query, how)?;
    let text = v.whole().whole();
    let c = v.chosen();
    let from = pattern::byte_at(&text, c.start)..pattern::byte_at(&text, c.end);
    let Some(m) = pattern::next(&text, &re, from, back) else { return Ok(false) };
    let (a, z) = (pattern::units(&text, m.start), pattern::units(&text, m.end));
    v.reach(a..z);
    v.choose(a, z);
    Ok(true)
}

/// Replaces the match the selection holds, or finds the next one. False if
/// there is none to replace or to find.
pub fn replace(v: &TextView, query: &str, with: &str, how: How) -> Result<bool, String> {
    if !v.isEditable() {
        return Err("The file cannot be changed.".into());
    }
    let re = pattern::compile(query, how)?;
    let text = v.whole().whole();
    let c = v.chosen();
    let here = pattern::all(&text, &re).into_iter().find(|m| pattern::units(&text, m.start) == c.start && pattern::units(&text, m.end) == c.end);
    if let Some(m) = here {
        let new = pattern::one(&text, &re, m, with, how);
        let done = if v.is_long() { v.change(c.start..c.end, &new, Some("Replace")) } else { v.edit_here(NSRange::new(c.start, c.end - c.start), &new, Some("Replace")) };
        if !done {
            return Err("The file cannot be changed.".into());
        }
    }
    find(v, query, how, false)
}

/// Replaces every match as one change, so one Undo puts it all back. How
/// many there were.
pub fn replace_all(v: &TextView, query: &str, with: &str, how: How) -> Result<usize, String> {
    let re = pattern::compile(query, how)?;
    let text = v.whole().whole();
    let Some((r, new, n)) = pattern::replace_all(&text, &re, with, how) else { return Ok(0) };
    let (a, z) = (pattern::units(&text, r.start), pattern::units(&text, r.end));
    let done = if v.is_long() { v.change(a..z, &new, Some("Replace All")) } else { v.edit_here(NSRange::new(a, z - a), &new, Some("Replace All")) };
    if !done {
        return Err("The file cannot be changed.".into());
    }
    Ok(n)
}

/// Finds the next match of what was asked last, or asks if nothing was.
pub fn again(v: &TextView, mtm: MainThreadMarker) {
    let (query, _, how) = LAST.with_borrow(Clone::clone);
    if query.is_empty() || !matches!(find(v, &query, how, false), Ok(true)) {
        ask(v, mtm);
    }
}

/// Asks what to find and what it becomes, and does it. A pattern that is not
/// valid is told in words and asked again.
pub fn ask(v: &TextView, mtm: MainThreadMarker) {
    let (mut query, mut with, mut how) = LAST.with_borrow(Clone::clone);
    let mut note = String::new();
    loop {
        let a = NSAlert::new(mtm);
        a.setMessageText(ns_string!("Find with Pattern"));
        a.setInformativeText(&NSString::from_str(&note));
        if !note.is_empty() {
            a.setAlertStyle(NSAlertStyle::Warning);
        }
        a.addButtonWithTitle(ns_string!("Find Next"));
        a.addButtonWithTitle(ns_string!("Replace All"));
        a.addButtonWithTitle(ns_string!("Cancel"));
        let size = NSSize::new(360.0, 84.0);
        let pane = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::ZERO, size));
        let field = |s: &str, place: &NSString, y: f64| {
            let f = NSTextField::textFieldWithString(&NSString::from_str(s), mtm);
            f.setPlaceholderString(Some(place));
            f.setFrame(NSRect::new(NSPoint::new(0.0, y), NSSize::new(size.width, 24.0)));
            pane.addSubview(&f);
            f
        };
        let (fq, fw) = (field(&query, ns_string!("Find"), 60.0), field(&with, ns_string!("Replace with ($1 for a group)"), 30.0));
        let check = |t: &NSString, on: bool, x: f64, w: f64| -> Retained<NSButton> {
            // SAFETY: no target or action; only its state is read.
            let b = unsafe { NSButton::checkboxWithTitle_target_action(t, None, None, mtm) };
            b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            b.setFrame(NSRect::new(NSPoint::new(x, 0.0), NSSize::new(w, 20.0)));
            pane.addSubview(&b);
            b
        };
        let bc = check(ns_string!("Match Case"), how.case, 0.0, 100.0);
        let bw = check(ns_string!("Whole Words"), how.words, 104.0, 110.0);
        let br = check(ns_string!("Regular Expression"), how.regex, 218.0, 142.0);
        a.setAccessoryView(Some(&pane));
        a.window().setInitialFirstResponder(Some(&fq));
        let answer = a.runModal();
        query = fq.stringValue().to_string();
        with = fw.stringValue().to_string();
        how = How { case: bc.state() == NSControlStateValueOn, words: bw.state() == NSControlStateValueOn, regex: br.state() == NSControlStateValueOn };
        LAST.set((query.clone(), with.clone(), how));
        let done = if answer == NSAlertFirstButtonReturn {
            find(v, &query, how, false).map(|hit| (!hit).then(|| "Nothing matches.".to_owned()))
        } else if answer == NSAlertSecondButtonReturn {
            replace_all(v, &query, &with, how).map(|n| match n {
                0 => Some("Nothing matches.".to_owned()),
                _ => None,
            })
        } else {
            return;
        };
        match done {
            Ok(None) => return,
            Ok(Some(s)) | Err(s) => note = s,
        }
    }
}
