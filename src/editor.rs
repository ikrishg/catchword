//! The text view. The text it holds is the file, character for character:
//! marks are hidden by giving them no glyph, never by taking them out, and
//! table cells are the row's own characters set side by side.

use crate::commands::{Copy, table_menu};
use crate::draw;
use crate::long::{Here, Search, WHOLE};
use crate::pictures::{self, Place, State};
use crate::theme::{self, Face, MONO, TEXT, colors, font, no_width};
use catchword::book::Book;
use catchword::code::{COMMENT, STRING, WORD};
use catchword::formulas;
use catchword::markdown::*;
use catchword::markdown::{pair_live, pair_span, parse_part};
use catchword::peek;
use catchword::text::Text;
use catchword::undo::{Edit, Log};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::Instant;

#[path = "folds.rs"]
pub mod folds;
#[path = "media.rs"]
pub mod media;

/// What the window needs to hear about.
/// How much of a pinch makes one step of the text's size.
const PINCH: f64 = 0.25;

/// The steps of size a pinch of `by` makes after `held` that was not enough for one, and what is still not enough.
fn pinch_steps(held: f64, by: f64) -> (isize, f64) {
    let sum = held + by;
    let steps = (sum / PINCH).trunc();
    (steps as isize, sum - steps * PINCH)
}

pub trait Host {
    fn changed(&self);
    /// A command began to change the text: calls `close_step` when it is over.
    fn step(&self);
    fn follow(&self, link: &str);
    fn go_heading(&self, h: usize);
    /// A click on Contents opens the heading popover.
    fn contents(&self);
    fn find(&self, tag: isize);
    fn find_shown(&self) -> bool;
    fn hide_find(&self);
    fn drop_files(&self, urls: Vec<Retained<NSURL>>, at: usize);
    fn paste_picture(&self, png: Vec<u8>);
    fn allow_web(&self);
    fn picture_menu(&self, file: Option<std::path::PathBuf>, line: usize, object: usize) -> Retained<NSMenu>;
    /// The menu of a diagram: it can be saved as a picture.
    fn diagram_menu(&self, lang: Rc<str>, src: Rc<str>, line: usize, object: usize) -> Retained<NSMenu>;
    /// A picture or diagram, by its line and number there, is to fill the window.
    fn look_closely(&self, line: usize, object: usize);
    /// The page moved without the text changing.
    fn changed_view(&self) {}
    /// The pinch asks for a larger or a smaller text in this window, by steps of the sizes Catchword has.
    fn resize(&self, step: isize);
    /// A tick may change the file: it is writable and not kept read only.
    fn may_tick(&self) -> bool {
        true
    }
}

/// Where words taken away are drawn: after a letter, or at the start of a line.
enum Spot {
    After(usize),
    Start,
}

/// Follows the name of a picture whose file is not there.
const MISSING: &str = " (not found)";

/// Values of the attribute that says how a hidden character is laid out.
const NOTHING: isize = 1;
const SLIVER: isize = 2;
/// A closing pipe: too wide to fit, so the next cell starts a line of its own.
const PIPE: isize = 3;
/// The first character of something drawn: as wide as the drawing.
const OBJECT: isize = 4;
/// `<br>`: the line ends here.
const BREAK: isize = 5;

fn hide_key() -> &'static NSString {
    ns_string!("CatchwordHide")
}

/// The far corner of the table with the cursor, in the view: the table's
/// edges, the room of one column and one row, and its size as rows under the
/// heading and columns.
#[derive(Clone, Copy)]
struct Corner {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    column: f64,
    row: f64,
    size: (usize, usize),
    rtl: bool,
}

/// The handle drawn at a table's far corner.
fn corner_rect(h: &Corner) -> NSRect {
    let x = if h.rtl { h.left - 10.0 } else { h.right + 2.0 };
    NSRect::new(NSPoint::new(x, h.bottom - 4.0), NSSize::new(8.0, 8.0))
}

/// A point on the handle, or near enough to take it.
fn on_corner(h: &Corner, at: NSPoint) -> bool {
    let r = corner_rect(h);
    (r.origin.x - 4.0..=r.origin.x + r.size.width + 4.0).contains(&at.x) && (r.origin.y - 4.0..=r.origin.y + r.size.height + 4.0).contains(&at.y)
}

#[derive(Clone, Default, PartialEq)]
struct Geo {
    lines: Range<usize>,
    x: Vec<f64>,
    w: Vec<f64>,
    aligns: Vec<Align>,
    rtl: bool,
    /// Where each column starts in the table, in reading order, as if it did not scroll.
    at: Vec<f64>,
    /// The table's whole width, and the left and width of the frame it shows in.
    wide: f64,
    left: f64,
    view: f64,
    /// How far it is scrolled from its start.
    shift: f64,
    /// Its first row as written, to know it again after an edit.
    head: String,
    /// View sort: column, and last to first. The file stays as it is.
    sort: Option<(usize, bool)>,
    /// File index of each body row in the order the view shows them.
    order: Vec<usize>,
    /// Height of each body row, from the last layout.
    tall: Vec<f64>,
    /// How far each body row sits from the first body row, in the view.
    lift: Vec<f64>,
    /// Height of the heading row, and how far the first body row is below it.
    head_h: f64,
    gap: f64,
}

impl Geo {
    /// Wider than its frame, so it scrolls sideways.
    fn scrolls(&self) -> bool {
        self.wide > self.view + 0.5
    }

    /// Body rows laid out in an order other than the file's.
    fn sorted(&self) -> bool {
        self.sort.is_some() && self.lift.len() + 2 == self.lines.len() && self.lift.len() == self.tall.len()
    }
}

/// A code block that can scroll sideways in its own band.
#[derive(Clone, Default, PartialEq)]
struct CodeGeo {
    lines: Range<usize>,
    /// The longest line, and the left and width of the frame it shows in.
    wide: f64,
    left: f64,
    view: f64,
    /// How far it is scrolled from its start.
    shift: f64,
    /// Its first line as written, to know it again after an edit.
    head: String,
}

impl CodeGeo {
    /// Wider than its frame, so it scrolls sideways.
    fn scrolls(&self) -> bool {
        self.wide > self.view + 0.5
    }
}

/// Where the table row being laid out has got to.
#[derive(Clone, Default)]
struct Row {
    line: usize,
    top: f64,
    cell: usize,
    /// First character of the current cell's first and latest line.
    first: usize,
    latest: usize,
    y: f64,
    h: f64,
    used: f64,
    bottom: f64,
    /// The line after a row that does not end in a pipe, and where it may start.
    after: Option<(usize, f64)>,
}

/// A preview beside the text, which never covers the lines in `keep`.
#[derive(Clone, PartialEq)]
struct Peek {
    what: Peeked,
    /// Top and bottom, in the view, of the lines it must not cover.
    keep: (f64, f64),
    /// Its left edge in the view.
    x: f64,
    /// Shown for the pointer, not the cursor.
    pointer: bool,
}

#[derive(Clone, PartialEq)]
enum Peeked {
    Note(String),
    Maths(Rc<str>, bool),
    /// Where a link leads, and whether that is a warning.
    Link(String, bool),
}

/// The text and its reading before a change, where the change was and where it is now.
type Before = (Rc<str>, Rc<Parsed>, Range<usize>, Range<usize>);

#[derive(Default)]
pub struct Core {
    pub text: RefCell<Rc<str>>,
    pub parsed: RefCell<Rc<Parsed>>,
    styled: RefCell<Option<(Rc<Parsed>, Option<usize>)>>,
    edited: Cell<Option<(usize, usize)>>,
    log: RefCell<Log>,
    /// The change under way is not something the person did.
    quiet: Cell<bool>,
    /// The text and its reading before the last change the person made, with
    /// where it was and where it is now, so that numbered lists can be put in
    /// order after it.
    before: RefCell<Option<Before>>,
    /// Numbers are being put in order: that is not a change to put in order.
    renumbering: Cell<bool>,
    tables: RefCell<Rc<Vec<Geo>>>,
    /// Where the heading of the table being laid out starts, and that table's first line.
    table_head: Cell<(usize, f64)>,
    /// The selection as it was, to tell which end of it moved.
    chosen: Cell<(usize, usize)>,
    active: Cell<Option<usize>>,
    /// The cell of the active table row that holds the cursor. The marks of the others stay hidden.
    cell: Cell<Option<usize>>,
    /// Where the cursor is in the active line. Only the marks of the bold, italic and other spans it is in or touches show.
    caret: Cell<Option<usize>>,
    /// The selection, so a span shows source when the selection covers it.
    hold: Cell<(usize, usize)>,
    row: RefCell<Row>,
    pub size: Cell<f64>,
    pub source: Cell<bool>,
    /// Reading mode: no caret, marks never show, and the keys turn pages.
    pub reading: Cell<bool>,
    /// Highlights, notes and bookmarks: whole-file UTF-16 ranges, drawn only.
    pub reader: RefCell<Vec<(usize, usize)>>,
    /// Where the page differs from an earlier copy: whole-file UTF-16 ranges, drawn only.
    pub changes: RefCell<Rc<Vec<catchword::changes::Change>>>,
    /// The text changed since they were found: they are not drawn until found again.
    changes_stale: Cell<bool>,
    /// A tick in reading mode is allowed to change the one character.
    tick_ok: Cell<bool>,
    /// Laid out for print, without the window's margins.
    pub paper: Cell<bool>,
    /// Laid out as a slide: the screen, not the editor column.
    pub slide: Cell<bool>,
    /// The paper is dark: a picture of a dark window. Print is always light.
    pub night: Cell<bool>,
    /// Each printed page: the part of the view on it, and where that goes.
    pub sheets: RefCell<Vec<(NSRect, NSPoint)>>,
    /// What a print job says about the file, and where its pages end.
    pub pages: RefCell<crate::paging::Job>,
    /// Width of the column when last asked.
    measure: Cell<f64>,
    /// The cursor counts once the person has clicked or typed.
    engaged: Cell<bool>,
    tracking: Cell<bool>,
    /// Too narrow for tables at their full size.
    narrow: Cell<bool>,
    /// How much of a pinch has not yet been made a step of size.
    pinch: Cell<f64>,
    pressed: Cell<Option<usize>>,
    pressing: Cell<bool>,
    /// The size a table's corner is being dragged to: rows under its heading, and columns.
    sizing: Cell<Option<(usize, usize)>>,
    /// What is shown beside the text: a footnote's words or the formula being written.
    peek: RefCell<Option<Peek>>,
    /// The preview asked for last for a link, with what it was asked for.
    link_shown: RefCell<Option<((usize, usize), Option<Peek>)>>,
    /// Where the corner of the table with the cursor was last drawn.
    corner: Cell<Option<NSRect>>,
    tick: Cell<Option<(usize, Instant)>>,
    styles: RefCell<HashMap<u64, Retained<NSParagraphStyle>>>,
    widths: RefCell<HashMap<(bool, bool, u16), f64>>,
    host: RefCell<Option<Weak<dyn Host>>>,
    direct: Cell<bool>,
    /// The cursor is being moved by a key, one step at a time.
    stepping: Cell<bool>,
    /// The whole of a long text, and what of it is in the view: see long.rs.
    pub book: RefCell<Option<Book>>,
    pub here: RefCell<Here>,
    /// A selection that is not all in the view: where it was begun, and its other end.
    pub wide: Cell<Option<(usize, usize)>>,
    /// Where a drag of the selection began, in the whole text.
    pub drag_from: Cell<Option<usize>>,
    /// The drag is putting the selection back after the view has moved.
    pub along: Cell<bool>,
    /// The change under way knows its place, wherever the cursor is.
    placed: Cell<bool>,
    /// The view takes on another part. That is not a change of the text.
    pub shifting: Cell<bool>,
    /// Height of one unit of text.
    pub rate: Cell<f64>,
    /// How far the part in the view is laid out, and whether that goes on.
    pub filled: Cell<usize>,
    pub filling: Cell<bool>,
    pub search: RefCell<Option<Search>>,
    /// Where the line of text being filled starts, and its width.
    fill: Cell<(usize, f64)>,
    /// The folder pictures are looked for in, and whether the web may be asked.
    pub folder: RefCell<std::path::PathBuf>,
    pub web: Cell<bool>,
    /// The code block the pointer is on, by its first line.
    hover_code: Cell<Option<usize>>,
    /// The block whose copy button last said Copied.
    copied: Cell<Option<usize>>,
    /// Each code block that may scroll sideways.
    codes: RefCell<Rc<Vec<CodeGeo>>>,
    /// Closed headings, list items and code blocks: where each closed line
    /// starts, in UTF-16 units of the whole text. See folds.rs.
    pub folds: RefCell<Vec<usize>>,
    fold_gen: Cell<usize>,
    shut: RefCell<folds::Shut>,
    /// The line whose fold mark shows because the pointer is near it.
    hover_fold: Cell<Option<usize>>,
    /// A fold let go of its line after a change: what it hid must be laid out again.
    fold_lost: Cell<bool>,
    /// Video and sound playing in the page. See media.rs.
    players: RefCell<Vec<media::Player>>,
}

/// Something drawn in the text, at its size on the page.
struct Drawn {
    size: NSSize,
    /// How far it reaches under the line the letters stand on.
    drop: f64,
    what: Show,
}

enum Show {
    Picture(Place),
    Emoji(&'static str, f64),
    Maths(Rc<draw::Formula>, f64),
    Diagram(Rc<draw::Diagram>),
    /// Words in place of a picture that is not there (yet).
    Words(String),
    /// A video or a sound, before it is played: what it is called, and whether it is a video.
    Media(String, bool),
}

/// A character of a table cell that shows, as the layout places it: the top
/// and height of its line, and where it starts along that line.
struct Piece {
    top: f64,
    height: f64,
    ch: usize,
    x: f64,
}

/// The bands, top and bottom, of the body rows of a table whose rows a view
/// sort moved, in the order of the file. `from` is where the rows start.
fn sorted_bands(from: f64, lift: &[f64], tall: &[f64]) -> Vec<(f64, f64)> {
    lift.iter().zip(tall).map(|(up, h)| (from + up, from + up + h)).collect()
}

/// The band that holds a height, whatever order the bands are in.
fn band_at(bands: &[(f64, f64)], y: f64) -> Option<usize> {
    bands.iter().position(|(top, bottom)| y >= *top && y < *bottom)
}

/// The insertion place a point gives in a cell. `pieces` are the characters
/// of the cell that show, in order; `to` is the place after the last one, and
/// `stop` is where that is along its line. The line is the one under the
/// point, or else the nearest, and the place the one nearest along it. Of
/// places that are the same (marks that do not show stand where the next
/// letter does), the last, so the caret goes to the letter.
fn cell_index(pieces: &[Piece], to: usize, stop: f64, at: NSPoint) -> usize {
    let Some(line) = pieces.iter().map(|p| p.top).min_by(|a, b| {
        let away = |top: f64| pieces.iter().filter(|p| p.top == top).map(|p| gap(at.y, (p.top, p.height))).fold(f64::MAX, f64::min);
        away(*a).total_cmp(&away(*b))
    }) else {
        return to;
    };
    let mine: Vec<&Piece> = pieces.iter().filter(|p| p.top == line).collect();
    let mut places: Vec<(usize, f64)> = mine.iter().map(|p| (p.ch, p.x)).collect();
    if mine.last().is_some_and(|m| pieces.last().is_some_and(|l| l.ch == m.ch)) {
        places.push((to, stop));
    }
    let mut best = (to, f64::MAX);
    for (ch, x) in places {
        if (x - at.x).abs() <= best.1 {
            best = (ch, (x - at.x).abs());
        }
    }
    best.0
}

/// The column of a table a horizontal place is in, or the one nearest to it.
fn nearest_column(x: &[f64], w: &[f64], at: f64) -> usize {
    let away = |i: usize| if at < x[i] { x[i] - at } else { (at - (x[i] + w[i])).max(0.0) };
    (0..x.len().min(w.len())).min_by(|a, b| away(*a).total_cmp(&away(*b))).unwrap_or(0)
}

/// How far a height is from a band `(top, height)`: nothing inside it.
fn gap(y: f64, (top, height): (f64, f64)) -> f64 {
    if y < top { top - y } else { (y - (top + height)).max(0.0) }
}

/// The cell of a table row that holds an offset of the line. A pipe belongs to
/// the cell before it.
fn cell_at(l: &Line, rel: usize) -> usize {
    l.cells.partition_point(|c| c.outer.end < rel)
}

/// The height of a blank line, in text sizes. One right after a heading is a
/// narrow gap, unless the cursor is on it: the caret is as high as its line.
fn blank_height(tight: bool, active: bool) -> f64 {
    if tight && !active { 0.42 } else { 0.95 }
}

/// The empty last line the caret stands on, if it stands past the last
/// character. The Mac lays that line out in the typing style, not in a style
/// of its own: it has no characters to carry one.
fn bare_end(lines: &[Line], len: usize, sel: NSRange) -> Option<usize> {
    let last = lines.len().checked_sub(1)?;
    (sel.length == 0 && sel.location == len && lines[last].full == 0).then_some(last)
}

struct Look {
    size: f64,
    face: Face,
    height: f64,
    before: f64,
    after: f64,
}

thread_local! {
    /// The numbers of the formulas of the text last laid out, with the place
    /// of each block by the address of its source.
    static FORMULAS: RefCell<Option<(Rc<Parsed>, bool, Rc<Formulas>)>> = const { RefCell::new(None) };
}

struct Formulas {
    at: HashMap<*const u8, usize>,
    numbers: formulas::Numbers,
}

/// Left edge and width of a slide: the screen, with room at the sides.
pub fn slide_column(width: f64, size: f64) -> (f64, f64) {
    let margin = if width < size * 34.0 { size * 1.6 } else { size * 3.2 };
    let measure = (width - 2.0 * margin).max(size * 6.0);
    (((width - measure) / 2.0).max(margin).round(), measure.round())
}

impl Core {
    /// The numbers and labels of the formulas of the text in the view.
    fn formulas(&self) -> Rc<Formulas> {
        let p = self.parsed();
        let all = crate::settings::formula_numbers();
        FORMULAS.with_borrow_mut(|c| {
            if let Some((q, a, f)) = c.as_ref()
                && Rc::ptr_eq(q, &p)
                && *a == all
            {
                return f.clone();
            }
            let (b, numbers) = formulas::of(&p, all);
            let f = Rc::new(Formulas { at: b.iter().enumerate().map(|(i, s)| (Rc::as_ptr(s) as *const u8, i)).collect(), numbers });
            *c = Some((p.clone(), all, f.clone()));
            f
        })
    }

    /// A formula as it is laid out: with its number, and references as the
    /// numbers they refer to. The text keeps what was written.
    fn maths(&self, t: &Rc<str>, display: bool) -> Rc<str> {
        let f = self.formulas();
        let shown = if display { f.at.get(&(Rc::as_ptr(t) as *const u8)).and_then(|&i| f.numbers.shown[i].as_deref()) } else { None };
        let s = formulas::prepare(t, shown, &f.numbers.labels);
        if *s == **t { t.clone() } else { s.into() }
    }

    fn host(&self) -> Option<Rc<dyn Host>> {
        self.host.borrow().as_ref()?.upgrade()
    }

    fn parsed(&self) -> Rc<Parsed> {
        self.parsed.borrow().clone()
    }

    /// Left edge and width of the text column.
    pub fn column(&self, width: f64) -> (f64, f64) {
        let c = self.margins(width);
        self.measure.set(c.1);
        c
    }

    fn margins(&self, width: f64) -> (f64, f64) {
        if self.paper.get() {
            return (0.0, width);
        }
        if self.slide.get() {
            return slide_column(width, self.size.get());
        }
        let s = self.size.get();
        let margin = if width < s * 34.0 { s * 1.6 } else { s * 3.2 };
        let measure = (s * crate::settings::width_chars()).min(width - 2.0 * margin).max(s * 6.0);
        (((width - measure) / 2.0).max(margin).round(), measure.round())
    }

    fn indent(&self, l: &Line) -> f64 {
        let s = self.size.get();
        let code = if matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. } | Kind::Meta) { 0.9 } else { 0.0 };
        s * (f64::from(l.depth.min(12)) * 1.65 + f64::from(l.quote.min(12)) * 1.2 + code) + self.numbers(l)
    }

    /// Room at the left of a line of code for its number, when they are shown.
    /// Three digits fit; a fourth and fifth go into the band's own margin.
    fn numbers(&self, l: &Line) -> f64 {
        if matches!(l.kind, Kind::Code { .. }) && !l.rtl && !self.source.get() && crate::settings::line_numbers() { (self.size.get() * catchword::code::gutter(3)).round() } else { 0.0 }
    }

    /// Width a line's drawings may take.
    fn room(&self, line: usize, l: &Line, rel: usize) -> f64 {
        if let Some((t, g)) = self.geo(line) {
            let c = l.cells.partition_point(|c| c.outer.end < rel);
            return t[g].w.get(c).copied().unwrap_or(40.0) - 4.0;
        }
        self.measure.get() - self.indent(l)
    }

    fn record(&self, st: &NSTextStorage, text: &str, r: NSRange, delta: isize) {
        let was = self.text.borrow().clone();
        let cut = |t: &str, from: usize, n: usize| -> Vec<u16> { t.encode_utf16().skip(from).take(n).collect() };
        let from = self.here.borrow().unit;
        let e = Edit { at: r.location + from, old: cut(&was, r.location, (r.length as isize - delta).max(0) as usize), new: cut(text, r.location, r.length) };
        let mut log = self.log.borrow_mut();
        let first = !log.is_open();
        let mtm = MainThreadMarker::new();
        // SAFETY: the layout managers of a storage are what AppKit says they are.
        let view = mtm.and_then(|m| st.layoutManagers().iter().find_map(|l| unsafe { l.firstTextView(m) }));
        let (sel, composing) = view.map_or((r.location..r.location, false), |v| {
            let s = NSTextInputClient::selectedRange(&*v);
            (s.location..s.location + s.length, NSTextInputClient::hasMarkedText(&*v))
        });
        log.record(e, sel.start + from..sel.end + from, composing, Instant::now());
        drop(log);
        // All that one command changes is one step.
        if first && let Some(h) = self.host() {
            h.step();
        }
    }

    /// A change that was not made in the view.
    pub fn note_step(&self, e: Edit, sel: Range<usize>) {
        let first = !self.log.borrow().is_open();
        self.log.borrow_mut().record(e, sel, false, Instant::now());
        if first && let Some(h) = self.host() {
            h.step();
        }
    }

    /// The start of the file, with its front matter.
    pub fn opening(&self) -> Rc<str> {
        match &*self.book.borrow() {
            Some(b) => b.text.part(0..16 << 10).whole().into(),
            None => self.text.borrow().clone(),
        }
    }

    /// What comes next is a step of its own, not part of typing before it.
    pub fn new_step(&self) {
        self.log.borrow_mut().split();
    }

    pub fn name_step(&self, name: &str) {
        self.log.borrow_mut().name(name);
    }

    pub fn moved_steps(&self, changes: &[(Range<usize>, usize)]) {
        self.log.borrow_mut().outside(changes);
    }

    pub fn forget_styles(&self) {
        self.styled.take();
        self.edited.set(None);
        self.active.set(None);
        self.cell.set(None);
        self.caret.set(None);
    }

    /// A change of the text is under way.
    pub fn styling(&self) -> bool {
        self.styled.borrow().is_some()
    }

    pub fn restyle_from(&self, old: Rc<Parsed>) {
        self.styled.borrow_mut().get_or_insert((old, self.active.get()));
    }

    /// `count` lines from `old` on are now those from `new` on.
    pub fn shifted(&self, old: usize, new: usize, count: usize, all: usize) {
        self.row.take();
        media::stop_all(self);
        let tables: Vec<Geo> = self
            .tables
            .borrow()
            .iter()
            .filter(|g| g.lines.start >= old && g.lines.end <= old + count)
            .map(|g| Geo { lines: g.lines.start - old + new..g.lines.end - old + new, ..g.clone() })
            .collect();
        *self.tables.borrow_mut() = Rc::new(tables);
        self.active.set(self.active.get().and_then(|a| a.checked_sub(old)).filter(|a| *a < count).map(|a| a + new).filter(|a| *a < all));
    }

    /// A mark at `ci` ends a cell, or is a `<br>`. The last pipe of a row has
    /// the end of the line behind it.
    fn parts(&self, ci: usize) -> Option<bool> {
        let p = self.parsed();
        let i = p.line_at(ci);
        let (l, rel) = (&p.lines[i], ci - p.starts[i]);
        match l.cells.iter().position(|c| c.outer.end == rel) {
            Some(n) => Some(n + 1 == l.cells.len()),
            None => l.objects.iter().any(|o| o.what == What::Break && o.range.start == rel).then_some(false),
        }
    }

    fn in_code(&self, ci: usize) -> bool {
        let p = self.parsed();
        matches!(p.lines[p.line_at(ci)].kind, Kind::Code { .. })
    }

    /// Some of its words run from right to left.
    fn has_rtl(&self, ci: usize) -> bool {
        let p = self.parsed();
        p.lines[p.line_at(ci)].mixed
    }

    /// Whether the marks at `rel` in line `i` show: the line is active, and the
    /// cursor is in the span that holds those marks. A heading's `#`s show with
    /// the line. In a table row the cursor must also be in the cell.
    fn live(&self, i: usize, rel: usize) -> bool {
        if !self.is_active(i) {
            return false;
        }
        let p = self.parsed.borrow();
        let Some(l) = p.lines.get(i) else { return true };
        let held = |span: Range<usize>| {
            if let Some(c) = self.caret.get() {
                span.start <= c && c <= span.end && (c < span.end || span.end < l.len)
            } else {
                let (a, z) = self.hold.get();
                let start = *p.starts.get(i).unwrap_or(&0);
                let (a, z) = (a.min(z).saturating_sub(start), a.max(z).saturating_sub(start));
                a < span.end && span.start < z && a != z
            }
        };
        let on = match self.caret.get() {
            Some(c) => pair_live(l, rel, c),
            None => pair_span(l, rel).is_none_or(|span| held(span)),
        };
        match (self.cell.get(), l.kind) {
            (Some(c), Kind::Row(RowKind::Header | RowKind::Body)) if !l.odd => cell_at(l, rel) == c && on,
            _ => on,
        }
    }

    /// Whether an object's source shows. A glyph, formula, picture or break
    /// stays drawn until the cursor is on it.
    fn object_source(&self, i: usize, o: &Object, active: bool) -> bool {
        if !active {
            return false;
        }
        let p = self.parsed.borrow();
        if self.caret.get().is_some_and(|c| {
            let len = p.lines.get(i).map_or(0, |l| l.len);
            o.range.start <= c && c <= o.range.end && (c < o.range.end || o.range.end < len)
        }) {
            return true;
        }
        let (a, z) = self.hold.get();
        let start = *p.starts.get(i).unwrap_or(&0);
        let (a, z) = (a.min(z).saturating_sub(start), a.max(z).saturating_sub(start));
        a < o.range.end && o.range.start < z && a != z
    }

    /// The cursor is in the line, or in the drawing it is a part of.
    fn is_active(&self, i: usize) -> bool {
        if self.reading.get() {
            return false;
        }
        let p = self.parsed.borrow();
        p.lines.get(i).is_some_and(|l| l.odd) || self.active.get().is_some_and(|a| a == i || p.together(i).contains(&a))
    }

    /// The end of a line that only holds source of the drawing above it.
    fn folded(&self, at: usize) -> Option<usize> {
        let p = self.parsed();
        let i = p.line_at(at);
        let l = p.lines.get(i)?;
        (matches!(l.part, Part::Middle | Part::Last) && !self.source.get() && !self.is_active(i) && l.full > 0 && at < p.starts[i] + l.full).then(|| p.starts[i] + l.full)
    }

    /// Centred on the page, as maths and diagrams are that stand on their own.
    fn centred(l: &Line) -> bool {
        l.cells.is_empty() && matches!(&l.objects[..], [Object { what: What::Math(_, true) | What::Diagram(..), range }] if *range == (l.prefix..l.len)) && l.marker.is_none()
    }

    fn drawn(&self, l: &Line, o: &Object, room: f64) -> Drawn {
        let s = self.size.get();
        // Among the words of a heading it is as large as they are.
        let own = if let Kind::Heading(_) = l.kind { self.look(l, false).size } else { s };
        let words = |t: String| {
            let w = theme::text_width(&NSString::from_str(&t), &font(s * 0.82, TEXT)) + s * 1.4;
            Drawn { size: NSSize::new(w.min(room).ceil(), (s * 1.45).round()), drop: (s * 0.42).round(), what: Show::Words(t) }
        };
        let p = match &o.what {
            What::Picture(p) => p,
            What::Emoji(e) => {
                let f = font(own, TEXT);
                let w = theme::text_width(&NSString::from_str(e), &f);
                return Drawn { size: NSSize::new(w.ceil(), (f.ascender() - f.descender()).ceil()), drop: -f.descender(), what: Show::Emoji(e, own) };
            }
            What::Math(t, display) => {
                return match draw::formula(&self.maths(t, *display), *display) {
                    Ok(f) => {
                        let k = own * if *display { 1.18 } else { 1.1 };
                        let k = k * (room / (f.width * k)).min(1.0);
                        Drawn { size: NSSize::new((f.width * k).max(1.0), ((f.height + f.depth) * k).max(1.0)), drop: f.depth * k, what: Show::Maths(f, k) }
                    }
                    // Among words what was typed says more than what is wrong.
                    Err(e) => words(if *display { e } else { t.to_string() }),
                };
            }
            What::Diagram(lang, t) => {
                return match draw::diagram(lang, t, if self.paper.get() { self.night.get() } else { theme::dark() }) {
                    Ok(d) => {
                        let k = (s * 0.82 / 14.0).min(room / d.size.width);
                        Drawn { size: NSSize::new((d.size.width * k).max(1.0), (d.size.height * k).max(1.0)), drop: 0.0, what: Show::Diagram(d) }
                    }
                    Err(e) => words(e),
                };
            }
            What::Break => return Drawn { size: NSSize::ZERO, drop: 0.0, what: Show::Words(String::new()) },
            // A page inside the page is never loaded: it is a link to that page.
            What::Embed(u) => return words(format!("Web page: {} ↗", pictures::site(u))),
            What::Media(m) => {
                let name = m.src.rsplit('/').next().unwrap_or(&m.src);
                let name = pictures::percent_decode(name);
                let place = media::place(self, m);
                // From the web it says where from, and waits to be allowed.
                let name = match &place {
                    Ok(Place::Web(a)) if !self.web.get() => format!("{name} · {} ↓", pictures::site(a)),
                    _ => name,
                };
                return match place {
                    Err(why) => words(why),
                    Ok(_) if m.video => {
                        let w = room.min(s * 30.0).floor();
                        Drawn { size: NSSize::new(w, (w * 9.0 / 16.0).round()), drop: 0.0, what: Show::Media(name, true) }
                    }
                    // Tall enough for the player's own controls.
                    Ok(_) => Drawn { size: NSSize::new(room.min(s * 24.0).floor(), (s * 3.4).round().max(54.0)), drop: (s * 0.6).round(), what: Show::Media(name, false) },
                };
            }
        };
        let root = front_matter(&self.opening(), "typora-root-url");
        let at = pictures::place(&p.src, &self.folder.borrow(), root.as_deref());
        let named = |els: &str| if p.alt.trim().is_empty() { els.to_owned() } else { p.alt.trim().to_owned() };
        let Some(at) = at else { return words(if pictures::insecure(&p.src) { "Only https addresses are fetched".to_owned() } else { named("Picture") }) };
        if let Place::Web(a) = &at {
            if !self.web.get() {
                return words(format!("{} ↓", named(pictures::site(a))));
            }
            pictures::fetch(&at);
        }
        let (state, own) = pictures::size(&at);
        if state != State::Ready {
            let file = p.src.rsplit('/').next().unwrap_or(&p.src);
            return words(match (&at, state) {
                (Place::Web(a), _) => named(pictures::site(a)),
                (_, State::Missing) => format!("{}{MISSING}", pictures::percent_decode(file)),
                _ => named("Picture"),
            });
        }
        let want = |m: Option<Measure>| {
            m.map(|m| match m {
                Measure::Points(n) => f64::from(n),
                Measure::Percent(n) => room * f64::from(n) / 100.0,
            })
        };
        let z = f64::from(p.zoom.unwrap_or(100)) / 100.0;
        let ratio = own.height / own.width;
        // A height in per cent means nothing on a page without an end.
        let tall = want(p.height.filter(|h| matches!(h, Measure::Points(_))));
        let (w, h) = match (want(p.width), tall) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * ratio),
            (None, Some(h)) => (h / ratio, h),
            (None, None) => (own.width * z, own.height * z),
        };
        let fit = (room / w).min(1.0);
        Drawn { size: NSSize::new((w * fit).max(1.0), (h * fit).max(1.0)), drop: 0.0, what: Show::Picture(at) }
    }

    /// A line that is one drawing and nothing else. It stays when the cursor
    /// comes, with its source under it.
    fn alone(&self, l: &Line) -> bool {
        Self::centred(l) || l.cells.is_empty() && l.objects.len() == 1 && matches!(l.objects[0].what, What::Picture(_)) && l.objects[0].range == (l.prefix..l.len) && l.marker.is_none()
    }

    /// Room for the drawing above the source of the active line.
    fn above(&self, i: usize, l: &Line) -> f64 {
        if self.source.get() || !self.is_active(i) || !self.alone(l) {
            return 0.0;
        }
        (self.drawn(l, &l.objects[0], self.room(i, l, 0)).size.height + self.size.get() * 0.5).round()
    }

    fn look(&self, l: &Line, active: bool) -> Look {
        let s = self.size.get();
        let bold = Face { bold: true, ..TEXT };
        let look = |size: f64, face, height: f64, before: f64, after: f64| Look { size: size * s, face, height: (height * s).round(), before: (before * s).round(), after: (after * s).round() };
        if self.source.get() {
            return look(0.82, MONO, 1.5, 0.0, 0.0);
        }
        // Lines of text are as tall as Settings says; code, tables and the marks that take no room are not.
        let space = crate::settings::line_space();
        let text = |size: f64, face, height: f64, before: f64, after: f64| look(size, face, height * space, before, after);
        let sliver = Look { size: 1.0, face: TEXT, height: 1.0, before: 0.0, after: 0.0 };
        // On paper a line that is all comment is not there, and takes no room.
        if self.paper.get() && l.kind == Kind::Para && l.len > l.prefix && l.runs.iter().all(|r| r.flags == COMMENT) && l.runs.first().is_some_and(|r| r.range == (l.prefix..l.len)) {
            return sliver;
        }
        match l.kind {
            _ if l.part == Part::First && !active => text(1.0, TEXT, 1.58, 0.0, 0.0),
            _ if l.part != Part::None && !active => sliver,
            Kind::Toc if !active => text(1.0, TEXT, 1.58, 0.0, 0.0),
            Kind::Blank => text(1.0, TEXT, blank_height(l.tight, active), 0.0, 0.0),
            Kind::Heading(1) => text(1.72, bold, 2.15, 0.3, 0.0),
            Kind::Heading(2) => text(1.3, bold, 1.75, 1.4, 0.0),
            Kind::Heading(3) => text(1.1, bold, 1.6, 0.7, 0.0),
            Kind::Heading(_) => text(1.0, bold, 1.6, 0.5, 0.0),
            Kind::Row(RowKind::Header) => look(if self.narrow.get() { 0.7 } else { 0.82 }, bold, 1.4, 0.0, 0.0),
            Kind::Row(RowKind::Body) => look(if self.narrow.get() { 0.76 } else { 0.92 }, TEXT, 1.4, 0.0, 0.0),
            Kind::Row(RowKind::Delimiter) => sliver,
            Kind::Underline if !active => sliver,
            Kind::Fence { .. } if !active => look(0.4, MONO, 0.6, 0.0, 0.0),
            Kind::Code { .. } | Kind::Fence { .. } => look(0.82, MONO, 1.4, 0.0, 0.0),
            Kind::Meta => text(0.9, TEXT, 1.6, 0.0, 0.0),
            Kind::Html if l.shown == Shown::Bare && !active => sliver,
            Kind::Html if l.shown != Shown::No => text(1.0, TEXT, 1.58, 0.0, 0.0),
            Kind::Html => look(0.82, MONO, 1.45, 0.0, 0.0),
            _ if l.depth > 0 => text(1.0, TEXT, 1.53, 0.0, 0.36),
            _ => text(1.0, TEXT, 1.58, 0.0, 0.0),
        }
    }

    /// `flow`: the line is a paragraph of reading text, and may be set with straight edges and broken at syllables.
    fn paragraph(&self, k: &Look, align: Align, way: NSWritingDirection, flow: bool) -> Retained<NSParagraphStyle> {
        let (straight, hyphens) = (flow && align == Align::Left && crate::settings::justified(), flow && crate::settings::hyphenated());
        let key = u64::from(k.height as u32) << 4 | (align as u64) << 2 | (way.0 & 3) as u64 | u64::from(straight) << 40 | u64::from(hyphens) << 41;
        if let Some(p) = self.styles.borrow().get(&key) {
            return p.clone();
        }
        let p = NSMutableParagraphStyle::new();
        p.setBaseWritingDirection(way);
        p.setMinimumLineHeight(k.height);
        match align {
            Align::Center => p.setAlignment(NSTextAlignment::Center),
            Align::Right => p.setAlignment(NSTextAlignment::Right),
            Align::Left if straight => p.setAlignment(NSTextAlignment::Justified),
            Align::Left => {}
        }
        if hyphens {
            p.setHyphenationFactor(1.0);
        }
        if k.height < k.size * 1.1 {
            p.setMaximumLineHeight(k.height);
        }
        let p = Retained::into_super(p);
        self.styles.borrow_mut().insert(key, p.clone());
        p
    }

    fn style_line(&self, st: &NSTextStorage, p: &Parsed, i: usize, active: bool) {
        self.style_line_plain(st, p, i, active);
        self.make_room(st, p, i);
    }

    /// Where the words taken away at `local` are drawn, if they are: after the
    /// letter before the place, or at the start of the line when nothing that
    /// shows comes before it. Table cells, code and lines with drawings have no
    /// room for them, and show only what is new.
    fn ghost_spot(&self, st: &NSTextStorage, p: &Parsed, local: usize) -> Option<Spot> {
        if self.source.get() || local > st.length() {
            return None;
        }
        let i = p.line_at(local);
        let l = p.lines.get(i)?;
        if !matches!(l.kind, Kind::Para | Kind::Heading(_)) || !l.objects.is_empty() {
            return None;
        }
        // SAFETY: a null range pointer is allowed.
        let shows = |k: &usize| unsafe { st.attribute_atIndex_effectiveRange(hide_key(), *k, std::ptr::null_mut()) }.is_none();
        Some((p.starts[i]..local).rev().find(shows).map_or(Spot::Start, Spot::After))
    }

    /// Where words were taken away, the letter before them is given the width
    /// of those words, which are drawn there. Only the layout changes, never
    /// the text.
    fn make_room(&self, st: &NSTextStorage, p: &Parsed, i: usize) {
        let list = self.changes.borrow().clone();
        if list.is_empty() || self.source.get() || self.changes_stale.get() {
            return;
        }
        let unit = self.here.borrow().unit;
        // The changes that start in this line, for the list is in order.
        let lo = unit + p.starts[i];
        let hi = p.starts.get(i + 1).map_or(usize::MAX, |s| unit + s);
        let (a, z) = (list.partition_point(|c| c.now.start < lo), list.partition_point(|c| c.now.start < hi));
        for c in list[a..z].iter().filter(|c| !c.was.is_empty()) {
            let Some(Spot::After(k)) = self.ghost_spot(st, p, c.now.start - unit) else { continue };
            let width = self.ghost_width(c, k, st);
            // SAFETY: the kern key takes a number; the range is one letter of this line.
            unsafe { st.addAttribute_value_range(NSKernAttributeName, &NSNumber::new_f64(width), NSRange::new(k, 1)) };
        }
    }

    fn ghost_width(&self, c: &catchword::changes::Change, at: usize, st: &NSTextStorage) -> f64 {
        // SAFETY: a null range pointer is allowed.
        let f = unsafe { st.attribute_atIndex_effectiveRange(NSFontAttributeName, at, std::ptr::null_mut()) }.and_then(|f| f.downcast::<NSFont>().ok());
        let f = f.unwrap_or_else(|| font(self.size.get(), TEXT));
        theme::text_width(&NSString::from_str(&catchword::changes::ghost(&c.was)), &f)
    }

    fn style_line_plain(&self, st: &NSTextStorage, p: &Parsed, i: usize, active: bool) {
        let l = &p.lines[i];
        if l.full == 0 {
            return;
        }
        let at = p.starts[i];
        let c = colors();
        let k = self.look(l, active);
        let done = matches!(l.marker, Some(Marker::Task { done: true, .. })) || l.cells.iter().any(|c| c.task == Some(true));
        let source = self.source.get() && !self.reading.get();
        let html = l.kind == Kind::Html && l.shown == Shown::No;
        let ink = if !source && (done || html || l.kind == Kind::Row(RowKind::Header) || l.quote > 0 && l.alert == 0) { &c.soft } else { &c.ink };
        let f = font(k.size, k.face);
        let para = self.paragraph(
            &k,
            if source { Align::Left } else { l.align },
            match l.kind {
                _ if self.source.get() && !self.reading.get() => NSWritingDirection::Natural,
                // Every cell goes its own way.
                Kind::Row(_) if l.mixed => NSWritingDirection::Natural,
                Kind::Row(_) => NSWritingDirection::LeftToRight,
                _ if l.rtl => NSWritingDirection::RightToLeft,
                _ => NSWritingDirection::LeftToRight,
            },
            !source && l.kind == Kind::Para,
        );
        // SAFETY: each key is given a value of the class AppKit documents for it.
        unsafe {
            let base =
                NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[&***f, &***ink, &***para]);
            st.setAttributes_range(Some(&base), NSRange::new(at, l.full));
        }
        // Front matter stays source: its keys are bold and its `---` quiet, nothing is hidden.
        if !source && l.kind == Kind::Meta && l.part == Part::None {
            let text = st.string().substringWithRange(NSRange::new(at, l.len)).to_string();
            // SAFETY: constant keys exported by AppKit; the ranges lie in this line.
            unsafe {
                match meta_part(&text) {
                    MetaPart::Fence => st.addAttribute_value_range(NSForegroundColorAttributeName, &***c.soft, NSRange::new(at, l.len)),
                    MetaPart::Key(r) => st.addAttribute_value_range(NSFontAttributeName, &***font(k.size, Face { bold: true, ..k.face }), NSRange::new(at + r.start, r.len())),
                    MetaPart::Plain => {}
                }
            }
        }
        let gone: RefCell<Vec<Range<usize>>> = RefCell::default();
        let hide = |r: Range<usize>, how: isize| {
            if r.start < r.end {
                // SAFETY: our own key; the range lies in this line.
                unsafe { st.addAttribute_value_range(hide_key(), &NSNumber::new_isize(how), NSRange::new(at + r.start, r.len())) };
                if l.mixed {
                    gone.borrow_mut().push(r);
                }
            }
        };
        let set = |key: &NSAttributedStringKey, v: &AnyObject, r: &Range<usize>| {
            // SAFETY: callers pass the class that belongs to the key; the range lies in this line.
            unsafe { st.addAttribute_value_range(key, v, NSRange::new(at + r.start, r.len())) };
        };
        // SAFETY: these are constant keys exported by AppKit.
        let (kfont, kcolor, kunder, kundercolor, kstrike, klink, kraise) = unsafe {
            (
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSUnderlineStyleAttributeName,
                NSUnderlineColorAttributeName,
                NSStrikethroughStyleAttributeName,
                NSLinkAttributeName,
                NSBaselineOffsetAttributeName,
            )
        };
        let one = NSNumber::new_isize(1);
        for r in &l.runs {
            let mark = r.flags & MARK != 0;
            // Comments and what says an abbreviation is are not on the page.
            if self.paper.get() && !source && r.flags & COMMENT != 0 && !matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. }) {
                hide(r.range.clone(), NOTHING);
                continue;
            }
            if mark && !(source || active && self.live(i, r.range.start)) {
                let code = r.flags & (CODE | KEY) != 0 && r.flags & (LINK | IMAGE) == 0;
                hide(r.range.clone(), NOTHING);
                if code {
                    hide(r.range.start..r.range.start + 1, SLIVER);
                }
                continue;
            }
            if source {
                if mark || r.flags & HTML != 0 {
                    set(kcolor, &c.soft, &r.range);
                }
                continue;
            }
            let face = Face { mono: k.face.mono || r.flags & (CODE | HTML) != 0, bold: (k.face.bold || r.flags & (BOLD | WORD | TERM) != 0) && !mark, italic: r.flags & ITALIC != 0 && !mark };
            let raised = r.flags & (SUP | SUB) != 0 && !mark;
            let size = k.size
                * if face.mono && !k.face.mono { 0.86 } else { 1.0 }
                * if raised { 0.72 } else { 1.0 }
                * if r.flags & KEY != 0 { 0.8 } else { 1.0 }
                * if r.flags & INOTE != 0 { 0.88 } else { 1.0 };
            if face != k.face || size != k.size {
                set(kfont, &font(size, face), &r.range);
            }
            if mark {
                let heading = matches!(l.kind, Kind::Heading(_)) && r.flags == MARK;
                if heading {
                    set(kfont, &font(self.size.get() * 0.82, MONO), &r.range);
                }
                set(kcolor, &c.soft, &r.range);
                continue;
            }
            if r.flags & STRIKE != 0 {
                set(kstrike, &one, &r.range);
                set(kcolor, &c.soft, &r.range);
            }
            if r.flags & (HTML | IMAGE | COMMENT | INOTE) != 0 {
                set(kcolor, &c.soft, &r.range);
            }
            if r.flags & STRING != 0 {
                set(kcolor, &c.leaf, &r.range);
            }
            if raised {
                let up = if r.flags & SUP != 0 { 0.34 } else { -0.16 };
                set(kraise, &NSNumber::new_f64(k.size * up), &r.range);
            }
            if r.flags & UNDER != 0 {
                set(kunder, &one, &r.range);
            }
            if r.flags & ABBR != 0 {
                // A dotted line, and what it stands for when the pointer rests on it.
                let word = st.string().substringWithRange(NSRange::new(at + r.range.start, r.range.len())).to_string();
                set(kunder, &NSNumber::new_isize(NSUnderlineStyle::Single.0 | NSUnderlineStyle::PatternDot.0), &r.range);
                set(kundercolor, &c.red_soft, &r.range);
                if let Some((_, what)) = p.abbrs.iter().find(|a| a.0 == word) {
                    // SAFETY: a constant key exported by AppKit, given a string.
                    set(unsafe { NSToolTipAttributeName }, &NSString::from_str(what), &r.range);
                }
            }
            if r.flags & LINK != 0 {
                if raised {
                    set(kcolor, &c.red, &r.range);
                } else {
                    set(kunder, &one, &r.range);
                    set(kundercolor, &c.red_soft, &r.range);
                }
                if let (Some(u), false) = (&r.link, active) {
                    set(klink, &NSString::from_str(u), &r.range);
                }
            }
        }
        if source {
            return;
        }
        hide(0..l.prefix, NOTHING);
        if matches!(l.part, Part::Middle | Part::Last) && !active {
            hide(l.prefix..l.len, NOTHING);
            return;
        }
        if !active || l.objects.iter().any(|o| !self.object_source(i, o, active)) {
            for o in l.objects.iter().filter(|o| !active || !self.object_source(i, o, active)) {
                hide(o.range.start..o.range.start + 1, if o.what == What::Break { BREAK } else { OBJECT });
                hide(o.range.start + 1..o.range.end, NOTHING);
                // Spaces after `<br>` do not indent the new line, as in a browser.
                if o.what == What::Break {
                    let spaces = st.string().substringWithRange(NSRange::new(at + o.range.end, l.len - o.range.end)).to_string();
                    hide(o.range.end..o.range.end + spaces.len() - spaces.trim_start_matches([' ', '\t']).len(), NOTHING);
                }
            }
            if l.part == Part::First {
                return;
            }
        }
        match l.kind {
            // One thin character stays, so the line has a place to draw in
            // even when nothing follows it.
            Kind::Rule | Kind::Toc | Kind::Alert(_) if !active => {
                hide(l.prefix..l.len, NOTHING);
                hide(l.prefix..(l.prefix + 1).min(l.len), SLIVER);
            }
            Kind::Underline | Kind::Fence { .. } if !active => hide(l.prefix..l.len, NOTHING),
            Kind::Html if l.shown == Shown::Bare && !active => hide(l.prefix..l.len, NOTHING),
            Kind::Rule | Kind::Underline | Kind::Fence { .. } | Kind::Alert(_) => set(kcolor, &c.soft, &(0..l.len)),
            Kind::Row(RowKind::Delimiter) => hide(l.prefix..l.len, NOTHING),
            Kind::Row(_) => {
                let mut at = l.prefix;
                for cell in &l.cells {
                    hide(at..cell.inner.start, NOTHING);
                    if cell.task.is_some() {
                        hide(cell.inner.clone(), NOTHING);
                    }
                    hide(cell.inner.end..cell.outer.end, NOTHING);
                    if cell.outer.end < l.len {
                        hide(cell.outer.end..cell.outer.end + 1, PIPE);
                    }
                    at = (cell.outer.end + 1).min(l.len);
                }
                hide(at..l.len, NOTHING);
            }
            _ => {}
        }
        // The Mac turns round the brackets among words that run from right to
        // left, and draws the turned ones even where they are hidden. These are
        // too narrow to see.
        let gone = gone.take();
        if !gone.is_empty() {
            let thin = no_width(k.size, k.face);
            for r in gone {
                set(kfont, &thin, &r);
                set(kcolor, &NSColor::clearColor(), &r);
            }
        }
    }

    /// Advance of a run of characters, from a cache of single characters.
    fn advance(&self, units: &[u16], bold: bool, mono: bool, size: f64) -> f64 {
        if units.iter().all(|u| *u < 0x250) {
            let mut m = self.widths.borrow_mut();
            return units
                .iter()
                .map(|u| {
                    *m.entry((bold, mono, *u)).or_insert_with(|| {
                        let f = font(size, Face { mono, bold, italic: false });
                        theme::text_width(&NSString::from_str(&String::from_utf16_lossy(&[*u; 8])), &f) / 8.0
                    })
                })
                .sum();
        }
        theme::text_width(&NSString::from_str(&String::from_utf16_lossy(units)), &font(size, Face { mono, bold, italic: false }))
    }

    /// Column positions for every table. Returns the lines whose layout moved.
    fn measure_tables(&self, width: f64) -> Vec<Range<usize>> {
        let p = self.parsed();
        let s = self.size.get();
        let text = self.text.borrow().clone();
        let mut out = Vec::new();
        if !self.source.get() && !p.tables.is_empty() {
            let units: Vec<u16> = text.encode_utf16().collect();
            let (left, column) = self.column(width);
            // Each table keeps its scroll across the change.
            let old = self.tables.borrow().clone();
            let prior: Vec<(usize, &str, f64)> = old.iter().map(|g| (g.lines.start, g.head.as_str(), g.shift)).collect();
            let now_heads: Vec<(usize, String)> = p
                .tables
                .iter()
                .map(|t| {
                    let first = t.lines.start;
                    (first, String::from_utf16_lossy(&units[p.starts[first]..p.starts[first] + p.lines[first].len]))
                })
                .collect();
            let old_heads: Vec<(usize, &str)> = old.iter().map(|g| (g.lines.start, g.head.as_str())).collect();
            let now_refs: Vec<(usize, &str)> = now_heads.iter().map(|(first, head)| (*first, head.as_str())).collect();
            let from = continued(&old_heads, &now_refs);
            let (body, header) = if self.narrow.get() { (0.76, 0.7) } else { (0.92, 0.82) };
            for (ti, t) in p.tables.iter().enumerate() {
                let mut natural: Vec<f64> = Vec::new();
                let mut least: Vec<f64> = Vec::new();
                let mut indent = 0.0;
                for i in t.lines.clone() {
                    let l = &p.lines[i];
                    let Kind::Row(k) = l.kind else { continue };
                    if k == RowKind::Delimiter {
                        continue;
                    }
                    indent = self.indent(l);
                    let head = k == RowKind::Header;
                    let base = if head { s * header } else { s * body };
                    // Header and body sizes differ; the cache is for body size.
                    let scale = base / (s * 0.92);
                    let line = &units[p.starts[i]..p.starts[i] + l.len];
                    let mut run = 0;
                    for (n, cell) in l.cells.iter().enumerate() {
                        if natural.len() <= n {
                            natural.push(0.0);
                            least.push(0.0);
                        }
                        if cell.task.is_some() {
                            natural[n] = natural[n].max(s);
                            least[n] = least[n].max(s);
                            continue;
                        }
                        let (mut total, mut word) = (0.0, 0.0);
                        let mut at = cell.inner.start;
                        let active = self.is_active(i);
                        while at < cell.inner.end {
                            if let Some(o) = l.objects.iter().find(|o| !self.object_source(i, o, active) && o.range.contains(&at)) {
                                if o.what == What::Break {
                                    natural[n] = natural[n].max(total);
                                    least[n] = least[n].max(word);
                                    (total, word) = (0.0, 0.0);
                                    at = o.range.end;
                                    continue;
                                }
                                let w = self.drawn(l, o, column).size.width;
                                total += w;
                                word += w.min(s * 5.0);
                                at = o.range.end;
                                continue;
                            }
                            let stop = l.objects.iter().filter(|o| !self.object_source(i, o, active)).map(|o| o.range.start).find(|a| *a > at).unwrap_or(usize::MAX);
                            while run < l.runs.len() && l.runs[run].range.end <= at {
                                run += 1;
                            }
                            let (flags, end) = match l.runs.get(run) {
                                Some(r) if r.range.start <= at => (r.flags, r.range.end),
                                Some(r) => (0, r.range.start),
                                None => (0, cell.inner.end),
                            };
                            let end = end.min(cell.inner.end).min(stop);
                            if flags & MARK != 0 {
                                if flags & CODE != 0 {
                                    total += s * 0.2;
                                    word += s * 0.2;
                                }
                                at = end;
                                continue;
                            }
                            let mono = flags & (CODE | HTML) != 0;
                            let scale = if mono { scale * 0.86 } else { scale };
                            for part in line[at..end].split_inclusive(|u| matches!(*u, 32 | 45 | 47)) {
                                let w = self.advance(part, head || flags & BOLD != 0, mono, s * 0.92) * scale;
                                total += w;
                                word += w;
                                if matches!(part.last(), Some(32 | 45 | 47)) {
                                    least[n] = least[n].max(word);
                                    word = 0.0;
                                }
                            }
                            at = end;
                        }
                        least[n] = least[n].max(word);
                        natural[n] = natural[n].max(total);
                    }
                }
                for (n, l) in natural.iter_mut().zip(&mut least) {
                    *n = (n.max(s * 1.2) * 1.01).ceil() + 5.0;
                    *l = (l.max(s * 1.2) * 1.01).ceil() + 5.0;
                }
                let gap = if self.narrow.get() { s * 0.55 } else { s * 1.5 };
                let gaps = gap * (natural.len().max(1) - 1) as f64;
                let x0 = left + indent;
                let fits = column - indent;
                // A table keeps to the column, as code does. One that could not
                // without cutting words or squeezing a column may use the right
                // margin; one wider still scrolls sideways in that frame.
                let edge = if self.narrow.get() { s * 0.9 } else { s * 1.6 };
                let margin = (width - edge - x0).max(fits);
                let (w, view) = match fit(&natural, &least, fits - gaps) {
                    Some(w) => (w, fits),
                    None => match fit(&natural, &least, margin - gaps) {
                        Some(w) => (w, margin),
                        None => (spread(&natural, &least, s * 20.0), margin),
                    },
                };
                let mut at = Vec::new();
                let mut run = 0.0;
                for w in &w {
                    at.push(run);
                    run += w + gap;
                }
                let wide = w.iter().sum::<f64>() + gaps;
                let first = t.lines.start;
                let head = now_heads[ti].1.clone();
                let shift = clamp_shift(carry(&prior, first, &head), wide, view);
                let rtl = p.lines[t.lines.start].rtl;
                let mut aligns = t.aligns.clone();
                let x: Vec<f64> = if !rtl {
                    at.iter().map(|a| (x0 + a - shift).round()).collect()
                } else {
                    // The first column stands on the right.
                    let from = if wide > view {
                        x0 + view - wide + shift
                    } else if wide > fits {
                        x0
                    } else {
                        left + column - indent - wide
                    };
                    aligns.iter_mut().filter(|a| **a == Align::Left).for_each(|a| *a = Align::Right);
                    at.iter().zip(&w).map(|(a, w)| (from + wide - a - w).round()).collect()
                };
                let was = from[ti].map(|j| &old[j]);
                let sort = was.and_then(|g| g.sort).filter(|(c, _)| *c < w.len());
                let cells: Vec<Vec<String>> = t
                    .lines
                    .clone()
                    .skip(2)
                    .map(|i| {
                        let (l, s) = (&p.lines[i], p.starts[i]);
                        l.cells.iter().map(|c| String::from_utf16_lossy(&units[s + c.inner.start..s + c.inner.end])).collect()
                    })
                    .collect();
                let order = sort.map(|(col, down)| catchword::edit::view_order(&cells, col, down)).unwrap_or_default();
                let tall = was.filter(|g| g.tall.len() == cells.len()).map(|g| g.tall.clone()).unwrap_or_default();
                let lift = if !order.is_empty() && tall.len() == order.len() { body_lifts(&tall, &order) } else { Vec::new() };
                let (head_h, gap) = was.map(|g| (g.head_h, g.gap)).unwrap_or((0.0, 0.0));
                out.push(Geo { lines: t.lines.clone(), x, w, aligns, rtl, at, wide, left: x0, view, shift, head, sort, order, tall, lift, head_h, gap });
            }
        }
        let old = std::mem::replace(&mut *self.tables.borrow_mut(), Rc::new(out.clone()));
        out.iter()
            .enumerate()
            .filter(|(i, g)| old.get(*i).is_none_or(|o| o.x != g.x || o.rtl != g.rtl || o.w != g.w || o.aligns != g.aligns || o.lift != g.lift))
            .map(|(_, g)| g.lines.clone())
            .collect()
    }

    /// Scrolls a table sideways; `measure_tables` lays it out there.
    fn set_shift(&self, g: usize, to: f64) {
        let mut t = (**self.tables.borrow()).clone();
        if let Some(geo) = t.get_mut(g) {
            geo.shift = clamp_shift(to, geo.wide, geo.view);
        }
        *self.tables.borrow_mut() = Rc::new(t);
    }

    fn geo(&self, line: usize) -> Option<(Rc<Vec<Geo>>, usize)> {
        let t = self.tables.borrow().clone();
        let i = t.partition_point(|g| g.lines.end <= line);
        (t.get(i)?.lines.contains(&line)).then_some((t, i))
    }

    /// Long lines of code scroll in the block, unless the page is paper or source.
    fn code_slides(&self) -> bool {
        crate::settings::code_scrolls() && !self.paper.get() && !self.source.get()
    }

    fn code_geo(&self, line: usize) -> Option<(Rc<Vec<CodeGeo>>, usize)> {
        let t = self.codes.borrow().clone();
        let i = t.partition_point(|g| g.lines.end <= line);
        (t.get(i)?.lines.contains(&line)).then_some((t, i))
    }

    /// Measures each code block: how wide its longest line is, and how far it is scrolled.
    fn measure_codes(&self, width: f64) -> Vec<Range<usize>> {
        if !self.code_slides() {
            let had = !self.codes.borrow().is_empty();
            *self.codes.borrow_mut() = Rc::new(Vec::new());
            return if had { vec![0..self.parsed().lines.len()] } else { Vec::new() };
        }
        let p = self.parsed();
        let text = self.text.borrow().clone();
        let units: Vec<u16> = text.encode_utf16().collect();
        let (left, column) = self.column(width);
        let s = self.size.get();
        let f = font(s * 0.82, MONO);
        let old = self.codes.borrow().clone();
        let prior: Vec<(usize, &str, f64)> = old.iter().map(|g| (g.lines.start, g.head.as_str(), g.shift)).collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < p.lines.len() {
            if !matches!(p.lines[i].kind, Kind::Code { .. } | Kind::Fence { .. }) {
                i += 1;
                continue;
            }
            let a = i;
            i += 1;
            while i < p.lines.len() && matches!(p.lines[i].kind, Kind::Code { .. } | Kind::Fence { .. }) {
                i += 1;
            }
            let lines = a..i;
            let first = lines.clone().find(|&j| matches!(p.lines[j].kind, Kind::Code { .. })).unwrap_or(a);
            let l = &p.lines[first];
            if l.rtl {
                continue;
            }
            let indent = self.indent(l);
            let view = code_view(column, indent, s);
            let mut words: f64 = 0.0;
            for j in lines.clone() {
                if !matches!(p.lines[j].kind, Kind::Code { .. }) {
                    continue;
                }
                let lj = &p.lines[j];
                let from = (p.starts[j] + lj.prefix).min(units.len());
                let to = (p.starts[j] + lj.len.max(lj.prefix)).min(units.len());
                let slice = String::from_utf16_lossy(&units[from..to]);
                words = words.max(theme::text_width(&NSString::from_str(&slice), &f));
            }
            let wide = code_room(false, column - copy_reserve(s), indent, words + s * 0.5);
            let head = String::from_utf16_lossy(&units[p.starts[a]..p.starts[a] + p.lines[a].len.min(units.len().saturating_sub(p.starts[a]))]);
            let shift = clamp_shift(carry(&prior, a, &head), wide, view);
            out.push(CodeGeo { lines, wide, left: left + indent, view, shift, head });
        }
        let moved = out
            .iter()
            .filter(|g| old.iter().find(|o| o.lines == g.lines).is_none_or(|o| o.wide != g.wide || o.view != g.view || o.shift != g.shift || o.left != g.left))
            .map(|g| g.lines.clone())
            .collect();
        *self.codes.borrow_mut() = Rc::new(out);
        moved
    }

    /// Scrolls a code block sideways; `measure_codes` lays it out there.
    fn set_code_shift(&self, g: usize, to: f64) {
        let mut t = (**self.codes.borrow()).clone();
        if let Some(geo) = t.get_mut(g) {
            geo.shift = clamp_shift(to, geo.wide, geo.view);
        }
        *self.codes.borrow_mut() = Rc::new(t);
    }

    /// Decides where the line of text starting at a character goes.
    fn place(&self, p: NSRect, ci: usize, width: f64) -> NSRect {
        let parsed = self.parsed();
        let i = parsed.line_at(ci);
        let Some(l) = parsed.lines.get(i) else { return p };
        let (left, measure) = self.column(width);
        let make = |x: f64, y: f64, w: f64| NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(8.0), p.size.height));
        if self.source.get() || self.is_shut(i) {
            return make(left, p.origin.y, measure);
        }
        let rel = ci - parsed.starts[i];
        if let Kind::Row(RowKind::Header | RowKind::Body) = l.kind
            && let Some((t, g)) = self.geo(i)
        {
            return self.place_cell(p, l, i, rel, &t[g]);
        }
        let mut y = p.origin.y;
        // A sorted table's last file row may sit at the top. The line after
        // the table still starts under the lowest body row.
        if let Some(bottom) = self.below_sorted_table(i) {
            y = y.max(bottom);
        }
        let row = self.row.borrow();
        if let Some((line, bottom)) = row.after
            && line == i
        {
            y = y.max(bottom);
        }
        drop(row);
        // The space between paragraphs is made here: the text system leaves it
        // out when a paragraph starts with hidden characters.
        if i > 0 && rel <= self.lead(l, self.is_active(i)) {
            let above = &parsed.lines[i - 1];
            y += self.look(l, false).before + self.look(above, false).after;
        }
        if rel <= l.prefix {
            y += self.above(i, l);
        }
        let mut x = left + if l.rtl { 0.0 } else { self.indent(l) };
        let mut w = measure - self.indent(l);
        let code = matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. }) && !l.rtl;
        if self.code_slides()
            && code
            && let Some((t, g)) = self.code_geo(i)
        {
            x -= t[g].shift;
            // Wide enough that the line does not wrap; the band clips what does not fit.
            w = 1e5;
        } else if code && !self.paper.get() {
            // Wrap: each row stops short of the copy button, as a scrolling line does.
            w = code_view(measure, self.indent(l), self.size.get());
        }
        if let Kind::Heading(_) = l.kind
            && rel <= l.prefix
            && !l.rtl
            && self.is_active(i)
            && let Some(m) = l.runs.first().filter(|r| r.flags == MARK && r.range.start == l.prefix)
        {
            // The marks of a heading hang in the margin, so the words stay put.
            let hang = m.range.len() as f64 * self.size.get() * 0.82 * 0.618;
            if hang <= x - 4.0 {
                x -= hang;
                w += hang;
            }
        }
        make(x, y, w)
    }

    /// Characters at the start of a line that have no glyph.
    fn lead(&self, l: &Line, active: bool) -> usize {
        let mut at = l.prefix;
        if active {
            return at;
        }
        for r in &l.runs {
            if r.range.start == at && r.flags & MARK != 0 && r.flags & CODE == 0 && !l.objects.iter().any(|o| o.range.start == at) {
                at = r.range.end;
            }
        }
        at
    }

    fn may_break(&self, st: &NSTextStorage, ci: usize) -> bool {
        let p = self.parsed();
        let i = p.line_at(ci);
        let (from, room) = self.fill.get();
        let (Some(l), false) = (p.lines.get(i), self.source.get() || self.is_active(i)) else { return true };
        let br = l.objects.iter().filter(|o| o.what == What::Break).map(|o| p.starts[i] + o.range.start).find(|b| *b >= ci);
        let Some(br) = br.filter(|b| from < *b && from >= p.starts[i]) else { return true };
        self.extent(st, from..br) > room
    }

    /// Width of the characters that show, set in one line.
    fn extent(&self, st: &NSTextStorage, r: Range<usize>) -> f64 {
        let (mut at, mut w) = (r.start, 0.0);
        while at < r.end {
            let mut run = NSRange::new(0, 0);
            let how = hidden(st, at, &mut run);
            let end = (run.location + run.length).clamp(at + 1, r.end);
            w += match how {
                0 => st.attributedSubstringFromRange(NSRange::new(at, end - at)).size().width,
                SLIVER => self.size.get() * 0.2,
                OBJECT => {
                    let p = self.parsed();
                    let i = p.line_at(at);
                    let rel = at - p.starts[i];
                    p.lines[i].objects.iter().find(|o| o.range.start == rel).map_or(0.0, |o| self.drawn(&p.lines[i], o, self.room(i, &p.lines[i], rel)).size.width)
                }
                _ => 0.0,
            };
            at = end;
        }
        w
    }

    /// Where the line after a sorted table may start, under every body row.
    fn below_sorted_table(&self, line: usize) -> Option<f64> {
        let g = self.tables.borrow().iter().find(|g| g.sorted() && g.lines.end == line).cloned()?;
        let head = self.table_head.get();
        if head.0 != g.lines.start {
            return None;
        }
        let gap = if g.gap > 0.0 { g.gap } else { g.head_h };
        Some(head.1 + gap + g.tall.iter().sum::<f64>())
    }

    /// A line of text that starts with `<br>` holds nothing else.
    fn breaks(&self, i: usize, l: &Line, rel: usize) -> bool {
        l.objects.iter().any(|o| o.range.start == rel && o.what == What::Break && !self.object_source(i, o, self.is_active(i)))
    }

    fn pad(&self) -> f64 {
        (self.size.get() * 0.4).round()
    }

    fn place_cell(&self, p: NSRect, l: &Line, line: usize, rel: usize, g: &Geo) -> NSRect {
        let pad = self.pad();
        let mut r = self.row.borrow_mut();
        let cell = l.cells.partition_point(|c| c.outer.end < rel);
        let end = cell >= l.cells.len();
        // An empty first cell has nothing to show, so its first line stands
        // for the closing pipe. That pipe is still this row, not a new one.
        let pipe0 = cell == 0 && l.cells.first().is_some_and(|c| rel == c.outer.end);
        if r.line != line || r.cell > cell || (cell == 0 && rel <= r.first && !pipe0) || r.after.is_some() {
            let mut top = p.origin.y;
            if matches!(l.kind, Kind::Row(RowKind::Header)) {
                self.table_head.set((g.lines.start, top));
            }
            if g.sorted()
                && matches!(l.kind, Kind::Row(RowKind::Body))
                && let Some(body) = line.checked_sub(g.lines.start + 2)
                && let Some(&lift) = g.lift.get(body)
                && self.table_head.get().0 == g.lines.start
            {
                top = self.table_head.get().1 + g.gap + lift;
            } else if let Some((after, bottom)) = r.after
                && after == line
            {
                top = top.max(bottom);
            }
            *r = Row { line, top, cell: usize::MAX, bottom: top + pad, ..Row::default() };
        }
        let rect = |x: f64, y: f64, w: f64, h: f64| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        if end {
            // Only the line ending is left. It gives the row its height.
            let x = g.x.last().zip(g.w.last()).map_or(p.origin.x, |(x, w)| x + w);
            r.cell = cell;
            let h = p.size.height;
            return rect(x, r.bottom + pad - h, 8.0, h);
        }
        let (x, w) = (g.x.get(cell).copied().unwrap_or(0.0), g.w.get(cell).copied().unwrap_or(40.0));
        let c = &l.cells[cell];
        // Hidden characters at the start all stand for the first one that shows.
        let mut shows = c.inner.start;
        for m in l.runs.iter().filter(|m| m.flags & MARK != 0 && m.flags & CODE == 0) {
            if m.range.start == shows && !self.live(line, shows) && !l.objects.iter().any(|o| o.range.start == shows) {
                shows = m.range.end;
            }
        }
        let rel = if rel == c.outer.end { rel } else { rel.max(shows) };
        if r.cell != cell {
            r.cell = cell;
            r.first = rel;
            r.latest = rel;
            r.y = r.top + pad;
            r.h = 0.0;
            r.used = 0.0;
        } else if rel == c.outer.end && rel > r.first {
            // The pipe sits at the end of the cell's last words.
            return rect((x + r.used).min(x + w), r.y, 6.0, r.h.max(p.size.height));
        } else if rel != r.latest {
            r.latest = rel;
            r.y += r.h;
        }
        if self.breaks(line, l, rel) {
            // `<br>` takes no height of its own.
            r.h = 0.0;
            return rect(x, r.y, w, p.size.height);
        }
        r.h = p.size.height;
        r.bottom = r.bottom.max(r.y + r.h);
        if c.outer.end >= l.len {
            let bottom = if g.sorted() && line + 1 == g.lines.end && self.table_head.get().0 == g.lines.start {
                self.table_head.get().1 + g.gap + g.tall.iter().sum::<f64>() + pad
            } else if g.sorted() && matches!(l.kind, Kind::Row(RowKind::Body)) {
                // The next file row finds its own place from the sort.
                r.bottom
            } else {
                r.bottom + pad
            };
            r.after = Some((line + 1, bottom));
            let after = r.after;
            let keep = r.clone();
            *r = Row { after, ..keep };
        }
        rect(x, r.y, w, p.size.height)
    }

    /// Moves a finished line of a centred or right-aligned cell, and centres
    /// the letters in the height of the line.
    fn settle(&self, rect: &mut NSRect, used: &mut NSRect, base: &mut f64, ci: usize, end: usize) {
        let parsed = self.parsed();
        let i = parsed.line_at(ci);
        let Some(l) = parsed.lines.get(i) else { return };
        let folded = matches!(l.part, Part::Middle | Part::Last) && !self.is_active(i);
        if self.is_shut(i) {
            // A line a fold hides takes next to no room.
            rect.size.height = 0.001;
            used.size.height = 0.001;
            used.size.width = 0.0;
            return;
        }
        if !self.source.get() && (folded || self.breaks(i, l, ci - parsed.starts[i])) {
            rect.size.height = 0.01;
            used.size.height = 0.01;
            return;
        }
        let k = self.look(l, self.is_active(i));
        let f = font(k.size, k.face);
        let extra = k.height - (f.ascender() - f.descender());
        if extra > 0.0 && rect.size.height >= k.height {
            *base -= (extra / 2.0).round();
        }
        if !l.objects.is_empty() && !self.source.get() && l.objects.iter().any(|o| !self.object_source(i, o, self.is_active(i))) {
            let at = parsed.starts[i];
            let (mut tall, mut low) = (0.0f64, 0.0f64);
            for o in l.objects.iter().filter(|o| (ci..end).contains(&(at + o.range.start)) && !self.object_source(i, o, self.is_active(i))) {
                let d = self.drawn(l, o, self.room(i, l, o.range.start));
                let drop = if self.alone(l) { 0.0 } else { d.drop };
                (tall, low) = (tall.max(d.size.height - drop), low.max(drop));
            }
            // Alone it has the line to itself; among words it stands on them.
            let gap = if l.objects.iter().all(|o| matches!(o.what, What::Picture(_))) { 0.2 } else { 0.0 };
            let need = tall + (k.size * if self.alone(l) { 0.3 } else { gap }).round();
            let up = (need - *base).max(0.0).ceil();
            let more = up + (low + 2.0 - (rect.size.height - *base)).max(0.0).ceil();
            if tall > 0.0 && more > 0.0 {
                *base += up;
                rect.size.height += more;
                used.size.height += more;
                let mut r = self.row.borrow_mut();
                if r.line == i && !l.cells.is_empty() {
                    r.h = rect.size.height;
                    let low = r.y + r.h;
                    r.bottom = r.bottom.max(low);
                    if let Some(a) = &mut r.after {
                        a.1 = a.1.max(low + self.pad());
                    }
                }
            }
        }
        if let Kind::Row(RowKind::Header | RowKind::Body) = l.kind
            && let Some((t, g)) = self.geo(i)
        {
            let rel = ci - parsed.starts[i];
            let cell = l.cells.partition_point(|c| c.outer.end < rel);
            let last = l.cells.last().is_some_and(|c| c.outer.end < l.len && end - parsed.starts[i] > c.outer.end);
            if last {
                // The closing pipe takes the row down to under its tallest cell.
                let bottom = self.row.borrow().bottom + self.pad();
                rect.size.height = (bottom - rect.origin.y).max(rect.size.height);
            }
            if cell >= l.cells.len() || rel == l.cells[cell].outer.end && !l.cells[cell].inner.is_empty() {
                return;
            }
            let w = used.size.width;
            let room = (t[g].w.get(cell).copied().unwrap_or(0.0) - w).max(0.0);
            let shift = match t[g].aligns.get(cell) {
                Some(Align::Right) => room,
                Some(Align::Center) => (room / 2.0).round(),
                _ => 0.0,
            };
            rect.origin.x += shift;
            used.origin.x += shift;
            self.row.borrow_mut().used = shift + w;
        }
    }
}

/// Fits columns into the room there is. Narrow columns keep their width and
/// the wide ones share the rest, but no column gets narrower than its longest
/// word unless there is no other way.
fn share(natural: &[f64], least: &[f64], room: f64) -> Vec<f64> {
    if natural.iter().sum::<f64>() <= room {
        return natural.to_vec();
    }
    let floor: f64 = least.iter().sum();
    if floor >= room {
        // Only the longest words are broken: find the width that makes the rest fit.
        let (mut low, mut high) = (0.0, room);
        for _ in 0..40 {
            let cap = (low + high) / 2.0;
            if least.iter().map(|l| l.min(cap)).sum::<f64>() > room { high = cap } else { low = cap }
        }
        return least.iter().map(|l| l.min(low).max(12.0).floor()).collect();
    }
    let mut w = least.to_vec();
    let mut left = room - floor;
    // Give every column that still needs room an equal part, until none is left.
    loop {
        let need: Vec<usize> = (0..w.len()).filter(|i| natural[*i] - w[*i] > 0.5).collect();
        if need.is_empty() || left < 1.0 {
            break;
        }
        let part = left / need.len() as f64;
        for i in need {
            let add = part.min(natural[i] - w[i]);
            w[i] += add;
            left -= add;
        }
    }
    w.iter().map(|w| w.floor()).collect()
}

/// The narrowest a column of a table is made, unless its words are narrower.
const READABLE: f64 = 60.0;

/// Column widths that fit `room` without breaking a word or making a column
/// narrower than [`READABLE`]; none if the table must scroll instead.
fn fit(natural: &[f64], least: &[f64], room: f64) -> Option<Vec<f64>> {
    if natural.iter().sum::<f64>() <= room {
        return Some(natural.to_vec());
    }
    if least.iter().sum::<f64>() > room {
        return None;
    }
    let w = share(natural, least, room);
    w.iter().zip(natural).all(|(w, n)| *w >= n.min(READABLE) - 0.5).then_some(w)
}

/// Column widths of a table that scrolls: each as wide as its words, but a
/// long one wraps at `cap`, and none is narrower than [`READABLE`] or its longest word.
fn spread(natural: &[f64], least: &[f64], cap: f64) -> Vec<f64> {
    natural.iter().zip(least).map(|(n, l)| n.min(cap.max(*l)).max(n.min(READABLE)).ceil()).collect()
}

/// How many rows or columns a drag of `by` points makes of `from`, at `step`
/// points each: one more or one fewer once the drag is past half of one,
/// never fewer than `least` nor more than `most`.
fn snap(from: usize, by: f64, step: f64, least: usize, most: usize) -> usize {
    let n = if step > 0.0 { from as f64 + (by / step).round() } else { from as f64 };
    (n.max(0.0) as usize).clamp(least, most)
}

/// How far a table `wide` across is scrolled in a frame `view` across: never past either end.
fn clamp_shift(shift: f64, wide: f64, view: f64) -> f64 {
    shift.clamp(0.0, (wide - view).max(0.0))
}

/// The copy button of a code block, in the top corner of its band.
fn copy_button(band: NSRect, size: f64, rtl: bool) -> NSRect {
    let w = (size * 3.2).round();
    let h = (size * 1.15).round();
    let pad = (size * 0.35).round();
    let x = if rtl { band.origin.x + pad } else { band.origin.x + band.size.width - w - pad };
    NSRect::new(NSPoint::new(x, band.origin.y + pad), NSSize::new(w, h))
}

/// Room at the right of a code line so the copy button does not sit on the letters.
fn copy_reserve(size: f64) -> f64 {
    let w = (size * 3.2).round();
    let pad = (size * 0.35).round();
    w + pad * 2.0
}

/// Width a code line may show: the column, less the indent and the copy button.
fn code_view(column: f64, indent: f64, size: f64) -> f64 {
    (column - indent - copy_reserve(size)).max(8.0)
}

/// A point on the copy button, or near enough to take it.
fn on_copy(r: NSRect, at: NSPoint) -> bool {
    (r.origin.x - 2.0..r.origin.x + r.size.width + 2.0).contains(&at.x) && (r.origin.y - 2.0..r.origin.y + r.size.height + 2.0).contains(&at.y)
}

/// Width a line of code may take: the column when it wraps, else as wide as its words.
fn code_room(wrap: bool, column: f64, indent: f64, words: f64) -> f64 {
    let fit = (column - indent).max(8.0);
    if wrap { fit } else { words.max(fit) }
}

/// Where a heading row is drawn while the page scrolls: none while it still
/// stands in its own place, or the table has left the view; else at the top
/// of the view, and never past the last of the table.
fn stick_head(head_top: f64, head_h: f64, table_bottom: f64, view_top: f64) -> Option<f64> {
    if head_h <= 0.0 || head_top + 0.5 >= view_top || table_bottom <= view_top {
        return None;
    }
    let y = view_top.min(table_bottom - head_h);
    (y + head_h > view_top + 0.5).then_some(y)
}

/// Where the stuck heading's ground ends. It ends at `bottom`, but when that
/// edge would cut through the words of a body row, or leave them touching it
/// (`row` is its top and bottom, `pad` the room above and below its words),
/// the ground goes on to the line under that row, so a row shows whole, with
/// some air under the heading, or not at all.
fn clear_of_cut(bottom: f64, row: (f64, f64), pad: f64) -> f64 {
    const AIR: f64 = 3.0;
    if bottom > row.0 + pad - AIR && bottom < row.1 - pad { row.1 - 1.0 } else { bottom }
}

/// How far each body row sits from the first body row, in the order `order`
/// shows them. `order[k]` is the file index of the row at visual place `k`.
fn body_lifts(heights: &[f64], order: &[usize]) -> Vec<f64> {
    let mut lift = vec![0.0; heights.len()];
    let mut y = 0.0;
    for &file in order {
        if let Some(h) = heights.get(file) {
            lift[file] = y;
            y += h;
        }
    }
    lift
}

/// The scroll that shows the span `a..b` of a table, moving as little as it can.
/// A span wider than the frame shows its start.
fn reveal(shift: f64, a: f64, b: f64, wide: f64, view: f64) -> f64 {
    let s = if a < shift || b - a > view {
        a
    } else if b > shift + view {
        b - view
    } else {
        shift
    };
    clamp_shift(s, wide, view)
}

/// The scroll a table had before the text changed: the old table with the
/// same first row on the same line, else the one with the same first row, else none.
fn carry(old: &[(usize, &str, f64)], first: usize, head: &str) -> f64 {
    let same = |o: &&(usize, &str, f64)| o.1 == head;
    old.iter().filter(same).find(|o| o.0 == first).or_else(|| old.iter().find(same)).map_or(0.0, |o| o.2)
}

/// Which old table each table now continues, if any. A table is known by
/// its first row: the same row on the same line, else the same row after it
/// moved, else the table still on this line whose first row no other table
/// now has, so a heading that was just edited still names the same table.
fn continued(old: &[(usize, &str)], now: &[(usize, &str)]) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    let mut out = vec![None; now.len()];
    let take = |used: &mut [bool], out: &mut [Option<usize>], i: usize, j: usize| {
        if !used[j] && out[i].is_none() {
            used[j] = true;
            out[i] = Some(j);
        }
    };
    for (i, (first, head)) in now.iter().enumerate() {
        if let Some(j) = old.iter().position(|o| o.0 == *first && o.1 == *head) {
            take(&mut used, &mut out, i, j);
        }
    }
    for (i, (_, head)) in now.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        if let Some(j) = old.iter().enumerate().find(|(j, o)| !used[*j] && o.1 == *head).map(|(j, _)| j) {
            take(&mut used, &mut out, i, j);
        }
    }
    for (i, (first, _)) in now.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        if let Some(j) = old.iter().enumerate().find(|(j, o)| !used[*j] && o.0 == *first).map(|(j, _)| j) {
            take(&mut used, &mut out, i, j);
        }
    }
    out
}

fn hidden(st: &NSTextStorage, at: usize, run: &mut NSRange) -> isize {
    // SAFETY: `at` is within the storage; `run` is a valid place for the range.
    unsafe { st.attribute_atIndex_effectiveRange(hide_key(), at, run) }.and_then(|v| v.downcast::<NSNumber>().ok()).map_or(0, |n| n.as_isize())
}

/// How a character of a part that is not in the view is laid out, as if the
/// cursor were elsewhere: marks stay hidden.
fn hide_away(l: &Line, rel: usize, source: bool) -> isize {
    if source || rel >= l.len {
        return 0;
    }
    if rel < l.prefix || matches!(l.part, Part::Middle | Part::Last) {
        return NOTHING;
    }
    if let Some(o) = l.objects.iter().find(|o| o.range.contains(&rel)) {
        return if rel == o.range.start { if o.what == What::Break { BREAK } else { OBJECT } } else { NOTHING };
    }
    if l.runs.iter().any(|r| r.flags & MARK != 0 && r.range.contains(&rel)) {
        return NOTHING;
    }
    match l.kind {
        Kind::Rule | Kind::Toc | Kind::Alert(_) | Kind::Underline | Kind::Fence { .. } | Kind::Row(RowKind::Delimiter) => NOTHING,
        Kind::Row(_) => {
            let mut at = l.prefix;
            for cell in &l.cells {
                if (at..cell.inner.start).contains(&rel) || cell.task.is_some() && cell.inner.contains(&rel) || (cell.inner.end..cell.outer.end).contains(&rel) {
                    return NOTHING;
                }
                if cell.outer.end < l.len && rel == cell.outer.end {
                    return PIPE;
                }
                at = (cell.outer.end + 1).min(l.len);
            }
            if rel >= at { NOTHING } else { 0 }
        }
        _ => 0,
    }
}

/// Spoken words of a parsed stretch, with the cursor treated as elsewhere.
fn speak_parsed(p: &Parsed, text: &str, r: Range<usize>, source: bool) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let end = r.end.min(units.len());
    let mut out: Vec<u16> = Vec::new();
    let mut at = r.start;
    while at < end {
        let i = p.line_at(at);
        let Some(l) = p.lines.get(i) else { break };
        let start = p.starts[i];
        if matches!(l.part, Part::Middle | Part::Last) && !source && l.full > 0 && at < start + l.full {
            at = (start + l.full).min(end);
            continue;
        }
        let rel = at.saturating_sub(start);
        let how = hide_away(l, rel, source);
        let mut stop = at + 1;
        while stop < end && stop < start + l.full && hide_away(l, stop - start, source) == how {
            stop += 1;
        }
        if how == 0 {
            out.extend(units[at..stop].iter().copied());
        } else if how == OBJECT {
            if let Some(o) = l.objects.iter().find(|o| o.range.start == rel) {
                match &o.what {
                    What::Picture(q) => out.extend(format!("picture: {}", if q.alt.is_empty() { q.src.rsplit('/').next().unwrap_or_default() } else { &q.alt }).encode_utf16()),
                    What::Emoji(e) => out.extend(e.encode_utf16()),
                    What::Math(t, _) => out.extend(format!("maths: {t}").encode_utf16()),
                    What::Diagram(_, t) => out.extend(format!("diagram: {t}").encode_utf16()),
                    What::Break => {}
                    What::Embed(u) => out.extend(format!("web page: {u}").encode_utf16()),
                    What::Media(m) => out.extend(format!("{}: {}", if m.video { "video" } else { "sound" }, m.src).encode_utf16()),
                }
            }
        } else if how == BREAK {
            out.push(10);
        } else if how == PIPE {
            out.extend(", ".encode_utf16());
        } else if how == NOTHING && !source {
            if l.kind == Kind::Toc && at < start + l.len {
                out.extend("Contents".encode_utf16());
                at = stop;
                continue;
            }
            if let Kind::Heading(n) = l.kind
                && at == start + l.prefix
            {
                out.extend(format!("heading {n}, ").encode_utf16());
            }
            let cells = l.cells.iter().filter_map(|c| c.task.map(|t| (c.inner.start + 1, t)));
            let own = if let Some(Marker::Task { at, done }) = l.marker { Some((at, done)) } else { None };
            for (a, done) in own.into_iter().chain(cells) {
                if (at..stop).contains(&(start + a)) {
                    out.extend(if done { "ticked, " } else { "not ticked, " }.encode_utf16());
                }
            }
        }
        at = stop;
    }
    String::from_utf16_lossy(&out)
}

define_class!(
    // SAFETY: NSTextContainer may be subclassed; no Drop is implemented.
    #[unsafe(super(NSTextContainer))]
    #[name = "CWContainer"]
    #[ivars = Rc<Core>]
    pub struct Container;

    impl Container {
        #[unsafe(method(lineFragmentRectForProposedRect:atIndex:writingDirection:remainingRect:))]
        fn fragment(&self, p: NSRect, ci: usize, _d: NSWritingDirection, rest: *mut NSRect) -> NSRect {
            if !rest.is_null() {
                // SAFETY: AppKit passes null or a rectangle to fill in.
                unsafe { *rest = NSRect::ZERO };
            }
            let core = self.ivars();
            let r = core.place(p, ci, self.size().width);
            core.fill.set((ci, r.size.width));
            r
        }

        #[unsafe(method(isSimpleRectangularTextContainer))]
        fn simple(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: NSATSTypesetter may be subclassed; no Drop is implemented.
    #[unsafe(super(NSATSTypesetter))]
    #[name = "CWTypesetter"]
    #[ivars = Rc<Core>]
    pub struct Typesetter;

    impl Typesetter {
        /// Every cell, and every part of a line up to a `<br>`, is a paragraph
        /// of its own if some words of the line run from right to left. The Mac
        /// never finishes such a line, or mixes up its order, if a mark in the
        /// middle has to end it.
        #[unsafe(method(setParagraphGlyphRange:separatorGlyphRange:))]
        fn set_paragraph(&self, mut g: NSRange, mut end: NSRange) {
            // SAFETY: the layout manager and its storage live as long as the layout.
            let lm = unsafe { self.layoutManager() };
            if let Some(lm) = lm
                && g.length > 0
                && let from = lm.characterIndexForGlyphAtIndex(g.location)
                && self.ivars().has_rtl(from)
                && let Some(st) = unsafe { lm.textStorage() }
            {
                let to = lm.characterIndexForGlyphAtIndex(g.location + g.length - 1) + 1;
                if let Some((at, closes)) = (from..to.min(st.length()))
                    .filter(|at| matches!(hidden(&st, *at, &mut NSRange::new(0, 0)), PIPE | BREAK))
                    .find_map(|at| Some((at, self.ivars().parts(at)?)))
                {
                    let pipe = lm.glyphIndexForCharacterAtIndex(at);
                    if !closes {
                        end = NSRange::new(pipe, 1);
                        g.length = pipe + 1 - g.location;
                    } else if (from..at).any(|c| hidden(&st, c, &mut NSRange::new(0, 0)) != NOTHING) {
                        // The last pipe goes with the end of the line, unless
                        // that would leave a paragraph with nothing in it.
                        end = NSRange::new(pipe, 0);
                        g.length = pipe - g.location;
                    }
                }
            }
            // SAFETY: the same call, with a shorter range.
            unsafe { msg_send![super(self), setParagraphGlyphRange: g, separatorGlyphRange: end] }
        }
    }
);

define_class!(
    // SAFETY: NSLayoutManager may be subclassed; no Drop is implemented.
    #[unsafe(super(NSLayoutManager))]
    #[name = "CWLayout"]
    #[ivars = Rc<Core>]
    pub struct Layout;

    impl Layout {
        /// The two ways the text view asks what a click is on. A row that a
        /// view sort lifted above the rows before it is found by its own place.
        #[unsafe(method(characterIndexForPoint:inTextContainer:fractionOfDistanceBetweenInsertionPoints:))]
        fn char_at(&self, at: NSPoint, tc: &NSTextContainer, f: *mut f64) -> usize {
            if let Some(i) = self.sorted_hit(at) {
                // SAFETY: AppKit passes null or a place for the fraction.
                if let Some(f) = unsafe { f.as_mut() } {
                    *f = 0.0;
                }
                return i;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), characterIndexForPoint: at, inTextContainer: tc, fractionOfDistanceBetweenInsertionPoints: f] }
        }

        #[unsafe(method(glyphIndexForPoint:inTextContainer:fractionOfDistanceThroughGlyph:))]
        fn glyph_at(&self, at: NSPoint, tc: &NSTextContainer, f: *mut f64) -> usize {
            if let Some(i) = self.sorted_hit(at) {
                // SAFETY: AppKit passes null or a place for the fraction.
                if let Some(f) = unsafe { f.as_mut() } {
                    *f = 0.0;
                }
                return self.glyphIndexForCharacterAtIndex(i);
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), glyphIndexForPoint: at, inTextContainer: tc, fractionOfDistanceThroughGlyph: f] }
        }

        #[unsafe(method(drawBackgroundForGlyphRange:atPoint:))]
        fn draw_background(&self, glyphs: NSRange, origin: NSPoint) {
            self.clipped(glyphs, origin, false, |g| {
                self.furniture(g, origin);
                // After the wash behind code, or it would cover what is marked there.
                self.draw_changes(g, origin);
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), drawBackgroundForGlyphRange: g, atPoint: origin] }
            });
        }

        #[unsafe(method(drawGlyphsForGlyphRange:atPoint:))]
        fn draw_glyphs(&self, glyphs: NSRange, origin: NSPoint) {
            // SAFETY: the same call, passed on.
            self.clipped(glyphs, origin, true, |g| unsafe { msg_send![super(self), drawGlyphsForGlyphRange: g, atPoint: origin] });
        }
    }
);

impl Layout {
    /// The character at a point in the body of a table whose rows a view sort
    /// has moved, or none if the point is not in such a row. The text system
    /// finds a point by walking the lines down the page, and a row that was
    /// lifted above the rows before it is never found, so the click lands in
    /// another row. Here the row is the one drawn under the point and the
    /// cell is the column it stands in. The point is in the text container.
    fn sorted_hit(&self, q: NSPoint) -> Option<usize> {
        let core = self.ivars();
        if core.source.get() {
            return None;
        }
        let p = core.parsed();
        let tables = core.tables.borrow().clone();
        for g in tables.iter().filter(|g| g.sorted() && g.lines.end <= p.lines.len()) {
            let head = self.frag(p.starts[g.lines.start]).origin.y;
            let gap = if g.gap > 0.0 { g.gap } else { g.head_h };
            let Some(row) = band_at(&sorted_bands(head + gap, &g.lift, &g.tall), q.y) else { continue };
            let i = g.lines.start + 2 + row;
            let (l, a) = (&p.lines[i], p.starts[i]);
            let Some(last) = l.cells.len().checked_sub(1) else { continue };
            let c = &l.cells[nearest_column(&g.x, &g.w, q.x).min(last)];
            let (from, to) = (a + c.inner.start, a + c.inner.end);
            // Each character of the cell that shows, where its line is and where it starts.
            let mut pieces: Vec<Piece> = Vec::new();
            for ch in from..to {
                let Some(gl) = self.glyph(ch) else { continue };
                let f = self.frag(ch);
                pieces.push(Piece { top: f.origin.y, height: f.size.height, ch, x: f.origin.x + self.locationForGlyphAtIndex(gl).x });
            }
            let Some(end) = pieces.last().and_then(|e| self.glyph(e.ch)) else { return Some(from) };
            // SAFETY: a null range pointer is allowed.
            let used = unsafe { self.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(end, std::ptr::null_mut()) };
            return Some(cell_index(&pieces, to, used.origin.x + used.size.width, q));
        }
        None
    }

    /// Draws a run of glyphs in parts, each table or code block that scrolls sideways cut to its frame.
    fn clipped(&self, glyphs: NSRange, origin: NSPoint, glyphs_only: bool, draw: impl Fn(NSRange)) {
        let core = self.ivars();
        let p = core.parsed();
        let (mut at, end) = (glyphs.location, glyphs.location + glyphs.length);
        if !core.source.get() {
            let mut frames: Vec<(usize, f64, f64)> = Vec::new();
            for g in core.tables.borrow().iter().filter(|g| g.scrolls() && g.lines.end <= p.lines.len()) {
                frames.push((g.lines.start, g.left, g.view));
            }
            // Line numbers and the band are drawn with the background, so only the letters are cut.
            if glyphs_only {
                for g in core.codes.borrow().iter().filter(|g| g.scrolls() && g.lines.end <= p.lines.len()) {
                    frames.push((g.lines.start, g.left, g.view));
                }
            }
            frames.sort_by_key(|f| f.0);
            for (start, left, view) in frames {
                let lines_end =
                    core.tables.borrow().iter().find(|g| g.lines.start == start).map(|g| g.lines.end).or_else(|| core.codes.borrow().iter().find(|g| g.lines.start == start).map(|g| g.lines.end));
                let Some(lines_end) = lines_end.filter(|e| *e <= p.lines.len() && *e > 0) else { continue };
                let last = lines_end - 1;
                let a = p.starts[start];
                let z = p.starts[last] + p.lines[last].full;
                // SAFETY: a null range pointer is allowed.
                let r = unsafe { self.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(a, z - a), std::ptr::null_mut()) };
                let (ga, gz) = (r.location.max(at), (r.location + r.length).min(end));
                if ga >= gz {
                    continue;
                }
                if ga > at {
                    draw(NSRange::new(at, ga - at));
                }
                NSGraphicsContext::saveGraphicsState_class();
                NSBezierPath::clipRect(NSRect::new(NSPoint::new(left + origin.x, -1e7), NSSize::new(view, 2e7)));
                draw(NSRange::new(ga, gz - ga));
                NSGraphicsContext::restoreGraphicsState_class();
                at = gz;
            }
        }
        if at < end {
            draw(NSRange::new(at, end - at));
        }
    }

    fn container(&self) -> Option<Retained<NSTextContainer>> {
        self.textContainers().firstObject()
    }

    /// The glyph for a character. A hidden character has a place only in the
    /// line before it, so the next one that shows stands in for it.
    fn glyph(&self, ch: usize) -> Option<usize> {
        // Not `numberOfGlyphs`: that lays out the whole file.
        let from = self.glyphIndexForCharacterAtIndex(ch);
        let shows = |g: &usize| !self.propertyForGlyphAtIndex(*g).contains(NSGlyphProperty::Null);
        (from..).take_while(|g| self.isValidGlyphIndex(*g)).find(shows).or_else(|| (0..from).rev().find(shows))
    }

    /// The first character of the line on screen that a character is on.
    fn line_start(&self, ch: usize) -> usize {
        let Some(g) = self.glyph(ch) else { return 0 };
        let mut r = NSRange::new(0, 0);
        // SAFETY: `r` is a valid place for the range.
        unsafe { self.lineFragmentRectForGlyphAtIndex_effectiveRange(g, &mut r) };
        self.characterIndexForGlyphAtIndex(r.location)
    }

    fn frag(&self, ch: usize) -> NSRect {
        if ch >= self.length() {
            return self.extraLineFragmentRect();
        }
        match self.glyph(ch) {
            // SAFETY: a null range pointer is allowed.
            Some(g) => unsafe { self.lineFragmentRectForGlyphAtIndex_effectiveRange(g, std::ptr::null_mut()) },
            None => self.extraLineFragmentRect(),
        }
    }

    fn length(&self) -> usize {
        // SAFETY: the storage outlives its layout manager's layout.
        unsafe { self.textStorage() }.map_or(0, |s| s.length())
    }

    /// Baseline of the first line of a paragraph.
    fn baseline(&self, ch: usize) -> f64 {
        let f = self.frag(ch);
        match self.glyph(ch).filter(|_| ch < self.length()) {
            Some(g) => f.origin.y + self.locationForGlyphAtIndex(g).y,
            None => f.origin.y + f.size.height * 0.68,
        }
    }

    /// The checkboxes of a line: the character to change, its state, its place.
    fn boxes(&self, p: &Parsed, i: usize) -> Vec<(usize, bool, NSRect)> {
        let core = self.ivars();
        if core.source.get() {
            return Vec::new();
        }
        let (l, at) = (&p.lines[i], p.starts[i]);
        let s = core.size.get();
        let side = (s * 0.86).round();
        let square = |x: f64, base: f64| NSRect::new(NSPoint::new(x.round(), (base - s * 0.34 - side / 2.0).round()), NSSize::new(side, side));
        let mut out = Vec::new();
        if let Some(Marker::Task { at: a, done }) = l.marker {
            let f = self.frag(at + l.prefix);
            let x = if l.rtl { f.origin.x + f.size.width + s * 0.52 } else { f.origin.x - s * 0.52 - side };
            out.push((at + a, done, square(x, self.baseline(at + l.prefix))));
        }
        for c in &l.cells {
            if let Some(done) = c.task {
                let f = self.frag(at + c.outer.end.min(l.len));
                out.push((at + c.inner.start + 1, done, square(f.origin.x, self.baseline(at + c.outer.end.min(l.len)))));
            }
        }
        out
    }

    /// Where a line's drawings are.
    fn places(&self, p: &Parsed, i: usize) -> Vec<(usize, NSRect)> {
        let core = self.ivars();
        let (l, at) = (&p.lines[i], p.starts[i]);
        if core.source.get() || l.objects.is_empty() {
            return Vec::new();
        }
        let across = |x: f64, d: &Drawn| {
            let room = core.room(i, l, 0);
            // Maths and diagrams stand in the middle.
            if Core::centred(l) && !matches!(d.what, Show::Words(_)) {
                core.margins(self.container().map_or(0.0, |c| c.size().width)).0 + core.indent(l) + ((room - d.size.width) / 2.0).max(0.0).round()
            } else if l.part == Part::First {
                x - self.ivars().size.get() * 0.9
            } else {
                x
            }
        };
        if core.is_active(i) {
            let up = core.above(i, l);
            if up > 0.0 {
                let f = self.frag(at + l.prefix);
                let d = core.drawn(l, &l.objects[0], core.room(i, l, 0));
                return vec![(0, NSRect::new(NSPoint::new(across(f.origin.x, &d), f.origin.y - up), d.size))];
            }
        }
        let active = core.is_active(i);
        let place = |(n, o): (usize, &Object)| {
            // Source that is showing is the drawing; a hidden object still needs its glyph.
            if active && core.object_source(i, o, true) {
                return None;
            }
            let g = self.glyph(at + o.range.start)?;
            // SAFETY: a null range pointer is allowed.
            let f = unsafe { self.lineFragmentRectForGlyphAtIndex_effectiveRange(g, std::ptr::null_mut()) };
            let q = self.locationForGlyphAtIndex(g);
            let d = core.drawn(l, o, core.room(i, l, o.range.start));
            let y = if core.alone(l) { f.origin.y } else { f.origin.y + q.y - d.size.height + d.drop };
            Some((n, NSRect::new(NSPoint::new(across(f.origin.x + q.x, &d), y), d.size)))
        };
        l.objects.iter().enumerate().filter_map(place).collect()
    }

    fn draw_object(&self, d: &Drawn, r: NSRect, ink: &NSColor) {
        let core = self.ivars();
        let (s, c) = (core.size.get(), colors());
        match &d.what {
            Show::Picture(at) => {
                if let Some(i) = pictures::image(at, core.paper.get()) {
                    // SAFETY: no hints are passed.
                    unsafe { i.drawInRect_fromRect_operation_fraction_respectFlipped_hints(r, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0, true, None) };
                } else {
                    c.wash.setFill();
                    fill(r);
                }
            }
            Show::Emoji(e, s) => text(e, r.origin, &font(*s, TEXT), &c.ink),
            Show::Diagram(d) => {
                // SAFETY: no hints are passed.
                unsafe { d.image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(r, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0, true, None) };
            }
            Show::Maths(f, k) => f.draw(r.origin, *k, ink),
            Show::Media(name, video) => media::draw(r, name, *video, s),
            Show::Words(t) if t.is_empty() => {}
            Show::Words(t) => {
                let h = r.size.height;
                let r = NSRect::new(r.origin, NSSize::new(r.size.width - s * 0.2, h));
                c.wash.setFill();
                round(r, 4.0, true, true);
                let f = font(s * 0.82, TEXT);
                let style = NSMutableParagraphStyle::new();
                // The name of a file that is not there is shortened in the
                // middle, so the words that say so stay.
                style.setLineBreakMode(if t.ends_with(MISSING) { NSLineBreakMode::ByTruncatingMiddle } else { NSLineBreakMode::ByTruncatingTail });
                // SAFETY: each key is given the class AppKit documents for it.
                unsafe {
                    let a = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(
                        &[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName],
                        &[&***f, &***c.soft, &***style],
                    );
                    let line = f.ascender() - f.descender();
                    let y = r.origin.y + ((h - line) / 2.0).round();
                    NSString::from_str(t).drawInRect_withAttributes(NSRect::new(NSPoint::new(r.origin.x + s * 0.55, y), NSSize::new(r.size.width - s * 1.0, line + 2.0)), Some(&a));
                }
            }
        }
    }

    /// Highlights, notes and bookmarks, behind the letters. The Markdown is not changed.
    fn draw_reader(&self, glyphs: NSRange, o: NSPoint) {
        let core = self.ivars();
        if glyphs.length == 0 || core.reader.borrow().is_empty() {
            return;
        }
        let from = core.here.borrow().unit;
        let n = core.text.borrow().encode_utf16().count();
        // SAFETY: a null range pointer is allowed.
        let chars = unsafe { self.characterRangeForGlyphRange_actualGlyphRange(glyphs, std::ptr::null_mut()) };
        let c = colors();
        let s = core.size.get();
        for &(start, len) in core.reader.borrow().iter() {
            let a = start.max(from);
            let z = (start + len).min(from + n);
            if a >= z {
                continue;
            }
            let local = a - from;
            let llen = z - a;
            if local + llen <= chars.location || local >= chars.location + chars.length {
                continue;
            }
            self.chips(local..local + llen, s, o, &c.mark);
        }
    }

    /// Words now on the page are tinted and words taken away are drawn struck
    /// through, where they were. Drawn only: no text is added, so nothing that
    /// is copied or saved has them.
    fn draw_changes(&self, glyphs: NSRange, o: NSPoint) {
        let core = self.ivars();
        let list = core.changes.borrow().clone();
        if list.is_empty() || glyphs.length == 0 || core.paper.get() || core.changes_stale.get() {
            return;
        }
        let from = core.here.borrow().unit;
        let n = self.length();
        // SAFETY: a null range pointer is allowed.
        let chars = unsafe { self.characterRangeForGlyphRange_actualGlyphRange(glyphs, std::ptr::null_mut()) };
        let (s, c) = (core.size.get(), colors());
        let p = core.parsed();
        for ch in list.iter() {
            let (a, z) = (ch.now.start.max(from), ch.now.end.min(from + n));
            if ch.now.end > from && ch.now.start <= from + n {
                let local = a.saturating_sub(from)..z.saturating_sub(from);
                if local.start < local.end && local.end > chars.location && local.start < chars.location + chars.length {
                    self.chips(local, s, o, &c.leaf.colorWithAlphaComponent(0.28));
                }
            }
            let Some(at) = ch.now.start.checked_sub(from).filter(|a| *a <= n && !ch.was.is_empty()) else { continue };
            // SAFETY: only reads the storage the layout belongs to.
            let Some(st) = (unsafe { self.textStorage() }) else { continue };
            let Some(spot) = core.ghost_spot(&st, &p, at) else { continue };
            let shown = match spot {
                Spot::After(k) => k,
                Spot::Start => at,
            };
            if shown < chars.location || shown >= chars.location + chars.length || shown >= st.length() {
                continue;
            }
            // SAFETY: null range pointers are allowed.
            let (g, frag, used) = unsafe {
                let g = self.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(shown, 1), std::ptr::null_mut());
                (g, self.lineFragmentRectForGlyphAtIndex_effectiveRange(g.location, std::ptr::null_mut()), self.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(g.location, std::ptr::null_mut()))
            };
            let loc = self.locationForGlyphAtIndex(g.location);
            let Spot::After(k) = spot else {
                // Nothing before the place to give room: a small minus, just before the first letter.
                let y = (frag.origin.y + loc.y - s * 0.3).round() - 1.0;
                c.red.setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(NSRect::new(NSPoint::new(frag.origin.x + loc.x - 10.0 + o.x, y + o.y), NSSize::new(7.0, 2.0)), 1.0, 1.0).fill();
                continue;
            };
            // The letter before the place carries the room; the words go after it.
            // SAFETY: a null range pointer is allowed.
            let f = unsafe { st.attribute_atIndex_effectiveRange(NSFontAttributeName, k, std::ptr::null_mut()) }.and_then(|f| f.downcast::<NSFont>().ok()).unwrap_or_else(|| font(s, TEXT));
            let words = NSString::from_str(&catchword::changes::ghost(&ch.was));
            let room = theme::text_width(&words, &f);
            let next = g.location + 1;
            let x = if next < self.numberOfGlyphs() && unsafe { self.lineFragmentRectForGlyphAtIndex_effectiveRange(next, std::ptr::null_mut()) }.origin.y == frag.origin.y {
                frag.origin.x + self.locationForGlyphAtIndex(next).x - room
            } else {
                used.origin.x + used.size.width - room
            };
            let y = frag.origin.y + loc.y - f.ascender();
            // SAFETY: each key is given the class AppKit documents for it.
            unsafe {
                let struck = NSNumber::new_isize(1);
                let a = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(
                    &[NSFontAttributeName, NSForegroundColorAttributeName, NSStrikethroughStyleAttributeName, NSStrikethroughColorAttributeName],
                    &[&***f, &***c.red, &*struck, &***c.red],
                );
                words.drawAtPoint_withAttributes(NSPoint::new(x + o.x, y + o.y), Some(&a));
            }
        }
    }

    /// Line numbers, and a wrap mark on each continuation of a numbered line.
    /// The number stays on the first visual row; the mark keeps a wrap from
    /// looking like a missing number. Drawn only, so never copied.
    fn draw_code_gutter(&self, at: usize, l: &Line, n: usize, left: f64, o: NSPoint, s: f64) {
        let core = self.ivars();
        let c = colors();
        let f = font(s * catchword::code::NUMBER_SIZE, MONO);
        let from = at + l.prefix;
        let to = at + l.len.max(l.prefix);
        let put = |label: &str, y: f64| {
            let w = theme::text_width(&NSString::from_str(label), &f);
            // Right-aligned, a little short of the code.
            text(label, NSPoint::new(left + core.indent(l) - s * 0.6 - w + o.x, y + o.y), &f, &c.soft);
        };
        if to <= from {
            put(&catchword::code::gutter_text(n, 0), self.baseline(from) - f.ascender());
            return;
        }
        // SAFETY: a null range pointer is allowed.
        let glyphs = unsafe { self.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(from, to - from), std::ptr::null_mut()) };
        if glyphs.length == 0 {
            put(&catchword::code::gutter_text(n, 0), self.baseline(from) - f.ascender());
            return;
        }
        let (mut g, end) = (glyphs.location, glyphs.location + glyphs.length);
        let mut visual = 0;
        while g < end {
            let mut line = NSRange::new(0, 0);
            // SAFETY: `line` is a valid place for the range.
            let frag = unsafe { self.lineFragmentRectForGlyphAtIndex_effectiveRange(g, &mut line) };
            let y = frag.origin.y + self.locationForGlyphAtIndex(g).y - f.ascender();
            put(&catchword::code::gutter_text(n, visual), y);
            visual += 1;
            g = (line.location + line.length).max(g + 1);
        }
    }

    /// Everything drawn that is not a letter.
    fn furniture(&self, glyphs: NSRange, o: NSPoint) {
        self.draw_reader(glyphs, o);
        let core = self.ivars();
        if core.source.get() || glyphs.length == 0 {
            return;
        }
        let Some(tc) = self.container() else { return };
        let p = core.parsed();
        let c = colors();
        let s = core.size.get();
        // SAFETY: a null range pointer is allowed.
        let chars = unsafe { self.characterRangeForGlyphRange_actualGlyphRange(glyphs, std::ptr::null_mut()) };
        let (first, last) = (p.line_at(chars.location), p.line_at((chars.location + chars.length).saturating_sub(1)));
        let (left, measure) = core.column(tc.size().width);
        let rect = |x: f64, y: f64, w: f64, h: f64| NSRect::new(NSPoint::new(x + o.x, y + o.y), NSSize::new(w, h));
        // The drawing above an active line belongs to the line after it.
        let last = if core.is_active(last + 1) { last + 1 } else { last };
        // The line of code numbered last, and its number.
        let mut numbered: Option<(usize, usize)> = None;
        for i in first..=last.min(p.lines.len().saturating_sub(1)) {
            let (l, at) = (&p.lines[i], p.starts[i]);
            if l.full == 0 && l.marker.is_none() || core.is_shut(i) {
                continue;
            }
            let top = self.frag(at);
            let bottom = self.frag((at + l.full).saturating_sub(1).max(at));
            let (y0, y1) = (top.origin.y, bottom.origin.y + bottom.size.height);
            for q in 0..l.quote {
                match l.alert {
                    4 | 5 if q + 1 == l.quote => c.red.setFill(),
                    1..=3 if q + 1 == l.quote => c.soft.setFill(),
                    _ => c.line.setFill(),
                }
                // Joins with the next line of the same quote.
                let next = p.lines.get(i + 1).filter(|n| n.quote > q).map_or(y1, |_| self.frag(at + l.full).origin.y.max(y1));
                let x = f64::from(q) * s * 1.2 + 1.0;
                fill(rect(left + if l.rtl { measure - x - 2.0 } else { x }, y0, 2.0, next - y0));
            }
            match l.kind {
                Kind::Code { .. } | Kind::Fence { .. } if l.part == Part::None || core.is_active(i) => {
                    let (open, close) = match l.kind {
                        Kind::Fence { open } => (open, !open || !matches!(p.lines.get(i + 1), Some(n) if matches!(n.kind, Kind::Code { .. } | Kind::Fence { open: false }))),
                        Kind::Code { first, last } => {
                            (first && !(i > 0 && matches!(p.lines[i - 1].kind, Kind::Fence { .. })), last && !matches!(p.lines.get(i + 1), Some(n) if n.kind == Kind::Fence { open: false }))
                        }
                        _ => (false, false),
                    };
                    let inset = s * 0.9;
                    let gutter = core.numbers(l);
                    let x = left + core.indent(l) - gutter - inset;
                    c.wash.setFill();
                    round(rect(x, y0, measure - (x - left), y1 - y0), 6.0, open, close);
                    if gutter > 0.0 {
                        let n = match numbered {
                            Some((j, n)) if j + 1 == i && matches!(l.kind, Kind::Code { first: false, .. }) => Some(n + 1),
                            _ => code_number(|j| p.lines.get(j).map(|l| l.kind), i),
                        };
                        if let Some(n) = n {
                            numbered = Some((i, n));
                            self.draw_code_gutter(at, l, n, left, o, s);
                        }
                    }
                    if let Some((t, g)) = core.code_geo(i)
                        && i + 1 == t[g].lines.end
                        && t[g].scrolls()
                    {
                        let part = t[g].view / t[g].wide;
                        c.line.setFill();
                        let r = rect(t[g].left + t[g].shift / t[g].wide * t[g].view, y1 + 3.0, t[g].view * part, 4.0);
                        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 2.0, 2.0).fill();
                    }
                }
                Kind::Meta if l.part == Part::None || core.is_active(i) => {
                    let near = |j: Option<&Line>| j.is_some_and(|n| n.kind == Kind::Meta);
                    let open = !(i > 0 && near(p.lines.get(i - 1)));
                    let close = !near(p.lines.get(i + 1));
                    let inset = s * 0.9;
                    let x = left + core.indent(l) - inset;
                    c.wash.setFill();
                    round(rect(x, y0, measure - (x - left), y1 - y0), 6.0, open, close);
                }
                Kind::Rule if !core.is_active(i) => {
                    c.line.setFill();
                    let x = left + core.indent(l);
                    fill(rect(x, ((y0 + y1) / 2.0).round(), measure - (x - left), 1.0));
                }
                Kind::Alert(n) if !core.is_active(i) => {
                    let f = font(s, Face { bold: true, ..TEXT });
                    let y = self.baseline(at + l.prefix) - f.ascender();
                    let ink = if n > 2 { &c.red } else { &c.ink };
                    text(ALERTS[n as usize], NSPoint::new(left + core.indent(l) + o.x, y + o.y), &f, ink);
                }
                Kind::Toc if !core.is_active(i) => self.contents(rect(left, y0, measure, y1 - y0)),
                Kind::Row(k) if k != RowKind::Delimiter => {
                    if let Some((t, g)) = core.geo(i) {
                        let b = self.row_bottom(at, l, core.pad());
                        let x = t[g].x.iter().copied().fold(f64::MAX, f64::min);
                        let w = t[g].x.iter().zip(&t[g].w).map(|(x, w)| x + w).fold(x, f64::max) - x;
                        if k == RowKind::Header {
                            c.soft.setFill();
                            fill(rect(x, b, w, 1.0));
                        } else if i + 1 < t[g].lines.end {
                            c.line.setFill();
                            fill(rect(x, b - 1.0, w, 1.0));
                        }
                        let g = &t[g];
                        if i + 1 == g.lines.end && g.scrolls() {
                            // A scroll bar under the table: how much of it shows, and where.
                            let part = g.view / g.wide;
                            let from = if g.rtl { g.wide - g.view - g.shift } else { g.shift };
                            c.line.setFill();
                            let r = rect(g.left + from / g.wide * g.view, b + 3.0, g.view * part, 4.0);
                            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 2.0, 2.0).fill();
                        }
                    }
                }
                _ => {}
            }
            for r in l.runs.iter().filter(|r| r.flags & (CODE | KEY) != 0) {
                if r.flags & MARK != 0 && !core.live(i, r.range.start) && l.runs.iter().any(|n| n.range.end == r.range.start && n.flags & (CODE | KEY) != 0) {
                    continue;
                }
                // From the opening mark to the closing one, once.
                if l.runs.iter().any(|n| n.range.end == r.range.start && n.flags & (CODE | KEY) != 0) {
                    continue;
                }
                let mut end = r.range.end;
                while let Some(n) = l.runs.iter().find(|n| n.range.start == end && n.flags & (CODE | KEY) != 0) {
                    end = n.range.end;
                }
                self.chips(at + r.range.start..at + end, s, o, &c.wash);
            }
            for r in l.runs.iter().filter(|r| r.flags & HILITE != 0 && r.flags & MARK == 0) {
                self.chips(at + r.range.start..at + r.range.end, s, o, &c.mark);
            }
            match &l.marker {
                Some(Marker::Bullet) => {
                    c.soft.setFill();
                    let d = (s * 0.29).round();
                    let f = self.frag(at + l.prefix);
                    let x = if l.rtl { f.origin.x + f.size.width + s * 0.78 } else { f.origin.x - s * 0.78 } - d / 2.0;
                    let y = self.baseline(at + l.prefix) - s * 0.31 - d / 2.0;
                    NSBezierPath::bezierPathWithOvalInRect(rect(x, y, d, d)).fill();
                }
                Some(Marker::Number(n) | Marker::Note(n)) => {
                    let f = font(s * 0.92, TEXT);
                    let short = if n.chars().count() > 5 { n.chars().take(4).chain(['…']).collect() } else { n.clone() };
                    let w = theme::text_width(&NSString::from_str(&short), &f);
                    let g = self.frag(at + l.prefix);
                    let x = if l.rtl { g.origin.x + g.size.width + s * 0.45 } else { g.origin.x - s * 0.45 - w };
                    let y = self.baseline(at + l.prefix) - f.ascender();
                    text(&short, NSPoint::new(x + o.x, y + o.y), &f, &c.soft);
                }
                _ => {}
            }
            for (n, r) in self.places(&p, i) {
                let o2 = NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), r.size);
                let ink = if l.quote > 0 && l.alert == 0 { &c.soft } else { &c.ink };
                self.draw_object(&core.drawn(l, &l.objects[n], core.room(i, l, l.objects[n].range.start)), o2, ink);
                if matches!(l.objects[n].what, What::Media(_)) {
                    media::keep(core, at + l.objects[n].range.start, o2);
                }
            }
            for (ch, done, r) in self.boxes(&p, i) {
                self.checkbox(ch, done, NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), r.size));
            }
        }
    }

    /// The Contents line that stands for `[toc]`. A click opens the heading popover.
    fn contents(&self, r: NSRect) {
        let core = self.ivars();
        let (s, c) = (core.size.get(), colors());
        let f = font(s, TEXT);
        let h = f.ascender() - f.descender();
        let y = r.origin.y + ((r.size.height - h) / 2.0).round();
        // SAFETY: each key is given the class AppKit documents for it.
        unsafe {
            let a = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[&***f, &**c.ink]);
            NSString::from_str("Contents").drawAtPoint_withAttributes(NSPoint::new(r.origin.x, y), Some(&a));
        }
    }

    /// The bottom of a table row, under its tallest cell.
    fn row_bottom(&self, at: usize, l: &Line, pad: f64) -> f64 {
        let end = |ch: usize| {
            let f = self.frag(ch);
            f.origin.y + f.size.height
        };
        if l.cells.last().is_some_and(|c| c.outer.end < l.len) && l.full > l.len {
            return end(at + l.cells.last().map_or(l.len, |c| c.outer.end));
        }
        l.cells.iter().map(|c| end(at + c.inner.end.max(c.outer.start + 1).min(l.len) - 1) + pad).fold(0.0, f64::max)
    }

    /// A quiet ground behind inline code, one piece for each line it runs over.
    fn chips(&self, r: Range<usize>, s: f64, o: NSPoint, ink: &NSColor) {
        // SAFETY: null range pointers are allowed.
        let all = unsafe { self.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(r.start, r.len()), std::ptr::null_mut()) };
        let (mut g, end) = (all.location, all.location + all.length);
        ink.setFill();
        while g < end {
            let mut line = NSRange::new(0, 0);
            // SAFETY: `line` is a valid place for the range.
            let (f, used) = unsafe { (self.lineFragmentRectForGlyphAtIndex_effectiveRange(g, &mut line), self.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(g, std::ptr::null_mut())) };
            let stop = (line.location + line.length).max(g + 1);
            let x0 = f.origin.x + self.locationForGlyphAtIndex(g).x;
            let x1 = if end < stop { f.origin.x + self.locationForGlyphAtIndex(end).x } else { used.origin.x + used.size.width };
            if x1 - x0 > 1.0 {
                let h = (s * 1.22).min(f.size.height).round();
                let y = (f.origin.y + self.locationForGlyphAtIndex(g).y - s * 0.3 - h / 2.0).round();
                let r = NSRect::new(NSPoint::new(x0 + o.x, y + o.y), NSSize::new(x1 - x0, h));
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 3.5, 3.5).fill();
            }
            g = stop;
        }
    }

    fn checkbox(&self, ch: usize, done: bool, r: NSRect) {
        let core = self.ivars();
        let c = colors();
        let pressed = core.pressed.get() == Some(ch);
        let b = NSRect::new(NSPoint::new(r.origin.x + 0.5, r.origin.y + 0.5), NSSize::new(r.size.width - 1.0, r.size.height - 1.0));
        let radius = r.size.width * 0.2;
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(b, radius, radius);
        if pressed {
            c.wash.setFill();
            path.fill();
        }
        path.setLineWidth(1.0);
        c.soft.colorWithAlphaComponent(if done { 0.45 } else { 0.8 }).setStroke();
        path.stroke();
        if !done {
            return;
        }
        // A pen tick that runs a little over the edge of the box, as on paper.
        let mut t = 1.0;
        if let Some((at, start)) = core.tick.get()
            && at == ch
        {
            let x = (start.elapsed().as_secs_f64() / 0.18).min(1.0);
            t = 1.0 - (1.0 - x).powi(3);
        }
        let at = |x: f64, y: f64| NSPoint::new(r.origin.x + x * r.size.width, r.origin.y + y * r.size.height);
        let (p0, p1, p2) = (at(0.2, 0.5), at(0.44, 0.76), at(1.06, -0.1));
        let mix = |a: NSPoint, b: NSPoint, t: f64| NSPoint::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        let tick = NSBezierPath::bezierPath();
        tick.setLineWidth(r.size.width * 0.13);
        tick.setLineCapStyle(NSLineCapStyle::Round);
        tick.setLineJoinStyle(NSLineJoinStyle::Round);
        tick.moveToPoint(p0);
        tick.lineToPoint(mix(p0, p1, (t / 0.3).min(1.0)));
        if t > 0.3 {
            tick.lineToPoint(mix(p1, p2, (t - 0.3) / 0.7));
        }
        c.red.setStroke();
        tick.stroke();
    }
}

/// Words drawn by hand, from their top left corner.
fn text(t: &str, at: NSPoint, f: &NSFont, ink: &NSColor) {
    // SAFETY: each key is given the class AppKit documents for it.
    unsafe {
        let a = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName], &[f, ink]);
        NSString::from_str(t).drawAtPoint_withAttributes(at, Some(&a));
    }
}

/// `NSRectFill` ignores transparency, so this does not use it.
fn fill(r: NSRect) {
    NSRectFillUsingOperation(r, NSCompositingOperation::SourceOver);
}

/// A rectangle with only its top or bottom corners rounded.
fn round(r: NSRect, radius: f64, top: bool, bottom: bool) {
    NSGraphicsContext::saveGraphicsState_class();
    NSBezierPath::clipRect(r);
    let up = if top { 0.0 } else { radius * 2.0 };
    let down = if bottom { 0.0 } else { radius * 2.0 };
    let big = NSRect::new(NSPoint::new(r.origin.x, r.origin.y - up), NSSize::new(r.size.width, r.size.height + up + down));
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(big, radius, radius).fill();
    NSGraphicsContext::restoreGraphicsState_class();
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses; no Drop is implemented.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWTextDelegate"]
    #[ivars = Rc<Core>]
    pub struct TextDelegate;

    unsafe impl NSObjectProtocol for TextDelegate {}

    unsafe impl NSLayoutManagerDelegate for TextDelegate {
        #[unsafe(method(layoutManager:shouldGenerateGlyphs:properties:characterIndexes:font:forGlyphRange:))]
        fn generate(
            &self,
            lm: &NSLayoutManager,
            glyphs: NonNull<u16>,
            props: NonNull<NSGlyphProperty>,
            chars: NonNull<usize>,
            f: &NSFont,
            range: NSRange,
        ) -> usize {
            let n = range.length;
            // SAFETY: AppKit passes arrays of `range.length` items, valid for this call.
            let (old, idx) = unsafe { (std::slice::from_raw_parts(props.as_ptr(), n), std::slice::from_raw_parts(chars.as_ptr(), n)) };
            // SAFETY: the text storage outlives its layout manager's layout.
            let Some(st) = (unsafe { lm.textStorage() }) else { return 0 };
            let len = st.length();
            let mut new: Option<Vec<NSGlyphProperty>> = None;
            let (mut run, mut how) = (NSRange::new(0, 0), 0);
            let folding = !self.ivars().folds.borrow().is_empty();
            let (mut shut, mut shut_run) = (false, 0..0);
            for k in 0..n {
                let ch = idx[k];
                if ch >= len {
                    break;
                }
                if folding && !shut_run.contains(&ch) {
                    (shut, shut_run) = self.ivars().fold_run(ch);
                }
                if shut {
                    // As a hidden mark: see below.
                    new.get_or_insert_with(|| old.to_vec())[k] = if ch != shut_run.start && ch + 1 < len { NSGlyphProperty::Null } else { NSGlyphProperty::ControlCharacter };
                    continue;
                }
                if !(run.location..run.location + run.length).contains(&ch) {
                    how = hidden(&st, ch, &mut run);
                }
                if how != 0 {
                    // The last character of the file keeps a glyph, without a
                    // width. Many Indic and Thai vowels are two glyphs, and the
                    // Mac then reads past an end that has none, for ever.
                    // So does the first of a hidden stretch. A wrapped line
                    // that starts with a character without a glyph has no
                    // places the Mac can find: nothing on it gets an underline.
                    new.get_or_insert_with(|| old.to_vec())[k] =
                        if how == NOTHING && ch != run.location && ch + 1 < len { NSGlyphProperty::Null } else { NSGlyphProperty::ControlCharacter };
                }
            }
            let Some(mut new) = new else { return 0 };
            // SAFETY: all three arrays hold `range.length` items.
            unsafe {
                lm.setGlyphs_properties_characterIndexes_font_forGlyphRange(glyphs, NonNull::new_unchecked(new.as_mut_ptr()), chars, f, range);
            }
            n
        }

        /// The word before a `<br>` stays where it fits. It would go down with
        /// the break, since nothing lets a line end between the two.
        #[unsafe(method(layoutManager:shouldBreakLineByWordBeforeCharacterAtIndex:))]
        fn may_break(&self, lm: &NSLayoutManager, ci: usize) -> bool {
            // SAFETY: the storage outlives its layout manager's layout.
            let st = unsafe { lm.textStorage() };
            st.is_none_or(|st| self.ivars().may_break(&st, ci))
        }

        #[unsafe(method(layoutManager:shouldUseAction:forControlCharacterAtIndex:))]
        fn action(&self, lm: &NSLayoutManager, a: NSControlCharacterAction, ci: usize) -> NSControlCharacterAction {
            // SAFETY: as above.
            let Some(st) = (unsafe { lm.textStorage() }) else { return a };
            let how = if ci < st.length() { hidden(&st, ci, &mut NSRange::new(0, 0)) } else { 0 };
            if !self.ivars().folds.borrow().is_empty() && self.ivars().fold_run(ci).0 {
                return NSControlCharacterAction::ZeroAdvancement;
            }
            match how {
                PIPE | BREAK if self.ivars().has_rtl(ci) => NSControlCharacterAction::ParagraphBreak,
                NOTHING => NSControlCharacterAction::ZeroAdvancement,
                1.. => NSControlCharacterAction::Whitespace,
                // Where letters run both ways and marks are hidden, the Mac can
                // look for the next tab stop for ever. In a sentence a tab is
                // only a space.
                _ if a == NSControlCharacterAction::HorizontalTab && self.ivars().has_rtl(ci) && !self.ivars().in_code(ci) => NSControlCharacterAction::Whitespace,
                _ => a,
            }
        }

        #[unsafe(method(layoutManager:boundingBoxForControlGlyphAtIndex:forTextContainer:proposedLineFragment:glyphPosition:characterIndex:))]
        fn control(&self, lm: &NSLayoutManager, _g: usize, _c: &NSTextContainer, _l: NSRect, p: NSPoint, ci: usize) -> NSRect {
            // SAFETY: as above.
            let how = unsafe { lm.textStorage() }.map_or(0, |st| hidden(&st, ci, &mut NSRange::new(0, 0)));
            let core = self.ivars();
            if !core.folds.borrow().is_empty() && core.fold_run(ci).0 {
                return NSRect::new(p, NSSize::new(0.0, 1.0));
            }
            let w = match how {
                PIPE | BREAK => 1e5,
                OBJECT => {
                    let q = core.parsed();
                    let i = q.line_at(ci);
                    let rel = ci - q.starts[i];
                    q.lines[i].objects.iter().find(|o| o.range.start == rel).map_or(1.0, |o| core.drawn(&q.lines[i], o, core.room(i, &q.lines[i], rel)).size.width)
                }
                0 => core.size.get() * 0.3,
                NOTHING => 0.0,
                _ => core.size.get() * 0.2,
            };
            NSRect::new(p, NSSize::new(w, 1.0))
        }

        #[unsafe(method(layoutManager:shouldSetLineFragmentRect:lineFragmentUsedRect:baselineOffset:inTextContainer:forGlyphRange:))]
        fn settle(&self, lm: &NSLayoutManager, r: NonNull<NSRect>, u: NonNull<NSRect>, b: NonNull<f64>, _c: &NSTextContainer, g: NSRange) -> bool {
            let ci = lm.characterIndexForGlyphAtIndex(g.location);
            let end = lm.characterIndexForGlyphAtIndex((g.location + g.length).saturating_sub(1)) + 1;
            // SAFETY: AppKit passes three valid, separate values to change in place.
            unsafe { self.ivars().settle(&mut *r.as_ptr(), &mut *u.as_ptr(), &mut *b.as_ptr(), ci, end) };
            true
        }
    }

    unsafe impl NSTextStorageDelegate for TextDelegate {
        #[unsafe(method(textStorage:didProcessEditing:range:changeInLength:))]
        fn processed(&self, st: &NSTextStorage, mask: NSTextStorageEditActions, r: NSRange, delta: isize) {
            if !mask.contains(NSTextStorageEditActions::EditedCharacters) {
                return;
            }
            let core = self.ivars();
            if core.shifting.get() {
                return;
            }
            // New words take after their neighbours, which may be hidden, and
            // the Mac lays them out before they get a style of their own.
            st.removeAttribute_range(hide_key(), r);
            let text = plain(&st.string());
            let new = Rc::new(core.read(&text, r, delta));
            if let Some(m) = MainThreadMarker::new()
                // SAFETY: the layout managers of a storage are what AppKit says they are.
                && let Some(v) = st.layoutManagers().iter().find_map(|l| unsafe { l.firstTextView(m) }).and_then(|v| v.downcast::<TextView>().ok())
            {
                v.noted();
            }
            let unit = core.here.borrow().unit;
            core.folds_moved(unit + r.location, (r.length as isize - delta).max(0) as usize, r.length);
            if !core.quiet.get() {
                core.record(st, &text, r, delta);
                let old = (r.length as isize - delta).max(0) as usize;
                let was = (core.text.borrow().clone(), core.parsed.borrow().clone());
                *core.before.borrow_mut() = Some((was.0, was.1, r.location..r.location + old, r.location..r.location + r.length));
            }
            *core.text.borrow_mut() = text.into();
            let old = std::mem::replace(&mut *core.parsed.borrow_mut(), new);
            core.styled.borrow_mut().get_or_insert((old, core.active.get()));
            let (a, z) = (r.location, r.location + r.length);
            core.edited.set(Some(match core.edited.get() {
                None => (a, z),
                Some((x, y)) => (x.min(a), (y as isize + delta.max(0)).max(z as isize) as usize),
            }));
            core.row.take();
        }
    }

    unsafe impl NSTextDelegate for TextDelegate {
        #[unsafe(method(textDidChange:))]
        fn changed(&self, n: &NSNotification) {
            if let Some(v) = n.object().and_then(|o| o.downcast::<TextView>().ok()) {
                v.refresh();
                v.renumber();
                v.type_at_end();
                if let Some(h) = self.ivars().host() {
                    h.changed();
                }
            }
        }
    }

    unsafe impl NSTextViewDelegate for TextDelegate {
        #[unsafe(method(textView:willChangeSelectionFromCharacterRange:toCharacterRange:))]
        fn will_select(&self, v: &NSTextView, old: NSRange, new: NSRange) -> NSRange {
            let core = self.ivars();
            if new.length > 0 || core.source.get() || NSTextInputClient::hasMarkedText(v) {
                return new;
            }
            // A place chosen by a command is not a step from the last one.
            let old = if core.direct.get() { new.location } else { old.location };
            let mut to = new.location;
            // SAFETY: a text view's storage is what AppKit says it is.
            if core.stepping.get()
                && let Some(st) = (unsafe { v.textStorage() })
            {
                to = core.over_hidden(&st, old, to);
            }
            let to = core.snap(old, to);
            // A step does not land in lines a fold hides.
            match v.downcast_ref::<TextView>() {
                Some(v) if core.stepping.get() => NSRange::new(v.step_over_folds(old, to), 0),
                _ => NSRange::new(to, 0),
            }
        }

        #[unsafe(method(textViewDidChangeSelection:))]
        fn selected(&self, n: &NSNotification) {
            if let Some(v) = n.object().and_then(|o| o.downcast::<TextView>().ok()) {
                if !self.ivars().shifting.get() {
                    self.ivars().wide.set(None);
                    v.moved_cursor();
                }
                v.drag_along();
                v.type_at_end();
            }
        }

        #[unsafe(method(textView:clickedOnLink:atIndex:))]
        fn link(&self, _v: &NSTextView, link: &AnyObject, _i: usize) -> bool {
            if let (Some(u), Some(h)) = (link.downcast_ref::<NSString>(), self.ivars().host()) {
                h.follow(&u.to_string());
            }
            true
        }
    }
);

/// Exact UTF-16 contents. `NSString::to_string` gives up on odd input.
pub fn plain(s: &NSString) -> String {
    let n = s.length();
    let mut u = vec![0u16; n];
    if let Some(p) = NonNull::new(u.as_mut_ptr()) {
        // SAFETY: the buffer holds exactly the `n` units asked for.
        unsafe { s.getCharacters_range(p, NSRange::new(0, n)) };
    }
    String::from_utf16_lossy(&u)
}

impl Core {
    /// Reads the text after a change. In a long file that is one part, and the
    /// change is made in the whole as well.
    fn read(&self, text: &str, r: NSRange, delta: isize) -> Parsed {
        let mut book = self.book.borrow_mut();
        let Some(b) = book.as_mut() else { return parse_with(text, crate::settings::extras()) };
        let was = self.text.borrow().clone();
        let mut here = self.here.borrow_mut();
        let byte = |s: &str, unit: usize| {
            let mut n = 0;
            for (i, c) in s.char_indices() {
                if n >= unit {
                    return i;
                }
                n += c.len_utf16();
            }
            s.len()
        };
        let old = (r.length as isize - delta).max(0) as usize;
        // Whole characters, should a change have parted one.
        let a = byte(&was, r.location).min(byte(text, r.location));
        let back = (was.len() - byte(&was, r.location + old)).min(text.len() - byte(text, r.location + r.length)).min(was.len() - a).min(text.len() - a);
        let edge = |s: &str, at: usize| s.is_char_boundary(at);
        let mut a = a;
        while !edge(&was, a) || !edge(text, a) {
            a -= 1;
        }
        let mut back = back;
        while !edge(&was, was.len() - back) || !edge(text, text.len() - back) {
            back -= 1;
        }
        b.change(here.byte.start + a..here.byte.start + was.len() - back, &text.as_bytes()[a..text.len() - back]);
        here.byte.end = here.byte.end - was.len() + text.len();
        // A cursor that is not in the view keeps its place in the text.
        if let Some((x, y)) = self.wide.get() {
            let start = here.unit + r.location;
            let shift = |at: usize| catchword::undo::moved(at, &(start..start + old), r.length);
            self.wide.set(Some((shift(x), shift(y))));
        }
        drop(was);
        drop(here);
        drop(book);
        let here = self.here.borrow();
        let mut p = parse_part(text, &here.lead, crate::settings::extras());
        if p.lines.iter().any(|l| l.kind == Kind::Toc) {
            p.toc = self.book.borrow().as_ref().map(|b| b.heads().into_iter().map(|h| catchword::markdown::Heading { level: h.level, line: 0, text: h.text }).collect());
        }
        p
    }

    /// The first character of a hidden stretch has a glyph of no width, so
    /// that a wrapped line starting there has places (see `generate`). The
    /// Mac would stop the cursor before it as well as after it, at the same
    /// place on screen. A step goes over the stretch, as if it had no glyph.
    fn over_hidden(&self, st: &NSTextStorage, old: usize, new: usize) -> usize {
        let p = self.parsed();
        let i = p.line_at(new);
        let Some(l) = p.lines.get(i) else { return new };
        let at = p.starts[i];
        let (edge, end) = (at + l.prefix, at + l.len);
        let mut run = NSRange::new(0, 0);
        // Tables and the marks at the start of a line are `snap`'s.
        if !l.cells.is_empty() || l.kind == Kind::Row(RowKind::Delimiter) || new < edge || new >= end || hidden(st, new, &mut run) != NOTHING {
            return new;
        }
        let after = (run.location + run.length).min(end);
        if new > old || after != old {
            return after;
        }
        // A step back from just after the stretch: on to the character before it.
        let text = st.string();
        let mut q = run.location;
        loop {
            if q <= edge {
                return if i > 0 { at - (p.lines[i - 1].full - p.lines[i - 1].len) } else { edge };
            }
            let c = text.rangeOfComposedCharacterSequenceAtIndex(q - 1).location.max(edge);
            if hidden(st, c, &mut run) != NOTHING {
                return c;
            }
            q = run.location.max(edge).min(c);
        }
    }

    /// Keeps the cursor out of characters that cannot be seen.
    fn snap(&self, old: usize, new: usize) -> usize {
        let p = self.parsed();
        let i = p.line_at(new);
        let Some(l) = p.lines.get(i) else { return new };
        let (at, back) = (p.starts[i], new < old);
        let rel = new - at;
        if l.kind == Kind::Row(RowKind::Delimiter) {
            return if back && i > 0 {
                let h = &p.lines[i - 1];
                p.starts[i - 1] + h.cells.last().map_or(h.len, |c| c.inner.end)
            } else if i + 1 < p.lines.len() {
                self.snap(old, p.starts[i + 1])
            } else {
                new
            };
        }
        let step_back = |edge: usize| {
            // One step left of the visible start goes to the line above.
            if back && old == at + edge && i > 0 { Some(self.snap(old + 1, at - (p.lines[i - 1].full - p.lines[i - 1].len))) } else { None }
        };
        if !l.cells.is_empty() {
            let c = l.cells.partition_point(|c| c.outer.end < rel).min(l.cells.len() - 1);
            let inner = &l.cells[c].inner;
            if rel < inner.start {
                if back && old == at + inner.start {
                    return if c > 0 { at + l.cells[c - 1].inner.end } else { step_back(inner.start).unwrap_or(at + inner.start) };
                }
                return at + inner.start;
            }
            if rel > inner.end {
                if !back && old == at + inner.end {
                    return match l.cells.get(c + 1) {
                        Some(n) => at + n.inner.start,
                        None if i + 1 < p.lines.len() => self.snap(old, p.starts[i + 1]),
                        None => at + inner.end,
                    };
                }
                return at + inner.end;
            }
            return new;
        }
        if rel < l.prefix {
            // A paragraph's leading spaces are still places in the text. Cut of
            // the first word leaves them, and the caret must stay in front so
            // Paste puts the words back.
            if l.kind == Kind::Para && l.marker.is_none() && l.quote == 0 {
                return new;
            }
            // One step left of the first word still goes to the line above.
            if let Some(to) = step_back(l.prefix) {
                return to;
            }
            // A list or quote prefix grows over the spaces Cut of the first
            // word leaves. Those spaces are still places, so Paste can put
            // the words back.
            if l.kind == Kind::Para && self.text.borrow().encode_utf16().skip(at + rel).take(l.prefix - rel).all(|u| u == u16::from(b' ') || u == u16::from(b'\t')) {
                return new;
            }
            return at + l.prefix;
        }
        new
    }
}

define_class!(
    // SAFETY: NSTextView may be subclassed; no Drop is implemented.
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[name = "CWTextView"]
    #[ivars = Rc<Core>]
    pub struct TextView;

    impl TextView {
        #[unsafe(method(textContainerOrigin))]
        fn container_origin(&self) -> NSPoint {
            // A scrolled code line can start left of the container. AppKit would
            // otherwise slide the whole page to keep that used rect in view.
            let inset = self.textContainerInset();
            // SAFETY: the same call, passed on, then the sideways origin is kept.
            let o: NSPoint = unsafe { msg_send![super(self), textContainerOrigin] };
            NSPoint::new(inset.width, o.y)
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, s: NSSize) {
            let core = self.ivars();
            let old = self.frame().size.width;
            let narrow = s.width < core.size.get() * 34.0;
            let flip = core.narrow.replace(narrow) != narrow;
            let start = self.visibleRect().origin.y <= 0.5;
            if (old - s.width).abs() > 0.1 {
                core.row.take();
                core.measure_tables(s.width);
                core.measure_codes(s.width);
            }
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), setFrameSize: s] };
            if self.is_long() && !core.shifting.get() {
                self.outgrow();
            }
            if flip {
                self.restyle();
            }
            // Lines that move while the page gets its new width take the page along.
            if start && !self.is_long() && self.visibleRect().origin.y > 0.5 {
                self.scrollPoint(NSPoint::ZERO);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, r: NSRect) {
            self.restack();
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), drawRect: r] };
            self.draw_stuck();
            self.draw_corner();
            self.draw_copy();
            self.draw_folds();
            self.draw_peek();
        }

        #[unsafe(method(knowsPageRange:))]
        fn knows_page_range(&self, range: *mut NSRange) -> bool {
            crate::paging::plan(self, range)
        }

        #[unsafe(method(rectForPage:))]
        fn rect_for_page(&self, page: isize) -> NSRect {
            crate::paging::rect(self, page)
        }

        #[unsafe(method(drawPageBorderWithSize:))]
        fn draw_page_border(&self, size: NSSize) {
            crate::paging::border(self, size);
        }

        #[unsafe(method(beginPageInRect:atPlacement:))]
        fn begin_page(&self, r: NSRect, at: NSPoint) {
            self.ivars().sheets.borrow_mut().push((r, at));
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), beginPageInRect: r, atPlacement: at] }
        }

        #[unsafe(method(drawInsertionPointInRect:color:turnedOn:))]
        fn draw_caret(&self, r: NSRect, color: &NSColor, on: bool) {
            #[cfg(feature = "dev")]
            DRAWN.with(|d| d.set(Some(r)));
            if self.ivars().reading.get() {
                return;
            }
            NSGraphicsContext::saveGraphicsState_class();
            if let Some(f) = self.frame_at(self.sel().location) {
                NSBezierPath::clipRect(f);
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), drawInsertionPointInRect: r, color: color, turnedOn: on] }
            NSGraphicsContext::restoreGraphicsState_class();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            if !self.slide_table(e) && !self.slide_code(e) {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), scrollWheel: e] }
            }
        }

        /// A pinch on the trackpad: one size larger or smaller for each `PINCH` of it.
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, e: &NSEvent) {
            if self.ivars().slide.get() {
                return;
            }
            if e.phase() == NSEventPhase::Began {
                self.ivars().pinch.set(0.0);
            }
            self.pinched(e.magnification());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            if self.ivars().slide.get() {
                crate::present::clicked();
                return;
            }
            let core = self.ivars();
            let at = self.convertPoint_fromView(e.locationInWindow(), None);
            if self.copy_at(at) || self.fold_click(at) {
                return;
            }
            if self.out_of_frame(at) {
                // A cell scrolled out of sight takes no click.
                return;
            }
            // A heading click sorts and moves the caret; a corner drag resizes.
            // Reading must leave the hidden insertion point and the view as they were.
            if !self.reading() && self.sort_heading(at) {
                return;
            }
            if let Some((ch, r)) = self.box_at(at) {
                if self.reading() && !(crate::settings::on("ReadTick") && core.host().is_some_and(|h| h.may_tick())) {
                    return;
                }
                self.press(ch, r);
                return;
            }
            if !self.reading()
                && let Some(h) = self.corner().filter(|h| on_corner(h, at))
            {
                self.drag_corner(h, at);
                return;
            }
            if e.modifierFlags().contains(NSEventModifierFlags::Command)
                && let Some(u) = self.link_at(at).or_else(|| self.diagram_link_at(at))
                && let Some(h) = core.host()
            {
                h.follow(&u);
                return;
            }
            // A reference to a formula is followed by Command-click, or by a click while reading.
            if (e.modifierFlags().contains(NSEventModifierFlags::Command) || self.reading())
                && let Some(u) = self.formula_ref_at(at)
                && let Some(h) = core.host()
            {
                h.follow(&u);
                return;
            }
            if self.contents_at(at)
                && let Some(h) = core.host()
            {
                h.contents();
                return;
            }
            if let Some((i, n, o)) = self.object_at(at)
                && let What::Media(m) = &o.what
            {
                self.play(i, n, m);
                return;
            }
            if let Some((_, _, o)) = self.object_at(at)
                && let What::Picture(p) = &o.what
                && !core.web.get()
                && matches!(pictures::place(&p.src, &core.folder.borrow(), None), Some(Place::Web(_)))
                && let Some(h) = core.host()
            {
                h.allow_web();
                return;
            }
            // A double-click, or a click while reading, on a picture or a diagram fills the window with it.
            if (e.clickCount() == 2 || self.reading())
                && let Some((i, n, o)) = self.object_at(at)
                && matches!(o.what, What::Picture(_) | What::Diagram(..))
                && let Some(h) = core.host()
            {
                h.look_closely(i, n);
                return;
            }
            // A click while reading must not move the hidden insertion point.
            // Leaving reading then keeps marks hidden unless the caret was already there.
            if self.reading() {
                return;
            }
            if e.modifierFlags().contains(NSEventModifierFlags::Shift) && self.click_far(at) {
                return;
            }
            // Marks appear when the button comes up, so nothing moves under the pointer.
            if self.is_long() && e.clickCount() < 2 {
                self.begin_drag(at, e.modifierFlags().contains(NSEventModifierFlags::Shift));
            }
            core.tracking.set(true);
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), mouseDown: e] };
            core.tracking.set(false);
            core.drag_from.set(None);
            core.engaged.set(true);
            self.update_active();
            self.follow_page();
        }

        #[unsafe(method(autoscroll:))]
        fn autoscroll(&self, e: &NSEvent) -> bool {
            // SAFETY: the same call, passed on.
            let ok: bool = unsafe { msg_send![super(self), autoscroll: e] };
            self.follow_page();
            self.drag_along();
            ok
        }

        /// While the cursor is not in the view, the view's own idea of it is
        /// wrong, and nothing may be changed there. A drop or a spelling
        /// correction names its own place in the view, so that change is let
        /// through after the selection is moved there.
        #[unsafe(method(shouldChangeTextInRange:replacementString:))]
        fn may_change(&self, r: NSRange, s: Option<&NSString>) -> bool {
            let core = self.ivars();
            if core.reading.get() && !core.tick_ok.get() {
                return false.into();
            }
            if core.tick_ok.get() {
                return true.into();
            }
            // Nothing a fold hides is changed while it cannot be seen.
            self.open_for_edit(r);
            let lost = core.wide.get().is_some() && !core.placed.get();
            let lost = lost && !self.take_named(r);
            if lost {
                NSBeep();
            }
            // SAFETY: the same call, passed on.
            !lost && unsafe { msg_send![super(self), shouldChangeTextInRange: r, replacementString: s] }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn mark(&self, s: &AnyObject, sel: NSRange, r: NSRange) {
            let r = self.own_place(r);
            if !self.composing() {
                self.gather(true);
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), setMarkedText: s, selectedRange: sel, replacementRange: r] }
        }

        #[unsafe(method(delete:))]
        fn delete_chosen(&self, s: Option<&AnyObject>) {
            if self.gather(true) {
                return;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), delete: s] }
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, s: objc2::runtime::Sel) {
            // SAFETY: the same call, passed on.
            let pass = |s: objc2::runtime::Sel| unsafe { msg_send![super(self), doCommandBySelector: s] };
            if self.ivars().reading.get() && self.reading_command(s) {
                return;
            }
            if !self.do_long(s, pass) {
                let name = s.name().to_bytes();
                let step = name.starts_with(b"move") || name.starts_with(b"page");
                let was = self.ivars().stepping.replace(step);
                pass(s);
                self.ivars().stepping.set(was);
            }
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, s: Option<&AnyObject>) {
            if self.is_long() {
                self.choose(0, self.units());
                return;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), selectAll: s] }
        }

        #[unsafe(method(findPattern:))]
        fn find_pattern(&self, _s: Option<&AnyObject>) {
            crate::seek::ask(self, self.mtm());
        }

        #[unsafe(method(expandSnippet:))]
        fn expand_snippet_action(&self, _s: Option<&AnyObject>) {
            self.expand_snippet();
        }

        #[unsafe(method(findPatternNext:))]
        fn find_pattern_next(&self, _s: Option<&AnyObject>) {
            crate::seek::again(self, self.mtm());
        }

        #[unsafe(method(performTextFinderAction:))]
        fn find_action(&self, s: Option<&AnyObject>) {
            if let (Some(h), Some(a)) = (self.ivars().host(), crate::long::action(s)) {
                h.find(a.0);
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, e: &NSEvent) -> Option<Retained<NSMenu>> {
            let own = self.own_menu(e);
            // SAFETY: the same call, passed on.
            own.or_else(|| {
                // The text view would select the word under the pointer, which beside
                // a line is the line break; the cursor goes to the click instead.
                let keep = self.right_click_select(e);
                // The heading right-clicked, not the one the caret was in.
                let head = self.on_heading().then(|| self.heading_link()).flatten();
                let m: Option<Retained<NSMenu>> = unsafe { msg_send![super(self), menuForEvent: e] };
                if let Some(r) = keep {
                    self.setSelectedRange(r);
                }
                if let Some(m) = m.as_ref().filter(|_| self.in_table() && self.isEditable()) {
                    table_menu(m);
                }
                if let (Some(m), Some(h)) = (m.as_ref(), head) {
                    heading_menu(m, &h);
                }
                // Read Only and Reading Mode are not editable: Cut, Paste and other edits stay off the menu. Copy stays.
                if let Some(m) = m.as_ref().filter(|_| !self.isEditable() || self.reading()) {
                    reading_menu(m);
                }
                m
            })
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            let at = self.convertPoint_fromView(e.locationInWindow(), None);
            let hover = self.char_at(at).and_then(|ch| {
                let p = self.ivars().parsed();
                let i = p.line_at(ch);
                self.note_peek(&p, i, ch - p.starts[i], true).or_else(|| self.link_peek(&p, i, ch - p.starts[i]))
            });
            if hover.is_some() || self.ivars().peek.borrow().as_ref().is_some_and(|k| k.pointer) {
                self.set_peek(hover.or_else(|| self.wanted_peek()));
            }
            if self.corner().is_some_and(|h| on_corner(&h, at)) {
                NSCursor::crosshairCursor().set();
                return;
            }
            if self.box_at(self.convertPoint_fromView(e.locationInWindow(), None)).is_some() {
                NSCursor::arrowCursor().set();
                return;
            }
            if self.contents_at(at) || self.diagram_link_at(at).is_some() {
                NSCursor::pointingHandCursor().set();
                return;
            }
            self.hover_code(at);
            self.hover_fold(at);
            if self.copy_button_at(at).is_some() {
                NSCursor::pointingHandCursor().set();
                return;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), mouseMoved: e] }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, e: &NSEvent) {
            self.hover_code_off();
            self.hover_fold_off();
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), mouseExited: e] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            if e.keyCode() == 53
                && let Some(h) = self.ivars().host()
                && h.find_shown()
            {
                h.hide_find();
                return;
            }
            if self.ivars().reading.get() {
                if self.reading_key(e) {
                    return;
                }
                let flags = e.modifierFlags();
                if flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option) {
                    // SAFETY: the same call, passed on.
                    unsafe { msg_send![super(self), keyDown: e] }
                }
                return;
            }
            if !self.ivars().engaged.replace(true) {
                self.start_here();
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), keyDown: e] }
        }

        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, s: &AnyObject, r: NSRange) {
            if self.ivars().reading.get() {
                return;
            }
            let named = self.take_named(r);
            let r = if named { r } else { self.own_place(r) };
            let plain_text = s.downcast_ref::<NSString>().map(plain).or_else(|| s.downcast_ref::<NSAttributedString>().map(|a| plain(&a.string())));
            // A bracket or a quote can go around the selection, which must
            // then stay; anything else takes its place.
            let mark = plain_text.as_deref().is_some_and(|t| t.len() == 1 && t.chars().all(|c| c.is_ascii_punctuation()));
            if !named && !(mark && r.location == NSNotFound as usize && !self.composing() && self.gather_whole()) {
                self.gather(true);
            }
            if let Some(t) = plain_text.filter(|t| !t.is_empty())
                && r.location == NSNotFound as usize
                && !self.composing()
                && self.type_in_cell(&t)
            {
                return;
            }
            let own = s.downcast_ref::<NSString>().map(plain).filter(|_| r.location == NSNotFound as usize && !self.composing());
            if own.as_ref().is_some_and(|t| self.typed(t)) {
                return;
            }
            // SAFETY: the same call, passed on.
            let _: () = unsafe { msg_send![super(self), insertText: s, replacementRange: r] };
            if own.is_some_and(|t| t.ends_with(|c: char| c.is_ascii_alphanumeric()))
                && self.completing().is_some()
                && !self.completions().is_empty()
                && self.window().is_some_and(|w| w.isKeyWindow())
            {
                // SAFETY: a plain call on the main thread.
                unsafe { self.complete(None) };
            }
        }

        #[unsafe(method(rangeForUserCompletion))]
        fn completion_range(&self) -> NSRange {
            self.completing().map_or(NSRange::new(NSNotFound as usize, 0), |c| c.0)
        }

        #[unsafe(method_id(completionsForPartialWordRange:indexOfSelectedItem:))]
        fn completion_list(&self, _r: NSRange, at: *mut isize) -> Option<Retained<NSArray<NSString>>> {
            if !at.is_null() {
                // SAFETY: AppKit passes null or a place for the number.
                unsafe { *at = 0 };
            }
            let all: Vec<_> = self.completions().iter().map(|s| NSString::from_str(s)).collect();
            Some(NSArray::from_retained_slice(&all))
        }

        /// Nothing goes into the text until one is chosen with Return or Tab.
        #[unsafe(method(insertCompletion:forPartialWordRange:movement:isFinal:))]
        fn insert_completion(&self, word: &NSString, _r: NSRange, movement: isize, last: bool) {
            if last && (movement == 0x10 || movement == 0x11) {
                self.take_completion(&word.to_string());
            }
        }

        #[unsafe(method(format:))]
        fn format_item(&self, i: &NSMenuItem) {
            self.format(i.tag());
        }

        #[unsafe(method(makeLink:))]
        fn link_item(&self, _s: Option<&AnyObject>) {
            self.make_link();
        }

        #[unsafe(method(frontMatter:))]
        fn front_matter_item(&self, _s: Option<&AnyObject>) {
            self.front_matter();
        }

        #[unsafe(method(newTable:))]
        fn new_table(&self, _s: Option<&AnyObject>) {
            if let Some((rows, columns)) = crate::window::ask_table_size(self.mtm()) {
                self.command(catchword::edit::Cmd::NewTable(rows, columns), "Table");
            }
        }

        #[unsafe(method(selectStyled:))]
        fn select_styled_item(&self, _s: Option<&AnyObject>) {
            self.select_styled();
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Usual);
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _s: Option<&AnyObject>) {
            if self.isEditable() && self.copy_far() {
                self.gather(true);
            } else if self.sel().length > 0 && self.isEditable() {
                self.copy_as(Copy::Usual);
                self.edit(self.sel(), "", Some("Cut"));
            }
        }

        #[unsafe(method(copyMarkdown:))]
        fn copy_markdown(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Markdown);
        }

        #[unsafe(method(copyHTML:))]
        fn copy_html(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Html);
        }

        #[unsafe(method(copyWords:))]
        fn copy_words(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Words);
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _s: Option<&AnyObject>) {
            self.step(false);
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _s: Option<&AnyObject>) {
            self.step(true);
        }

        #[unsafe(method(copyCode:))]
        fn copy_code(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Code);
        }

        /// Copy As > Link to Heading: `#name`, as a link to the heading is written.
        #[unsafe(method(copyHeadingLink:))]
        fn copy_heading_link(&self, s: Option<&AnyObject>) {
            // From the right-click menu it is the heading clicked; from Edit, the caret's.
            let clicked = s.and_then(|s| s.downcast_ref::<NSMenuItem>()).and_then(|i| i.representedObject()).and_then(|o| o.downcast::<NSString>().ok()).map(|s| s.to_string());
            if let Some(l) = clicked.or_else(|| self.heading_link()) {
                let b = crate::commands::board();
                b.clearContents();
                // SAFETY: the type name is a constant exported by AppKit.
                b.setString_forType(&NSString::from_str(&l), unsafe { NSPasteboardTypeString });
            }
        }

        #[unsafe(method(copyCSV:))]
        fn copy_csv(&self, _s: Option<&AnyObject>) {
            self.copy_as(Copy::Csv);
        }

        #[unsafe(method(pastePlain:))]
        fn paste_plain(&self, _s: Option<&AnyObject>) {
            // SAFETY: the type name is a constant exported by AppKit.
            if let Some(s) = crate::commands::board().stringForType(unsafe { NSPasteboardTypeString }) {
                self.put_in(plain(&s));
            }
        }

        /// The system's own check does not know these commands.
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, i: &NSMenuItem) -> bool {
            let any = self.sel().length > 0;
            match i.action() {
                Some(a) if a == sel!(format:) => self.can(i.tag()),
                Some(a) if [sel!(copyMarkdown:), sel!(copyHTML:), sel!(copyWords:)].contains(&a) => any,
                Some(a) if a == sel!(undo:) || a == sel!(redo:) => {
                    let redo = a == sel!(redo:);
                    let (word, next) = (if redo { "Redo" } else { "Undo" }, self.can_step(redo));
                    i.setTitle(&NSString::from_str(format!("{word} {}", next.as_deref().unwrap_or_default()).trim()));
                    next.is_some()
                }
                Some(a) if a == sel!(performTextFinderAction:) => true,
                Some(a) if a == sel!(copyCode:) => self.code_here().is_some(),
                Some(a) if a == sel!(copyCSV:) => self.in_table(),
                Some(a) if a == sel!(copyHeadingLink:) => self.heading_link().is_some(),
                Some(a) if [sel!(makeLink:), sel!(newTable:), sel!(frontMatter:), sel!(pastePlain:), sel!(expandSnippet:)].contains(&a) => self.isEditable(),
                Some(a) if a == sel!(tickLine:) => self.isEditable() || (self.reading() && crate::settings::on("ReadTick")),
                Some(a) if [sel!(selectStyled:), sel!(findPattern:), sel!(findPatternNext:)].contains(&a) => true,
                // Reading Mode and Read Only are not editable: Cut and Paste stay unavailable. Copy still goes to super.
                Some(a) if a == sel!(cut:) || a == sel!(paste:) => {
                    // SAFETY: the same call, passed on.
                    self.isEditable() && unsafe { msg_send![super(self), validateMenuItem: i] }
                }
                // SAFETY: the same call, passed on.
                _ => unsafe { msg_send![super(self), validateMenuItem: i] },
            }
        }

        #[unsafe(method(fold:))]
        fn fold_item(&self, s: Option<&AnyObject>) {
            let tag = s.and_then(|s| s.downcast_ref::<NSMenuItem>()).map_or(folds::HERE, |i| i.tag());
            self.fold(tag);
        }

        #[unsafe(method(insertNewline:))]
        fn insert_newline(&self, _s: Option<&AnyObject>) {
            self.newline();
        }

        #[unsafe(method(insertLineBreak:))]
        fn insert_line_break(&self, _s: Option<&AnyObject>) {
            self.line_break();
        }

        #[unsafe(method(insertTab:))]
        fn insert_tab(&self, s: Option<&AnyObject>) {
            if !self.tab(false) {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), insertTab: s] }
            }
        }

        #[unsafe(method(insertBacktab:))]
        fn insert_backtab(&self, _s: Option<&AnyObject>) {
            self.tab(true);
        }

        #[unsafe(method(deleteBackward:))]
        fn delete_backward(&self, s: Option<&AnyObject>) {
            if !self.unmark() && !self.unpair() {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), deleteBackward: s] }
            }
        }

        /// Command-Delete. The Mac finds the start of the line from the
        /// layout, where hidden marks have no place, and took words of the
        /// line before with it.
        #[unsafe(method(deleteToBeginningOfLine:))]
        fn delete_to_line_start(&self, s: Option<&AnyObject>) {
            let sel = self.sel();
            if sel.length > 0 || self.composing() {
                // SAFETY: the same call, passed on.
                return unsafe { msg_send![super(self), deleteToBeginningOfLine: s] };
            }
            let at = sel.location;
            let from = if at > 0 { self.layout().line_start(at - 1) } else { 0 };
            if let Some(r) = catchword::edit::to_line_start(&self.ivars().parsed(), at, from, self.ivars().source.get()) {
                self.edit(NSRange::new(r.start, r.len()), "", None);
            }
        }

        #[unsafe(method(moveUp:))]
        fn move_up(&self, s: Option<&AnyObject>) {
            if !self.row_step(true) {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), moveUp: s] }
            }
        }

        #[unsafe(method(moveDown:))]
        fn move_down(&self, s: Option<&AnyObject>) {
            if !self.row_step(false) {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), moveDown: s] }
            }
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _s: Option<&AnyObject>) {
            // SAFETY: the type name is a constant exported by AppKit.
            let board = crate::commands::board();
            let s = board.stringForType(unsafe { NSPasteboardTypeString });
            if self.isEditable()
                && let Some(h) = self.ivars().host()
            {
                let f = files(&board);
                if !f.is_empty() && f.iter().all(|u| u.path().is_some_and(|p| pictures::is_picture(std::path::Path::new(&p.to_string())))) {
                    h.drop_files(f, self.sel().location);
                    return;
                }
                if s.is_none() {
                    // SAFETY: the type names are constants exported by AppKit.
                    let (png, tiff) = unsafe { (board.dataForType(NSPasteboardTypePNG), board.dataForType(NSPasteboardTypeTIFF)) };
                    if let Some(d) = png.map(|d| d.to_vec()).or_else(|| pictures::png(&*tiff?)) {
                        h.paste_picture(d);
                        return;
                    }
                }
            }
            let Some(s) = s.filter(|_| self.isEditable()) else { return };
            // What it becomes depends on where it goes, which must be in the view.
            self.gather(true);
            self.put_in(self.rich_paste().unwrap_or_else(|| plain(&s)));
        }

        #[unsafe(method(tickLine:))]
        fn tick_line(&self, _s: Option<&AnyObject>) {
            self.gather(false);
            let core = self.ivars();
            let p = core.parsed();
            let i = p.line_at(self.sel().location);
            let Some(l) = p.lines.get(i) else { return };
            let at = match l.marker {
                Some(Marker::Task { at, .. }) => Some(at),
                _ => l.cells.iter().find(|c| c.task.is_some()).map(|c| c.inner.start + 1),
            };
            match at {
                Some(a) => self.toggle(p.starts[i] + a, false),
                None if !l.cells.is_empty() => {
                    self.command(catchword::edit::Cmd::Row { below: true }, "Row Below");
                }
                None => NSBeep(),
            }
        }

        #[unsafe(method(accessibilityNumberOfCharacters))]
        fn ax_characters(&self) -> isize {
            if self.is_long() {
                self.units() as isize
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityNumberOfCharacters] }
            }
        }

        #[unsafe(method_id(accessibilityValue))]
        fn ax_value(&self) -> Option<Retained<AnyObject>> {
            if self.is_long() {
                Some(Retained::into_super(Retained::into_super(NSString::from_str(&self.whole().whole()))))
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityValue] }
            }
        }

        #[unsafe(method_id(accessibilitySelectedText))]
        fn ax_selected_text(&self) -> Option<Retained<NSString>> {
            if self.is_long() {
                let r = self.chosen();
                let t = self.whole();
                Some(NSString::from_str(&t.string(t.byte_of(r.start)..t.byte_of(r.end))))
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilitySelectedText] }
            }
        }

        #[unsafe(method(accessibilitySelectedTextRange))]
        fn ax_selected_range(&self) -> NSRange {
            if self.is_long() {
                let r = self.chosen();
                NSRange::new(r.start, r.len())
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilitySelectedTextRange] }
            }
        }

        #[unsafe(method(setAccessibilitySelectedTextRange:))]
        fn set_ax_selected_range(&self, r: NSRange) {
            if self.is_long() {
                self.place_ax(r);
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), setAccessibilitySelectedTextRange: r] }
            }
        }

        #[unsafe(method_id(accessibilitySelectedTextRanges))]
        fn ax_selected_ranges(&self) -> Option<Retained<NSArray<NSValue>>> {
            if self.is_long() {
                let r = self.chosen();
                // SAFETY: a range is a plain value.
                Some(NSArray::from_retained_slice(&[unsafe { NSValue::valueWithRange(NSRange::new(r.start, r.len())) }]))
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilitySelectedTextRanges] }
            }
        }

        #[unsafe(method(setAccessibilitySelectedTextRanges:))]
        fn set_ax_selected_ranges(&self, ranges: &NSArray<NSValue>) {
            if self.is_long() {
                if let Some(v) = ranges.firstObject() {
                    // SAFETY: the values are ranges.
                    self.place_ax(unsafe { v.rangeValue() });
                }
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), setAccessibilitySelectedTextRanges: ranges] }
            }
        }

        #[unsafe(method(accessibilityVisibleCharacterRange))]
        fn ax_visible(&self) -> NSRange {
            if self.is_long() {
                let r = self.in_view();
                NSRange::new(r.start, r.len())
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityVisibleCharacterRange] }
            }
        }

        #[unsafe(method(accessibilityLineForIndex:))]
        fn ax_line_for_index(&self, index: isize) -> isize {
            if self.is_long() {
                let t = self.whole();
                let i = (index.max(0) as usize).min(t.units());
                t.line_of(t.byte_of(i)) as isize
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityLineForIndex: index] }
            }
        }

        #[unsafe(method(accessibilityRangeForLine:))]
        fn ax_range_for_line(&self, line: isize) -> NSRange {
            if self.is_long() {
                self.line_range(line)
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityRangeForLine: line] }
            }
        }

        #[unsafe(method(accessibilityRangeForIndex:))]
        fn ax_range_for_index(&self, index: isize) -> NSRange {
            if self.is_long() {
                let n = self.units();
                let i = (index.max(0) as usize).min(n.saturating_sub(1));
                NSRange::new(i, usize::from(n > 0))
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityRangeForIndex: index] }
            }
        }

        #[unsafe(method(accessibilityInsertionPointLineNumber))]
        fn ax_caret_line(&self) -> isize {
            if self.is_long() {
                let t = self.whole();
                t.line_of(t.byte_of(self.chosen().start.min(t.units()))) as isize
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityInsertionPointLineNumber] }
            }
        }

        #[unsafe(method(accessibilityFrameForRange:))]
        fn ax_frame_for_range(&self, r: NSRange) -> NSRect {
            if self.is_long() {
                let unit = self.core().here.borrow().unit;
                let held = unit..unit + self.storage().length();
                let end = r.location.saturating_add(r.length);
                if r.location >= held.start && end <= held.end {
                    let local = NSRange::new(r.location - unit, r.length);
                    // SAFETY: the same call, passed on, with a range in the view.
                    unsafe { msg_send![super(self), accessibilityFrameForRange: local] }
                } else {
                    NSRect::ZERO
                }
            } else {
                // SAFETY: the same call, passed on.
                unsafe { msg_send![super(self), accessibilityFrameForRange: r] }
            }
        }

        #[unsafe(method_id(accessibilityStringForRange:))]
        fn spoken_string(&self, r: NSRange) -> Option<Retained<NSString>> {
            Some(NSString::from_str(&self.spoken(r)))
        }

        #[unsafe(method_id(accessibilityAttributedStringForRange:))]
        fn spoken_attributed(&self, r: NSRange) -> Option<Retained<NSAttributedString>> {
            Some(NSAttributedString::from_nsstring(&NSString::from_str(&self.spoken(r))))
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, s: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if !files(&s.draggingPasteboard()).is_empty() {
                return NSDragOperation::Copy;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), draggingEntered: s] }
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, s: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if !files(&s.draggingPasteboard()).is_empty() {
                return NSDragOperation::Copy;
            }
            // SAFETY: the same call, passed on.
            unsafe { msg_send![super(self), draggingUpdated: s] }
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare_drag(&self, s: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            // SAFETY: the same call, passed on.
            !files(&s.draggingPasteboard()).is_empty() || unsafe { msg_send![super(self), prepareForDragOperation: s] }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, s: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let f = files(&s.draggingPasteboard());
            let at = self.characterIndexForInsertionAtPoint(self.convertPoint_fromView(s.draggingLocation(), None));
            if self.ivars().wide.get().is_some() {
                let u = self.ivars().here.borrow().unit + at;
                self.choose(u, u);
            }
            if f.is_empty() {
                // SAFETY: the same call, passed on.
                return unsafe { msg_send![super(self), performDragOperation: s] };
            }
            if let Some(h) = self.ivars().host() {
                h.drop_files(f, at);
            }
            true
        }
    }
);

fn files(s: &NSPasteboard) -> Vec<Retained<NSURL>> {
    let Some(items) = s.pasteboardItems() else { return Vec::new() };
    items
        .iter()
        // SAFETY: the type name is a constant exported by AppKit.
        .filter_map(|i| i.stringForType(unsafe { NSPasteboardTypeFileURL }))
        .filter_map(|s| NSURL::URLWithString(&s))
        .collect()
}

impl TextView {
    /// The view, and the delegate that must live as long as it does.
    pub fn new(mtm: MainThreadMarker, size: f64, host: Weak<dyn Host>) -> (Retained<TextView>, Retained<TextDelegate>) {
        let core = Rc::new(Core::default());
        core.size.set(size);
        *core.parsed.borrow_mut() = Rc::new(parse(""));
        *core.host.borrow_mut() = Some(host);
        let st = NSTextStorage::new();
        // SAFETY: plain initialisers of the superclasses.
        let (lm, tc, d): (Retained<Layout>, Retained<Container>, Retained<TextDelegate>) = unsafe {
            (
                msg_send![super(Layout::alloc().set_ivars(core.clone())), init],
                msg_send![super(Container::alloc().set_ivars(core.clone())), initWithSize: NSSize::new(600.0, 1e7)],
                msg_send![super(TextDelegate::alloc(mtm).set_ivars(core.clone())), init],
            )
        };
        tc.setLineFragmentPadding(0.0);
        tc.setWidthTracksTextView(true);
        // SAFETY: the plain initializer of the class above.
        let ts: Retained<Typesetter> = unsafe { msg_send![super(Typesetter::alloc().set_ivars(core.clone())), init] };
        lm.setTypesetter(&ts);
        lm.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        lm.setAllowsNonContiguousLayout(true);
        lm.addTextContainer(&tc);
        st.addLayoutManager(&lm);
        // Our caller keeps the delegate for as long as the view.
        st.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(600.0, 400.0));
        // SAFETY: the designated initialiser, with a container that has a layout manager and a storage.
        let v: Retained<TextView> = unsafe { msg_send![super(TextView::alloc(mtm).set_ivars(core)), initWithFrame: frame, textContainer: &*tc] };
        v.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        v.setMinSize(NSSize::ZERO);
        v.setMaxSize(NSSize::new(1e7, 1e7));
        v.setVerticallyResizable(true);
        v.setHorizontallyResizable(false);
        v.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        v.setTextContainerInset(NSSize::new(0.0, 28.0));
        v.setRichText(false);
        v.setImportsGraphics(false);
        // The view keeps its own steps: see undo.rs.
        v.setAllowsUndo(false);
        // Nothing may change characters the person did not type.
        v.setAutomaticQuoteSubstitutionEnabled(false);
        v.setAutomaticDashSubstitutionEnabled(false);
        v.setAutomaticTextReplacementEnabled(false);
        v.setAutomaticSpellingCorrectionEnabled(false);
        v.setAutomaticLinkDetectionEnabled(false);
        v.setAutomaticDataDetectionEnabled(false);
        v.setSmartInsertDeleteEnabled(false);
        v.setUsesFontPanel(false);
        v.setUsesFindBar(false);
        v.setIncrementalSearchingEnabled(false);
        v.wear();
        v.track_pointer();
        // SAFETY: the keys are given values of the classes AppKit documents.
        unsafe {
            let link = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSCursorAttributeName], &[&**NSCursor::pointingHandCursor()]);
            v.setLinkTextAttributes(Some(&link));
            v.registerForDraggedTypes(&NSArray::from_slice(&[NSPasteboardTypeFileURL, NSPasteboardTypeString]));
        }
        (v, d)
    }

    /// Marks the page to be drawn again. The Mac lays out all that is marked, so
    /// in a long file that is no more than what is on screen or close to it.
    pub fn redraw(&self) {
        if self.ivars().paper.get() {
            // Not on screen. It would be laid out over and over for nothing.
        } else if !self.is_long() {
            self.setNeedsDisplay(true);
        } else if !self.ivars().shifting.get() {
            let (see, ready) = (self.visibleRect(), NSIntersectionRect(self.preparedContentRect(), self.bounds()));
            self.setNeedsDisplayInRect(if ready.size.height < 4.0 * see.size.height { NSUnionRect(see, ready) } else { see });
        }
    }

    /// The cursor was moved.
    pub fn moved_cursor(&self) {
        self.open_chosen();
        self.show_cell();
        self.show_code();
        self.update_active();
    }

    /// A sideways scroll over a table that is wider than its frame moves that
    /// table only. Returns whether it did.
    fn slide_table(&self, e: &NSEvent) -> bool {
        let (dx, dy) = (e.scrollingDeltaX(), e.scrollingDeltaY());
        if dx.abs() <= dy.abs() || dx == 0.0 {
            return false;
        }
        let dx = if e.hasPreciseScrollingDeltas() { dx } else { dx * 8.0 };
        let point = self.convertPoint_fromView(e.locationInWindow(), None);
        let core = self.ivars();
        let line = if let Some((g, _, _)) = self.stuck_at(point) { core.tables.borrow()[g].lines.start } else { self.parsed().line_at(self.characterIndexForInsertionAtPoint(point)) };
        let Some((t, g)) = core.geo(line).filter(|(t, g)| t[*g].scrolls()) else { return false };
        let by = if t[g].rtl { dx } else { -dx };
        core.set_shift(g, t[g].shift + by);
        self.slid();
        true
    }

    /// A sideways scroll over a code block that is wider than its frame moves that
    /// block only. Returns whether it did.
    fn slide_code(&self, e: &NSEvent) -> bool {
        let (dx, dy) = (e.scrollingDeltaX(), e.scrollingDeltaY());
        if dx.abs() <= dy.abs() || dx == 0.0 {
            return false;
        }
        let dx = if e.hasPreciseScrollingDeltas() { dx } else { dx * 8.0 };
        let point = self.convertPoint_fromView(e.locationInWindow(), None);
        let core = self.ivars();
        let line = self.parsed().line_at(self.characterIndexForInsertionAtPoint(point));
        let Some((t, g)) = core.code_geo(line).filter(|(t, g)| t[*g].scrolls()) else { return false };
        core.set_code_shift(g, t[g].shift - dx);
        self.slid_code();
        true
    }

    /// Lays out again the tables whose scroll has changed.
    fn slid(&self) {
        let core = self.ivars();
        let p = core.parsed();
        for r in core.measure_tables(self.frame().size.width) {
            self.relayout(&p, r);
        }
        self.setNeedsDisplay(true);
    }

    /// Lays out again the code blocks whose scroll has changed.
    fn slid_code(&self) {
        let core = self.ivars();
        let p = core.parsed();
        core.measure_codes(self.frame().size.width);
        for g in core.codes.borrow().iter() {
            self.relayout(&p, g.lines.clone());
        }
        self.setNeedsDisplay(true);
    }

    /// After a layout, puts each sorted table's rows where the view sort says.
    fn restack(&self) {
        let core = self.ivars();
        if core.source.get() {
            return;
        }
        let p = core.parsed();
        if p.tables.is_empty() {
            return;
        }
        // Unsorted tables keep the file's order; measuring them here would
        // lay the table out again on every draw and stretch a row.
        if core.tables.borrow().iter().all(|g| g.sort.is_none() && g.lift.is_empty()) {
            return;
        }
        let lm = self.layout();
        let mut t = (**core.tables.borrow()).clone();
        let mut dirty = Vec::new();
        let units: Vec<u16> = core.text.borrow().encode_utf16().collect();
        for g in &mut t {
            if g.lines.end > p.lines.len() || g.lines.len() < 3 {
                continue;
            }
            if g.sort.is_none() && g.lift.is_empty() {
                continue;
            }
            let a = p.starts[g.lines.start];
            let last = g.lines.end - 1;
            let z = p.starts[last] + p.lines[last].full;
            lm.ensureLayoutForCharacterRange(NSRange::new(a, z.saturating_sub(a)));
            let head_top = lm.frag(a).origin.y;
            let head_h = (lm.row_bottom(a, &p.lines[g.lines.start], core.pad()) - head_top).max(1.0);
            let delim = g.lines.start + 1;
            let gap = if delim < p.lines.len() {
                let f = lm.frag(p.starts[delim]);
                (f.origin.y + f.size.height - head_top).max(head_h)
            } else {
                head_h
            };
            let mut tall = Vec::new();
            for i in g.lines.clone().skip(2) {
                let top = lm.frag(p.starts[i]).origin.y;
                tall.push((lm.row_bottom(p.starts[i], &p.lines[i], core.pad()) - top).max(1.0));
            }
            let (order, lift) = match g.sort {
                Some((col, down)) => {
                    let cells: Vec<Vec<String>> = g
                        .lines
                        .clone()
                        .skip(2)
                        .map(|i| {
                            let (l, s) = (&p.lines[i], p.starts[i]);
                            l.cells.iter().map(|c| String::from_utf16_lossy(&units[s + c.inner.start..s + c.inner.end])).collect()
                        })
                        .collect();
                    let order = catchword::edit::view_order(&cells, col, down);
                    let lift = body_lifts(&tall, &order);
                    (order, lift)
                }
                None => (Vec::new(), Vec::new()),
            };
            if g.tall != tall || g.lift != lift || g.order != order || (g.head_h - head_h).abs() > 0.5 || (g.gap - gap).abs() > 0.5 {
                g.tall = tall;
                g.lift = lift;
                g.order = order;
                g.head_h = head_h;
                g.gap = gap;
                dirty.push(g.lines.clone());
            }
        }
        if dirty.is_empty() {
            return;
        }
        *core.tables.borrow_mut() = Rc::new(t);
        for r in dirty {
            self.invalidate(&p, r);
        }
        // The layout that follows uses the new places. One more pass is enough
        // once the heights are known.
        for g in core.tables.borrow().iter() {
            if g.sorted() {
                let a = p.starts[g.lines.start];
                let last = g.lines.end - 1;
                let z = p.starts[last] + p.lines[last].full;
                lm.ensureLayoutForCharacterRange(NSRange::new(a, z.saturating_sub(a)));
            }
        }
    }

    /// A click on a heading sorts the view. The file is not written.
    /// The caret goes into that heading cell, so typing still edits it.
    fn sort_heading(&self, at: NSPoint) -> bool {
        let Some((g, col)) = self.heading_at(at) else { return false };
        self.sort_view(g, col);
        self.caret_in_heading(g, col);
        true
    }

    /// Puts the caret in heading cell `col` of table `g`, without scrolling
    /// a stuck heading back into its own place.
    fn caret_in_heading(&self, gi: usize, col: usize) {
        let p = self.parsed();
        let t = self.ivars().tables.borrow().clone();
        let Some(g) = t.get(gi) else { return };
        let line = g.lines.start;
        let Some(l) = p.lines.get(line) else { return };
        let Some(c) = l.cells.get(col) else { return };
        let at = p.starts[line] + c.inner.start;
        let u = self.ivars().here.borrow().unit + at;
        self.choose(u, u);
        self.update_active();
    }

    /// The heading cell at a point, including a heading that stays in view.
    fn heading_at(&self, at: NSPoint) -> Option<(usize, usize)> {
        let core = self.ivars();
        if core.source.get() {
            return None;
        }
        let p = core.parsed();
        let o = self.textContainerOrigin();
        let q = NSPoint::new(at.x - o.x, at.y - o.y);
        if let Some((g, col, _)) = self.stuck_at(at) {
            return Some((g, col));
        }
        let ch = self.characterIndexForInsertionAtPoint(at);
        let i = p.line_at(ch);
        let (t, gi) = core.geo(i)?;
        if !matches!(p.lines.get(i)?.kind, Kind::Row(RowKind::Header)) {
            return None;
        }
        let col = t[gi].x.iter().zip(&t[gi].w).position(|(x, w)| q.x >= *x && q.x < x + w)?;
        Some((gi, col))
    }

    /// The stuck heading under a point: table, column, and the heading's own top.
    fn stuck_at(&self, at: NSPoint) -> Option<(usize, usize, f64)> {
        let core = self.ivars();
        if core.source.get() {
            return None;
        }
        let vis = self.visibleRect();
        let o = self.textContainerOrigin();
        let p = core.parsed();
        let t = core.tables.borrow().clone();
        for (gi, g) in t.iter().enumerate() {
            if g.lines.end > p.lines.len() || g.lines.is_empty() {
                continue;
            }
            let Some((head_top, head_h, table_bottom)) = self.table_ys(g, &p) else { continue };
            let Some(y) = stick_head(head_top, head_h, table_bottom, vis.origin.y) else { continue };
            if at.y < y || at.y >= y + head_h {
                continue;
            }
            let q = NSPoint::new(at.x - o.x, at.y - o.y);
            if g.scrolls() && (q.x < g.left || q.x > g.left + g.view) {
                continue;
            }
            let col = g.x.iter().zip(&g.w).position(|(x, w)| q.x >= *x && q.x < x + w)?;
            return Some((gi, col, head_top));
        }
        None
    }

    fn table_ys(&self, g: &Geo, p: &Parsed) -> Option<(f64, f64, f64)> {
        if g.lines.end > p.lines.len() || g.lines.is_empty() {
            return None;
        }
        let lm = self.layout();
        let o = self.textContainerOrigin();
        let core = self.ivars();
        let a = p.starts[g.lines.start];
        let head_top = lm.frag(a).origin.y + o.y;
        let head_h = if g.head_h > 0.0 { g.head_h } else { (lm.row_bottom(a, &p.lines[g.lines.start], core.pad()) + o.y - head_top).max(1.0) };
        let last = g.lines.end - 1;
        let table_bottom = lm.row_bottom(p.starts[last], &p.lines[last], core.pad()) + o.y;
        // A sorted table's last file row may not be the lowest on screen.
        let table_bottom = if g.sorted() {
            let gap = if g.gap > 0.0 { g.gap } else { head_h };
            head_top + gap + g.tall.iter().sum::<f64>()
        } else {
            table_bottom
        };
        Some((head_top, head_h, table_bottom))
    }

    /// Sorts the view of table `g` by `col`. A second click turns the order around.
    fn sort_view(&self, gi: usize, col: usize) {
        let core = self.ivars();
        let mut t = (**core.tables.borrow()).clone();
        let Some(g) = t.get_mut(gi) else { return };
        if col >= g.w.len() {
            return;
        }
        g.sort = Some(catchword::edit::next_sort(g.sort, col));
        g.lift.clear();
        *core.tables.borrow_mut() = Rc::new(t);
        self.restack();
        self.setNeedsDisplay(true);
        core.engaged.set(true);
    }

    /// The view order of the table with the cursor, if that view is sorted.
    pub fn view_order(&self) -> Option<Vec<usize>> {
        let p = self.parsed();
        let (t, g) = self.ivars().geo(p.line_at(self.sel().location))?;
        let g = &t[g];
        (!g.order.is_empty()).then(|| g.order.clone())
    }

    /// Writes nothing: the file order is what Sort Rows by Column puts there.
    pub fn clear_view_sort(&self) {
        let core = self.ivars();
        let p = core.parsed();
        let line = p.line_at(self.sel().location);
        let Some((_, gi)) = core.geo(line) else { return };
        let mut t = (**core.tables.borrow()).clone();
        if let Some(g) = t.get_mut(gi)
            && g.sort.is_some()
        {
            g.sort = None;
            g.order.clear();
            g.lift.clear();
            *core.tables.borrow_mut() = Rc::new(t);
            self.invalidate(&p, core.tables.borrow()[gi].lines.clone());
            self.setNeedsDisplay(true);
        }
    }

    /// How tall the ground of a stuck heading is, standing at `y`: the heading
    /// and the rule under it, and further down, to the line under the body
    /// row that edge would cut through. Never past the end of the table.
    fn stuck_ground(&self, g: &Geo, p: &Parsed, (head_top, head_h, table_bottom): (f64, f64, f64), y: f64) -> f64 {
        let (lm, o, pad) = (self.layout(), self.textContainerOrigin(), self.ivars().pad());
        let bottom = (y + head_h + 1.0).min(table_bottom);
        let first = g.lines.start + 2;
        if g.lines.end > p.lines.len() || g.lines.end <= first {
            return bottom - y;
        }
        let row = if g.sorted() && g.tall.len() == g.lines.end - first && g.lift.len() == g.tall.len() {
            // Rows stand where the view sort put them.
            let base = head_top + if g.gap > 0.0 { g.gap } else { head_h };
            g.tall.iter().zip(&g.lift).map(|(h, lift)| (base + lift, base + lift + h)).find(|r| r.0 <= bottom && bottom < r.1)
        } else {
            // The last body row that starts at or above the edge.
            let (mut lo, mut hi) = (first, g.lines.end);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if lm.frag(p.starts[mid]).origin.y + o.y <= bottom { lo = mid + 1 } else { hi = mid }
            }
            let i = lo.checked_sub(1).filter(|i| *i >= first);
            i.map(|i| (lm.frag(p.starts[i]).origin.y + o.y, lm.row_bottom(p.starts[i], &p.lines[i], pad) + o.y))
        };
        row.map_or(bottom, |r| clear_of_cut(bottom, r, pad)) - y
    }

    /// The heading row of a long table, drawn at the top of the view.
    fn draw_stuck(&self) {
        let core = self.ivars();
        if core.source.get() || core.paper.get() {
            return;
        }
        let vis = self.visibleRect();
        let o = self.textContainerOrigin();
        let p = core.parsed();
        let t = core.tables.borrow().clone();
        let lm = self.layout();
        let c = colors();
        for g in t.iter() {
            let Some((head_top, head_h, table_bottom)) = self.table_ys(g, &p) else { continue };
            let Some(y) = stick_head(head_top, head_h, table_bottom, vis.origin.y) else { continue };
            let dy = y - head_top;
            let ground = self.stuck_ground(g, &p, (head_top, head_h, table_bottom), y);
            let last = g.lines.start;
            let a = p.starts[last];
            let z = a + p.lines[last].full;
            let range = unsafe { lm.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(a, z.saturating_sub(a)), std::ptr::null_mut()) };
            let (x, w) = if g.scrolls() {
                (g.left, g.view)
            } else {
                (g.x.iter().copied().fold(f64::MAX, f64::min), g.x.iter().zip(&g.w).map(|(x, w)| x + w).fold(0.0, f64::max) - g.x.iter().copied().fold(f64::MAX, f64::min))
            };
            NSGraphicsContext::saveGraphicsState_class();
            NSBezierPath::clipRect(NSRect::new(NSPoint::new(x + o.x, y), NSSize::new(w.max(8.0), ground)));
            c.paper.setFill();
            fill(NSRect::new(NSPoint::new(x + o.x, y), NSSize::new(w.max(8.0), ground + 2.0)));
            lm.drawBackgroundForGlyphRange_atPoint(range, NSPoint::new(o.x, o.y + dy));
            lm.drawGlyphsForGlyphRange_atPoint(range, NSPoint::new(o.x, o.y + dy));
            NSGraphicsContext::restoreGraphicsState_class();
        }
    }

    /// What a script needs to see of the tables: scroll, heading, row places.
    #[cfg(feature = "dev")]
    pub fn table_said(&self) -> String {
        self.restack();
        let core = self.ivars();
        let p = core.parsed();
        let vis = self.visibleRect();
        let clip = self.enclosingScrollView().map(|s| s.contentView().bounds().origin).unwrap_or(NSPoint::ZERO);
        let mut out = format!("page x={:.1} y={:.1} view y={:.1}", clip.x, clip.y, vis.origin.y);
        for (n, g) in core.tables.borrow().iter().enumerate() {
            let ys = self.table_ys(g, &p);
            let stuck = ys.and_then(|(top, h, bot)| stick_head(top, h, bot, vis.origin.y));
            let ground = ys.zip(stuck).map(|(ys, y)| self.stuck_ground(g, &p, ys, y).round());
            out.push_str(&format!(
                "\ntable {n} lines={}..{} shift={:.1} wide={:.1} view={:.1} scrolls={} sort={:?} order={:?} head={:?} stuck={:?} ground={ground:?}",
                g.lines.start,
                g.lines.end,
                g.shift,
                g.wide,
                g.view,
                g.scrolls(),
                g.sort,
                g.order,
                ys.map(|y| (y.0.round(), y.1.round(), y.2.round())),
                stuck.map(|y| y.round())
            ));
            for (k, i) in g.lines.clone().enumerate() {
                if i >= p.lines.len() {
                    break;
                }
                let y = self.layout().frag(p.starts[i]).origin.y;
                let cell = p.lines[i]
                    .cells
                    .first()
                    .map(|c| {
                        let s = p.starts[i];
                        self.shown(NSRange::new(s + c.inner.start, c.inner.len()))
                    })
                    .unwrap_or_default();
                out.push_str(&format!("\n  row {k} y={:.1} {cell:?}", y));
            }
        }
        out
    }

    /// Moves the table with the cursor sideways, as a trackpad would.
    #[cfg(feature = "dev")]
    pub fn slide_here(&self, dx: f64) {
        let core = self.ivars();
        let line = core.parsed().line_at(self.sel().location);
        let Some((t, g)) = core.geo(line).filter(|(t, g)| t[*g].scrolls()) else { return };
        core.set_shift(g, t[g].shift + dx);
        self.slid();
    }

    /// The frame, in the view, of a table or code block that scrolls sideways and holds a character.
    fn frame_at(&self, ch: usize) -> Option<NSRect> {
        let core = self.ivars();
        let line = core.parsed().line_at(ch);
        let o = self.textContainerOrigin();
        if let Some((t, g)) = core.geo(line).filter(|(t, g)| t[*g].scrolls()) {
            return Some(NSRect::new(NSPoint::new(t[g].left + o.x, -1e7), NSSize::new(t[g].view, 2e7)));
        }
        let (t, g) = core.code_geo(line).filter(|(t, g)| t[*g].scrolls())?;
        Some(NSRect::new(NSPoint::new(t[g].left + o.x, -1e7), NSSize::new(t[g].view, 2e7)))
    }

    /// A point beside a table that scrolls sideways, where its hidden cells are.
    fn out_of_frame(&self, at: NSPoint) -> bool {
        let ch = self.characterIndexForInsertionAtPoint(at);
        self.frame_at(ch).is_some_and(|f| at.x < f.origin.x || at.x > f.origin.x + f.size.width)
    }

    /// Scrolls the table that holds the cursor to show the cursor's cell, or
    /// the cursor itself in a cell wider than the frame. Of a selection, the
    /// end that moved is shown.
    fn show_cell(&self) {
        let core = self.ivars();
        let (p, sel) = (core.parsed(), self.sel());
        let (a0, z0) = core.chosen.replace((sel.location, sel.location + sel.length));
        let end = if sel.length > 0 && a0 == sel.location && z0 != sel.location + sel.length { sel.location + sel.length } else { sel.location };
        let i = p.line_at(end);
        let Some((t, g)) = core.geo(i).filter(|(t, g)| t[*g].scrolls()) else { return };
        let Some(l) = p.lines.get(i) else { return };
        let cell = cell_at(l, end - p.starts[i]);
        let (Some(a), Some(w), Some(x)) = (t[g].at.get(cell), t[g].w.get(cell), t[g].x.get(cell)) else { return };
        let geo = &t[g];
        let to = if *w <= geo.view {
            reveal(geo.shift, *a, a + w, geo.wide, geo.view)
        } else {
            // Where the cursor is in the cell, as laid out now.
            let lm = self.layout();
            let gl = lm.glyphIndexForCharacterAtIndex(end);
            let gx = lm.frag(end).origin.x + if lm.isValidGlyphIndex(gl) { lm.locationForGlyphAtIndex(gl).x } else { 0.0 };
            let c = a + if geo.rtl { x + w - gx } else { gx - x };
            reveal(geo.shift, c - 2.0, c + 2.0, geo.wide, geo.view)
        };
        if (to - geo.shift).abs() < 0.5 {
            return;
        }
        core.set_shift(g, to);
        // While an edit is under way, `refresh` follows and lays it out.
        if core.styled.borrow().is_none() {
            self.slid();
        }
    }

    /// Scrolls the code block that holds the cursor so the cursor is in the frame.
    fn show_code(&self) {
        let core = self.ivars();
        let sel = self.sel();
        let at = if sel.length > 0 { sel.location + sel.length } else { sel.location };
        let p = core.parsed();
        let i = p.line_at(at.min(p.starts.last().copied().unwrap_or(0).saturating_add(p.lines.last().map_or(0, |l| l.full))));
        let Some((t, g)) = core.code_geo(i).filter(|(t, g)| t[*g].scrolls()) else { return };
        let geo = &t[g];
        let lm = self.layout();
        let ch = at.min(self.storage().length().saturating_sub(1));
        let gl = lm.glyphIndexForCharacterAtIndex(ch);
        let gx = lm.frag(ch).origin.x + if lm.isValidGlyphIndex(gl) { lm.locationForGlyphAtIndex(gl).x } else { 0.0 };
        let c = gx - geo.left + geo.shift;
        let to = reveal(geo.shift, c - 2.0, c + 2.0, geo.wide, geo.view);
        if (to - geo.shift).abs() < 0.5 {
            return;
        }
        core.set_code_shift(g, to);
        if core.styled.borrow().is_none() {
            self.slid_code();
        }
    }

    /// The window hears of a change that did not come from the view.
    pub fn told(&self) {
        if let Some(h) = self.ivars().host() {
            h.changed();
        }
    }

    fn sel(&self) -> NSRange {
        NSTextInputClient::selectedRange(&**self)
    }

    /// On an empty last line the caret is as high as the typing style says, so
    /// that style is the one of a blank line with the cursor on it. Left alone
    /// it is the Mac's 12 pt, and the caret is tiny.
    fn type_at_end(&self) {
        let core = self.ivars();
        if self.composing() {
            return;
        }
        let st = self.storage();
        let p = core.parsed();
        let Some(i) = bare_end(&p.lines, st.length(), self.sel()) else { return };
        let k = core.look(&p.lines[i], true);
        let way = if core.source.get() { NSWritingDirection::Natural } else { NSWritingDirection::LeftToRight };
        let (f, ink, para) = (font(k.size, k.face), colors().ink.clone(), core.paragraph(&k, Align::Left, way, false));
        // SAFETY: each key is given a value of the class AppKit documents for it.
        let want = unsafe {
            NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[&***f, &***ink, &***para])
        };
        if self.typingAttributes().isEqualToDictionary(&want) {
            return;
        }
        // SAFETY: the keys and values are the ones the text view types with.
        unsafe { self.setTypingAttributes(&want) };
        // The extra line was laid out in the old style.
        // SAFETY: the range lies in the text; a null actual range is allowed.
        if let Some(lm) = unsafe { self.layoutManager() } {
            let n = st.length();
            unsafe { lm.invalidateLayoutForCharacterRange_actualCharacterRange(NSRange::new(n.saturating_sub(1), n.min(1)), std::ptr::null_mut()) };
        }
    }

    pub fn parsed(&self) -> Rc<Parsed> {
        self.ivars().parsed()
    }

    pub fn is_source(&self) -> bool {
        self.ivars().source.get()
    }

    /// Where an input method asks to put its text. With the selection out of
    /// the view it asks about the part in the view, which is not the part the
    /// text goes to: then the text takes the place of the selection.
    fn own_place(&self, r: NSRange) -> NSRange {
        let far = self.is_long() && !self.composing() && self.ivars().wide.get().is_some();
        if far && r.location != NSNotFound as usize { NSRange::new(NSNotFound as usize, 0) } else { r }
    }

    /// A drop or a spelling correction names a place in the view. True if the
    /// selection was moved there, so the change can be made.
    fn take_named(&self, r: NSRange) -> bool {
        if !self.is_long() || self.composing() || self.ivars().wide.get().is_none() {
            return false;
        }
        let n = self.storage().length();
        if r.location == NSNotFound as usize || r.location.saturating_add(r.length) > n || r == self.sel() {
            return false;
        }
        let u = self.ivars().here.borrow().unit;
        self.choose(u + r.location, u + r.location + r.length);
        true
    }

    /// Puts pasted text in place of the selection.
    fn put_in(&self, s: String) {
        // First, so that what is asked of the place is asked where it goes.
        self.gather(true);
        let mut s = s;
        if s.contains(['\n', '\r']) {
            s = s.replace("\r\n", "\n").replace('\r', "\n");
            // A line break inside a cell would end the table there.
            s = if self.in_row() { s.replace('\n', " ") } else { s.replace('\n', self.line_ending()) };
        }
        if self.in_row() && s.contains('|') {
            // As when it is typed: a bare one would start a new cell.
            s = s.replace("\\|", "|").replace('|', "\\|");
        }
        self.edit(self.sel(), &s, None);
        self.scrollRangeToVisible(self.sel());
    }

    /// Puts the cursor where a command wants it.
    pub fn put_cursor(&self, r: NSRange) {
        self.ivars().direct.set(true);
        self.setSelectedRange(r);
        self.ivars().direct.set(false);
        self.scrollRangeToVisible(self.sel());
    }

    /// The person is at work here, so the cursor counts.
    pub fn engage(&self) {
        self.ivars().engaged.set(true);
    }

    /// Reading mode: no caret, marks never show, keys turn pages.
    pub fn set_reading(&self, on: bool) {
        self.ivars().reading.set(on);
        if on {
            self.ivars().active.set(None);
            self.ivars().cell.set(None);
            self.ivars().caret.set(None);
        }
        self.restyle();
        self.setNeedsDisplay(true);
    }

    pub fn reading(&self) -> bool {
        self.ivars().reading.get()
    }

    /// Space, Shift-Space, the arrows, and J and K move through the page.
    fn reading_key(&self, e: &NSEvent) -> bool {
        let flags = e.modifierFlags();
        if flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option) {
            return false;
        }
        let shift = flags.contains(NSEventModifierFlags::Shift);
        let chars = e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
        match reading_step(e.keyCode(), &chars, shift) {
            Some((down, whole)) => {
                self.turn_page(down, whole);
                true
            }
            None => false,
        }
    }

    fn reading_command(&self, s: objc2::runtime::Sel) -> bool {
        let name = s.name().to_bytes();
        let down = matches!(name, b"moveDown:" | b"moveRight:" | b"pageDown:" | b"scrollPageDown:" | b"moveToEndOfDocument:" | b"scrollToEndOfDocument:");
        let up = matches!(name, b"moveUp:" | b"moveLeft:" | b"pageUp:" | b"scrollPageUp:" | b"moveToBeginningOfDocument:" | b"scrollToBeginningOfDocument:");
        if down || up {
            let whole = name.starts_with(b"page") || name.starts_with(b"scroll") || name.starts_with(b"moveTo");
            self.turn_page(down, whole);
            return true;
        }
        name.starts_with(b"insert") || name.starts_with(b"delete")
    }

    /// Moves the page. A whole step is most of the view; a small one is a few lines.
    pub fn turn_page(&self, down: bool, whole: bool) {
        let Some(scroll) = self.enclosingScrollView() else { return };
        let clip = scroll.contentView();
        let vis = self.visibleRect();
        let doc_h = self.frame().size.height;
        let step = if whole { (vis.size.height - 28.0).max(vis.size.height * 0.85) } else { (self.ivars().size.get() * 3.2).max(48.0) };
        let max = (doc_h - vis.size.height).max(0.0);
        let y = (vis.origin.y + if down { step } else { -step }).clamp(0.0, max);
        clip.scrollToPoint(NSPoint::new(0.0, y));
        scroll.reflectScrolledClipView(&clip);
        if let Some(h) = self.ivars().host() {
            h.changed_view();
        }
    }

    /// Nothing but white space.
    pub fn is_blank(&self) -> bool {
        !self.is_long() && self.text().trim().is_empty()
    }

    pub fn opening(&self) -> Rc<str> {
        self.ivars().opening()
    }

    /// The characters of a stretch that can be seen.
    pub fn shown(&self, r: NSRange) -> String {
        let (st, mut at) = (self.storage(), r.location);
        let end = (r.location + r.length).min(st.length());
        let s = st.string();
        let mut out: Vec<u16> = Vec::new();
        while at < end {
            if let Some(next) = self.ivars().folded(at) {
                at = next.min(end);
                continue;
            }
            let mut run = NSRange::new(0, 0);
            let how = hidden(&st, at, &mut run);
            let stop = (run.location + run.length).clamp(at + 1, end);
            match how {
                0 => out.extend((at..stop).map(|i| s.characterAtIndex(i))),
                PIPE if at + 1 < end => out.push(9),
                BREAK => out.push(10),
                OBJECT => {
                    let p = self.parsed();
                    let i = p.line_at(at);
                    let rel = at - p.starts[i];
                    match p.lines[i].objects.iter().find(|o| o.range.start == rel).map(|o| &o.what) {
                        Some(What::Picture(q)) => out.extend(q.alt.encode_utf16()),
                        Some(What::Emoji(e)) => out.extend(e.encode_utf16()),
                        Some(What::Math(t, _) | What::Diagram(_, t)) => out.extend(t.encode_utf16()),
                        _ => {}
                    }
                }
                _ => {}
            }
            at = stop;
        }
        String::from_utf16_lossy(&out)
    }

    pub fn selected(&self) -> NSRange {
        self.sel()
    }

    pub fn in_code(&self, at: usize) -> bool {
        let p = self.ivars().parsed();
        p.lines.get(p.line_at(at)).is_some_and(|l| matches!(l.kind, Kind::Code { .. }))
    }

    pub fn size_picture(&self, line: usize, n: usize, zoom: u32) {
        let p = self.ivars().parsed();
        let Some(o) = p.lines.get(line).and_then(|l| l.objects.get(n)) else { return };
        let What::Picture(q) = &o.what else { return };
        let r = NSRange::new(p.starts[line] + o.range.start, o.range.len());
        self.edit(r, &resized(q, zoom), Some("Picture Size"));
    }

    /// An input method is part way through a character.
    pub fn composing(&self) -> bool {
        NSTextInputClient::hasMarkedText(&**self)
    }

    /// While true, the text must not be changed from outside.
    pub fn busy(&self) -> bool {
        let core = self.ivars();
        self.composing() || core.tracking.get() || core.pressing.get()
    }

    /// A drag may still move the page, so a long file can take on more text.
    pub fn page_busy(&self) -> bool {
        self.composing() || self.ivars().pressing.get()
    }

    pub fn finish_composing(&self) {
        if self.composing() {
            NSTextInputClient::unmarkText(&**self);
            self.refresh();
        }
    }

    pub fn core(&self) -> &Rc<Core> {
        self.ivars()
    }

    /// Shows where the page differs from an earlier copy, or nothing for `None`.
    /// Only the look of the lines they touch is made again.
    pub fn set_changes(&self, list: Vec<catchword::changes::Change>) {
        let core = self.ivars();
        // The old places are not where they were after an edit: every line is made again.
        let stale = core.changes_stale.replace(false);
        let old = core.changes.replace(Rc::new(list));
        let (p, unit) = (core.parsed(), core.here.borrow().unit);
        let n = self.storage().length();
        let mut lines: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for c in old.iter().chain(core.changes.borrow().iter()) {
            let (a, z) = (c.now.start.saturating_sub(unit).min(n), c.now.end.saturating_sub(unit).min(n));
            if c.now.end >= unit && c.now.start <= unit + n {
                lines.extend(p.line_at(a.saturating_sub(1))..=p.line_at(z));
            }
        }
        self.style_some(&p, |i| stale || lines.contains(&i));
        self.setNeedsDisplay(true);
    }

    /// The text changed and the changes have not been found again yet.
    pub fn mark_changes_stale(&self) {
        let core = self.ivars();
        if !core.changes_stale.replace(true) && !core.changes.borrow().is_empty() {
            self.setNeedsDisplay(true);
        }
    }

    /// Ranges of highlights, notes and bookmarks, in the whole file.
    pub fn set_reader(&self, ranges: Vec<(usize, usize)>) {
        self.ivars().reader.replace(ranges);
        self.setNeedsDisplay(true);
    }

    pub fn storage(&self) -> Retained<NSTextStorage> {
        // SAFETY: the view was made with a storage and never loses it.
        unsafe { self.textStorage() }.expect("the view has a text storage")
    }

    fn layout(&self) -> Retained<Layout> {
        // SAFETY: as above, and the layout manager is always ours.
        unsafe { self.layoutManager() }.and_then(|l| l.downcast().ok()).expect("the view has our layout manager")
    }

    /// The text in the view, which in a long file is only a part. For anything
    /// that is written to disk, ask for the `whole`.
    pub fn text(&self) -> Rc<str> {
        self.ivars().text.borrow().clone()
    }

    pub fn line_ending(&self) -> &'static str {
        let t = self.text();
        match t.find('\n') {
            Some(i) if i > 0 && t.as_bytes()[i - 1] == b'\r' => "\r\n",
            _ => "\n",
        }
    }

    /// Shows a file for the first time.
    pub fn load(&self, text: &Text) {
        if text.len() > WHOLE && self.enclosingScrollView().is_some() {
            self.begin_long(text.clone());
            self.ivars().log.borrow_mut().clear();
            return;
        }
        let text = &text.whole();
        self.ivars().quiet.set(true);
        self.storage().replaceCharactersInRange_withString(NSRange::new(0, self.storage().length()), &NSString::from_str(text));
        self.ivars().quiet.set(false);
        // A new file starts with every table at its start.
        *self.ivars().tables.borrow_mut() = Rc::default();
        self.setSelectedRange(NSRange::new(0, 0));
        self.refresh();
        self.ivars().log.borrow_mut().clear();
        self.close_callouts();
    }

    /// As tall as its text: for paper.
    pub fn fit(&self) {
        let lm = self.layout();
        if let Some(tc) = lm.container() {
            lm.ensureLayoutForTextContainer(&tc);
            let h = lm.usedRectForTextContainer(&tc).size.height;
            self.setFrameSize(NSSize::new(self.frame().size.width, h.ceil() + 1.0));
        }
    }

    /// Every link, with the places of its words.
    pub fn link_places(&self) -> Vec<(NSRect, Rc<str>)> {
        let core = self.ivars();
        let (lm, o, p) = (self.layout(), self.textContainerOrigin(), core.parsed());
        let Some(tc) = lm.container() else { return Vec::new() };
        let out: Rc<RefCell<Vec<(NSRect, Rc<str>)>>> = Rc::default();
        for (i, l) in p.lines.iter().enumerate() {
            for r in &l.runs {
                let Some(link) = &r.link else { continue };
                // A name in double brackets leads to another file, which a page cannot carry; only a heading of this one is a link there.
                let link: Rc<str> = match catchword::wiki::dest(link).map(catchword::wiki::split) {
                    Some(("", h)) if !h.is_empty() => format!("#{}", catchword::html::slug(h)).into(),
                    Some(_) => continue,
                    None => link.clone(),
                };
                // SAFETY: a null range pointer is allowed.
                let g = unsafe { lm.glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(p.starts[i] + r.range.start, r.range.len()), std::ptr::null_mut()) };
                let (sink, link) = (out.clone(), link.clone());
                let b = block2::RcBlock::new(move |r: NSRect, _: std::ptr::NonNull<objc2::runtime::Bool>| {
                    if r.size.width > 0.5 {
                        let mut all = sink.borrow_mut();
                        // One place for words that follow each other.
                        if let Some((last, l)) = all.last_mut()
                            && *l == link
                            && (last.origin.y - r.origin.y - o.y).abs() < 1.0
                            && r.origin.x + o.x >= last.origin.x
                            && r.origin.x + o.x < last.origin.x + last.size.width + 4.0
                        {
                            last.size.width = last.size.width.max(r.origin.x + o.x + r.size.width - last.origin.x);
                            return;
                        }
                        all.push((NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), NSSize::new(r.size.width, r.size.height)), link.clone()));
                    }
                });
                lm.enumerateEnclosingRectsForGlyphRange_withinSelectedGlyphRange_inTextContainer_usingBlock(g, NSRange::new(NSNotFound as usize, 0), &tc, &b);
            }
        }
        out.take()
    }

    /// The height of a heading in the view.
    /// The top and bottom of every line that is not blank: words, a picture,
    /// a rule. Pages with none of it are empty.
    pub fn ink(&self) -> Vec<(f64, f64)> {
        let (lm, p, o) = (self.layout(), self.parsed(), self.textContainerOrigin().y);
        let n = lm.length();
        if n == 0 {
            return Vec::new();
        }
        // The last character of each line: its line break, or the end of the text.
        let lasts = p.starts.iter().skip(1).map(|s| s.saturating_sub(1)).chain([n - 1]);
        p.lines
            .iter()
            .zip(&p.starts)
            .zip(lasts)
            .filter(|((l, _), _)| l.kind != Kind::Blank)
            .map(|((_, a), z)| {
                let a = (*a).min(n - 1);
                let (top, foot) = (lm.frag(a), lm.frag(z.clamp(a, n - 1)));
                (top.origin.y + o, foot.origin.y + foot.size.height + o)
            })
            .collect()
    }

    /// The top and foot of each row of type in each parsed line, counted down
    /// the view: where a printed page may end.
    pub fn line_rows(&self) -> Vec<Vec<(f64, f64)>> {
        let (lm, p, o) = (self.layout(), self.parsed(), self.textContainerOrigin().y);
        let out: Rc<RefCell<Vec<Vec<(f64, f64)>>>> = Rc::new(RefCell::new(vec![Vec::new(); p.lines.len()]));
        let Some(g) = self.glyphs(0..usize::MAX) else { return out.take() };
        let (sink, lm2) = (out.clone(), lm.clone());
        let b = block2::RcBlock::new(move |r: NSRect, _: NSRect, _: NonNull<NSTextContainer>, glyphs: NSRange, _: NonNull<objc2::runtime::Bool>| {
            let line = p.line_at(lm2.characterIndexForGlyphAtIndex(glyphs.location));
            if let Some(rows) = sink.borrow_mut().get_mut(line) {
                rows.push((r.origin.y + o, r.origin.y + r.size.height + o));
            }
        });
        lm.enumerateLineFragmentsForGlyphRange_usingBlock(g, &b);
        out.take()
    }

    pub fn heading_y(&self, line: usize) -> f64 {
        self.layout().frag(self.parsed().starts[line]).origin.y + self.textContainerOrigin().y
    }

    /// The foot of each parsed line, counted down from the top of the view.
    pub fn line_feet(&self) -> Vec<f64> {
        let (lm, p, o) = (self.layout(), self.parsed(), self.textContainerOrigin().y);
        let n = lm.length();
        if n == 0 {
            return vec![0.0; p.lines.len()];
        }
        let lasts = p.starts.iter().skip(1).map(|s| s.saturating_sub(1)).chain([n - 1]);
        p.starts
            .iter()
            .zip(lasts)
            .map(|(&a, z)| {
                let a = a.min(n - 1);
                let foot = lm.frag(z.clamp(a, n - 1));
                foot.origin.y + foot.size.height + o
            })
            .collect()
    }

    /// Undo, or redo: the text as it was one step before or after.
    pub fn step(&self, redo: bool) -> bool {
        self.finish_composing();
        let core = self.ivars();
        if !self.isEditable() || self.busy() {
            return false;
        }
        let Some((edits, sel)) = core.log.borrow_mut().go(redo) else { return false };
        if self.is_long() && self.step_far(&edits, &sel) {
            return true;
        }
        let from = core.here.borrow().unit;
        let (edits, sel) = (edits.into_iter().map(|(r, n)| (r.start - from..r.end - from, n)), sel.start - from..sel.end - from);
        let st = self.storage();
        core.quiet.set(true);
        st.beginEditing();
        for (r, new) in edits {
            // SAFETY: the pointer and the length are those of the units.
            let s = unsafe { NSString::initWithCharacters_length(NSString::alloc(), NonNull::new(new.as_ptr().cast_mut()).unwrap_or(NonNull::dangling()), new.len()) };
            st.replaceCharactersInRange_withString(NSRange::new(r.start, r.len()), &s);
        }
        st.endEditing();
        core.quiet.set(false);
        let end = st.length();
        let a = sel.start.min(end);
        self.setSelectedRange(NSRange::new(a, sel.end.min(end).max(a) - a));
        self.didChangeText();
        self.scrollRangeToVisible(self.sel());
        true
    }

    /// How many steps undo can take back.
    pub fn steps(&self) -> usize {
        self.ivars().log.borrow().len()
    }

    pub fn can_step(&self, redo: bool) -> Option<String> {
        let l = self.ivars().log.borrow();
        l.next(redo).filter(|_| self.isEditable()).map(str::to_owned)
    }

    /// What comes next is a step of its own.
    pub fn close_step(&self) {
        self.ivars().log.borrow_mut().close();
    }

    /// Takes in a new version of the file, touching only what differs, with
    /// the cursor and the page left where they are.
    pub fn take(&self, text: &Text) {
        if self.is_long() {
            self.take_long(text);
            return;
        }
        if text.len() > WHOLE && self.enclosingScrollView().is_some() {
            let old = self.text();
            self.begin_long(Text::from(&*old));
            self.take_long(text);
            return;
        }
        let text = &text.whole();
        let st = self.storage();
        let edits = catchword::merge::edits(&self.text(), text);
        if edits.is_empty() {
            return;
        }
        let (mut top, offset) = self.top();
        let mut sel = self.sel();
        self.ivars().quiet.set(true);
        st.beginEditing();
        for (r, new) in &edits {
            let n = new.encode_utf16().count();
            let shift = |at: usize| {
                if at >= r.end { at - r.len() + n } else { at.min(r.start + n) }
            };
            top = shift(top);
            let end = shift(sel.location + sel.length);
            sel.location = shift(sel.location);
            sel.length = end.saturating_sub(sel.location);
            st.replaceCharactersInRange_withString(NSRange::new(r.start, r.len()), &NSString::from_str(new));
        }
        st.endEditing();
        self.ivars().quiet.set(false);
        // Steps that can be undone move with the text.
        self.ivars().log.borrow_mut().outside(&edits.iter().map(|(r, s)| (r.clone(), s.encode_utf16().count())).collect::<Vec<_>>());
        self.setSelectedRange(sel);
        self.refresh();
        self.show_at(top, offset);
    }

    /// First character in view, and how far its line is from the top edge.
    pub fn top(&self) -> (usize, f64) {
        let (lm, r) = (self.layout(), self.visibleRect());
        let inset = self.textContainerOrigin().y;
        let Some(tc) = lm.container() else { return (0, 0.0) };
        if lm.length() == 0 {
            return (0, 0.0);
        }
        let g = lm.glyphIndexForPoint_inTextContainer(NSPoint::new(r.size.width / 2.0, (r.origin.y - inset).max(0.0)), &tc);
        let ch = lm.characterIndexForGlyphAtIndex(g);
        let p = self.ivars().parsed();
        let at = p.starts[p.line_at(ch)];
        (at, lm.frag(at).origin.y + inset - r.origin.y)
    }

    /// Changes the size of the page around the text, which stays where it was read.
    pub fn holding(&self, change: impl FnOnce()) {
        let start = self.visibleRect().origin.y <= 0.5;
        let (ch, offset) = self.top();
        change();
        if start {
            self.scrollPoint(NSPoint::ZERO);
        } else {
            self.show_at(ch, offset);
        }
    }

    pub fn show_at(&self, ch: usize, offset: f64) {
        let lm = self.layout();
        if lm.length() == 0 {
            return;
        }
        let y = lm.frag(ch.min(self.storage().length().saturating_sub(1))).origin.y + self.textContainerOrigin().y - offset;
        self.scrollPoint(NSPoint::new(0.0, y.max(0.0)));
    }

    /// The UTF-16 range of a source line in a long file.
    fn line_range(&self, line: isize) -> NSRange {
        let t = self.whole();
        let line = line.max(0) as usize;
        let Some(start) = t.line_start(line) else {
            return NSRange::new(t.units(), 0);
        };
        let end = t.line_start(line + 1).unwrap_or(t.len());
        let a = t.unit_of(start);
        NSRange::new(a, t.unit_of(end).saturating_sub(a))
    }

    /// Moves the caret as VoiceOver asks, in the whole of a long file.
    fn place_ax(&self, r: NSRange) {
        let n = self.units();
        let a = r.location.min(n);
        let z = r.location.saturating_add(r.length).min(n);
        self.reach(a..z);
        self.choose(a, z);
    }

    /// What VoiceOver says for a stretch of text: the words that show, and
    /// whether a box is ticked. Hidden marks are left out. In a long file the
    /// range is of the whole text, including what is not in the view.
    pub fn spoken(&self, r: NSRange) -> String {
        if !self.is_long() {
            return self.spoken_view(r);
        }
        let n = self.units();
        let start = r.location.min(n);
        let end = r.location.saturating_add(r.length).min(n);
        if start >= end {
            return String::new();
        }
        let unit = self.core().here.borrow().unit;
        let held = unit..unit + self.storage().length();
        let mut out = String::new();
        if start < held.start {
            out.push_str(&self.spoken_away(start..end.min(held.start)));
        }
        let a = start.max(held.start);
        let z = end.min(held.end);
        if a < z {
            out.push_str(&self.spoken_view(NSRange::new(a - unit, z - a)));
        }
        if end > held.end {
            out.push_str(&self.spoken_away(start.max(held.end)..end));
        }
        out
    }

    /// Spoken text of a stretch that is not in the view. The view is left as it is.
    fn spoken_away(&self, mut r: Range<usize>) -> String {
        let source = self.core().source.get();
        let mut out = String::new();
        while r.start < r.end {
            let Some((text, lead, unit, until)) = self.away_window(r.start) else { break };
            if r.start < unit || until <= r.start {
                break;
            }
            let local = r.start - unit..((r.end.min(until)) - unit);
            let parsed = parse_part(&text, &lead, crate::settings::extras());
            out.push_str(&speak_parsed(&parsed, &text, local, source));
            r.start = r.end.min(until);
        }
        out
    }

    /// A window of the whole text around a unit, with what parse needs.
    fn away_window(&self, at: usize) -> Option<(String, String, usize, usize)> {
        let b = self.core().book.borrow();
        let b = b.as_ref()?;
        let byte = b.text.byte_of(at.min(b.text.units()));
        let window = b.around(byte, 64 << 10);
        let text = b.text.string(window.clone());
        let lead = b.lead(window.clone(), &text);
        Some((text, lead, b.text.unit_of(window.start), b.text.unit_of(window.end)))
    }

    /// What VoiceOver says for a stretch of the text in the view.
    fn spoken_view(&self, r: NSRange) -> String {
        let core = self.ivars();
        let (p, st) = (core.parsed(), self.storage());
        let end = (r.location + r.length).min(st.length());
        let s = st.string();
        let mut out: Vec<u16> = Vec::new();
        let mut run = NSRange::new(0, 0);
        let mut at = r.location;
        while at < end {
            if let Some(next) = self.ivars().folded(at) {
                at = next.min(end);
                continue;
            }
            let how = hidden(&st, at, &mut run);
            let stop = (run.location + run.length).clamp(at + 1, end);
            if how == 0 {
                out.extend((at..stop).map(|i| s.characterAtIndex(i)));
            } else if how == OBJECT {
                let i = p.line_at(at);
                let rel = at - p.starts[i];
                if let Some(o) = p.lines[i].objects.iter().find(|o| o.range.start == rel) {
                    match &o.what {
                        What::Picture(q) => out.extend(format!("picture: {}", if q.alt.is_empty() { q.src.rsplit('/').next().unwrap_or_default() } else { &q.alt }).encode_utf16()),
                        What::Emoji(e) => out.extend(e.encode_utf16()),
                        What::Math(t, _) => out.extend(format!("maths: {t}").encode_utf16()),
                        What::Diagram(_, t) => out.extend(format!("diagram: {t}").encode_utf16()),
                        What::Break => {}
                        What::Embed(u) => out.extend(format!("web page: {u}").encode_utf16()),
                        What::Media(m) => out.extend(format!("{}: {}", if m.video { "video" } else { "sound" }, m.src).encode_utf16()),
                    }
                }
            } else if how == BREAK {
                out.push(10);
            } else if how == PIPE {
                out.extend(", ".encode_utf16());
            } else if how == NOTHING && !core.source.get() {
                let i = p.line_at(at);
                let l = &p.lines[i];
                if l.kind == Kind::Toc && at < p.starts[i] + l.len {
                    out.extend("Contents".encode_utf16());
                    at = stop;
                    continue;
                }
                if let Kind::Heading(n) = l.kind
                    && at == p.starts[i] + l.prefix
                {
                    out.extend(format!("heading {n}, ").encode_utf16());
                }
                let cells = l.cells.iter().filter_map(|c| c.task.map(|t| (c.inner.start + 1, t)));
                let own = if let Some(Marker::Task { at, done }) = l.marker { Some((at, done)) } else { None };
                for (a, done) in own.into_iter().chain(cells) {
                    // A line is read from its start or from its first word.
                    if (at..stop).contains(&(p.starts[i] + a)) {
                        out.extend(if done { "ticked, " } else { "not ticked, " }.encode_utf16());
                    }
                }
            }
            at = stop;
        }
        String::from_utf16_lossy(&out)
    }

    /// Brings the look of the text up to date with its characters.
    pub fn refresh(&self) {
        let core = self.ivars();
        if self.composing() {
            return;
        }
        let p = core.parsed();
        let sel = self.sel();
        core.active.set(self.wanted_active(sel));
        core.cell.set(self.wanted_cell(sel));
        core.caret.set(self.wanted_caret(sel));
        core.hold.set((sel.location, sel.location + sel.length));
        let moved = core.measure_tables(self.frame().size.width);
        let moved_codes = core.measure_codes(self.frame().size.width);
        let (old, was) = match core.styled.take() {
            Some((o, a)) => (o, a),
            None => {
                core.edited.set(None);
                self.set_peek(self.wanted_peek());
                return;
            }
        };
        let (a, b) = (&old.lines, &p.lines);
        let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
        let mut dirty = head..b.len() - tail;
        if let Some((x, y)) = core.edited.take() {
            let (x, y) = (p.line_at(x), p.line_at(y) + 1);
            dirty = if dirty.is_empty() { x..y } else { dirty.start.min(x)..dirty.end.max(y) };
        }
        let st = self.storage();
        // The contents list changes with the headings, wherever it is.
        let contents: Vec<usize> = if old.list().iter().map(|h| (h.level, &h.text)).eq(p.list().iter().map(|h| (h.level, &h.text))) {
            Vec::new()
        } else {
            (0..b.len()).filter(|i| b[*i].kind == Kind::Toc && !dirty.contains(i)).collect()
        };
        st.beginEditing();
        for i in contents {
            core.style_line(&st, &p, i, core.is_active(i));
        }
        for i in dirty.clone() {
            core.style_line(&st, &p, i, core.is_active(i));
        }
        // The line that was active may have moved with the edit.
        let was = was.map(|w| if w >= head { (w + b.len()).saturating_sub(a.len()) } else { w });
        for i in [was, core.active.get()].into_iter().flatten().flat_map(|i| p.together(i)) {
            if i < b.len() && !dirty.contains(&i) {
                core.style_line(&st, &p, i, core.is_active(i));
            }
        }
        st.endEditing();
        if !moved.is_empty() || !moved_codes.is_empty() {
            moved.into_iter().chain(moved_codes).for_each(|r| self.invalidate(&p, r));
            self.redraw();
        }
        self.set_peek(self.wanted_peek());
    }

    fn relayout(&self, p: &Parsed, lines: Range<usize>) {
        self.invalidate(p, lines);
        self.redraw();
    }

    fn invalidate(&self, p: &Parsed, lines: Range<usize>) {
        self.ivars().row.take();
        let a = p.starts[lines.start];
        let z = p.starts.get(lines.end).copied().unwrap_or(self.storage().length());
        // SAFETY: a null range pointer is allowed.
        unsafe { self.layout().invalidateLayoutForCharacterRange_actualCharacterRange(NSRange::new(a, z - a), std::ptr::null_mut()) };
    }

    /// Reads the text again: after a change of what counts as Markdown.
    pub fn reread(&self) {
        let core = self.ivars();
        if self.is_long() {
            let (at, offset) = self.top();
            let (at, ends) = (at + core.here.borrow().unit, self.chosen());
            self.begin_long(self.whole());
            self.go_unit(at, offset);
            self.choose(ends.start, ends.end);
            return;
        }
        let new = Rc::new(parse_with(&core.text.borrow().clone(), crate::settings::extras()));
        *core.parsed.borrow_mut() = new;
        self.restyle();
    }

    /// A pinch of `by` (the event's own measure, a share of the size of the hands' spread) more:
    /// steps the text larger or smaller when enough has been made, and keeps the rest for the next.
    pub fn pinched(&self, by: f64) {
        let core = self.ivars();
        let (steps, rest) = pinch_steps(core.pinch.get(), by);
        core.pinch.set(rest);
        if steps != 0
            && let Some(h) = core.host()
        {
            h.resize(steps);
        }
    }

    /// Styles every line again: after a change of size or of view.
    pub fn restyle(&self) {
        let (top, offset) = self.top();
        self.style_all();
        self.show_at(top, offset);
        self.learn_rate();
    }

    pub fn style_all(&self) {
        let core = self.ivars();
        core.styles.borrow_mut().clear();
        core.widths.borrow_mut().clear();
        core.row.take();
        core.narrow.set(self.frame().size.width < core.size.get() * 34.0);
        core.measure_tables(self.frame().size.width);
        core.measure_codes(self.frame().size.width);
        core.active.set(self.wanted_active(self.sel()));
        core.cell.set(self.wanted_cell(self.sel()));
        core.caret.set(self.wanted_caret(self.sel()));
        let sel = self.sel();
        core.hold.set((sel.location, sel.location + sel.length));
        let (st, p) = (self.storage(), core.parsed());
        st.beginEditing();
        // On clean text every style goes at the end of the list of styles. Put
        // between the old ones, a long file would take minutes.
        // SAFETY: no attributes, over the whole text.
        unsafe { st.setAttributes_range(None, NSRange::new(0, st.length())) };
        for i in 0..p.lines.len() {
            core.style_line(&st, &p, i, core.is_active(i));
        }
        st.endEditing();
        // A new text size or source view changes the typing style too.
        self.type_at_end();
        self.redraw();
    }

    /// Styles the lines that `which` names, after the view took on more text.
    pub fn style_some(&self, p: &Parsed, which: impl Fn(usize) -> bool) {
        let core = self.ivars();
        core.styled.take();
        core.edited.set(None);
        let sel = self.sel();
        core.hold.set((sel.location, sel.location + sel.length));
        let old = core.tables.borrow().clone();
        core.measure_tables(self.frame().size.width);
        let moved_codes = core.measure_codes(self.frame().size.width);
        let st = self.storage();
        st.beginEditing();
        for i in (0..p.lines.len()).filter(|i| which(*i)) {
            core.style_line(&st, p, i, core.is_active(i));
        }
        st.endEditing();
        // Only a table that was there before and has other columns now.
        for g in core.tables.borrow().iter() {
            if old.iter().any(|o| o.lines == g.lines && (o.x != g.x || o.w != g.w)) {
                self.invalidate(p, g.lines.clone());
            }
        }
        for r in moved_codes {
            self.invalidate(p, r);
        }
    }

    pub fn layout_quietly(&self) {
        self.layout().setBackgroundLayoutEnabled(false);
    }

    /// The first character that has no place yet.
    pub fn hole(&self) -> usize {
        self.layout().firstUnlaidCharacterIndex()
    }

    /// Lays out a stretch now, so that nothing in it moves later.
    pub fn lay_out(&self, r: Range<usize>) {
        self.layout().ensureLayoutForCharacterRange(NSRange::new(r.start, r.len()));
    }

    /// Where a line starts, in the view.
    pub fn line_y(&self, ch: usize) -> f64 {
        let n = self.storage().length();
        if n == 0 { 0.0 } else { self.layout().frag(ch.min(n - 1)).origin.y + self.textContainerOrigin().y }
    }

    /// What of the text is on screen.
    pub fn in_view(&self) -> Range<usize> {
        let (lm, mut r) = (self.layout(), self.visibleRect());
        let Some(tc) = lm.container() else { return 0..0 };
        r.origin.y -= self.textContainerOrigin().y;
        let g = lm.glyphRangeForBoundingRectWithoutAdditionalLayout_inTextContainer(r, &tc);
        // SAFETY: a null range pointer is allowed.
        let c = unsafe { lm.characterRangeForGlyphRange_actualGlyphRange(g, std::ptr::null_mut()) };
        let from = self.ivars().here.borrow().unit;
        from + c.location..from + c.location + c.length
    }

    /// The glyphs of a stretch of the whole text, if the view has it.
    fn glyphs(&self, r: Range<usize>) -> Option<NSRange> {
        let (from, n) = (self.ivars().here.borrow().unit, self.storage().length());
        let (a, z) = (r.start.max(from), r.end.min(from + n));
        // SAFETY: a null range pointer is allowed.
        (a < z).then(|| unsafe { self.layout().glyphRangeForCharacterRange_actualCharacterRange(NSRange::new(a - from, z - a), std::ptr::null_mut()) })
    }

    pub fn rects(&self, r: Range<usize>) -> Vec<NSRect> {
        let (lm, o) = (self.layout(), self.textContainerOrigin());
        let (Some(g), Some(tc)) = (self.glyphs(r), lm.container()) else { return Vec::new() };
        let out: Rc<RefCell<Vec<NSRect>>> = Rc::default();
        let sink = out.clone();
        let b = block2::RcBlock::new(move |mut r: NSRect, _: NonNull<objc2::runtime::Bool>| {
            r.origin.x += o.x;
            r.origin.y += o.y;
            sink.borrow_mut().push(r);
        });
        lm.enumerateEnclosingRectsForGlyphRange_withinSelectedGlyphRange_inTextContainer_usingBlock(g, NSRange::new(NSNotFound as usize, 0), &tc, &b);
        out.take()
    }

    pub fn draw_range(&self, r: Range<usize>) {
        if let Some(g) = self.glyphs(r) {
            self.layout().drawGlyphsForGlyphRange_atPoint(g, self.textContainerOrigin());
        }
    }

    fn wanted_active(&self, sel: NSRange) -> Option<usize> {
        let core = self.ivars();
        if core.reading.get() || !core.engaged.get() || core.source.get() || !self.isEditable() {
            return None;
        }
        let p = core.parsed();
        let i = p.line_at(sel.location);
        (sel.length == 0 || p.together(i).contains(&p.line_at(sel.location + sel.length))).then_some(i)
    }

    /// Where the cursor is in its line, when nothing is selected.
    fn wanted_caret(&self, sel: NSRange) -> Option<usize> {
        let p = self.ivars().parsed();
        let i = p.line_at(sel.location);
        let start = *p.starts.get(i)?;
        (sel.length == 0).then(|| sel.location.saturating_sub(start))
    }

    /// The cell of a table row that holds the whole selection, if it is in one.
    fn wanted_cell(&self, sel: NSRange) -> Option<usize> {
        let p = self.ivars().parsed();
        let i = p.line_at(sel.location);
        let l = p.lines.get(i)?;
        if !matches!(l.kind, Kind::Row(RowKind::Header | RowKind::Body)) || p.line_at(sel.location + sel.length) != i {
            return None;
        }
        let at = |u: usize| cell_at(l, u - p.starts[i]);
        let c = at(sel.location);
        (at(sel.location + sel.length) == c).then_some(c)
    }

    /// Shows the marks of the line the cursor is in and hides the last one's.
    fn update_active(&self) {
        let core = self.ivars();
        self.corner_moved();
        // While an edit is under way, `refresh` follows and does this.
        if core.tracking.get() || core.styled.borrow().is_some() || self.composing() {
            return;
        }
        self.set_peek(self.wanted_peek());
        let sel = self.sel();
        core.hold.set((sel.location, sel.location + sel.length));
        let new = self.wanted_active(sel);
        let old = core.active.replace(new);
        let (was, now) = (core.cell.replace(self.wanted_cell(sel)), core.cell.get());
        let caret = core.caret.replace(self.wanted_caret(sel));
        let p = core.parsed();
        let spans = |c: Option<usize>, a: Option<usize>| {
            a.zip(c).and_then(|(a, c)| p.lines.get(a).map(|l| l.runs.iter().filter(|r| r.flags & MARK != 0).map(|r| pair_live(l, r.range.start, c)).collect::<Vec<_>>()))
        };
        let glyphs = |c: Option<usize>, a: Option<usize>| {
            a.zip(c).and_then(|(a, c)| p.lines.get(a).map(|l| l.objects.iter().map(|o| o.range.start <= c && c <= o.range.end && (c < o.range.end || o.range.end < l.len)).collect::<Vec<_>>()))
        };
        let same = spans(caret, old) == spans(core.caret.get(), new) && glyphs(caret, old) == glyphs(core.caret.get(), new);
        // A selection sets the caret to none, so a change of what it covers
        // must restyle even when the line stays the same.
        let selecting = sel.length > 0;
        if old == new && was == now && same && !selecting {
            return;
        }
        let (st, p) = (self.storage(), core.parsed());
        if let (Some(a), Some(b)) = (old, new)
            && p.together(a).contains(&b)
            && was == now
            && same
            && !selecting
        {
            return;
        }
        core.row.take();
        st.beginEditing();
        for i in [old, new].into_iter().flatten().flat_map(|i| p.together(i)) {
            if i < p.lines.len() {
                core.style_line(&st, &p, i, core.is_active(i));
            }
        }
        st.endEditing();
        self.redraw();
    }

    fn wear(&self) {
        let c = colors();
        self.setBackgroundColor(&c.paper);
        self.setInsertionPointColor(Some(&c.red));
        // SAFETY: the key is given a value of the class AppKit documents.
        unsafe {
            let sel = NSDictionary::<NSAttributedStringKey, AnyObject>::from_slices(&[NSBackgroundColorAttributeName], &[&***c.select]);
            self.setSelectedTextAttributes(&sel);
        }
    }

    /// The first key press starts from what is on screen, not from the top.
    fn start_here(&self) {
        let r = self.visibleRect();
        if (r.origin.y > 1.0 || self.ivars().here.borrow().unit > 0) && self.chosen() == (0..0) {
            self.setSelectedRange(NSRange::new(self.top().0, 0));
        }
        self.update_active();
    }

    /// A change by the app on the person's behalf. It can be undone.
    pub fn edit(&self, r: NSRange, new: &str, name: Option<&str>) -> bool {
        if new.len() >= WHOLE && self.isEditable() && self.enclosingScrollView().is_some() {
            // Too much for the view to hold.
            let at = r.location + self.ivars().here.borrow().unit;
            if !self.is_long() {
                self.begin_long(self.whole());
            }
            return self.change(at..at + r.length, new, name);
        }
        self.edit_here(r, new, name)
    }

    /// Puts in order the numbers of the lists the last change touched, as
    /// part of the same step.
    fn renumber(&self) {
        let core = self.ivars();
        let Some((was_text, was_p, was, now)) = core.before.take() else { return };
        if core.renumbering.get() || self.composing() {
            return;
        }
        let (text, p) = (core.text.borrow().clone(), core.parsed());
        let (old, new): (Vec<u16>, Vec<u16>) = (was_text.encode_utf16().collect(), text.encode_utf16().collect());
        let fixes = catchword::numbers::after((&old, &was_p), (&new, &p), was, now);
        if fixes.is_empty() {
            return;
        }
        let sel = self.sel();
        let shift = |at: usize| {
            let by: isize = fixes.iter().filter(|(r, _)| r.end <= at).map(|(r, n)| n.len() as isize - r.len() as isize).sum();
            (at as isize + by).max(0) as usize
        };
        let (a, z) = (shift(sel.location), shift(sel.location + sel.length));
        // One change however many numbers, so a long list is quick.
        let Some((r, n)) = catchword::numbers::batch(&new, &fixes) else { return };
        core.renumbering.set(true);
        self.edit_here(NSRange::new(r.start, r.len()), &n, None);
        core.renumbering.set(false);
        self.setSelectedRange(NSRange::new(a, z.max(a) - a));
    }

    pub fn edit_here(&self, r: NSRange, new: &str, name: Option<&str>) -> bool {
        let s = NSString::from_str(new);
        let core = self.ivars();
        core.placed.set(true);
        // SAFETY: the range lies in the text.
        let may = (self.isEditable() || core.tick_ok.get()) && self.shouldChangeTextInRange_replacementString(r, Some(&s));
        core.placed.set(false);
        if !may {
            return false;
        }
        self.storage().replaceCharactersInRange_withString(r, &s);
        self.didChangeText();
        if let Some(n) = name {
            self.ivars().log.borrow_mut().name(n);
        }
        true
    }

    fn box_at(&self, at: NSPoint) -> Option<(usize, NSRect)> {
        let core = self.ivars();
        let lm = self.layout();
        let o = self.textContainerOrigin();
        let p = core.parsed();
        let q = NSPoint::new(at.x - o.x, at.y - o.y);
        if core.source.get() || lm.length() == 0 {
            return None;
        }
        let i = self.line_near(q)?;
        lm.boxes(&p, i).into_iter().find_map(|(ch, _, r)| {
            // A larger target than the drawing.
            let by = core.size.get() * 0.42;
            let hit = q.x > r.origin.x - by && q.x < r.origin.x + r.size.width + by && q.y > r.origin.y - by && q.y < r.origin.y + r.size.height + by;
            hit.then(|| (ch, NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), r.size)))
        })
    }

    /// Puts the cursor where a right-click landed, or keeps the selection it
    /// landed in. Returns the selection now, or nothing over a picture, which
    /// has a menu of its own.
    fn right_click_select(&self, e: &NSEvent) -> Option<NSRange> {
        // A right-click while reading must not move the hidden insertion point.
        if self.reading() {
            return Some(self.sel());
        }
        let at = self.convertPoint_fromView(e.locationInWindow(), None);
        if let Some((_, _, o)) = self.object_at(at)
            && matches!(o.what, What::Picture(_))
        {
            return None;
        }
        let sel = self.sel();
        let selected = if sel.length == 0 { String::new() } else { self.string().substringWithRange(sel).to_string() };
        let ch = self.characterIndexForInsertionAtPoint(at);
        let r = right_click(sel.location..sel.location + sel.length, ch, &selected);
        let r = NSRange::new(r.start, r.end - r.start);
        if r != sel {
            self.setSelectedRange(r);
        }
        Some(r)
    }

    fn own_menu(&self, e: &NSEvent) -> Option<Retained<NSMenu>> {
        let core = self.ivars();
        let (i, n, o) = self.object_at(self.convertPoint_fromView(e.locationInWindow(), None))?;
        if let What::Diagram(lang, src) = &o.what {
            return Some(core.host()?.diagram_menu(lang.clone(), src.clone(), i, n));
        }
        let What::Picture(p) = &o.what else { return None };
        let root = front_matter(&core.opening(), "typora-root-url");
        let file = match pictures::place(&p.src, &core.folder.borrow(), root.as_deref()) {
            Some(Place::File(f)) if f.is_file() => Some(f),
            _ => None,
        };
        Some(core.host()?.picture_menu(file, i, n))
    }

    /// Every picture and diagram of the text that can be looked at, in order,
    /// and the place in that list of the one the caret is on, or else the
    /// first in view.
    pub fn drawings(&self) -> (Vec<crate::zoom::Drawing>, usize) {
        use crate::zoom::{Drawing, Kind};
        let core = self.ivars();
        let p = core.parsed();
        let root = front_matter(&core.opening(), "typora-root-url");
        let dark = if core.paper.get() { core.night.get() } else { theme::dark() };
        let mut out: Vec<Drawing> = Vec::new();
        for (i, l) in p.lines.iter().enumerate() {
            for (n, o) in l.objects.iter().enumerate() {
                let (kind, name) = match &o.what {
                    What::Picture(q) => {
                        let Some(at) = pictures::place(&q.src, &core.folder.borrow(), root.as_deref()) else { continue };
                        // A picture from the web is looked at once it has been allowed and has arrived.
                        if matches!(at, Place::Web(_)) && !core.web.get() || pictures::size(&at).0 != State::Ready {
                            continue;
                        }
                        let file = q.src.split(['?', '#']).next().unwrap_or(&q.src).rsplit('/').next().unwrap_or_default();
                        let name = if q.alt.trim().is_empty() { pictures::percent_decode(file) } else { q.alt.trim().to_owned() };
                        (Kind::Picture(at), name)
                    }
                    What::Diagram(lang, t) => (Kind::Diagram(lang.clone(), t.clone(), dark), format!("{lang} diagram")),
                    _ => continue,
                };
                out.push(Drawing { line: i, object: n, kind, name });
            }
        }
        // The caret's own, else the first at or below the top of the window.
        let caret = self.sel().location;
        let here = p.line_at(caret);
        let inside = caret.saturating_sub(p.starts.get(here).copied().unwrap_or(0));
        let own = |d: &&Drawing| d.line == here;
        let at = out
            .iter()
            .position(|d| d.line == here && p.lines[here].objects[d.object].range.contains(&inside))
            .or_else(|| out.iter().position(|d| own(&d)))
            .or_else(|| {
                let top = self.line_near(NSPoint::new(0.0, (self.visibleRect().origin.y - self.textContainerOrigin().y).max(0.0))).unwrap_or(0);
                out.iter().position(|d| d.line >= top)
            })
            .unwrap_or(0);
        (out, at)
    }

    /// The drawing at a point: its line, its number there, and itself.
    fn object_at(&self, at: NSPoint) -> Option<(usize, usize, Object)> {
        self.object_place_at(at).map(|(i, n, o, _)| (i, n, o))
    }

    /// The drawing at a point, with where the point is on it, from its top left.
    fn object_place_at(&self, at: NSPoint) -> Option<(usize, usize, Object, NSRect)> {
        let (lm, o, p) = (self.layout(), self.textContainerOrigin(), self.ivars().parsed());
        if lm.length() == 0 {
            return None;
        }
        let q = NSPoint::new(at.x - o.x, at.y - o.y);
        let i = self.line_near(q)?;
        // The drawing above an active line is nearest to the line before it.
        [Some(i), Some(i + 1).filter(|j| *j < p.lines.len())].into_iter().flatten().find_map(|i| {
            let (n, r) = lm.places(&p, i).into_iter().find(|(_, r)| q.x >= r.origin.x && q.x < r.origin.x + r.size.width && q.y >= r.origin.y && q.y < r.origin.y + r.size.height)?;
            Some((i, n, p.lines[i].objects[n].clone(), NSRect::new(NSPoint::new(q.x - r.origin.x, q.y - r.origin.y), r.size)))
        })
    }

    /// The link in a diagram at a point.
    fn diagram_link_at(&self, at: NSPoint) -> Option<Rc<str>> {
        let (_, _, o, r) = self.object_place_at(at)?;
        let What::Diagram(lang, t) = &o.what else { return None };
        let core = self.ivars();
        let d = draw::diagram(lang, t, if core.paper.get() { core.night.get() } else { theme::dark() }).ok()?;
        let (x, y) = (r.origin.x * d.size.width / r.size.width.max(1.0), r.origin.y * d.size.height / r.size.height.max(1.0));
        catchword::diagram::link_at(&d.links, x, y).map(Rc::from)
    }

    /// The link to the formula that the maths in a drawing refers to, if it
    /// refers to one the file has.
    fn formula_ref(&self, o: &Object) -> Option<Rc<str>> {
        let What::Math(t, false) = &o.what else { return None };
        let f = self.ivars().formulas();
        formulas::refers_to(t, &f.numbers.labels).map(|l| format!("#{}", formulas::anchor(l)).into())
    }

    /// The link to the formula that the maths at a point refers to.
    fn formula_ref_at(&self, at: NSPoint) -> Option<Rc<str>> {
        let (_, _, o, _) = self.object_place_at(at)?;
        self.formula_ref(&o)
    }

    /// Where each reference to a formula is drawn, with the link it follows.
    pub fn formula_links(&self) -> Vec<(NSRect, Rc<str>)> {
        let (o, p) = (self.textContainerOrigin(), self.ivars().parsed());
        let mut out = Vec::new();
        for i in 0..p.lines.len() {
            for (n, r) in self.layout().places(&p, i) {
                if let Some(link) = self.formula_ref(&p.lines[i].objects[n]) {
                    out.push((NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), r.size), link));
                }
            }
        }
        out
    }

    /// The name and height of each formula a reference can lead to, as the
    /// links name them.
    pub fn formula_heights(&self) -> Vec<(String, f64)> {
        let (o, p, core) = (self.textContainerOrigin(), self.ivars().parsed(), self.ivars());
        let f = core.formulas();
        let mut out = Vec::new();
        for i in 0..p.lines.len() {
            for (n, r) in self.layout().places(&p, i) {
                let What::Math(t, true) = &p.lines[i].objects[n].what else { continue };
                let Some(k) = f.at.get(&(Rc::as_ptr(t) as *const u8)) else { continue };
                out.extend(f.numbers.labels.iter().filter(|(_, v)| v.1 == *k).map(|(l, _)| (formulas::anchor(l), r.origin.y + o.y)));
            }
        }
        out
    }

    /// Where the formula named by a link such as `#eq-name` starts, in the
    /// file, if the part in view has it.
    pub fn formula_start(&self, name: &str) -> Option<usize> {
        let (p, core) = (self.ivars().parsed(), self.ivars());
        let f = core.formulas();
        let unit = core.here.borrow().unit;
        p.lines.iter().enumerate().find_map(|(i, l)| {
            l.objects.iter().find_map(|o| {
                let What::Math(t, true) = &o.what else { return None };
                let k = f.at.get(&(Rc::as_ptr(t) as *const u8))?;
                f.numbers.labels.iter().any(|(l, v)| v.1 == *k && formulas::anchor(l) == name).then_some(unit + p.starts[i] + o.range.start)
            })
        })
    }

    /// A picture was read. Lays the text out again if its size was not known.
    pub fn picture_ready(&self, place: &Place, sized: bool) {
        let core = self.ivars();
        let p = core.parsed();
        let root = front_matter(&core.opening(), "typora-root-url");
        let dir = core.folder.borrow().clone();
        let mine = |o: &Object| {
            let What::Picture(p) = &o.what else { return false };
            pictures::place(&p.src, &dir, root.as_deref()).as_ref() == Some(place)
        };
        let lines: Vec<usize> = (0..p.lines.len()).filter(|i| p.lines[*i].objects.iter().any(mine)).collect();
        if lines.is_empty() {
            return;
        }
        if sized {
            let (top, offset) = self.top();
            for r in core.measure_tables(self.frame().size.width) {
                self.relayout(&p, r);
            }
            for r in core.measure_codes(self.frame().size.width) {
                self.relayout(&p, r);
            }
            for i in lines {
                self.relayout(&p, i..i + 1);
            }
            self.show_at(top, offset);
        }
        self.redraw();
    }

    /// Whether a point is on the Contents line that stands for `[toc]`.
    fn contents_at(&self, at: NSPoint) -> bool {
        let core = self.ivars();
        let (lm, o, p) = (self.layout(), self.textContainerOrigin(), core.parsed());
        if core.source.get() || lm.length() == 0 {
            return false;
        }
        let q = NSPoint::new(at.x - o.x, at.y - o.y);
        let Some(i) = self.line_near(q) else { return false };
        if p.lines[i].kind != Kind::Toc || core.is_active(i) {
            return false;
        }
        let f = lm.frag(p.starts[i]);
        q.y >= f.origin.y && q.y < f.origin.y + f.size.height
    }

    /// The source line at a height, whatever the horizontal position.
    fn line_near(&self, q: NSPoint) -> Option<usize> {
        let (lm, p) = (self.layout(), self.ivars().parsed());
        let tc = lm.container()?;
        let g = lm.glyphIndexForPoint_inTextContainer(q, &tc);
        Some(p.line_at(lm.characterIndexForGlyphAtIndex(g)))
    }

    /// What the preview shows, for test scripts.
    #[cfg(feature = "dev")]
    pub fn peek_said(&self) -> String {
        let Some(k) = self.ivars().peek.borrow().clone() else { return "no preview".into() };
        let what = match &k.what {
            Peeked::Note(w) => format!("note {w:?}"),
            Peeked::Link(w, warn) => format!("link {w:?} warn={warn}"),
            Peeked::Maths(t, d) => draw::formula(&self.ivars().maths(t, *d), *d).map_or_else(|e| peek::mistake(&e), |_| format!("maths {t:?}")),
        };
        format!("{what} keep={:?} pointer={}", k.keep, k.pointer)
    }

    /// The character under a point, when the point is on it.
    fn char_at(&self, at: NSPoint) -> Option<usize> {
        let (lm, o) = (self.layout(), self.textContainerOrigin());
        let tc = lm.container()?;
        let q = NSPoint::new(at.x - o.x, at.y - o.y);
        let g = lm.glyphIndexForPoint_inTextContainer(q, &tc);
        let r = lm.boundingRectForGlyphRange_inTextContainer(NSRange::new(g, 1), &tc);
        let on = q.x >= r.origin.x && q.x < r.origin.x + r.size.width && q.y >= r.origin.y && q.y < r.origin.y + r.size.height;
        on.then(|| lm.characterIndexForGlyphAtIndex(g))
    }

    /// The preview the cursor asks for: the words of the footnote it is on, or
    /// the formula it is in.
    fn wanted_peek(&self) -> Option<Peek> {
        let core = self.ivars();
        let sel = self.sel();
        if sel.length > 0 || self.composing() {
            return None;
        }
        let p = core.parsed();
        let i = p.line_at(sel.location);
        let rel = sel.location.checked_sub(*p.starts.get(i)?)?;
        if let Some(n) = self.note_peek(&p, i, rel, false) {
            return Some(n);
        }
        // A formula that is drawn in place needs no preview.
        if !core.source.get() && !core.is_active(i) {
            return None;
        }
        let t = p.together(i);
        // A block of maths is held by its first line, wherever the cursor is in it.
        let (t_src, display, range) = peek::maths_at(&p.lines[t.start].objects, if t.start == i { rel } else { p.lines[t.start].prefix })?;
        let at = p.starts[t.start] + range.start;
        Some(Peek { what: Peeked::Maths(t_src, display), keep: self.span_of(p.starts[t.start]..p.starts[t.end - 1] + p.lines[t.end - 1].len.max(1))?, x: self.left_of(at), pointer: false })
    }

    /// The footnote whose reference holds `rel` in line `i`, with its words.
    fn note_peek(&self, p: &Parsed, i: usize, rel: usize, pointer: bool) -> Option<Peek> {
        let l = p.lines.get(i)?;
        let on = |r: &Range<usize>| if pointer { r.contains(&rel) } else { r.start <= rel && rel <= r.end };
        let (r, name) = l.runs.iter().find_map(|r| r.link.as_deref().and_then(peek::note_name).filter(|_| on(&r.range)).map(|n| (r.range.clone(), n.to_owned())))?;
        let words = peek::note_words(&self.text(), &name).unwrap_or_else(|| "That footnote has no text.".into());
        let at = p.starts[i] + r.start;
        let keep = if pointer { self.span_of(at..p.starts[i] + r.end)? } else { self.span_of(p.starts[i]..p.starts[i] + l.len.max(1))? };
        Some(Peek { what: Peeked::Note(words), keep, x: self.left_of(at), pointer })
    }

    /// Where the link under the pointer leads, in words beside it. Nothing is
    /// fetched: a web address is shown as it is written, and the start of a
    /// heading or a file is read from this Mac.
    fn link_peek(&self, p: &Parsed, i: usize, rel: usize) -> Option<Peek> {
        use catchword::link::{Target, look, target_in};
        let core = self.ivars();
        let l = p.lines.get(i)?;
        let run = l.runs.iter().find(|r| r.range.contains(&rel) && r.flags & IMAGE == 0)?;
        let link = run.link.clone()?;
        // The words are the run that is not a mark, wherever the pointer is on the link.
        let words = l.runs.iter().find(|r| r.flags & MARK == 0 && r.link.as_ref().is_some_and(|k| Rc::ptr_eq(k, &link))).map_or(run.range.clone(), |r| r.range.clone());
        let said: String = String::from_utf16_lossy(&self.text().encode_utf16().skip(p.starts[i] + words.start).take(words.len()).collect::<Vec<_>>());
        let at = p.starts[i] + run.range.start;
        // The same link is asked about again at every move of the pointer.
        let key = (at, Rc::as_ptr(&core.parsed()) as usize);
        if let Some((k, shown)) = &*core.link_shown.borrow()
            && *k == key
        {
            return shown.clone();
        }
        let dir = core.folder.borrow().clone();
        let home = std::path::PathBuf::from(NSHomeDirectory().to_string());
        let notes = catchword::wiki::dest(&link).and_then(|_| crate::app::wiki_scope(&dir, 30));
        let to = target_in(&link, &dir, &home, look, notes.as_deref());
        let tilde = |p: &std::path::Path| {
            let h = home.to_string_lossy();
            let s = p.to_string_lossy();
            s.strip_prefix(&*h).map_or_else(|| s.to_string(), |r| format!("~{r}"))
        };
        // Only the start of a file is read, and a very long file shows no more than its heading.
        let read = |f: &std::path::Path| {
            use std::io::Read;
            let mut b = Vec::new();
            std::fs::File::open(f).ok()?.take(256 * 1024).read_to_end(&mut b).ok()?;
            Some(String::from_utf8_lossy(&b).into_owned())
        };
        let (words, warn) = match &to {
            Target::Heading(n) if self.is_long() && !n.is_empty() && !n.starts_with("eq-") => {
                let k = self.slugs().iter().position(|s| *s == n.to_lowercase());
                match k.and_then(|k| self.head(k)) {
                    Some(h) => (h.text, false),
                    None => ("No heading has that name.".to_owned(), true),
                }
            }
            _ => {
                let this = self.text().to_string();
                peek::link_words(&to, &said, &this, &read, &tilde)
            }
        };
        let shown = self.span_of(at..p.starts[i] + run.range.end).map(|keep| Peek { what: Peeked::Link(words, warn), keep, x: self.left_of(at), pointer: true });
        core.link_shown.replace(Some((key, shown.clone())));
        shown
    }

    /// The link to the heading the caret is in, or under: `#` and its name, as
    /// a link to it is written in this file and in others.
    pub fn heading_link(&self) -> Option<String> {
        let at: Vec<usize> = self.heads().iter().map(|h| h.at).collect();
        let k = peek::section_of(&at, self.ivars().here.borrow().unit + self.sel().location)?;
        Some(format!("#{}", self.slugs().get(k)?))
    }

    /// Whether the caret is on a line that is a heading.
    fn on_heading(&self) -> bool {
        let p = self.ivars().parsed();
        p.lines.get(p.line_at(self.sel().location)).is_some_and(|l| matches!(l.kind, Kind::Heading(_)))
    }

    /// The top and bottom of the lines a stretch of characters is laid out on.
    fn span_of(&self, r: Range<usize>) -> Option<(f64, f64)> {
        let rs = self.rects(r);
        let top = rs.iter().map(|r| r.origin.y).reduce(f64::min)?;
        let bottom = rs.iter().map(|r| r.origin.y + r.size.height).reduce(f64::max)?;
        Some((top, bottom))
    }

    fn left_of(&self, ch: usize) -> f64 {
        self.rects(ch..ch + 1).first().map_or(self.textContainerOrigin().x, |r| r.origin.x)
    }

    /// Shows a new preview, and says it to VoiceOver when the cursor brought it.
    fn set_peek(&self, new: Option<Peek>) {
        let core = self.ivars();
        if *core.peek.borrow() == new {
            return;
        }
        let old = core.peek.replace(new.clone());
        self.setNeedsDisplayInRect(self.visibleRect());
        let spoken = |k: &Option<Peek>| {
            k.as_ref().filter(|k| !k.pointer).and_then(|k| match &k.what {
                Peeked::Note(w) => Some(format!("Footnote: {w}")),
                Peeked::Link(..) => None,
                Peeked::Maths(t, d) => draw::formula(&core.maths(t, *d), *d).err().map(|e| peek::mistake(&e)),
            })
        };
        if let Some(s) = spoken(&new).filter(|s| Some(s) != spoken(&old).as_ref()) {
            self.announce(&s);
        }
    }

    /// The preview, in a box beside the lines it is about and never over them.
    fn draw_peek(&self) {
        let core = self.ivars();
        // Never on paper, in a picture of the page or in print.
        if core.paper.get() || !NSGraphicsContext::currentContextDrawingToScreen() {
            return;
        }
        let Some(k) = core.peek.borrow().clone() else { return };
        let (s, c, seen) = (core.size.get(), colors(), self.visibleRect());
        let pad = (s * 0.5).round();
        let room = (seen.size.width - s * 2.0).min(s * 32.0).max(s * 4.0);
        let f = font(s * 0.82, TEXT);
        let line_h = (f.ascender() - f.descender() + f.leading()).ceil();
        let lines = |t: &str| peek::wrap(t, room - pad * 2.0, |x| theme::text_width(&NSString::from_str(x), &f));
        // What goes in the box, and its size inside the padding.
        let (shape, words, ink, size) = match &k.what {
            Peeked::Maths(t, d) => match draw::formula(&self.ivars().maths(t, *d), *d) {
                Ok(m) => {
                    let n = s * if *d { 1.18 } else { 1.1 };
                    let n = n.min((room - pad * 2.0) / m.width.max(0.01));
                    let size = NSSize::new(m.width * n, (m.height + m.depth) * n);
                    (Some((m, n)), Vec::new(), c.ink.clone(), size)
                }
                Err(e) => {
                    let w = lines(&peek::mistake(&e));
                    (None, w.clone(), c.red.clone(), self.words_size(&w, &f, line_h))
                }
            },
            Peeked::Note(t) => {
                let w = lines(t);
                (None, w.clone(), c.ink.clone(), self.words_size(&w, &f, line_h))
            }
            Peeked::Link(t, warn) => {
                let w = lines(t);
                (None, w.clone(), if *warn { c.red.clone() } else { c.ink.clone() }, self.words_size(&w, &f, line_h))
            }
        };
        let (w, h) = ((size.width + pad * 2.0).ceil(), (size.height + pad * 2.0).ceil());
        let y = peek::place(k.keep.0, k.keep.1, h, (seen.origin.y, seen.origin.y + seen.size.height), (s * 0.3).round());
        let x = k.x.min(seen.origin.x + seen.size.width - w - s * 0.5).max(seen.origin.x + s * 0.5);
        let r = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        c.paper.setFill();
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 6.0, 6.0);
        path.fill();
        c.soft.setStroke();
        path.setLineWidth(1.0);
        path.stroke();
        let inside = NSPoint::new(x + pad, y + pad);
        match shape {
            Some((m, n)) => m.draw(inside, n, &ink),
            None => {
                for (j, l) in words.iter().enumerate() {
                    text(l, NSPoint::new(inside.x, inside.y + line_h * j as f64), &f, &ink);
                }
            }
        }
    }

    fn words_size(&self, lines: &[String], f: &NSFont, line_h: f64) -> NSSize {
        let w = lines.iter().map(|l| theme::text_width(&NSString::from_str(l), f)).fold(0.0, f64::max);
        NSSize::new(w.ceil(), line_h * lines.len() as f64)
    }

    fn link_at(&self, at: NSPoint) -> Option<Rc<str>> {
        let (lm, o, p) = (self.layout(), self.textContainerOrigin(), self.ivars().parsed());
        let tc = lm.container()?;
        let g = lm.glyphIndexForPoint_inTextContainer(NSPoint::new(at.x - o.x, at.y - o.y), &tc);
        let ch = lm.characterIndexForGlyphAtIndex(g);
        let i = p.line_at(ch);
        let rel = ch - p.starts[i];
        p.lines[i].runs.iter().find(|r| r.range.contains(&rel)).and_then(|r| r.link.clone())
    }

    /// The table that holds the cursor, for the handle at its far corner.
    fn corner(&self) -> Option<Corner> {
        let core = self.ivars();
        if !self.isEditable() || core.source.get() || self.is_long() || core.wide.get().is_some() {
            return None;
        }
        let p = core.parsed();
        let line = p.line_at(self.sel().location);
        let (t, g) = core.geo(line)?;
        let g = &t[g];
        let (rows, columns) = catchword::edit::table_size(&p, line)?;
        let lm = self.layout();
        let o = self.textContainerOrigin();
        let mut x0 = g.x.iter().copied().fold(f64::MAX, f64::min);
        let mut x1 = g.x.iter().zip(&g.w).map(|(x, w)| x + w).fold(x0, f64::max);
        if g.scrolls() {
            (x0, x1) = (x0.max(g.left), x1.min(g.left + g.view));
        }
        let last = g.lines.end - 1;
        let top = lm.frag(p.starts[g.lines.start]).origin.y + o.y;
        let bottom = lm.row_bottom(p.starts[last], &p.lines[last], core.pad()) + o.y;
        // Narrow columns would turn a small move into many; a step is never under 60 pt.
        let column = (g.w.iter().sum::<f64>() / columns.max(1) as f64).max(60.0);
        let row = ((bottom - top) / (rows + 1) as f64).max(1.0);
        Some(Corner { left: x0 + o.x, right: x1 + o.x, top, bottom, column, row, size: (rows, columns), rtl: g.rtl })
    }

    /// The middle of the handle at the corner of the table with the cursor, and
    /// that table's size, for scripts.
    pub fn corner_at(&self) -> Option<(NSPoint, (usize, usize))> {
        self.corner().map(|h| {
            let r = corner_rect(&h);
            (NSPoint::new(r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0), h.size)
        })
    }

    /// Follows the pointer so a code block can show its copy button.
    fn track_pointer(&self) {
        let opts = NSTrackingAreaOptions::MouseMoved | NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::ActiveAlways | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view owns the area and outlives it.
        let area = unsafe { NSTrackingArea::initWithRect_options_owner_userInfo(NSTrackingArea::alloc(), NSRect::ZERO, opts, Some(self), None) };
        self.addTrackingArea(&area);
    }

    /// The first line of the code block that holds `i`, fences included.
    fn code_block_at(&self, i: usize) -> Option<usize> {
        let p = self.ivars().parsed();
        let code = |j: usize| p.lines.get(j).is_some_and(|l| matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. }));
        if !code(i) {
            return None;
        }
        Some((0..=i).rev().take_while(|j| code(*j)).last().unwrap_or(i))
    }

    /// The band of the code block that starts at `start`, in the view.
    fn code_band(&self, start: usize) -> Option<NSRect> {
        let core = self.ivars();
        if core.source.get() || core.paper.get() {
            return None;
        }
        let p = core.parsed();
        let code = |j: usize| p.lines.get(j).is_some_and(|l| matches!(l.kind, Kind::Code { .. } | Kind::Fence { .. }));
        if !code(start) {
            return None;
        }
        let end = (start..p.lines.len()).take_while(|j| code(*j)).last()?;
        let lm = self.layout();
        let o = self.textContainerOrigin();
        let width = self.enclosingScrollView().map_or(self.frame().size.width, |s| s.contentSize().width);
        let (left, measure) = core.column(width);
        let s = core.size.get();
        let l = &p.lines[start];
        let top = lm.frag(p.starts[start]);
        let last = &p.lines[end];
        let bottom = lm.frag((p.starts[end] + last.full).saturating_sub(1).max(p.starts[end]));
        let y0 = top.origin.y + o.y;
        let y1 = bottom.origin.y + bottom.size.height + o.y;
        let inset = s * 0.9;
        let gutter = core.numbers(l);
        let x = left + core.indent(l) - gutter - inset;
        Some(NSRect::new(NSPoint::new(x + o.x, y0), NSSize::new(measure - (x - left), (y1 - y0).max(8.0))))
    }

    /// The copy button of the block under the pointer, when it is shown.
    fn copy_shown(&self) -> Option<(usize, NSRect)> {
        let start = self.ivars().hover_code.get()?;
        let band = self.code_band(start)?;
        let rtl = self.ivars().parsed().lines.get(start).is_some_and(|l| l.rtl);
        Some((start, copy_button(band, self.ivars().size.get(), rtl)))
    }

    fn copy_button_at(&self, at: NSPoint) -> Option<usize> {
        self.copy_shown().filter(|(_, r)| on_copy(*r, at)).map(|(s, _)| s)
    }

    /// The middle of the copy button of the block under the pointer, for scripts.
    #[cfg(feature = "dev")]
    pub fn copy_at_point(&self) -> Option<NSPoint> {
        self.copy_shown().map(|(_, r)| NSPoint::new(r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0))
    }

    /// What a script needs to see of wrapping and scrolling in code blocks.
    #[cfg(feature = "dev")]
    pub fn code_said(&self) -> String {
        let core = self.ivars();
        let p = core.parsed();
        let origin = self.textContainerOrigin();
        let mut out = format!("scroll={} wrap={} origin={:.0}", crate::settings::code_scrolls(), !core.code_slides(), origin.x);
        for (n, g) in core.codes.borrow().iter().enumerate() {
            out.push_str(&format!("\ncode {n} lines={}..{} shift={:.1} wide={:.1} view={:.1} scrolls={}", g.lines.start, g.lines.end, g.shift, g.wide, g.view, g.scrolls()));
            if g.lines.start < p.lines.len() {
                let i = g.lines.clone().find(|&j| matches!(p.lines[j].kind, Kind::Code { .. })).unwrap_or(g.lines.start);
                let f = self.layout().frag(p.starts[i] + p.lines[i].prefix);
                out.push_str(&format!(" frag={:.0}x{:.0}", f.size.width, f.size.height));
            }
        }
        out
    }

    /// Moves the code block with the cursor sideways, as a trackpad would.
    #[cfg(feature = "dev")]
    pub fn slide_code_here(&self, dx: f64) {
        let core = self.ivars();
        let line = core.parsed().line_at(self.sel().location);
        let Some((t, g)) = core.code_geo(line).filter(|(t, g)| t[*g].scrolls()) else { return };
        core.set_code_shift(g, t[g].shift + dx);
        self.slid_code();
    }

    /// What a script needs to see of the copy button.
    #[cfg(feature = "dev")]
    pub fn copy_said(&self) -> String {
        match (self.ivars().hover_code.get(), self.copy_shown(), self.ivars().copied.get()) {
            (Some(h), Some((_, r)), copied) => format!("hover={h} copy={:.0},{:.0} {:.0}x{:.0} copied={copied:?}", r.origin.x, r.origin.y, r.size.width, r.size.height),
            (h, _, copied) => format!("hover={h:?} copy=none copied={copied:?}"),
        }
    }

    /// A click on the copy button copies that block and leaves the cursor where it was.
    fn copy_at(&self, at: NSPoint) -> bool {
        let Some(start) = self.copy_button_at(at).or_else(|| {
            self.hover_code(at);
            self.copy_button_at(at)
        }) else {
            return false;
        };
        let Some(text) = self.code_of(start) else { return false };
        let b = crate::commands::board();
        b.clearContents();
        // SAFETY: the type name is a constant exported by AppKit.
        b.setString_forType(&NSString::from_str(&text), unsafe { NSPasteboardTypeString });
        self.ivars().copied.set(Some(start));
        self.setNeedsDisplay(true);
        true
    }

    /// The pointer is at `at`: show the copy button of the block it is on.
    fn hover_code(&self, at: NSPoint) {
        let core = self.ivars();
        if core.source.get() || core.paper.get() {
            self.hover_code_off();
            return;
        }
        let i = core.parsed().line_at(self.characterIndexForInsertionAtPoint(at));
        let start =
            self.code_block_at(i).filter(|&s| self.code_band(s).is_some_and(|b| at.y >= b.origin.y && at.y < b.origin.y + b.size.height && at.x >= b.origin.x && at.x < b.origin.x + b.size.width));
        if core.hover_code.replace(start) != start {
            if start.is_none() {
                core.copied.set(None);
            }
            self.setNeedsDisplay(true);
        }
    }

    fn hover_code_off(&self) {
        let core = self.ivars();
        if core.hover_code.replace(None).is_some() {
            core.copied.set(None);
            self.setNeedsDisplay(true);
        }
    }

    /// The pointer has left the view, as a script asks.
    #[cfg(feature = "dev")]
    pub fn leave_code(&self) {
        self.hover_code_off();
    }

    /// The copy button of the block under the pointer.
    fn draw_copy(&self) {
        let core = self.ivars();
        if core.paper.get() || !NSGraphicsContext::currentContextDrawingToScreen() {
            return;
        }
        let Some((start, r)) = self.copy_shown() else { return };
        let c = colors();
        c.paper.setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 4.0, 4.0).fill();
        c.line.setStroke();
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 4.0, 4.0);
        path.setLineWidth(1.0);
        path.stroke();
        let words = if core.copied.get() == Some(start) { "Copied" } else { "Copy" };
        let f = font(core.size.get() * 0.7, TEXT);
        let w = theme::text_width(&NSString::from_str(words), &f);
        let y = r.origin.y + ((r.size.height - (f.ascender() - f.descender())) / 2.0).round() - f.descender();
        text(words, NSPoint::new(r.origin.x + ((r.size.width - w) / 2.0).round(), y), &f, &c.soft);
    }

    /// Redraws where the corner was and where it is now.
    fn corner_moved(&self) {
        let now = self.corner().map(|h| corner_rect(&h));
        if let Some(r) = self.ivars().corner.replace(now) {
            self.setNeedsDisplayInRect(r);
        }
        if let Some(r) = now {
            self.setNeedsDisplayInRect(r);
        }
    }

    /// The handle at a table's corner, and while it is dragged, the size it will take.
    fn draw_corner(&self) {
        let core = self.ivars();
        let Some(h) = self.corner() else { return };
        let c = colors();
        c.soft.setFill();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(corner_rect(&h), 2.0, 2.0).fill();
        let Some((rows, columns)) = core.sizing.get() else { return };
        let grow = |now: f64, to: usize, was: usize, step: f64| (now + (to as f64 - was as f64) * step).max(step);
        let w = grow(h.right - h.left, columns, h.size.1, h.column);
        let x = if h.rtl { h.right - w } else { h.left };
        let r = NSRect::new(NSPoint::new(x, h.top), NSSize::new(w, grow(h.bottom - h.top, rows, h.size.0, h.row)));
        c.red.setStroke();
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 3.0, 3.0);
        path.setLineWidth(1.5);
        path.stroke();
        let f = font(core.size.get() * 0.75, TEXT);
        let words = format!("{columns} × {}", rows + 1);
        text(&words, NSPoint::new(if h.rtl { x } else { x + w - theme::text_width(&NSString::from_str(&words), &f) }, r.origin.y + r.size.height + 4.0), &f, &c.red);
    }

    /// Follows the pointer from press to release on a table's corner, and
    /// gives the table the size it was let go at, as one change.
    fn drag_corner(&self, h: Corner, from: NSPoint) {
        let core = self.ivars();
        let Some(w) = self.window() else { return };
        let mut size = h.size;
        loop {
            core.sizing.set(Some(size));
            self.setNeedsDisplayInRect(self.visibleRect());
            let mask = NSEventMask::LeftMouseUp | NSEventMask::LeftMouseDragged;
            let Some(e) = w.nextEventMatchingMask(mask) else { break };
            let q = self.convertPoint_fromView(e.locationInWindow(), None);
            let dx = if h.rtl { from.x - q.x } else { q.x - from.x };
            size = (snap(h.size.0, q.y - from.y, h.row, 0, 500), snap(h.size.1, dx, h.column, 1, 60));
            if e.r#type() == NSEventType::LeftMouseUp {
                break;
            }
        }
        core.sizing.set(None);
        self.setNeedsDisplayInRect(self.visibleRect());
        if size != h.size {
            self.resize_table(size.0, size.1);
        }
    }

    /// Makes the table with the cursor a new size, asking first if a cell with
    /// something in it would go.
    pub fn resize_table(&self, rows: usize, columns: usize) -> bool {
        let p = self.parsed();
        let line = p.line_at(self.sel().location);
        if catchword::edit::resize_drops(&self.text(), &p, line, rows, columns) {
            let a = NSAlert::new(self.mtm());
            a.setMessageText(ns_string!("Take away cells with something in them?"));
            a.setInformativeText(ns_string!("The rows and columns that go are not all empty."));
            a.addButtonWithTitle(ns_string!("Take Away"));
            a.addButtonWithTitle(ns_string!("Cancel"));
            if a.runModal() != NSAlertFirstButtonReturn {
                return false;
            }
        }
        let done = self.command(catchword::edit::Cmd::Resize { rows, columns }, "Table Size");
        self.corner_moved();
        done
    }

    /// Follows the pointer from press to release on a checkbox.
    fn press(&self, ch: usize, r: NSRect) {
        let core = self.ivars();
        let by = core.size.get() * 0.42;
        let near = NSRect::new(NSPoint::new(r.origin.x - by, r.origin.y - by), NSSize::new(r.size.width + 2.0 * by, r.size.height + 2.0 * by));
        let Some(w) = self.window() else { return };
        let mut over = true;
        core.pressing.set(true);
        loop {
            core.pressed.set(over.then_some(ch));
            self.setNeedsDisplayInRect(near);
            let mask = NSEventMask::LeftMouseUp | NSEventMask::LeftMouseDragged;
            let Some(e) = w.nextEventMatchingMask(mask) else { break };
            let q = self.convertPoint_fromView(e.locationInWindow(), None);
            over = self.mouse_inRect(q, near);
            if e.r#type() == NSEventType::LeftMouseUp {
                break;
            }
        }
        core.pressing.set(false);
        core.pressed.set(None);
        self.setNeedsDisplayInRect(near);
        if over {
            self.toggle(ch, true);
        }
    }

    /// Ticks or unticks. Only the character between the brackets changes.
    pub fn toggle(&self, ch: usize, drawn: bool) {
        let core = self.ivars();
        let st = self.storage();
        if ch == 0 || ch + 1 >= st.length() || st.string().characterAtIndex(ch - 1) != 0x5b || st.string().characterAtIndex(ch + 1) != 0x5d {
            return;
        }
        let done = match st.string().characterAtIndex(ch) {
            0x20 => true,
            0x78 | 0x58 => false,
            _ => return,
        };
        let reading_tick = self.reading() && crate::settings::on("ReadTick") && self.ivars().host().is_some_and(|h| h.may_tick());
        if (self.reading() && !reading_tick) || (!self.isEditable() && !reading_tick) {
            NSBeep();
            return;
        }
        self.close_step();
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        if done && drawn && !still {
            core.tick.set(Some((ch, Instant::now())));
            self.draw_tick();
        }
        core.tick_ok.set(reading_tick);
        let held = reading_tick && !self.isEditable();
        if held {
            self.setEditable(true);
        }
        let ok = self.edit(NSRange::new(ch, 1), if done { "x" } else { " " }, Some(if done { "Tick" } else { "Untick" }));
        if held {
            self.setEditable(false);
        }
        core.tick_ok.set(false);
        if !ok {
            return;
        }
        self.close_step();
        self.announce(if done { "Ticked" } else { "Not ticked" });
    }

    fn draw_tick(&self) {
        let v = objc2::rc::Weak::from_retained(&self.retain_self());
        let step = block2::RcBlock::new(move |t: NonNull<NSTimer>| {
            let v = v.load();
            let over = v.as_ref().is_none_or(|v| {
                let core = v.ivars();
                v.setNeedsDisplayInRect(v.visibleRect());
                core.tick.get().is_none_or(|(_, s)| s.elapsed().as_millis() > 200)
            });
            if over {
                if let Some(v) = v {
                    v.ivars().tick.set(None);
                }
                // SAFETY: the timer passes itself and is alive during its own call.
                unsafe { t.as_ref() }.invalidate();
            }
        });
        // SAFETY: the block and the timer stay on the main thread.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0 / 60.0, true, &step) };
    }

    pub fn retain_self(&self) -> Retained<TextView> {
        // SAFETY: `self` is a live object, so retaining it is sound.
        unsafe { Retained::retain(self as *const Self as *mut Self) }.expect("not null")
    }

    pub fn announce(&self, s: &str) {
        let Some(w) = self.window() else { return };
        // SAFETY: the keys and values are what the announcement notification documents.
        unsafe {
            let info = NSDictionary::<NSString, AnyObject>::from_slices(
                &[NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey],
                &[&***NSString::from_str(s), &***NSNumber::new_isize(NSAccessibilityPriorityLevel::High.0)],
            );
            NSAccessibilityPostNotificationWithUserInfo(&w, NSAccessibilityAnnouncementRequestedNotification, Some(&info));
        }
    }

    fn here(&self) -> Option<(Rc<Parsed>, usize, usize)> {
        let sel = self.sel();
        if sel.length > 0 || self.ivars().source.get() || self.composing() {
            return None;
        }
        let p = self.ivars().parsed();
        let i = p.line_at(sel.location);
        let rel = sel.location - p.starts[i];
        Some((p, i, rel))
    }

    fn in_row(&self) -> bool {
        let p = self.ivars().parsed();
        p.lines.get(p.line_at(self.sel().location)).is_some_and(|l| !l.cells.is_empty()) && !self.ivars().source.get()
    }

    /// Typing in a table: a pipe in a cell's text is escaped, so it stays in
    /// its cell (not one in a delimiter row or one that closes the row, see
    /// `escapes_pipe`), and the first word of an empty cell gets a space
    /// after it. False when the text can go in as it is.
    fn type_in_cell(&self, t: &str) -> bool {
        let Some((p, i, rel)) = self.here() else { return false };
        let l = &p.lines[i];
        let Some(c) = l.cells.iter().find(|c| c.outer.end >= rel) else { return false };
        let empty = c.inner.is_empty() && c.outer.end < l.len;
        let kind = match l.kind {
            Kind::Row(k) => Some(k),
            _ => None,
        };
        let rest: Vec<u16> = self.text().encode_utf16().skip(p.starts[i] + rel).take(l.len.saturating_sub(rel)).collect();
        let escape = t.contains('|') && catchword::edit::escapes_pipe(kind, &String::from_utf16_lossy(&rest));
        if !empty && !escape {
            return false;
        }
        let new = if escape { t.replace('|', "\\|") } else { t.to_owned() };
        if empty {
            let r = NSRange::new(p.starts[i] + c.outer.start, c.outer.len());
            if self.edit(r, &format!(" {new} "), None) {
                self.setSelectedRange(NSRange::new(r.location + 1 + new.encode_utf16().count(), 0));
            }
            return true;
        }
        let lead = if empty && c.outer.is_empty() { " " } else { "" };
        let sel = self.sel();
        if self.edit(sel, &format!("{lead}{new}{}", if empty { " " } else { "" }), None) {
            self.setSelectedRange(NSRange::new(sel.location + lead.len() + new.encode_utf16().count(), 0));
        }
        true
    }

    /// Return: carries a list on, ends an empty item, adds a table row.
    fn newline(&self) {
        let nl = self.line_ending();
        let sel = self.sel();
        let Some((p, i, rel)) = self.here() else {
            if !self.in_row() {
                self.edit(sel, nl, None);
            }
            return;
        };
        let (l, at) = (&p.lines[i], p.starts[i]);
        if !l.cells.is_empty() {
            let end = if matches!(l.kind, Kind::Row(RowKind::Header)) && i + 1 < p.lines.len() { i + 1 } else { i };
            let e = p.starts[end] + p.lines[end].len;
            // In a quote or a list the row starts as the one above it.
            let lead: Vec<u16> = self.text().encode_utf16().skip(p.starts[end]).take(p.lines[end].prefix.min(p.lines[end].len)).collect();
            let lead = String::from_utf16_lossy(&lead).trim_end_matches('|').to_owned();
            let row = format!("{nl}{lead}|{}", "  |".repeat(l.cells.len()));
            if self.edit(NSRange::new(e, 0), &row, None) {
                self.setSelectedRange(NSRange::new(e + nl.len() + lead.encode_utf16().count() + 3, 0));
            }
            return;
        }
        let units: Vec<u16> = self.text().encode_utf16().skip(at).take(l.prefix).collect();
        let prefix = String::from_utf16_lossy(&units);
        if l.marker.is_some() && l.prefix >= l.len {
            // An empty item: out a level, or the list ends here.
            self.make_change(catchword::edit::end_item(&self.text(), &p, i));
            return;
        }
        if let Some(c) = catchword::edit::end_quote(&self.text(), &p, i) {
            self.make_change(c);
            return;
        }
        let quoted = l.quote > 0 && l.marker.is_none();
        let next = match &l.marker {
            _ if rel < l.prefix => String::new(),
            Some(m) => catchword::edit::next_mark(&prefix, m),
            None if quoted => prefix,
            None if matches!(l.kind, Kind::Code { .. }) || l.depth > 0 => prefix,
            None => String::new(),
        };
        self.edit(sel, &format!("{nl}{next}"), None);
        self.scrollRangeToVisible(self.sel());
    }

    fn make_change(&self, c: catchword::edit::Change) {
        if self.edit(NSRange::new(c.range.start, c.range.len()), &c.new, None) {
            self.setSelectedRange(NSRange::new(c.select.start, c.select.len()));
            self.scrollRangeToVisible(self.sel());
        }
    }

    /// Control-Return. The Mac's own puts in U+2028, which other readers of
    /// Markdown do not take for the end of a line.
    fn line_break(&self) {
        if self.composing() {
            return;
        }
        self.gather(true);
        let s = self.sel();
        if self.ivars().source.get() {
            self.edit(s, self.line_ending(), None);
        } else if let Some(c) = catchword::edit::line_break(&self.text(), &self.ivars().parsed(), s.location..s.location + s.length) {
            self.make_change(c);
        }
    }

    /// Backspace at the start of an item, or among a heading's hashes, takes its mark away.
    fn unmark(&self) -> bool {
        let Some((p, i, rel)) = self.here() else { return false };
        let (l, at) = (&p.lines[i], p.starts[i]);
        if !l.cells.is_empty() {
            // Do not eat the pipe between two cells.
            return l.cells.iter().any(|c| c.inner.start == rel);
        }
        if let Some(c) = catchword::edit::unhead(&self.text(), &p, at + rel) {
            self.make_change(c);
            return true;
        }
        if let Some(c) = catchword::edit::unbreak(&self.text(), &p, at + rel) {
            self.make_change(c);
            return true;
        }
        if rel != l.prefix || l.prefix == 0 {
            return false;
        }
        if let Some(Marker::Task { at: a, .. }) = l.marker {
            // First the box, then the bullet.
            return self.edit(NSRange::new(at + a - 1, l.prefix - (a - 1)), "", None);
        }
        self.edit(NSRange::new(at, l.prefix), "", None)
    }

    /// Tab: the next cell, or one level deeper in a list.
    fn tab(&self, back: bool) -> bool {
        if self.sel().length > 0 {
            // Items are moved; anything else selected is replaced, as usual.
            return !self.ivars().source.get() && !self.composing() && self.nest(back);
        }
        let Some((p, i, rel)) = self.here() else { return false };
        let l = &p.lines[i];
        if !l.cells.is_empty() {
            let c = l.cells.partition_point(|c| c.outer.end < rel);
            let step = |i: usize, c: usize| Some(p.starts[i] + p.lines[i].cells.get(c)?.inner.start);
            let row = |mut i: usize| {
                loop {
                    i = if back { i.checked_sub(1)? } else { i + 1 };
                    match p.lines.get(i)?.kind {
                        Kind::Row(RowKind::Delimiter) => continue,
                        Kind::Row(_) => return Some(i),
                        _ => return None,
                    }
                }
            };
            let to = if back { if c > 0 { step(i, c - 1) } else { row(i).and_then(|r| step(r, p.lines[r].cells.len() - 1)) } } else { step(i, c + 1).or_else(|| row(i).and_then(|r| step(r, 0))) };
            if let Some(to) = to {
                self.setSelectedRange(NSRange::new(to, 0));
                self.scrollRangeToVisible(NSRange::new(to, 0));
            } else if !back {
                self.command(catchword::edit::Cmd::Row { below: true }, "Row Below");
            }
            return true;
        }
        l.marker.is_some() && self.nest(back)
    }

    fn nest(&self, back: bool) -> bool {
        let p = self.ivars().parsed();
        let s = self.sel();
        // Nothing to move: the key keeps its usual work, without a beep.
        catchword::edit::nest_width(&p, &(s.location..s.location + s.length)).is_some() && {
            self.command(catchword::edit::Cmd::Nest(back), if back { "Outdent" } else { "Indent" });
            true
        }
    }

    /// Up and down inside a table keep to the column.
    fn row_step(&self, up: bool) -> bool {
        let core = self.ivars();
        let Some((p, i, _)) = self.here() else { return false };
        if p.lines[i].cells.is_empty() {
            return false;
        }
        let lm = self.layout();
        let at = self.sel().location;
        let f = lm.frag(at);
        let g = lm.glyphIndexForCharacterAtIndex(at);
        let x = f.origin.x + if lm.isValidGlyphIndex(g) { lm.locationForGlyphAtIndex(g).x } else { 0.0 };
        let l = &p.lines[i];
        let c = l.cells.partition_point(|c| c.outer.end < at - p.starts[i]).min(l.cells.len() - 1);
        // Another line of the same cell.
        let y = if up { f.origin.y - 2.0 } else { f.origin.y + f.size.height + 2.0 };
        if let Some(to) = self.char_in_cell(&p, i, c, x, y, false) {
            self.setSelectedRange(NSRange::new(to, 0));
            return true;
        }
        let mut j = i;
        loop {
            j = match if up { j.checked_sub(1) } else { Some(j + 1) } {
                Some(j) if j < p.lines.len() => j,
                _ => return true,
            };
            match p.lines[j].kind {
                Kind::Row(RowKind::Delimiter) => continue,
                Kind::Row(_) => {
                    let c = c.min(p.lines[j].cells.len().saturating_sub(1));
                    let y = if up { f64::MAX } else { 0.0 };
                    if let Some(to) = self.char_in_cell(&p, j, c, x, y, true) {
                        self.setSelectedRange(NSRange::new(to, 0));
                        self.scrollRangeToVisible(NSRange::new(to, 0));
                    }
                    return true;
                }
                _ => {
                    let to = p.starts[j] + if up { p.lines[j].len } else { 0 };
                    self.setSelectedRange(NSRange::new(core.snap(at, to), 0));
                    self.scrollRangeToVisible(self.sel());
                    return true;
                }
            }
        }
    }

    /// The character of a cell nearest to a point. With `clamp`, a height
    /// above or below the cell means its first or last line.
    fn char_in_cell(&self, p: &Parsed, i: usize, c: usize, x: f64, y: f64, clamp: bool) -> Option<usize> {
        let lm = self.layout();
        let cell = p.lines[i].cells.get(c)?;
        let (a, z) = (p.starts[i] + cell.inner.start, p.starts[i] + cell.inner.end);
        let mut best: Option<(f64, f64, usize)> = None;
        let (top, bottom) = (lm.frag(a).origin.y, lm.frag(z).origin.y);
        let y = if clamp { y.clamp(top, bottom) + 1.0 } else { y };
        for ch in a..=z {
            let f = lm.frag(ch);
            if y < f.origin.y || y > f.origin.y + f.size.height {
                continue;
            }
            let g = lm.glyphIndexForCharacterAtIndex(ch);
            if !lm.isValidGlyphIndex(g) {
                continue;
            }
            let d = (f.origin.x + lm.locationForGlyphAtIndex(g).x - x).abs();
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, f.origin.y, ch));
            }
        }
        best.map(|b| b.2)
    }

    /// Shows a line and selects words in it.
    pub fn go_line(&self, line: usize, words: &str, how: catchword::pattern::How) {
        let (p, mut line) = (self.parsed(), line);
        let there = self.ivars().book.borrow().as_ref().map(|b| b.text.line_start(line).map(|at| b.text.unit_of(at)));
        let p = match there {
            Some(None) => return,
            Some(Some(unit)) => {
                self.go_unit(unit, self.visibleRect().size.height * 0.3);
                let p = self.parsed();
                line = p.line_at(unit - self.ivars().here.borrow().unit);
                p
            }
            None => p,
        };
        let Some(at) = p.starts.get(line).copied() else { return };
        let t: String = String::from_utf16_lossy(&self.text().encode_utf16().skip(at).take(p.lines[line].len).collect::<Vec<_>>());
        let n = |s: &str| s.encode_utf16().count();
        let words = words.trim();
        let r = match catchword::pattern::compile(words, how).ok().and_then(|re| re.find(&t).map(|m| m.range())) {
            Some(m) => NSRange::new(at + n(&t[..m.start]), n(&t[m.start..m.end])),
            None => NSRange::new(at + p.lines[line].prefix, 0),
        };
        self.setSelectedRange(r);
        self.show_at(at, self.visibleRect().size.height * 0.3);
    }

    /// Puts a heading at the top of the window.
    pub fn go_to(&self, h: usize) {
        if let Some(h) = self.head(h) {
            self.go_unit(h.at, self.ivars().size.get());
            // A heading inside a fold opens, and the page goes to it again.
            if self.open_unit(h.at) {
                self.go_unit(h.at, self.ivars().size.get());
            }
        }
    }

    /// The headings above the top edge and below the bottom edge.
    pub fn around(&self) -> (Option<usize>, Option<usize>) {
        self.around_all(self.around_here())
    }

    /// The first place in sight, counted in units from the start of the whole text.
    pub fn top_unit(&self) -> usize {
        let lm = self.layout();
        let Some(tc) = lm.container() else { return 0 };
        let mut r = self.visibleRect();
        r.origin.y -= self.textContainerOrigin().y;
        let seen = lm.glyphRangeForBoundingRectWithoutAdditionalLayout_inTextContainer(r, &tc);
        let local = if seen.length == 0 { 0 } else { lm.characterIndexForGlyphAtIndex(seen.location) };
        self.ivars().here.borrow().unit + local
    }

    fn around_here(&self) -> (Option<usize>, Option<usize>) {
        let (lm, p) = (self.layout(), self.ivars().parsed());
        let Some(tc) = lm.container() else { return (None, None) };
        if p.headings.is_empty() || lm.length() == 0 {
            return (None, None);
        }
        let mut r = self.visibleRect();
        r.origin.y -= self.textContainerOrigin().y;
        let seen = lm.glyphRangeForBoundingRectWithoutAdditionalLayout_inTextContainer(r, &tc);
        if seen.length == 0 {
            return (None, None);
        }
        let first = p.line_at(lm.characterIndexForGlyphAtIndex(seen.location));
        let last = p.line_at(lm.characterIndexForGlyphAtIndex(seen.location + seen.length - 1));
        let above = p.headings.partition_point(|h| h.line <= first + 1);
        let mut below = p.headings.partition_point(|h| h.line <= last);
        // One that is cut by the foot of the page is still to come.
        if below > 0 && p.headings[below - 1].line > first {
            let f = lm.frag(p.starts[p.headings[below - 1].line]);
            if f.origin.y + f.size.height > r.origin.y + r.size.height - 8.0 {
                below -= 1;
            }
        }
        (above.checked_sub(1), (below < p.headings.len()).then_some(below))
    }
}

pub fn tick_selector() -> objc2::runtime::Sel {
    sel!(tickLine:)
}

/// In reading mode: whether this key moves down the page, and whether it turns a whole page.
/// Space and Shift-Space turn pages; the arrows and J and K take a smaller step.
pub fn reading_step(code: u16, chars: &str, shift: bool) -> Option<(bool, bool)> {
    match code {
        49 if !shift => Some((true, true)),
        49 if shift => Some((false, true)),
        125 | 124 => Some((true, false)),
        126 | 123 => Some((false, false)),
        _ if !shift && (chars.eq_ignore_ascii_case("j")) => Some((true, false)),
        _ if !shift && (chars.eq_ignore_ascii_case("k")) => Some((false, false)),
        _ => None,
    }
}

#[cfg(feature = "dev")]
thread_local! {
    /// The last rectangle the text system asked the caret to be drawn in.
    static DRAWN: std::cell::Cell<Option<NSRect>> = const { std::cell::Cell::new(None) };
}

#[cfg(feature = "dev")]
impl TextView {
    /// Where the caret is drawn now: what the text system last asked for, after a redraw.
    pub fn drawn_caret(&self) -> Option<NSRect> {
        // SAFETY: plain calls on the view and its window, on the main thread.
        unsafe {
            if let Some(w) = self.window() {
                w.makeKeyAndOrderFront(None);
                w.makeFirstResponder(Some(self));
            }
            let _: () = msg_send![self, updateInsertionPointStateAndRestartTimer: true];
        }
        self.setNeedsDisplay(true);
        if let Some(w) = self.window() {
            w.displayIfNeeded();
        }
        DRAWN.get()
    }

    pub fn box_points(&self) -> Vec<(usize, NSPoint)> {
        let (lm, p, o) = (self.layout(), self.ivars().parsed(), self.textContainerOrigin());
        (0..p.lines.len()).flat_map(|i| lm.boxes(&p, i)).map(|(ch, _, r)| (ch, NSPoint::new(r.origin.x + o.x + r.size.width / 2.0, r.origin.y + o.y + r.size.height / 2.0))).collect()
    }

    /// The middle of each link in a diagram on the page, with where it leads.
    pub fn diagram_links(&self) -> Vec<(NSPoint, Rc<str>)> {
        let (lm, o, p) = (self.layout(), self.textContainerOrigin(), self.ivars().parsed());
        let core = self.ivars();
        let mut out = Vec::new();
        for i in 0..p.lines.len() {
            for (n, r) in lm.places(&p, i) {
                let What::Diagram(lang, t) = &p.lines[i].objects[n].what else { continue };
                let Ok(d) = draw::diagram(lang, t, if core.paper.get() { core.night.get() } else { theme::dark() }) else { continue };
                let k = r.size.width / d.size.width;
                for ([x, y, w, h], to) in &d.links {
                    out.push((NSPoint::new(o.x + r.origin.x + (x + w / 2.0) * k, o.y + r.origin.y + (y + h / 2.0) * k), Rc::from(&**to)));
                }
            }
        }
        out
    }

    pub fn point_of(&self, ch: usize) -> NSPoint {
        let (lm, o) = (self.layout(), self.textContainerOrigin());
        let f = lm.frag(ch);
        let g = lm.glyphIndexForCharacterAtIndex(ch);
        let x = if lm.isValidGlyphIndex(g) { lm.locationForGlyphAtIndex(g).x } else { 0.0 };
        NSPoint::new(f.origin.x + x + o.x + 0.5, f.origin.y + f.size.height / 2.0 + o.y)
    }
}

/// What a right-click does to the selection: `sel` is the selection before it,
/// `at` the place the click maps to (beside a line, the end of that line) and
/// `selected` the selected text. A click in a selection, or at either end of
/// it, keeps it; anywhere else, or in a selection of line breaks only, the
/// cursor goes to the click and nothing is selected.
fn right_click(sel: std::ops::Range<usize>, at: usize, selected: &str) -> std::ops::Range<usize> {
    let breaks = selected.chars().all(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'));
    if !sel.is_empty() && !breaks && (sel.start..=sel.end).contains(&at) { sel } else { at..at }
}

/// Commands on the text view's menu that would change the file or how it is written.
fn reading_edit(item: &NSMenuItem) -> bool {
    let Some(a) = item.action() else { return false };
    [
        sel!(cut:),
        sel!(paste:),
        sel!(pasteAsPlainText:),
        sel!(pasteAsRichText:),
        sel!(delete:),
        sel!(showWritingTools:),
        sel!(showGuessPanel:),
        sel!(checkSpelling:),
        sel!(toggleContinuousSpellChecking:),
        sel!(toggleGrammarChecking:),
        sel!(toggleAutomaticSpellingCorrection:),
        sel!(replaceQuotesInSelection:),
        sel!(replaceDashesInSelection:),
        sel!(replaceTextInSelection:),
        sel!(orderFrontSubstitutionsPanel:),
        sel!(toggleSmartInsertDelete:),
        sel!(toggleAutomaticQuoteSubstitution:),
        sel!(toggleAutomaticDashSubstitution:),
        sel!(toggleAutomaticLinkDetection:),
        sel!(toggleAutomaticDataDetection:),
        sel!(toggleAutomaticTextReplacement:),
        sel!(uppercaseWord:),
        sel!(lowercaseWord:),
        sel!(capitalizeWord:),
    ]
    .contains(&a)
}

fn menu_has_command(m: &NSMenu) -> bool {
    (0..m.numberOfItems()).any(|i| m.itemAtIndex(i).is_some_and(|item| !item.isSeparatorItem()))
}

/// Drops leading, trailing and doubled separators after edits have been taken off.
fn tidy_menu(m: &NSMenu) {
    let mut i = m.numberOfItems();
    while i > 0 {
        i -= 1;
        let sep = m.itemAtIndex(i).is_some_and(|item| item.isSeparatorItem());
        let prev_sep = i == 0 || m.itemAtIndex(i - 1).is_some_and(|item| item.isSeparatorItem());
        let last = i + 1 == m.numberOfItems();
        if sep && (prev_sep || last) {
            m.removeItemAtIndex(i);
        }
    }
}

/// The command for a heading, in the menu under the pointer.
fn heading_menu(m: &NSMenu, link: &str) {
    let mtm = objc2::MainThreadOnly::mtm(m);
    // SAFETY: the text view implements the action.
    let i = unsafe { m.insertItemWithTitle_action_keyEquivalent_atIndex(ns_string!("Copy Link to Heading"), Some(sel!(copyHeadingLink:)), ns_string!(""), 0) };
    // SAFETY: no target means the text view in the responder chain.
    unsafe { i.setTarget(None) };
    // SAFETY: the item holds the string for as long as the menu lives.
    unsafe { i.setRepresentedObject(Some(&NSString::from_str(link))) };
    m.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 1);
}

/// While reading, the context menu keeps Copy and commands that do not change the file.
fn reading_menu(m: &NSMenu) {
    let mut i = m.numberOfItems();
    while i > 0 {
        i -= 1;
        let Some(item) = m.itemAtIndex(i) else { continue };
        if let Some(sub) = item.submenu() {
            reading_menu(&sub);
            if !menu_has_command(&sub) {
                m.removeItemAtIndex(i);
            }
        } else if reading_edit(&item) {
            m.removeItemAtIndex(i);
        }
    }
    tidy_menu(m);
}

#[cfg(test)]
mod tests {
    use super::{
        Piece, READABLE, band_at, bare_end, blank_height, body_lifts, carry, cell_at, cell_index, clamp_shift, clear_of_cut, code_room, code_view, continued, copy_button, copy_reserve, fit,
        nearest_column, on_copy, reading_step, reveal, right_click, slide_column, snap, sorted_bands, spread, stick_head,
    };
    use objc2_foundation::NSPoint;

    #[test]
    fn a_pinch_makes_a_step_for_each_quarter_and_keeps_the_rest() {
        use super::pinch_steps;
        assert_eq!(pinch_steps(0.0, 0.1), (0, 0.1));
        let (n, rest) = pinch_steps(0.1, 0.2);
        assert_eq!(n, 1);
        assert!((rest - 0.05).abs() < 1e-9);
        assert_eq!(pinch_steps(0.0, -0.6).0, -2);
        assert_eq!(pinch_steps(0.0, 0.0), (0, 0.0));
    }

    #[test]
    fn a_slide_is_laid_out_for_the_screen() {
        let size = 29.0;
        let width = 1470.0;
        let (left, measure) = slide_column(width, size);
        let editor = size * catchword::look::WIDTHS[catchword::look::DEFAULT_WIDTH].1;
        assert!(measure > editor, "slide {measure} is still the editor column {editor}");
        let right = width - left - measure;
        assert!((left - right).abs() <= 1.0, "left {left} right {right}");
    }

    #[test]
    fn a_right_click_beside_a_line_puts_the_cursor_at_its_end() {
        // "one\ntwo": a click right of "one" maps to 3, before the line break.
        assert_eq!(right_click(0..0, 3, ""), 3..3);
        // A caret elsewhere moves there too.
        assert_eq!(right_click(6..6, 3, ""), 3..3);
    }

    #[test]
    fn a_right_click_in_a_selection_keeps_it() {
        assert_eq!(right_click(0..3, 1, "one"), 0..3);
        // Past the end of a line that is selected to its end.
        assert_eq!(right_click(0..3, 3, "one"), 0..3);
        // Across lines, the break inside is part of it.
        assert_eq!(right_click(0..7, 5, "one\ntwo"), 0..7);
        // Outside it, the cursor goes to the click.
        assert_eq!(right_click(0..3, 6, "one"), 6..6);
    }

    #[test]
    fn a_selected_line_break_is_not_kept() {
        // The line break of "one\ntwo" selected by the click itself.
        assert_eq!(right_click(3..4, 3, "\n"), 3..3);
        assert_eq!(right_click(3..4, 4, "\n"), 4..4);
        assert_eq!(right_click(3..5, 3, "\r\n"), 3..3);
    }

    #[test]
    fn a_table_keeps_its_scroll_when_a_table_is_put_above_it() {
        let old = [(2, "| a | b |", 120.0), (9, "| c | d |", 40.0)];
        // A new table now stands on line 2 and the others moved down by four lines.
        let new: Vec<f64> = [(2, "| x |"), (6, "| a | b |"), (13, "| c | d |")].iter().map(|(f, h)| carry(&old, *f, h)).collect();
        assert_eq!(new, [0.0, 120.0, 40.0]);
        // Two tables with the same first row: the one on the same line wins.
        let twins = [(2, "| a |", 10.0), (8, "| a |", 30.0)];
        assert_eq!(carry(&twins, 8, "| a |"), 30.0);
    }

    #[test]
    fn a_body_row_lifted_above_the_rows_before_it_is_found_where_it_is_drawn() {
        // File rows 20, 30 and 10 high, shown in the order 2, 0, 1: the last row of the file is drawn first.
        let tall = [20.0, 30.0, 10.0];
        let bands = sorted_bands(100.0, &body_lifts(&tall, &[2, 0, 1]), &tall);
        assert_eq!(bands, [(110.0, 130.0), (130.0, 160.0), (100.0, 110.0)]);
        // A point at the top belongs to the last row of the file, though its lines come last in the text.
        assert_eq!(band_at(&bands, 105.0), Some(2));
        assert_eq!(band_at(&bands, 115.0), Some(0));
        assert_eq!(band_at(&bands, 159.0), Some(1));
        assert_eq!(band_at(&bands, 160.0), None);
        assert_eq!(band_at(&bands, 99.0), None);
    }

    #[test]
    fn a_point_in_a_table_is_in_the_column_it_stands_over_or_the_nearest() {
        let (x, w) = ([54.0, 106.0], [40.0, 84.0]);
        assert_eq!(nearest_column(&x, &w, 60.0), 0);
        assert_eq!(nearest_column(&x, &w, 106.0), 1);
        assert_eq!(nearest_column(&x, &w, 190.0), 1);
        assert_eq!(nearest_column(&x, &w, 10.0), 0);
        // In the gap between two columns, the nearer.
        assert_eq!(nearest_column(&x, &w, 102.0), 1);
        assert_eq!(nearest_column(&x, &w, 98.0), 0);
    }

    #[test]
    fn a_click_in_a_cell_puts_the_caret_at_the_letter_nearest_it() {
        let fig = [Piece { top: 83.0, height: 24.0, ch: 57, x: 106.0 }, Piece { top: 83.0, height: 24.0, ch: 58, x: 112.0 }, Piece { top: 83.0, height: 24.0, ch: 59, x: 120.0 }];
        assert_eq!(cell_index(&fig, 60, 128.0, NSPoint::new(106.5, 95.0)), 57);
        assert_eq!(cell_index(&fig, 60, 128.0, NSPoint::new(111.0, 95.0)), 58);
        // Past the last letter, or to the left of the first: the ends of the cell.
        assert_eq!(cell_index(&fig, 60, 128.0, NSPoint::new(300.0, 95.0)), 60);
        assert_eq!(cell_index(&fig, 60, 128.0, NSPoint::new(0.0, 95.0)), 57);
        // A point under the row still belongs to the only line the cell has.
        assert_eq!(cell_index(&fig, 60, 128.0, NSPoint::new(106.5, 500.0)), 57);
        // A cell with nothing in it ends where it starts.
        assert_eq!(cell_index(&[], 40, 0.0, NSPoint::new(1.0, 1.0)), 40);
    }

    #[test]
    fn marks_that_do_not_show_leave_the_caret_at_the_letter_after_them() {
        // `**zoo**` with its marks hidden: the marks and the first letter stand at one place.
        let at = |ch| Piece { top: 10.0, height: 24.0, ch, x: 106.0 };
        let zoo = [at(10), at(11), at(12)];
        assert_eq!(cell_index(&zoo, 20, 130.0, NSPoint::new(106.0, 20.0)), 12);
    }

    #[test]
    fn a_click_in_a_cell_that_wraps_goes_to_the_line_under_it() {
        let at = |top, ch, x| Piece { top, height: 24.0, ch, x };
        let wrapped = [at(10.0, 1, 0.0), at(10.0, 2, 5.0), at(34.0, 3, 0.0), at(34.0, 4, 5.0)];
        assert_eq!(cell_index(&wrapped, 5, 10.0, NSPoint::new(6.0, 40.0)), 4);
        // At the end of the second line, after the last letter of the cell.
        assert_eq!(cell_index(&wrapped, 5, 10.0, NSPoint::new(90.0, 40.0)), 5);
        // At the end of the first line the caret stays on that line, before its last letter's successor.
        assert_eq!(cell_index(&wrapped, 5, 10.0, NSPoint::new(90.0, 15.0)), 2);
        // Above or below the cell, the nearest line.
        assert_eq!(cell_index(&wrapped, 5, 10.0, NSPoint::new(0.0, 0.0)), 1);
        assert_eq!(cell_index(&wrapped, 5, 10.0, NSPoint::new(0.0, 99.0)), 3);
    }

    #[test]
    fn a_table_is_still_the_same_after_its_heading_is_edited() {
        let old = [(2, "| n | w |")];
        // Typing in the heading changes the first row; the table is still that table.
        assert_eq!(continued(&old, &[(2, "| Xn | w |")]), [Some(0)]);
        // An unchanged heading still names it.
        assert_eq!(continued(&old, &[(2, "| n | w |")]), [Some(0)]);
    }

    #[test]
    fn a_new_table_is_not_taken_for_the_one_it_pushed_down() {
        let old = [(2, "| a | b |")];
        assert_eq!(continued(&old, &[(2, "| x | y |"), (6, "| a | b |")]), [None, Some(0)]);
    }

    #[test]
    fn a_table_keeps_its_view_sort_when_another_heading_of_the_same_words_is_edited() {
        let old = [(2, "| a |"), (8, "| a |")];
        // The first heading is edited; the second still has the old words.
        assert_eq!(continued(&old, &[(2, "| Xa |"), (8, "| a |")]), [Some(0), Some(1)]);
    }

    #[test]
    fn a_table_that_fits_keeps_its_widths() {
        assert_eq!(fit(&[100.0, 50.0], &[40.0, 30.0], 200.0), Some(vec![100.0, 50.0]));
    }

    #[test]
    fn a_table_wraps_its_words_when_no_column_gets_too_narrow() {
        let w = fit(&[300.0, 300.0], &[80.0, 80.0], 400.0).unwrap();
        assert!(w.iter().all(|w| *w >= READABLE));
        assert!(w.iter().sum::<f64>() <= 400.0);
    }

    #[test]
    fn a_table_scrolls_rather_than_break_a_word_or_squeeze_a_column() {
        // Its longest words do not fit.
        assert_eq!(fit(&[300.0, 300.0], &[250.0, 250.0], 400.0), None);
        // Eight columns would each be squeezed below the readable width.
        assert_eq!(fit(&[100.0; 8], &[40.0; 8], 400.0), None);
    }

    #[test]
    fn a_scrolling_table_gives_each_column_its_width_within_limits() {
        // Natural width; a long text wraps at the cap; a long word is kept
        // whole; columns whose words are narrower than readable stay so.
        let w = spread(&[120.0, 900.0, 700.0, 50.0, 20.0], &[60.0, 80.0, 700.0, 50.0, 20.0], 300.0);
        assert_eq!(w, vec![120.0, 300.0, 700.0, 50.0, 20.0]);
        let w = spread(&[90.0], &[30.0], 300.0);
        assert_eq!(w, vec![90.0]);
        assert_eq!(spread(&[200.0], &[40.0], 50.0), vec![READABLE]);
    }

    #[test]
    fn a_dragged_corner_snaps_to_whole_rows_and_columns_within_limits() {
        assert_eq!(snap(3, 0.0, 80.0, 1, 50), 3);
        assert_eq!(snap(3, 39.0, 80.0, 1, 50), 3);
        assert_eq!(snap(3, 41.0, 80.0, 1, 50), 4);
        assert_eq!(snap(3, 250.0, 80.0, 1, 50), 6);
        assert_eq!(snap(3, -130.0, 80.0, 1, 50), 1);
        assert_eq!(snap(3, -1e4, 80.0, 0, 50), 0);
        assert_eq!(snap(3, 1e6, 80.0, 1, 50), 50);
        assert_eq!(snap(2, 500.0, 0.0, 1, 50), 2);
    }

    #[test]
    fn a_table_scrolls_no_further_than_its_ends() {
        assert_eq!(clamp_shift(-10.0, 1000.0, 400.0), 0.0);
        assert_eq!(clamp_shift(900.0, 1000.0, 400.0), 600.0);
        assert_eq!(clamp_shift(50.0, 300.0, 400.0), 0.0);
        assert_eq!(clamp_shift(120.0, 1000.0, 400.0), 120.0);
    }

    #[test]
    fn a_heading_row_stays_at_the_top_of_the_view_until_the_table_leaves() {
        // Still in its own place.
        assert_eq!(stick_head(100.0, 24.0, 400.0, 80.0), None);
        // The page has moved past it: it sits at the top of the view.
        assert_eq!(stick_head(100.0, 24.0, 400.0, 140.0), Some(140.0));
        // The table is leaving: the heading rides up with the last of it.
        assert_eq!(stick_head(100.0, 24.0, 160.0, 140.0), Some(136.0));
        // Gone.
        assert_eq!(stick_head(100.0, 24.0, 140.0, 140.0), None);
        assert_eq!(stick_head(100.0, 24.0, 130.0, 140.0), None);
    }

    #[test]
    fn a_stuck_heading_never_ends_inside_the_words_of_a_row() {
        // A row 100..138 with 7 above and below its words.
        let row = (100.0, 138.0);
        // Above the row, or in the room over its words: nothing to clear.
        assert_eq!(clear_of_cut(90.0, row, 7.0), 90.0);
        assert_eq!(clear_of_cut(104.0, row, 7.0), 104.0);
        // Touching the words, or through them: the ground goes on to the
        // line under the row.
        assert_eq!(clear_of_cut(105.0, row, 7.0), 137.0);
        assert_eq!(clear_of_cut(120.0, row, 7.0), 137.0);
        assert_eq!(clear_of_cut(130.5, row, 7.0), 137.0);
        // In the room under the words, or past the row: as it was.
        assert_eq!(clear_of_cut(131.0, row, 7.0), 131.0);
        assert_eq!(clear_of_cut(150.0, row, 7.0), 150.0);
    }

    #[test]
    fn a_view_sort_places_each_body_row_by_the_heights_of_those_before_it() {
        // File order, no move.
        assert_eq!(body_lifts(&[20.0, 30.0, 10.0], &[0, 1, 2]), [0.0, 20.0, 50.0]);
        // Last row first: it takes the top, the others follow.
        assert_eq!(body_lifts(&[20.0, 30.0, 10.0], &[2, 0, 1]), [10.0, 30.0, 0.0]);
    }

    #[test]
    fn the_cell_with_the_cursor_is_scrolled_into_view() {
        // Already shown: no move.
        assert_eq!(reveal(100.0, 150.0, 250.0, 1000.0, 400.0), 100.0);
        // To the right: its right edge comes to the frame's.
        assert_eq!(reveal(0.0, 500.0, 600.0, 1000.0, 400.0), 200.0);
        // To the left: its left edge comes to the frame's.
        assert_eq!(reveal(300.0, 100.0, 200.0, 1000.0, 400.0), 100.0);
        // Wider than the frame: its start shows.
        assert_eq!(reveal(0.0, 300.0, 800.0, 1000.0, 400.0), 300.0);
        // Never past the end.
        assert_eq!(reveal(0.0, 900.0, 1000.0, 1000.0, 400.0), 600.0);
    }

    #[test]
    fn a_blank_line_after_a_heading_is_narrow_until_the_cursor_is_on_it() {
        assert_eq!(blank_height(true, false), 0.42);
        assert_eq!(blank_height(true, true), 0.95);
        assert_eq!(blank_height(false, false), 0.95);
        assert_eq!(blank_height(false, true), 0.95);
    }

    #[test]
    fn the_caret_after_return_at_the_end_stands_on_an_empty_line_of_its_own() {
        use objc2_foundation::NSRange;
        let caret = |at: usize| NSRange::new(at, 0);
        // Return after a heading at the end of the file.
        let p = catchword::markdown::parse("# Title\n");
        let i = bare_end(&p.lines, 8, caret(8)).expect("an empty last line");
        assert_eq!(p.lines[i].full, 0);
        // It is laid out as a blank line with the cursor on it: full size.
        assert_eq!(blank_height(p.lines[i].tight, true), 0.95);
        // After a paragraph too.
        let p = catchword::markdown::parse("words\n");
        assert!(bare_end(&p.lines, 6, caret(6)).is_some());
        // Not before the end, not with a selection, not when the last line has words.
        assert_eq!(bare_end(&p.lines, 6, caret(5)), None);
        assert_eq!(bare_end(&p.lines, 6, NSRange::new(5, 1)), None);
        let p = catchword::markdown::parse("# Title");
        assert_eq!(bare_end(&p.lines, 7, caret(7)), None);
        // An empty file is one empty line.
        let p = catchword::markdown::parse("");
        assert_eq!(bare_end(&p.lines, 0, caret(0)), Some(0));
    }

    #[test]
    fn the_cursor_is_in_the_cell_before_the_pipe_it_stands_on() {
        let p = catchword::markdown::parse("| a | **b** | c |\n| - | - | - |\n");
        let l = &p.lines[0];
        // Before the first pipe, in each cell, on each pipe, and after the last.
        let at: Vec<usize> = [0, 1, 4, 5, 8, 12, 13, 14, 16].iter().map(|r| cell_at(l, *r)).collect();
        assert_eq!(at, [0, 0, 0, 1, 1, 1, 2, 2, 2]);
    }

    #[test]
    fn reading_keys_move_through_the_page() {
        assert_eq!(reading_step(49, " ", false), Some((true, true)));
        assert_eq!(reading_step(49, " ", true), Some((false, true)));
        assert_eq!(reading_step(125, "", false), Some((true, false)));
        assert_eq!(reading_step(126, "", false), Some((false, false)));
        assert_eq!(reading_step(124, "", false), Some((true, false)));
        assert_eq!(reading_step(123, "", false), Some((false, false)));
        assert_eq!(reading_step(38, "j", false), Some((true, false)));
        assert_eq!(reading_step(40, "k", false), Some((false, false)));
        assert_eq!(reading_step(38, "J", false), Some((true, false)));
        assert_eq!(reading_step(0, "a", false), None);
        assert_eq!(reading_step(38, "j", true), None);
    }

    #[test]
    fn a_copy_button_sits_in_the_top_right_of_the_block() {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let band = NSRect::new(NSPoint::new(40.0, 80.0), NSSize::new(400.0, 120.0));
        let r = copy_button(band, 17.0, false);
        // Inside the band, at the top right, with a little room from the edges.
        assert!(r.origin.x + r.size.width <= band.origin.x + band.size.width - 4.0);
        assert!(r.origin.x >= band.origin.x + band.size.width / 2.0);
        assert!(r.origin.y >= band.origin.y);
        assert!(r.origin.y + r.size.height <= band.origin.y + 28.0);
        assert!(on_copy(r, NSPoint::new(r.origin.x + 2.0, r.origin.y + 2.0)));
        assert!(!on_copy(r, NSPoint::new(band.origin.x + 8.0, band.origin.y + 40.0)));
        // Right-to-left: the button sits at the top left.
        let rtl = copy_button(band, 17.0, true);
        assert!(rtl.origin.x <= band.origin.x + 12.0);
        assert!(rtl.origin.x + rtl.size.width < band.origin.x + band.size.width / 2.0);
    }

    #[test]
    fn scrolling_code_stops_before_the_copy_button() {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let size = 17.0;
        let band = NSRect::new(NSPoint::new(40.0, 80.0), NSSize::new(400.0, 120.0));
        let button = copy_button(band, size, false);
        // The letters of a scrolling line use the band, less the room kept for Copy.
        let view = code_view(band.size.width, 0.0, size);
        assert!(band.origin.x + view <= button.origin.x);
        assert!(copy_reserve(size) >= band.origin.x + band.size.width - button.origin.x);
        // A line that fills the old column still has somewhere to scroll.
        assert!(code_room(false, band.size.width - copy_reserve(size), 0.0, band.size.width) > view);
    }

    #[test]
    fn wrapping_code_stops_before_the_copy_button() {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let size = 17.0;
        let band = NSRect::new(NSPoint::new(40.0, 80.0), NSSize::new(400.0, 120.0));
        let button = copy_button(band, size, false);
        // Wrap uses the same reserved width as a scrolling line, so a full first row stops before Copy.
        let view = code_view(band.size.width, 0.0, size);
        assert!(band.origin.x + view <= button.origin.x);
        assert!(view < band.size.width);
    }

    #[test]
    fn wrapping_code_keeps_to_the_column_and_scrolling_code_is_as_wide_as_its_words() {
        // Wrap: the line has the column, less the indent.
        assert_eq!(code_room(true, 400.0, 20.0, 900.0), 380.0);
        // Scroll: the line is as wide as its words, never narrower than the column.
        assert_eq!(code_room(false, 400.0, 20.0, 900.0), 900.0);
        assert_eq!(code_room(false, 400.0, 20.0, 100.0), 380.0);
    }
}
