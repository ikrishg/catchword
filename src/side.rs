//! The sidebar: files of a folder, the outline, or a search. It is hidden until
//! asked for.

use crate::app;
use crate::theme::{self, colors};
use crate::window::Page;
use catchword::find;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Weak;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Files,
    Outline,
    Search,
}

const PARTS: [(Show, &str); 3] = [(Show::Files, "Files"), (Show::Outline, "Outline"), (Show::Search, "Search")];

/// The strip of parts along the top.
const BAR: f64 = 34.0;

/// How far down the list starts: below the strip, and below the field when searching.
fn list_top(what: Show) -> f64 {
    if what == Show::Search { BAR + 38.0 } else { BAR }
}

/// How a heading is set, by how deep it sits: size, bold, soft. The top ones
/// lead; each level under them is smaller, and the deepest go soft.
fn heading_face(depth: isize) -> (f64, bool, bool) {
    match depth {
        0 => (14.0, true, false),
        1 => (13.0, false, false),
        _ => (12.5, false, true),
    }
}

pub struct NodeIvars {
    title: String,
    path: Option<PathBuf>,
    folder: bool,
    /// A heading's place, or a line of a file.
    at: Option<usize>,
    kids: OnceCell<Vec<Retained<Node>>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWNode"]
    #[ivars = NodeIvars]
    pub struct Node;

    unsafe impl NSObjectProtocol for Node {}
);

impl Node {
    fn new(mtm: MainThreadMarker, title: String, path: Option<PathBuf>, folder: bool, at: Option<usize>) -> Retained<Node> {
        let n = Node::alloc(mtm).set_ivars(NodeIvars { title, path, folder, at, kids: OnceCell::new() });
        // SAFETY: a plain initialiser of the superclass.
        unsafe { msg_send![super(n), init] }
    }

    /// A folder is read when it is opened, not before.
    fn kids(&self) -> &[Retained<Node>] {
        let i = self.ivars();
        i.kids.get_or_init(|| match (&i.path, i.folder) {
            (Some(p), true) => files(self.mtm(), p),
            _ => Vec::new(),
        })
    }
}

fn files(mtm: MainThreadMarker, dir: &Path) -> Vec<Retained<Node>> {
    find::list(dir)
        .into_iter()
        .map(|(p, folder)| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Node::new(mtm, name, Some(p), folder, None)
        })
        .collect()
}

define_class!(
    // SAFETY: NSTableRowView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSTableRowView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWRow"]
    struct Row;

    /// The row in front has the page's own selection colour, not the
    /// system's loud bar.
    impl Row {
        #[unsafe(method(drawBackgroundInRect:))]
        fn ground(&self, _r: NSRect) {
            if !self.isSelected() {
                return;
            }
            // What shows of the row: the list may be wider than its view.
            let b = self.visibleRect();
            let r = NSRect::new(NSPoint::new(b.origin.x + 8.0, 1.0), NSSize::new((b.size.width - 16.0).max(0.0), self.bounds().size.height - 2.0));
            colors().select.setFill();
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 4.0, 4.0).fill();
        }

        #[unsafe(method(drawSelectionInRect:))]
        fn selection(&self, _r: NSRect) {}

        #[unsafe(method(setSelected:))]
        fn set_selected(&self, on: bool) {
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), setSelected: on] };
            self.setNeedsDisplay(true);
        }
    }
);

pub struct Ivars {
    page: Weak<Page>,
    list: Retained<NSOutlineView>,
    field: Retained<NSSearchField>,
    /// Under the field when a search has found nothing.
    none: Retained<NSTextField>,
    /// Files, Outline and Search, along the top.
    parts: Retained<NSSegmentedControl>,
    roots: RefCell<Vec<Retained<Node>>>,
    show: Cell<Show>,
    /// A search that has been overtaken stops when this moves on.
    turn: Arc<AtomicUsize>,
    /// The search whose results the list holds.
    shown: Cell<usize>,
}

define_class!(
    // SAFETY: NSView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWSide"]
    #[ivars = Ivars]
    pub struct Side;

    unsafe impl NSObjectProtocol for Side {}

    unsafe impl NSOutlineViewDataSource for Side {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn count(&self, _o: &NSOutlineView, item: Option<&AnyObject>) -> isize {
            match item.and_then(|i| i.downcast_ref::<Node>()) {
                Some(n) => n.kids().len() as isize,
                None => self.ivars().roots.borrow().len() as isize,
            }
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _o: &NSOutlineView, i: isize, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let n = match item.and_then(|i| i.downcast_ref::<Node>()) {
                Some(n) => n.kids()[i as usize].clone(),
                None => self.ivars().roots.borrow()[i as usize].clone(),
            };
            Retained::into_super(Retained::into_super(n))
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn expandable(&self, _o: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Node>().is_some_and(|n| n.ivars().folder || n.ivars().kids.get().is_some_and(|k| !k.is_empty()))
        }
    }

    unsafe impl NSControlTextEditingDelegate for Side {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, _n: &NSNotification) {
            self.search();
        }
    }

    unsafe impl NSTextFieldDelegate for Side {}
    unsafe impl NSSearchFieldDelegate for Side {}

    unsafe impl NSOutlineViewDelegate for Side {
        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn cell(&self, _o: &NSOutlineView, _c: Option<&NSTableColumn>, item: &AnyObject) -> Option<Retained<NSView>> {
            let n = item.downcast_ref::<Node>().map(|n| n.ivars());
            let t = NSTextField::labelWithString(&NSString::from_str(n.map_or("", |n| &n.title)), self.mtm());
            t.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            let show = self.ivars().show.get();
            let (font, soft) = match show {
                // Headings in the page's own type, each level a step down.
                Show::Outline => {
                    let (size, bold, soft) = heading_face(
                        // SAFETY: the item came from this list.
                        unsafe { _o.levelForItem(Some(item)) },
                    );
                    (theme::font(size, theme::Face { bold, ..theme::TEXT }), soft)
                }
                // A line found under its file, in the type of the page.
                Show::Search if n.is_some_and(|n| n.at.is_some()) => (theme::font(12.5, theme::TEXT), true),
                // SAFETY: the weights are constants exported by AppKit.
                Show::Search => (NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightSemibold }), false),
                // SAFETY: as above.
                Show::Files if n.is_some_and(|n| n.folder) => (NSFont::systemFontOfSize_weight(12.5, unsafe { NSFontWeightMedium }), true),
                Show::Files => (NSFont::systemFontOfSize(12.5), false),
            };
            t.setFont(Some(&font));
            // A folded heading ends in an ellipsis, as there is no arrow to show it.
            // SAFETY: the item came from this list.
            if show == Show::Outline && n.is_some_and(|n| n.kids.get().is_some_and(|k| !k.is_empty())) && !unsafe { _o.isItemExpanded(Some(item)) } {
                t.setStringValue(&NSString::from_str(&format!("{} …", n.map_or("", |n| &n.title))));
            }
            let c = colors();
            t.setTextColor(Some(if soft { &c.soft } else { &c.ink }));
            // Held in the middle of the row at any height and width.
            let holder = NSView::initWithFrame(NSView::alloc(self.mtm()), NSRect::new(NSPoint::ZERO, NSSize::new(200.0, 24.0)));
            t.setFrame(NSRect::new(NSPoint::new(0.0, 3.0), NSSize::new(200.0, 17.0)));
            t.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin | NSAutoresizingMaskOptions::ViewMaxYMargin);
            holder.addSubview(&t);
            Some(holder)
        }

        /// Left and Right arrow still fold and open a heading; its row is drawn
        /// again so the mark of a folded one shows.
        #[unsafe(method(outlineViewItemDidCollapse:))]
        fn folded(&self, n: &NSNotification) {
            self.redraw_item(n);
        }

        #[unsafe(method(outlineViewItemDidExpand:))]
        fn opened(&self, n: &NSNotification) {
            self.redraw_item(n);
        }

        /// Headings sit indented by level, with no arrows beside them.
        #[unsafe(method(outlineView:shouldShowOutlineCellForItem:))]
        fn arrow(&self, _o: &NSOutlineView, _i: &AnyObject) -> bool {
            self.ivars().show.get() != Show::Outline
        }

        #[unsafe(method(outlineView:heightOfRowByItem:))]
        fn height(&self, o: &NSOutlineView, item: &AnyObject) -> f64 {
            // The top headings get a little more air above them.
            // SAFETY: the item came from this list.
            if self.ivars().show.get() == Show::Outline && unsafe { o.levelForItem(Some(item)) } == 0 { 30.0 } else { 24.0 }
        }

        #[unsafe(method_id(outlineView:rowViewForItem:))]
        fn row_view(&self, _o: &NSOutlineView, _i: &AnyObject) -> Option<Retained<NSTableRowView>> {
            // SAFETY: a plain initialiser of the superclass.
            let r: Retained<Row> = unsafe { msg_send![Row::alloc(self.mtm()), init] };
            Some(Retained::into_super(r))
        }
    }

    impl Side {
        #[unsafe(method(part:))]
        fn part(&self, s: Option<&AnyObject>) {
            let k = s.and_then(|s| s.downcast_ref::<NSSegmentedControl>()).map_or(0, |b| b.selectedSegment());
            if let (Some(p), Some((what, _))) = (self.ivars().page.upgrade(), PARTS.get(k as usize)) {
                p.show_side(*what, false);
            }
        }

        #[unsafe(method(pick:))]
        fn pick(&self, _s: Option<&AnyObject>) {
            let list = &self.ivars().list;
            self.go(list.clickedRow());
        }

        #[unsafe(method(newHere:))]
        fn new_here(&self, _s: Option<&AnyObject>) {
            let dir = self.target().map(|p| if p.is_dir() { p } else { p.parent().map(Path::to_owned).unwrap_or(p) }).or_else(app::folder);
            if let Some(d) = dir {
                app::make_in(&d);
                self.refresh();
            }
        }

        #[unsafe(method(renameThis:))]
        fn rename_this(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target() {
                app::rename(&p);
                self.refresh();
            }
        }

        #[unsafe(method(copyThis:))]
        fn copy_this(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target() {
                app::copy_file(&p);
                self.refresh();
            }
        }

        #[unsafe(method(trashThis:))]
        fn trash_this(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target() {
                app::trash(&p);
                self.refresh();
            }
        }

        #[unsafe(method(revealThis:))]
        fn reveal_this(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target() {
                let u = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
                NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[u]));
            }
        }

        #[unsafe(method(copyPath:))]
        fn copy_path(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target() {
                let b = crate::commands::board();
                b.clearContents();
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&NSString::from_str(&p.to_string_lossy()), unsafe { NSPasteboardTypeString });
            }
        }

        #[unsafe(method(tabThis:))]
        fn tab_this(&self, _s: Option<&AnyObject>) {
            if let Some(p) = self.target().filter(|p| p.is_file()) {
                app::open_at(&p, app::Place::Window);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _r: NSRect) {
            let c = colors();
            let b = self.bounds();
            c.paper.setFill();
            NSRectFill(b);
            c.wash.setFill();
            NSRectFillUsingOperation(b, NSCompositingOperation::SourceOver);
            // A hairline where the page ends, and one under the strip of parts.
            c.line.setFill();
            NSRectFill(NSRect::new(NSPoint::ZERO, NSSize::new(1.0, b.size.height)));
            NSRectFill(NSRect::new(NSPoint::new(1.0, b.size.height - BAR), NSSize::new(b.size.width - 1.0, 1.0)));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            // Return opens what is selected in the list.
            if e.charactersIgnoringModifiers().is_some_and(|c| c.to_string() == "\r") {
                self.go(self.ivars().list.selectedRow());
                return;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), keyDown: e] }
        }
    }
);

impl Side {
    pub fn new(mtm: MainThreadMarker, page: Weak<Page>, frame: NSRect) -> Retained<Side> {
        let list = NSOutlineView::new(mtm);
        let field = NSSearchField::new(mtm);
        let none = NSTextField::labelWithString(ns_string!("No results"), mtm);
        let labels: Vec<Retained<NSString>> = PARTS.iter().map(|(_, t)| NSString::from_str(t)).collect();
        // SAFETY: the target is set once the view exists.
        let parts = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(&NSArray::from_retained_slice(&labels), NSSegmentSwitchTracking::SelectOne, None, Some(sel!(part:)), mtm)
        };
        parts.setControlSize(NSControlSize::Small);
        parts.setSegmentDistribution(NSSegmentDistribution::FillEqually);
        let s = Side::alloc(mtm).set_ivars(Ivars {
            page,
            list: list.clone(),
            field: field.clone(),
            none: none.clone(),
            parts: parts.clone(),
            roots: RefCell::default(),
            show: Cell::new(Show::Files),
            turn: Arc::default(),
            shown: Cell::new(0),
        });
        // SAFETY: the designated initialiser.
        let s: Retained<Side> = unsafe { msg_send![super(s), initWithFrame: frame] };
        let col = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("name"));
        list.addTableColumn(&col);
        // SAFETY: the view implements what the list asks of it and holds the list.
        unsafe {
            list.setOutlineTableColumn(Some(&col));
            list.setDataSource(Some(ProtocolObject::from_ref(&*s)));
            NSOutlineView::setDelegate(&list, Some(ProtocolObject::from_ref(&*s)));
            list.setTarget(Some(&s));
            list.setAction(Some(sel!(pick:)));
        }
        col.setWidth(frame.size.width - 30.0);
        col.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
        list.setHeaderView(None);
        list.setBackgroundColor(&NSColor::clearColor());
        list.setStyle(NSTableViewStyle::Plain);
        list.setGridStyleMask(NSTableViewGridLineStyle::GridNone);
        list.setIntercellSpacing(NSSize::new(0.0, 0.0));
        list.setSelectionHighlightStyle(NSTableViewSelectionHighlightStyle::None);
        list.setRowHeight(24.0);
        list.setIndentationPerLevel(14.0);
        list.setFloatsGroupRows(false);
        list.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle);
        let m = NSMenu::new(mtm);
        for (t, a) in [
            ("New File", Some(sel!(newHere:))),
            ("Open in New Tab", Some(sel!(tabThis:))),
            ("-", None),
            ("Rename…", Some(sel!(renameThis:))),
            ("Duplicate", Some(sel!(copyThis:))),
            ("Move to Bin", Some(sel!(trashThis:))),
            ("-", None),
            ("Copy Path", Some(sel!(copyPath:))),
            ("Show in Finder", Some(sel!(revealThis:))),
        ] {
            if a.is_none() {
                m.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            // SAFETY: the view implements these and holds the menu.
            unsafe { m.addItemWithTitle_action_keyEquivalent(&NSString::from_str(t), a, ns_string!("")).setTarget(Some(&s)) };
        }
        // SAFETY: as above.
        unsafe { list.setMenu(Some(&m)) };
        // SAFETY: as above.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*s))) };
        field.setControlSize(NSControlSize::Regular);
        let (w, h) = (frame.size.width, frame.size.height);
        use NSAutoresizingMaskOptions as R;
        // SAFETY: the view implements the action and holds the control.
        unsafe { parts.setTarget(Some(&s)) };
        parts.setFrame(NSRect::new(NSPoint::new(12.0, h - BAR + 6.0), NSSize::new(w - 24.0, BAR - 12.0)));
        parts.setAutoresizingMask(R::ViewWidthSizable | R::ViewMinYMargin);
        s.addSubview(&parts);
        field.setFrame(NSRect::new(NSPoint::new(12.0, h - BAR - 32.0), NSSize::new(w - 24.0, 24.0)));
        field.setAutoresizingMask(R::ViewWidthSizable | R::ViewMinYMargin);
        field.setFocusRingType(NSFocusRingType::None);
        s.addSubview(&field);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::new(1.0, 0.0), NSSize::new(w - 1.0, h - BAR)));
        scroll.setAutoresizingMask(R::ViewWidthSizable | R::ViewHeightSizable);
        scroll.setHasVerticalScroller(true);
        scroll.setHasHorizontalScroller(false);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&list));
        s.addSubview(&scroll);
        none.setTextColor(Some(&colors().soft));
        none.setFont(Some(&theme::font(13.0, theme::Face { italic: true, ..theme::TEXT })));
        none.setFrame(NSRect::new(NSPoint::new(16.0, h - BAR - 26.0), NSSize::new(w - 32.0, 18.0)));
        none.setAutoresizingMask(R::ViewWidthSizable | R::ViewMinYMargin);
        none.setHidden(true);
        s.addSubview(&none);
        list.sizeLastColumnToFit();
        s
    }

    pub fn showing(&self) -> Show {
        self.ivars().show.get()
    }

    pub fn show(&self, what: Show) {
        let i = self.ivars();
        i.show.set(what);
        i.turn.fetch_add(1, Ordering::Relaxed);
        i.field.setHidden(what != Show::Search);
        i.none.setHidden(true);
        let b = self.bounds().size;
        if let Some(sc) = i.list.enclosingScrollView() {
            sc.setFrame(NSRect::new(NSPoint::new(1.0, 0.0), NSSize::new(b.width - 1.0, b.height - list_top(what))));
        }
        i.list.sizeLastColumnToFit();
        let none_y = b.height - list_top(what) - 26.0;
        i.none.setFrameOrigin(NSPoint::new(16.0, none_y));
        self.mark_part();
        self.refresh();
        if what == Show::Search
            && let Some(w) = self.window()
        {
            w.makeFirstResponder(Some(&i.field));
        }
        // Arrow keys and Return reach the headings.
        if what == Show::Outline
            && let Some(w) = self.window()
        {
            w.makeFirstResponder(Some(&i.list));
        }
    }

    fn redraw_item(&self, n: &NSNotification) {
        if self.ivars().show.get() != Show::Outline {
            return;
        }
        // SAFETY: AppKit gives the item under this key, and it came from this list.
        unsafe {
            if let Some(item) = n.userInfo().and_then(|u| u.objectForKey(ns_string!("NSObject"))) {
                self.ivars().list.reloadItem(Some(&item));
            }
        }
    }

    /// The part in front is the one chosen in the control.
    fn mark_part(&self) {
        let i = self.ivars();
        if let Some(k) = PARTS.iter().position(|p| p.0 == i.show.get()) {
            i.parts.setSelectedSegment(k as isize);
        }
        self.setNeedsDisplay(true);
    }

    /// Reads the folder or the outline again; open folders stay open.
    pub fn refresh(&self) {
        let i = self.ivars();
        let mtm = self.mtm();
        match i.show.get() {
            Show::Search => return self.search(),
            Show::Files => {
                let open: Vec<PathBuf> = (0..i.list.numberOfRows())
                    .filter_map(|r| i.list.itemAtRow(r))
                    // SAFETY: the item came from this list.
                    .filter(|n| unsafe { i.list.isItemExpanded(Some(n)) })
                    .filter_map(|n| n.downcast_ref::<Node>().and_then(|n| n.ivars().path.clone()))
                    .collect();
                let root = app::folder();
                i.roots.replace(root.map(|r| files(mtm, &r)).unwrap_or_default());
                i.list.reloadData();
                self.open_again(&open);
            }
            Show::Outline => {
                let Some(p) = i.page.upgrade() else { return };
                let heads = p.view.heads();
                // Each heading goes under the last one that is above its level.
                let mut stack: Vec<(u8, Vec<Retained<Node>>, Option<Retained<Node>>)> = vec![(0, Vec::new(), None)];
                let close = |stack: &mut Vec<(u8, Vec<Retained<Node>>, Option<Retained<Node>>)>| {
                    if let Some((_, kids, Some(n))) = stack.pop() {
                        let _ = n.ivars().kids.set(kids);
                    }
                };
                for (k, h) in heads.iter().enumerate() {
                    while stack.last().is_some_and(|s| s.0 >= h.level) {
                        close(&mut stack);
                    }
                    let n = Node::new(mtm, if h.text.trim().is_empty() { "Untitled".into() } else { h.text.clone() }, None, false, Some(k));
                    if let Some(s) = stack.last_mut() {
                        s.1.push(n.clone());
                    }
                    stack.push((h.level, Vec::new(), Some(n)));
                }
                while stack.len() > 1 {
                    close(&mut stack);
                }
                i.roots.replace(stack.pop().map(|s| s.1).unwrap_or_default());
                i.list.reloadData();
                // SAFETY: nothing stands for every item.
                unsafe { i.list.expandItem_expandChildren(None, true) };
                i.none.setStringValue(ns_string!("This file has no headings."));
                i.none.setHidden(!heads.is_empty());
            }
        }
        self.follow();
    }

    fn open_again(&self, open: &[PathBuf]) {
        let list = &self.ivars().list;
        let mut r = 0;
        while r < list.numberOfRows() {
            if let Some(n) = list.itemAtRow(r)
                && n.downcast_ref::<Node>().is_some_and(|n| n.ivars().folder && n.ivars().path.as_ref().is_some_and(|p| open.contains(p)))
            {
                // SAFETY: the item came from this list.
                unsafe { list.expandItem(Some(&n)) };
            }
            r += 1;
        }
    }

    /// Marks the file or the heading that is in front.
    pub fn follow(&self) {
        let i = self.ivars();
        let Some(p) = i.page.upgrade() else { return };
        let here = p.view.around().0;
        let path = p.path();
        let all = i.list.numberOfRows();
        // With everything open, a heading's row has its number. A long file has very many.
        let guess = here.map(|h| h as isize).filter(|r| i.show.get() == Show::Outline && *r < all);
        let row = guess.into_iter().chain(if all > 5000 && i.show.get() == Show::Outline { 0..0 } else { 0..all }).find(|r| {
            let n = i.list.itemAtRow(*r);
            n.as_ref().and_then(|n| n.downcast_ref::<Node>()).is_some_and(|n| match i.show.get() {
                Show::Outline => n.ivars().at.is_some() && n.ivars().at == here,
                Show::Files => n.ivars().path.as_ref() == Some(&path),
                Show::Search => false,
            })
        });
        if i.show.get() == Show::Search {
            return;
        }
        match row {
            Some(r) if i.list.selectedRow() != r => i.list.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(r as usize), false),
            // SAFETY: no sender is needed.
            None => unsafe { i.list.deselectAll(None) },
            _ => {}
        }
    }

    fn at(&self, row: isize) -> Option<Retained<Node>> {
        (row >= 0).then(|| self.ivars().list.itemAtRow(row)).flatten()?.downcast::<Node>().ok()
    }

    /// The file or folder the menu was opened on.
    fn target(&self) -> Option<PathBuf> {
        let l = &self.ivars().list;
        let row = if l.clickedRow() >= 0 { l.clickedRow() } else { l.selectedRow() };
        self.at(row)?.ivars().path.clone()
    }

    fn go(&self, row: isize) {
        let i = self.ivars();
        let Some(n) = self.at(row) else { return };
        let v = n.ivars();
        if i.show.get() == Show::Outline {
            if let (Some(p), Some(h)) = (i.page.upgrade(), v.at) {
                p.go_to(h);
            }
            return;
        }
        let Some(path) = &v.path else { return };
        if v.folder {
            // SAFETY: the item came from this list.
            unsafe { if i.list.isItemExpanded(Some(&n)) { i.list.collapseItem(Some(&n)) } else { i.list.expandItem(Some(&n)) } }
            return;
        }
        app::open_beside(path, i.page.upgrade().as_deref());
        if let Some(line) = v.at {
            let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if let Some(p) = app::pages().into_iter().find(|p| p.path() == real) {
                p.go_line(line, &i.field.stringValue().to_string(), catchword::pattern::How::default());
            }
        }
    }

    pub fn words(&self) -> String {
        self.ivars().field.stringValue().to_string()
    }

    pub fn look_for(&self, words: &str) {
        self.ivars().field.setStringValue(&NSString::from_str(words));
        self.search();
    }

    fn search(&self) {
        let i = self.ivars();
        let words = i.field.stringValue().to_string();
        let turn = i.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let (Some(root), false) = (app::folder(), words.trim().is_empty()) else {
            i.roots.borrow_mut().clear();
            i.list.reloadData();
            i.none.setHidden(true);
            return;
        };
        let (count, page) = (i.turn.clone(), i.page.upgrade().map_or(0, |p| p.id));
        dispatch2::DispatchQueue::global_queue(dispatch2::GlobalQueueIdentifier::QualityOfService(dispatch2::DispatchQoS::UserInitiated)).exec_async(move || {
            let old = || count.load(Ordering::Relaxed) != turn;
            // Wait for the rest of the word.
            std::thread::sleep(std::time::Duration::from_millis(120));
            if old() {
                return;
            }
            // Results go to the list as they are found, a batch at a time.
            let send = move |found: Vec<(PathBuf, Vec<(usize, String)>)>, done: bool| {
                dispatch2::DispatchQueue::main().exec_async(move || {
                    if let Some(s) = app::pages().iter().find(|p| p.id == page).and_then(|p| p.side())
                        && s.ivars().turn.load(Ordering::Relaxed) == turn
                    {
                        s.found(turn, found, done);
                    }
                });
            };
            let (mut found, mut since) = (Vec::new(), std::time::Instant::now());
            for p in find::walk(&root, &old) {
                if old() {
                    return;
                }
                let Ok(f) = std::fs::File::open(&p) else { continue };
                let size = f.metadata().map_or(0, |m| m.len());
                if find::due(found.len(), since.elapsed(), size) {
                    send(std::mem::take(&mut found), false);
                    since = std::time::Instant::now();
                }
                let hits = find::search_in(std::io::BufReader::new(f), words.trim(), catchword::pattern::How::default(), &old).unwrap_or_default();
                if !hits.is_empty() {
                    found.push((p, hits));
                }
            }
            if !old() {
                send(found, true);
            }
        });
    }

    /// Adds a batch of results to the list. The first batch of a new search
    /// takes the place of the old results; new rows are put in, not the whole
    /// list read again, so it stays quick with many thousands.
    fn found(&self, turn: usize, batch: Vec<(PathBuf, Vec<(usize, String)>)>, done: bool) {
        let (i, mtm) = (self.ivars(), self.mtm());
        if i.shown.replace(turn) != turn {
            i.roots.borrow_mut().clear();
            i.list.reloadData();
        }
        let nodes = batch
            .into_iter()
            .map(|(p, hits)| {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let n = Node::new(mtm, name, Some(p.clone()), false, None);
                let kids = hits.into_iter().map(|(at, s)| Node::new(mtm, s, Some(p.clone()), false, Some(at))).collect();
                let _ = n.ivars().kids.set(kids);
                n
            })
            .collect::<Vec<_>>();
        let start = i.roots.borrow().len();
        i.roots.borrow_mut().extend(nodes.iter().cloned());
        if !nodes.is_empty() {
            let at = NSIndexSet::indexSetWithIndexesInRange(NSRange::new(start, nodes.len()));
            // SAFETY: the rows were added to the roots above, at these places.
            unsafe { i.list.insertItemsAtIndexes_inParent_withAnimation(&at, None, NSTableViewAnimationOptions::empty()) };
            for n in &nodes {
                // SAFETY: the item is in this list.
                unsafe { i.list.expandItem(Some(n)) };
            }
        }
        i.none.setStringValue(ns_string!("No results"));
        i.none.setHidden(!(done && i.roots.borrow().is_empty()));
    }

    #[cfg(feature = "dev")]
    pub fn rows(&self) -> Vec<String> {
        let l = &self.ivars().list;
        (0..l.numberOfRows()).filter_map(|r| self.at(r).map(|n| format!("{}{}{}", "  ".repeat(l.levelForRow(r) as usize), n.ivars().title, if l.selectedRow() == r { " <" } else { "" }))).collect()
    }

    #[cfg(feature = "dev")]
    pub fn press_row(&self, r: isize) {
        self.go(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_starts_below_the_parts_and_the_field() {
        assert_eq!(list_top(Show::Files), BAR);
        assert_eq!(list_top(Show::Outline), BAR);
        assert!(list_top(Show::Search) > BAR + 24.0);
    }

    #[test]
    fn deeper_headings_are_set_smaller() {
        let sizes: Vec<f64> = (0..4).map(|d| heading_face(d).0).collect();
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]));
        assert!(heading_face(0).1 && !heading_face(0).2);
        assert!(heading_face(3).2);
    }
}
