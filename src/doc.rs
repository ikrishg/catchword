//! A file on disk and what was last agreed with it.
//!
//! The rule everywhere: never replace bytes on disk that have not been seen
//! and compared first, and never drop either side of a conflict.

use crate::encoding::{Encoding, Form, detect, sniff};
use crate::text::Text;
use std::cell::RefCell;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a save from here is protected from a program with an older copy.
const RECENT: Duration = Duration::from_secs(120);

#[derive(Debug)]
pub struct Doc {
    path: PathBuf,
    /// The exact bytes on disk that the text in the window is based on.
    base: Arc<Vec<u8>>,
    /// A text that is known to be the same as `base`, which makes `dirty` quick.
    seen: RefCell<Option<Text>>,
    /// The encoding `base` is in, and whether it starts with a byte order mark.
    form: Form,
    crlf: bool,
    locked: Option<Locked>,
    /// Where versions that lost a conflict are kept.
    kept: PathBuf,
    /// What the file held before our recent saves, and when the last one was.
    before: Option<(Arc<Vec<u8>>, Instant)>,
    /// How the file looked on disk when it was last read and found to be
    /// `base`. While it still looks so, it is not read again.
    stamp: Option<Stamp>,
}

/// What the disk says about a file without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    modified: Option<SystemTime>,
    /// Changes with every write, also when the time of change is put back.
    changed: (i64, i64),
}

impl Stamp {
    fn of(m: &fs::Metadata) -> Stamp {
        Stamp { dev: m.dev(), ino: m.ino(), len: m.len(), modified: m.modified().ok(), changed: (m.ctime(), m.ctime_nsec()) }
    }
}

/// Some disks keep the time of change to two seconds. A change made within
/// that time of the last can leave the stamp as it was.
const COARSE: Duration = Duration::from_secs(3);

/// A stamp taken before and after reading can stand for the bytes read only if
/// nothing changed meanwhile, and if a later change is sure to show in it.
fn trusted(before: Stamp, after: Stamp, now: SystemTime) -> Option<Stamp> {
    let old = after.modified.and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > COARSE);
    (before == after && old).then_some(after)
}

/// Whether a file that was changed `age` ago may still be being written, and
/// `None` when only its bytes can say.
fn settling_by(len: u64, base: usize, age: Duration) -> Option<bool> {
    // Many programs empty a file first and fill it after.
    let wait = if len == 0 && base > 0 { 2000 } else { 150 };
    if age >= Duration::from_millis(wait) {
        Some(false)
    } else if len != base as u64 {
        Some(true)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locked {
    Permission,
    /// No encoding reads the file as text that would be written back the same.
    NotText,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    /// The file already holds this text. Nothing was written.
    Unchanged,
    Written,
    /// The disk changed first. Nothing was written.
    DiskChanged,
    Missing,
    Locked,
    /// The file's encoding can't hold this letter. Nothing was written.
    Unencodable(char),
}

/// A save that can run away from the window. The text is a cheap copy.
pub struct SaveWork {
    path: PathBuf,
    kept: PathBuf,
    base: Arc<Vec<u8>>,
    form: Form,
    text: Text,
}

impl SaveWork {
    pub fn text(&self) -> &Text {
        &self.text
    }

    /// Reads, compares, encodes and writes. The window can go on changing meanwhile.
    pub fn run(&self) -> io::Result<Result<Vec<u8>, Saved>> {
        match read(&self.path) {
            Ok(d) if d == *self.base => {}
            Ok(_) => return Ok(Err(Saved::DiskChanged)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Err(Saved::Missing)),
            Err(e) => return Err(e),
        }
        let new = match encode_as(self.form, &self.text) {
            Ok(b) => b,
            Err(c) if c == '\u{FFFD}' && self.form.is_utf8() => return Err(io::Error::new(io::ErrorKind::OutOfMemory, "not enough memory")),
            Err(c) => return Ok(Err(Saved::Unencodable(c))),
        };
        match write_to(&self.path, &self.kept, &new, &self.base)? {
            Wrote::Done => Ok(Ok(new)),
            Wrote::DiskChanged | Wrote::Displaced(_) | Wrote::NoCopy => Ok(Err(Saved::DiskChanged)),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    None,
    /// The window had no edits of its own: show this.
    Reload(String),
    /// The same, but it undoes something saved from here a moment ago. The
    /// window's version has been kept.
    Replaced(String),
    /// Both changed, in different places: show this, then save it.
    Merged(String),
    /// Both changed the same lines. A person has to choose.
    Conflict,
    Missing,
    /// The file is there but is no longer readable text.
    Unreadable,
}

enum Wrote {
    Done,
    DiskChanged,
    /// The disk changed twice while saving. A version from in between is here.
    Displaced(PathBuf),
    /// Its permissions and tags can't be copied, so it can't be swapped.
    NoCopy,
}

impl Doc {
    pub fn open(path: &Path, kept: &Path) -> io::Result<(Doc, Text)> {
        // Saving replaces the real file, not a link that points to it.
        let path = fs::canonicalize(path)?;
        let (bytes, stamp) = read_stamped(&path)?;
        let base = Arc::new(bytes);
        let (form, text, locked) = match sniff(&base) {
            Some(f) if f.is_utf8() => (f, Text::from_shared(base.clone(), f.head()..base.len()), None),
            Some(f) => (f, Text::from(f.decode(&base).unwrap_or_default()), None),
            None => (Form::UTF8, Text::from_bytes(String::from_utf8_lossy(&base).into_owned().into_bytes()), Some(Locked::NotText)),
        };
        let crlf = crlf_text(&text);
        let mut doc = Doc { path, form, seen: RefCell::new(None), crlf, base, locked, kept: kept.to_owned(), before: None, stamp };
        doc.check_lock();
        Ok((doc, text))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn newline(&self) -> &'static str {
        if self.crlf { "\r\n" } else { "\n" }
    }

    pub fn locked(&self) -> Option<Locked> {
        self.locked
    }

    pub fn encoding(&self) -> Encoding {
        self.form.enc
    }

    /// The last bytes agreed with the disk, read again in another encoding.
    /// `None`, and nothing changes, if that encoding would not write them
    /// back the same. The window's text is replaced, so it must have no edits.
    pub fn reopen_as(&mut self, enc: Encoding) -> Option<String> {
        let f = Form::of(enc, &self.base);
        let t = f.decode(&self.base)?;
        self.form = f;
        self.seen.take();
        self.crlf = crlf(&t);
        if self.locked == Some(Locked::NotText) {
            self.locked = None;
            self.check_lock();
        }
        Some(t)
    }

    /// Permissions can change while a file is open.
    pub fn check_lock(&mut self) -> Option<Locked> {
        if self.locked != Some(Locked::NotText) {
            self.locked = (self.path.exists() && !writable(&self.path)).then_some(Locked::Permission);
        }
        self.locked
    }

    /// The file was renamed or moved and is still the same file.
    pub fn moved(&mut self, to: &Path) {
        self.path = to.to_owned();
    }

    /// The bytes for the disk, or the first letter the encoding can't hold.
    /// UTF-8 is copied once from the text's pieces.
    fn encode(&self, text: &Text) -> Result<Vec<u8>, char> {
        encode_as(self.form, text)
    }

    /// For a copy that is only kept: in UTF-8 when the encoding can't hold
    /// the text, as a letter must never be lost.
    fn encode_kept(&self, text: &Text) -> Vec<u8> {
        self.encode(text).unwrap_or_else(|_| text.whole().into_bytes())
    }

    /// Other bytes from the disk, in this file's encoding.
    fn read_as(&self, b: &[u8]) -> Option<String> {
        Form::of(self.form.enc, b).decode(b)
    }

    /// True while the file looks on disk as it did when it was last found to
    /// be `base`.
    fn unmoved(&self) -> bool {
        self.stamp.is_some() && fs::metadata(&self.path).ok().map(|m| Stamp::of(&m)) == self.stamp
    }

    fn set_base(&mut self, b: Vec<u8>) -> Arc<Vec<u8>> {
        self.seen.take();
        self.stamp = None;
        std::mem::replace(&mut self.base, Arc::new(b))
    }

    /// `dirty`, for a text of any length after every key: what it shares with
    /// one that was the same as the file is not read again.
    pub fn changed(&self, text: &Text) -> bool {
        if self.locked == Some(Locked::NotText) {
            return false;
        }
        let head = self.form.head();
        if self.form.is_utf8() && self.base.len() != text.len() + head {
            return true;
        }
        if let Some(t) = &*self.seen.borrow() {
            return t != text;
        }
        let same = if self.form.is_utf8() { self.base.get(head..).is_some_and(|b| *text == *b) } else { self.encode(text).is_ok_and(|b| b == *self.base) };
        if same {
            *self.seen.borrow_mut() = Some(text.clone());
        }
        !same
    }

    pub fn dirty(&self, text: &str) -> bool {
        if self.locked == Some(Locked::NotText) {
            return false;
        }
        if !self.form.is_utf8() {
            return self.form.encode(text).ok().as_deref() != Some(self.base.as_slice());
        }
        self.base.get(self.form.head()..) != Some(text.as_bytes())
    }

    /// Looks at the disk and says what the window should do about it.
    pub fn check(&mut self, text: impl Into<Text>) -> io::Result<Change> {
        let text = text.into();
        if self.unmoved() {
            return Ok(Change::None);
        }
        let (disk, stamp) = match read_stamped(&self.path) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Change::Missing),
            Err(e) => return Err(e),
        };
        if disk == *self.base {
            self.stamp = stamp;
            return Ok(Change::None);
        }
        if self.locked == Some(Locked::NotText) {
            let Some((f, theirs)) = detect(&disk) else {
                return Ok(Change::Unreadable);
            };
            self.form = f;
            self.locked = None;
            self.agree(disk, stamp);
            self.check_lock();
            return Ok(Change::Reload(theirs));
        }
        let Some((form, theirs)) = self.read_disk(&disk) else {
            return Ok(Change::Unreadable);
        };
        if !self.changed(&text) {
            // A program that read the file before our last save and wrote it
            // after drops that save without knowing.
            let undone = self.before.take().is_some_and(|(b, at)| at.elapsed() < RECENT && self.read_as(&b).is_some_and(|b| crate::merge::merge(&b, &text.whole(), &theirs).as_ref() != Some(&theirs)));
            if undone {
                self.keep(&self.encode_kept(&text))?;
            }
            self.agree_as(form, disk, stamp);
            return Ok(if undone { Change::Replaced(theirs) } else { Change::Reload(theirs) });
        }
        if text == *theirs.as_bytes() {
            self.agree_as(form, disk, stamp);
            return Ok(Change::None);
        }
        let base = self.read_as(&self.base).unwrap_or_default();
        match crate::merge::merge(&base, &text.whole(), &theirs) {
            Some(m) => {
                self.agree_as(form, disk, stamp);
                Ok(Change::Merged(m))
            }
            None => Ok(Change::Conflict),
        }
    }

    /// True while another program may be half way through writing the file.
    pub fn settling(&self) -> bool {
        let Ok(m) = fs::metadata(&self.path) else { return false };
        let age = m.modified().ok().and_then(|t| t.elapsed().ok()).unwrap_or(Duration::MAX);
        settling_by(m.len(), self.base.len(), age).unwrap_or_else(|| read(&self.path).is_ok_and(|d| d != *self.base))
    }

    /// New bytes from the disk, and the encoding they are now in.
    fn agree_as(&mut self, form: Form, disk: Vec<u8>, stamp: Option<Stamp>) {
        self.form = form;
        self.set_base(disk);
        self.stamp = stamp;
    }

    /// Bytes another program wrote, and the encoding to read them in. UTF-16
    /// is taken whenever it is found, with or without a mark. UTF-8 is taken
    /// when it has a mark, when the bytes are not ASCII, or when this file's
    /// encoding is not ASCII-compatible: UTF-16 is not, and ASCII bytes must
    /// not keep it. UTF-8 and Windows-1252 treat ASCII the same, so ASCII
    /// bytes keep those. Otherwise the file's own encoding is kept when it
    /// reads them exactly. Between two legacy encodings the current one is
    /// kept while it reads the new bytes exactly. The old encoding is never
    /// put around bytes in a new one.
    fn read_disk(&self, disk: &[u8]) -> Option<(Form, String)> {
        let found = detect(disk);
        let ascii_compatible = !matches!(self.form.enc, Encoding::Utf16Le | Encoding::Utf16Be);
        let plain = |f: &Form| match f.enc {
            Encoding::Utf16Le | Encoding::Utf16Be => true,
            Encoding::Utf8 => f.bom || !disk.is_ascii() || !ascii_compatible,
            _ => false,
        };
        match found {
            Some((f, t)) if f.enc == self.form.enc || plain(&f) => Some((f, t)),
            found => self.read_as(disk).map(|t| (Form::of(self.form.enc, disk), t)).or(found),
        }
    }

    fn agree(&mut self, disk: Vec<u8>, stamp: Option<Stamp>) {
        self.form = Form::of(self.form.enc, &disk);
        self.set_base(disk);
        self.stamp = stamp;
    }

    pub fn save(&mut self, text: impl Into<Text>) -> io::Result<Saved> {
        let text = text.into();
        match self.prepare_save(text.clone())? {
            Err(s) => Ok(s),
            Ok(work) => {
                let r = work.run()?;
                Ok(self.finish_save(text, r))
            }
        }
    }

    /// What can be known without writing: locked, unchanged, or work for `SaveWork::run`.
    pub fn prepare_save(&mut self, text: impl Into<Text>) -> io::Result<Result<SaveWork, Saved>> {
        let text = text.into();
        if self.locked == Some(Locked::NotText) {
            return Ok(Err(Saved::Locked));
        }
        if !self.changed(&text) {
            return Ok(Err(Saved::Unchanged));
        }
        if self.check_lock().is_some() {
            return Ok(Err(Saved::Locked));
        }
        Ok(Ok(SaveWork { path: self.path.clone(), kept: self.kept.clone(), base: self.base.clone(), form: self.form, text }))
    }

    /// Takes in the result of `SaveWork::run`.
    pub fn finish_save(&mut self, text: Text, result: Result<Vec<u8>, Saved>) -> Saved {
        match result {
            Ok(new) => {
                let old = self.set_base(new);
                *self.seen.borrow_mut() = Some(text);
                let first = self.before.take().filter(|(_, at)| at.elapsed() < RECENT).map_or(old, |(b, _)| b);
                self.before = Some((first, Instant::now()));
                Saved::Written
            }
            Err(Saved::DiskChanged) => {
                // The stamp said the file was as it was, and it was not.
                self.stamp = None;
                Saved::DiskChanged
            }
            Err(s) => s,
        }
    }

    /// The window's text wins. What was on disk is kept. A deleted file is written again.
    pub fn keep_mine(&mut self, text: impl Into<Text>) -> io::Result<Saved> {
        let text = text.into();
        if self.locked == Some(Locked::NotText) {
            return Ok(Saved::Locked);
        }
        match read(&self.path) {
            Ok(disk) => {
                if disk != *self.base {
                    self.keep(&disk)?;
                }
                // The person chose the window's text, so its BOM stays as it was.
                self.set_base(disk);
                self.save(text)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let new = match self.encode(&text) {
                    Ok(b) => b,
                    Err(c) => return Ok(Saved::Unencodable(c)),
                };
                // create_new: if something appeared here meanwhile, leave it alone.
                let mut f = match OpenOptions::new().write(true).create_new(true).open(&self.path) {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(Saved::DiskChanged),
                    Err(e) => return Err(e),
                };
                f.write_all(&new)?;
                f.sync_all()?;
                self.set_base(new);
                Ok(Saved::Written)
            }
            Err(e) => Err(e),
        }
    }

    /// Writes the text to another file and goes on with that one. A file that
    /// is replaced is kept first: the person agreed to lose its place, but may
    /// have picked the wrong name.
    pub fn save_as(&mut self, text: impl Into<Text>, to: &Path) -> io::Result<()> {
        // Through a link, to the real file.
        let to = fs::canonicalize(to).unwrap_or_else(|_| to.to_owned());
        let new = self.encode(&text.into()).map_err(|c| self.cannot_hold(c))?;
        match read(&to) {
            Ok(old) => {
                if old != new {
                    self.keep(&old)?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        write_new(&to, &new, true)?;
        self.path = fs::canonicalize(&to)?;
        self.set_base(new);
        self.before = None;
        self.locked = None;
        self.check_lock();
        Ok(())
    }

    /// Puts a copy of the text next to the file under a free name.
    pub fn duplicate(&self, text: impl Into<Text>, dir: Option<&Path>) -> io::Result<PathBuf> {
        let dir = dir.or(self.path.parent()).ok_or(io::ErrorKind::InvalidInput)?;
        let new = self.encode(&text.into()).map_err(|c| self.cannot_hold(c))?;
        for p in free_names(dir, &self.path) {
            match write_new(&p, &new, false) {
                Ok(()) => return Ok(p),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("no free name"))
    }

    /// Renames or moves the file. Nothing at the new place is ever replaced.
    pub fn move_to(&mut self, to: &Path) -> io::Result<()> {
        move_file(&self.path, to)?;
        self.path = fs::canonicalize(to)?;
        Ok(())
    }

    /// The disk wins. The window's text is kept.
    pub fn use_disk(&mut self, text: impl Into<Text>) -> io::Result<Option<String>> {
        let (disk, stamp) = read_stamped(&self.path)?;
        let Some((form, theirs)) = self.read_disk(&disk) else {
            return Ok(None);
        };
        self.keep(&self.encode_kept(&text.into()))?;
        self.agree_as(form, disk, stamp);
        Ok(Some(theirs))
    }

    /// Puts a copy in the kept folder and returns where.
    pub fn keep(&self, bytes: &[u8]) -> io::Result<PathBuf> {
        keep_in(&self.kept, &self.path, bytes)
    }

    pub fn keep_text(&self, text: impl Into<Text>) -> io::Result<PathBuf> {
        self.keep(&self.encode_kept(&text.into()))
    }

    fn cannot_hold(&self, c: char) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, format!("{} can’t hold “{c}”", self.form.enc.name()))
    }
}

/// Renames or moves a file or a folder. Nothing at the new place is replaced.
pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } != 0 {
        let e = io::Error::last_os_error();
        // The same name in other letters: the disk sees one file.
        let same = fs::metadata(from).ok().zip(fs::metadata(to).ok()).is_some_and(|(x, y)| x.ino() == y.ino() && x.dev() == y.dev());
        if e.raw_os_error() == Some(libc::EEXIST) && same {
            fs::rename(from, to)?;
        } else if e.raw_os_error() == Some(libc::EXDEV) {
            // Another disk: copy, check the copy, and only then remove.
            let bytes = read(from)?;
            write_new(to, &bytes, false)?;
            if read(to)? != bytes || read(from)? != bytes {
                return Err(io::Error::other("the file changed while it was being moved, so both are kept"));
            }
            fs::remove_file(from)?;
        } else {
            return Err(e);
        }
    }
    Ok(())
}

/// Puts a copy of a file beside it under a free name.
pub fn copy_beside(path: &Path) -> io::Result<PathBuf> {
    let bytes = read(path)?;
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    for p in free_names(dir, path) {
        match write_new(&p, &bytes, false) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name"))
}

/// Writes a whole file under a new name, or over an old one if `replace`.
pub fn write_new(to: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let tmp = Temp(dir.join(format!(".catchword-new-{}-{}-{}", std::process::id(), stamp(), N.fetch_add(1, Ordering::Relaxed))));
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp.0)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    if replace {
        fs::rename(&tmp.0, to)?;
    } else {
        let (a, b) = (c(&tmp.0)?, c(to)?);
        // SAFETY: both strings are NUL-terminated and outlive the call.
        if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } != 0 {
            let e = io::Error::last_os_error();
            if !matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) {
                return Err(e);
            }
            // A disk without that call: claim the name first, then fill it.
            OpenOptions::new().write(true).create_new(true).open(to)?;
            fs::rename(&tmp.0, to)?;
        }
    }
    sync_dir(dir);
    Ok(())
}

/// Writes a file that may be there already; what it held goes to `kept` first.
pub fn write_over(to: &Path, bytes: &[u8], kept: &Path) -> io::Result<()> {
    match Doc::open(to, kept) {
        Ok((old, _)) => old.keep(&old.base).and_then(|_| write_new(&old.path, bytes, true)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => write_new(to, bytes, false),
        Err(e) => Err(e),
    }
}

/// `note copy.md`, `note copy 2.md` and so on.
fn free_names(dir: &Path, like: &Path) -> impl Iterator<Item = PathBuf> {
    let stem = like.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = like.extension().map_or("md".into(), |e| e.to_string_lossy().into_owned());
    let dir = dir.to_owned();
    (1..1000).map(move |n| dir.join(if n == 1 { format!("{stem} copy.{ext}") } else { format!("{stem} copy {n}.{ext}") }))
}

fn stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Whether most of the text's lines end in CR LF.
fn crlf(text: &str) -> bool {
    crlf_bytes(text.as_bytes())
}

fn crlf_text(text: &Text) -> bool {
    let (mut lines, mut crlf, mut prev) = (0usize, 0usize, 0u8);
    for p in text.pieces() {
        for &b in p {
            if b == b'\n' {
                lines += 1;
                if prev == b'\r' {
                    crlf += 1;
                }
            }
            prev = b;
        }
    }
    lines > 0 && crlf * 2 > lines
}

fn crlf_bytes(text: &[u8]) -> bool {
    let lines = text.iter().filter(|&&b| b == b'\n').count();
    let n = text.windows(2).filter(|w| *w == b"\r\n").count();
    lines > 0 && n * 2 > lines
}

fn encode_as(form: Form, text: &Text) -> Result<Vec<u8>, char> {
    if !form.is_utf8() {
        return form.encode(&text.whole());
    }
    let mut v = Vec::new();
    if v.try_reserve(text.len() + 3).is_err() {
        return Err('\u{FFFD}');
    }
    v.extend_from_slice(&form.encode("")?);
    for p in text.pieces() {
        v.extend_from_slice(p);
    }
    Ok(v)
}

fn keep_in(kept: &Path, path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(kept)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map_or("md".into(), |e| e.to_string_lossy());
    for n in 0..1000 {
        let p = kept.join(format!("{stem} {}-{n}.{ext}", stamp()));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p) {
            Ok(mut f) => {
                f.write_all(bytes)?;
                f.sync_all()?;
                return Ok(p);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name in the kept folder"))
}

fn write_to(path: &Path, kept: &Path, new: &[u8], base: &[u8]) -> io::Result<Wrote> {
    let meta = fs::metadata(path)?;
    // A new file in its place would cut hard links and change the owner.
    // SAFETY: geteuid takes nothing and cannot fail.
    let own = meta.uid() == unsafe { libc::geteuid() };
    if meta.nlink() == 1 && own {
        match swap_in(path, new, base) {
            Ok(Wrote::Displaced(old)) => {
                keep_in(kept, path, &read(&old)?)?;
                let _ = fs::remove_file(old);
                return Ok(Wrote::DiskChanged);
            }
            Ok(Wrote::NoCopy) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => {}
            r => return r,
        }
    }
    let copies = [keep_in(kept, path, base)?, keep_in(kept, path, new)?];
    let r = in_place(path, new, base);
    if r.is_ok() {
        for c in copies {
            let _ = fs::remove_file(c);
        }
    }
    r
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    read_stamped(path).map(|(v, _)| v)
}

/// The bytes, and a stamp that stands for them if one can.
fn read_stamped(path: &Path) -> io::Result<(Vec<u8>, Option<Stamp>)> {
    // Asked first: opening a pipe would wait for its other end.
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    let f = File::open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    let len = meta.len();
    let mut v = Vec::new();
    if v.try_reserve(len as usize).is_err() {
        return Err(io::Error::new(io::ErrorKind::OutOfMemory, "not enough memory"));
    }
    (&f).read_to_end(&mut v)?;
    // The path, not the open file: the stamp is compared with the path later.
    let now = fs::metadata(path).ok().filter(|m| m.ino() == meta.ino() && m.dev() == meta.dev());
    let stamp = now.and_then(|m| trusted(Stamp::of(&meta), Stamp::of(&m), SystemTime::now())).filter(|s| s.len == v.len() as u64);
    Ok((v, stamp))
}

fn c(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn writable(path: &Path) -> bool {
    // SAFETY: the string is NUL-terminated and outlives the call.
    c(path).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0)
}

/// Removes the temporary file unless it is told to leave it.
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Writes a complete new file next to the old one, then swaps the two in one
/// step. The old file is then compared with what we expected to replace: if
/// another program got in between, the swap is undone.
fn swap_in(path: &Path, new: &[u8], base: &[u8]) -> io::Result<Wrote> {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = format!(".catchword-{}-{}-{}", std::process::id(), stamp(), N.fetch_add(1, Ordering::Relaxed));
    let tmp = Temp(dir.join(name));
    let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp.0)?;
    let (from, to) = (c(path)?, c(&tmp.0)?);
    let old = File::open(path)?;
    // Permissions, tags and other extended attributes. Before the text, so the date is new.
    // SAFETY: both descriptors are open for the whole call; no state is passed.
    if unsafe { libc::fcopyfile(old.as_raw_fd(), f.as_raw_fd(), std::ptr::null_mut(), libc::COPYFILE_METADATA) } != 0 {
        return Ok(Wrote::NoCopy);
    }
    f.write_all(new)?;
    f.sync_all()?;
    drop(f);

    let swap = || -> io::Result<()> {
        // SAFETY: both strings are NUL-terminated and outlive the call.
        match unsafe { libc::renamex_np(to.as_ptr(), from.as_ptr(), libc::RENAME_SWAP) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    };
    match swap() {
        Ok(()) => {
            let old = read(&tmp.0);
            if old.as_ref().is_ok_and(|o| o == base) {
                sync_dir(dir);
                return Ok(Wrote::Done);
            }
            // Someone else's version came out. Put it back, unless the path has
            // changed yet again: then what is there is newer.
            let mut put = new.to_vec();
            let mut out = old;
            for _ in 0..100 {
                let Ok(o) = &out else { break };
                if !read(path).is_ok_and(|now| now == put) {
                    break;
                }
                let back = o.clone();
                if swap().is_err() {
                    break;
                }
                out = read(&tmp.0);
                if out.as_ref().is_ok_and(|o| *o == put) {
                    if put == new {
                        return Ok(Wrote::DiskChanged);
                    }
                    break;
                }
                // Something newer slipped in just before the swap and came out
                // with it. Swap again, so the newest ends up at the path.
                put = back;
            }
            let left = tmp.0.clone();
            std::mem::forget(tmp);
            Ok(Wrote::Displaced(left))
        }
        // Not every disk format can swap (exFAT, some network disks).
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) => {
            if read(path)? != base {
                return Ok(Wrote::DiskChanged);
            }
            fs::rename(&tmp.0, path)?;
            sync_dir(dir);
            Ok(Wrote::Done)
        }
        Err(e) => Err(e),
    }
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

fn in_place(path: &Path, new: &[u8], base: &[u8]) -> io::Result<Wrote> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    // SAFETY: the descriptor belongs to `f`, which is open. The lock is only advice.
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    let mut now = Vec::new();
    f.read_to_end(&mut now)?;
    if now != base {
        return Ok(Wrote::DiskChanged);
    }
    f.rewind()?;
    f.write_all(new)?;
    f.set_len(new.len() as u64)?;
    f.sync_all()?;
    Ok(Wrote::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Dir {
            static N: AtomicU32 = AtomicU32::new(0);
            let d = std::env::temp_dir().join(format!("cw-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn put(&self, b: impl AsRef<[u8]>) -> PathBuf {
            let p = self.0.join("a.md");
            fs::write(&p, b).unwrap();
            p
        }
        fn open(&self, p: &Path) -> (Doc, String) {
            let (doc, text) = Doc::open(p, &self.0.join("kept")).unwrap();
            (doc, text.whole())
        }
        fn kept(&self) -> Vec<Vec<u8>> {
            fs::read_dir(self.0.join("kept")).map_or(vec![], |d| d.map(|e| fs::read(e.unwrap().path()).unwrap()).collect())
        }
        fn files(&self) -> usize {
            fs::read_dir(&self.0).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_over_32_mb_opens_and_saves_an_edit() {
        let d = Dir::new();
        let n = (32 << 20) + 64;
        let mut src = vec![b'a'; n];
        src[n - 1] = b'\n';
        let p = d.put(&src);
        let (mut doc, t) = d.open(&p);
        assert_eq!(t.len(), n);
        assert!(!doc.dirty(&t));
        let mut edited = t.clone();
        edited.replace_range(0..0, "X");
        assert_eq!(doc.save(&edited).unwrap(), Saved::Written);
        let now = fs::read(&p).unwrap();
        assert_eq!(&now[..1], b"X");
        assert_eq!(&now[1..], &src);
    }

    #[test]
    fn saves_only_what_changed() {
        for src in ["", "a", "a\r\nb\nc", "\u{feff}# x\r\n", "नमस्ते 👩🏽‍💻\n\n", "\0\u{2028}z"] {
            let d = Dir::new();
            let p = d.put(src);
            let (mut doc, t) = d.open(&p);
            let before = fs::metadata(&p).unwrap();
            assert_eq!(doc.save(&t).unwrap(), Saved::Unchanged);
            let after = fs::metadata(&p).unwrap();
            assert_eq!((before.ino(), before.mtime_nsec()), (after.ino(), after.mtime_nsec()));
            assert_eq!(doc.save(&(t.clone() + "!")).unwrap(), Saved::Written);
            assert_eq!(fs::read(&p).unwrap(), (src.to_owned() + "!").into_bytes());
            assert_eq!(doc.save(&t).unwrap(), Saved::Written);
            assert_eq!(fs::read(&p).unwrap(), src.as_bytes());
            assert_eq!(d.files(), 1, "temporary file left behind");
        }
    }

    #[test]
    fn keeps_mode_and_attributes() {
        let d = Dir::new();
        let p = d.put("a");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        std::process::Command::new("xattr").args(["-w", "me.test", "tag"]).arg(&p).status().unwrap();
        let (mut doc, _) = d.open(&p);
        doc.save("b").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().mode() & 0o777, 0o640);
        let o = std::process::Command::new("xattr").args(["-p", "me.test"]).arg(&p).output().unwrap();
        assert_eq!(o.stdout, b"tag\n");
    }

    #[test]
    fn never_overwrites_an_unseen_change() {
        let d = Dir::new();
        let p = d.put("one\n");
        let (mut doc, _) = d.open(&p);
        fs::write(&p, "theirs\n").unwrap();
        assert_eq!(doc.save("mine\n").unwrap(), Saved::DiskChanged);
        assert_eq!(fs::read(&p).unwrap(), b"theirs\n");
        assert_eq!(doc.check("mine\n").unwrap(), Change::Conflict);
        // Also when it lands after the first check, inside the write.
        assert!(matches!(swap_in(&p, b"mine", b"one\n").unwrap(), Wrote::DiskChanged));
        assert_eq!(fs::read(&p).unwrap(), b"theirs\n");
        assert!(matches!(in_place(&p, b"mine", b"one\n").unwrap(), Wrote::DiskChanged));
        assert_eq!(fs::read(&p).unwrap(), b"theirs\n");
        assert_eq!(d.files(), 1);
    }

    #[test]
    fn reloads_and_merges() {
        let d = Dir::new();
        let p = d.put("- [ ] a\n- [ ] b\n- [ ] c\n- [ ] d\n");
        let (mut doc, t) = d.open(&p);
        fs::write(&p, "new\n- [ ] a\n- [ ] b\n- [ ] c\n- [ ] d\n").unwrap();
        let Change::Reload(t2) = doc.check(&t).unwrap() else { panic!() };
        assert_eq!(doc.check(&t2).unwrap(), Change::None);
        let mine = t2.replace("[ ] d", "[x] d");
        fs::write(&p, t2.replace("[ ] a", "[x] a")).unwrap();
        let Change::Merged(m) = doc.check(&mine).unwrap() else { panic!() };
        assert_eq!(m, "new\n- [x] a\n- [ ] b\n- [ ] c\n- [x] d\n");
        assert_eq!(doc.save(&m).unwrap(), Saved::Written);
        assert_eq!(fs::read_to_string(&p).unwrap(), m);
    }

    #[test]
    fn both_sides_of_a_conflict_survive() {
        for mine_wins in [true, false] {
            let d = Dir::new();
            let p = d.put("x\n");
            let (mut doc, _) = d.open(&p);
            fs::write(&p, "theirs\n").unwrap();
            assert_eq!(doc.check("mine\n").unwrap(), Change::Conflict);
            if mine_wins {
                assert_eq!(doc.keep_mine("mine\n").unwrap(), Saved::Written);
                assert_eq!(fs::read(&p).unwrap(), b"mine\n");
                assert_eq!(d.kept(), [b"theirs\n"]);
            } else {
                assert_eq!(doc.use_disk("mine\n").unwrap().as_deref(), Some("theirs\n"));
                assert_eq!(fs::read(&p).unwrap(), b"theirs\n");
                assert_eq!(d.kept(), [b"mine\n"]);
            }
        }
    }

    /// Another program replaces the file as fast as it can while this one saves.
    /// Every version it wrote must be seen here, be replaced by its own next
    /// version, or be kept.
    #[test]
    fn races_lose_nothing() {
        let d = Dir::new();
        let p = d.put("top\n\nmine 0\n\nmiddle\n\ntheirs 0\n\nend\n");
        let (mut doc, mut text) = d.open(&p);
        let there = p.clone();
        let other = std::thread::spawn(move || {
            let tmp = there.with_extension("tmp");
            for n in 1..=400 {
                // For a moment, a save that is about to be undone can be seen here.
                let mut now = fs::read_to_string(&there).unwrap();
                for _ in 0..200 {
                    if number(&now, "theirs ") == n - 1 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    now = fs::read_to_string(&there).unwrap();
                }
                assert_eq!(number(&now, "theirs "), n - 1, "their change was lost");
                fs::write(&tmp, now.replace(&format!("theirs {}\n", n - 1), &format!("theirs {n}\n"))).unwrap();
                fs::rename(&tmp, &there).unwrap();
                std::thread::sleep(std::time::Duration::from_micros(n * 37 % 900));
            }
        });
        let (mut n, mut stopped) = (0, 0);
        while !other.is_finished() {
            n += 1;
            text = text.replace(&format!("mine {}\n", n - 1), &format!("mine {n}\n"));
            loop {
                match doc.save(&text).unwrap() {
                    Saved::Written | Saved::Unchanged => break,
                    _ => {
                        stopped += 1;
                        match doc.check(&text).unwrap() {
                            Change::Merged(t) | Change::Reload(t) | Change::Replaced(t) => text = t,
                            Change::None => {}
                            // Their program put an older line of ours back.
                            Change::Conflict => text = doc.use_disk(&text).unwrap().unwrap(),
                            c => panic!("{c:?}"),
                        }
                    }
                }
            }
            n = number(&text, "mine ");
        }
        other.join().unwrap();
        println!("{n} saves, {stopped} stopped, {} kept", d.kept().len());
        assert!(stopped > 0);
        assert_eq!(d.files(), 1, "nothing left behind");
    }

    fn number(s: &str, what: &str) -> u64 {
        s.lines().find_map(|l| l.strip_prefix(what)).unwrap().parse().unwrap()
    }

    #[test]
    fn a_save_undone_by_an_older_copy_is_kept() {
        let d = Dir::new();
        let p = d.put("- [ ] one\n- [ ] two\n");
        let (mut doc, _) = d.open(&p);
        let mine = "- [x] one\n- [ ] two\n";
        assert_eq!(doc.save(mine).unwrap(), Saved::Written);
        // Based on the new version: an ordinary change.
        d.put("- [x] one\n- [ ] two\n- [ ] three\n");
        assert!(matches!(doc.check(mine).unwrap(), Change::Reload(_)));
        assert!(d.kept().is_empty());
        let mine = "- [x] one\n- [x] two\n- [ ] three\n";
        assert_eq!(doc.save(mine).unwrap(), Saved::Written);
        // Based on the version before that save.
        let old = "- [x] one\n- [ ] two\n- [ ] three\n- [ ] four\n";
        d.put(old);
        assert_eq!(doc.check(mine).unwrap(), Change::Replaced(old.into()));
        assert_eq!(d.kept(), [mine.as_bytes()]);
    }

    #[test]
    fn waits_for_a_half_written_file() {
        let d = Dir::new();
        let p = d.put("one\n");
        let (doc, _) = d.open(&p);
        assert!(!doc.settling(), "our own version needs no wait");
        d.put("");
        assert!(doc.settling());
        std::thread::sleep(Duration::from_millis(200));
        assert!(doc.settling(), "empty waits longer");
        d.put("one\ntwo\n");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!doc.settling());
    }

    #[test]
    fn save_as_moves_on_and_keeps_what_it_replaced() {
        let d = Dir::new();
        let p = d.put("one\r\n");
        let (mut doc, t) = d.open(&p);
        let to = d.0.join("b.md");
        fs::write(&to, "theirs").unwrap();
        doc.save_as(&(t + "two"), &to).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"one\r\n", "the first file is left alone");
        assert_eq!(fs::read(&to).unwrap(), b"one\r\ntwo");
        assert_eq!(d.kept(), [b"theirs".to_vec()]);
        assert!(!doc.dirty("one\r\ntwo"));
        assert_eq!(doc.save("one\r\ntwo!").unwrap(), Saved::Written);
        assert_eq!(fs::read(&to).unwrap(), b"one\r\ntwo!");
        assert_eq!(d.files(), 2);
    }

    #[test]
    fn duplicate_and_move_never_replace() {
        let d = Dir::new();
        let p = d.put("text");
        let (mut doc, _) = d.open(&p);
        let a = doc.duplicate("text now", None).unwrap();
        let b = doc.duplicate("text now", None).unwrap();
        assert!(a.ends_with("a copy.md") && b.ends_with("a copy 2.md"));
        assert_eq!(fs::read(&a).unwrap(), b"text now");
        assert_eq!(doc.move_to(&a).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&a).unwrap(), b"text now");
        let to = d.0.join("new name.md");
        doc.move_to(&to).unwrap();
        assert!(!p.exists());
        // Only the case of the letters.
        doc.move_to(&d.0.join("New Name.md")).unwrap();
        assert_eq!(doc.save("changed").unwrap(), Saved::Written);
        assert_eq!(fs::read(&to).unwrap(), b"changed");
        assert_eq!(d.files(), 3);
    }

    #[test]
    fn deleted_file_is_not_recreated_unasked() {
        let d = Dir::new();
        let p = d.put("x\n");
        let (mut doc, t) = d.open(&p);
        fs::remove_file(&p).unwrap();
        assert_eq!(doc.check(&t).unwrap(), Change::Missing);
        assert_eq!(doc.save("y\n").unwrap(), Saved::Missing);
        assert!(!p.exists());
        assert_eq!(doc.keep_mine("y\n").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"y\n");
    }

    #[test]
    fn read_only_stays_untouched() {
        let d = Dir::new();
        let p = d.put("x\n");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o444)).unwrap();
        let (mut doc, _) = d.open(&p);
        assert_eq!(doc.locked(), Some(Locked::Permission));
        assert_eq!(doc.save("y\n").unwrap(), Saved::Locked);
        assert_eq!(fs::read(&p).unwrap(), b"x\n");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(doc.save("y\n").unwrap(), Saved::Written);
    }

    #[test]
    fn folder_without_write_access_is_written_in_place() {
        let d = Dir::new();
        let sub = d.0.join("s");
        fs::create_dir(&sub).unwrap();
        let p = sub.join("a.md");
        fs::write(&p, "long text\n").unwrap();
        let (mut doc, _) = d.open(&p);
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o555)).unwrap();
        let r = doc.save("y\n");
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(r.unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"y\n");
        assert!(d.kept().is_empty());
    }

    #[test]
    fn links_survive() {
        let d = Dir::new();
        let p = d.put("x\n");
        let (soft, hard) = (d.0.join("soft.md"), d.0.join("hard.md"));
        std::os::unix::fs::symlink(&p, &soft).unwrap();
        fs::hard_link(&p, &hard).unwrap();
        let (mut doc, _) = d.open(&soft);
        assert_eq!(doc.save("y\n").unwrap(), Saved::Written);
        assert!(fs::symlink_metadata(&soft).unwrap().is_symlink());
        assert_eq!(fs::read(&hard).unwrap(), b"y\n");
        assert_eq!(fs::metadata(&p).unwrap().nlink(), 2);
    }

    #[test]
    fn not_text_is_shown_but_never_saved() {
        let d = Dir::new();
        let p = d.put(b"\x89PNG\0\xff\n");
        let (mut doc, t) = d.open(&p);
        assert_eq!(doc.locked(), Some(Locked::NotText));
        assert!(!doc.dirty(&t));
        assert_eq!(doc.save(&t).unwrap(), Saved::Locked);
        assert_eq!(doc.save("x").unwrap(), Saved::Locked);
        assert_eq!(doc.check(&t).unwrap(), Change::None);
        assert_eq!(fs::read(&p).unwrap(), b"\x89PNG\0\xff\n");
        // Text written over it by another program is taken in.
        fs::write(&p, b"caf\xe9\n").unwrap();
        assert_eq!(doc.check(&t).unwrap(), Change::Reload("café\n".into()));
        assert_eq!(doc.locked(), None);
        assert_eq!(doc.encoding(), Encoding::Windows1252);
    }

    #[test]
    fn other_encodings_are_edited_and_saved_in_their_own_bytes() {
        let d = Dir::new();
        let p = d.put(b"caf\xe9\r\n");
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.locked(), doc.encoding(), t.as_str(), doc.newline()), (None, Encoding::Windows1252, "café\r\n", "\r\n"));
        assert!(!doc.dirty(&t));
        assert!(!doc.changed(&Text::from(t.as_str())));
        assert_eq!(doc.save(&t).unwrap(), Saved::Unchanged);
        assert_eq!(doc.save("café crème\r\n").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"caf\xe9 cr\xe8me\r\n");
        assert!(!doc.dirty("café crème\r\n"));
        // A letter the file can't hold is told, and nothing is written.
        assert_eq!(doc.save("café 日本\r\n").unwrap(), Saved::Unencodable('日'));
        assert_eq!(fs::read(&p).unwrap(), b"caf\xe9 cr\xe8me\r\n");
        assert!(doc.dirty("café 日本\r\n"));
        assert!(doc.duplicate("café 日本\r\n", None).is_err());
        // A kept copy is never lost: it goes to UTF-8.
        let k = doc.keep_text("café 日本\r\n").unwrap();
        assert_eq!(fs::read(k).unwrap(), "café 日本\r\n".as_bytes());
        // Another program's change is read in the same encoding. It drops
        // the save a moment ago, which is kept.
        fs::write(&p, b"th\xe9\r\n").unwrap();
        assert_eq!(doc.check("café crème\r\n").unwrap(), Change::Replaced("thé\r\n".into()));
        assert_eq!(doc.save("thé!\r\n").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"th\xe9!\r\n");
    }

    #[test]
    fn a_file_rewritten_in_utf8_by_another_program_is_read_as_utf8() {
        let d = Dir::new();
        let p = d.put(b"caf\xe9\n");
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::Windows1252, "café\n"));
        fs::write(&p, "café\n").unwrap();
        assert_eq!(doc.check(t.as_str()).unwrap(), Change::Reload("café\n".into()));
        assert_eq!(doc.encoding(), Encoding::Utf8);
        assert!(!doc.dirty("café\n"));
        assert_eq!(doc.save("café crème 日本\n").unwrap(), Saved::Written);
        assert_eq!(std::str::from_utf8(&fs::read(&p).unwrap()).unwrap(), "café crème 日本\n");
        // And back: bytes that are not UTF-8 are found again too.
        fs::write(&p, b"th\xe9\n").unwrap();
        assert!(matches!(doc.check("café crème 日本\n").unwrap(), Change::Reload(t) | Change::Replaced(t) if t == "thé\n"));
        assert_eq!(doc.encoding(), Encoding::Windows1252);
        // Between two legacy encodings a guess is not changed while the
        // file's own reads the bytes exactly, as it may have been chosen by
        // hand; the whole file is then in that one encoding.
        let sj = Form { enc: Encoding::ShiftJis, bom: false }.encode("日本語のテキストです。\n").unwrap();
        fs::write(&p, &sj).unwrap();
        let t = match doc.check("thé\n").unwrap() {
            Change::Reload(t) | Change::Replaced(t) => t,
            c => panic!("{c:?}"),
        };
        assert_eq!(doc.encoding(), Encoding::Windows1252);
        assert_eq!(Form { enc: Encoding::Windows1252, bom: false }.encode(&t).unwrap(), sj);
        assert_eq!(doc.reopen_as(Encoding::ShiftJis).as_deref(), Some("日本語のテキストです。\n"));
    }

    #[test]
    fn a_utf8_file_rewritten_as_utf16le_without_a_mark_is_read_as_utf16le() {
        let d = Dir::new();
        let p = d.put("hello world\n");
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::Utf8, "hello world\n"));
        let wide = Form { enc: Encoding::Utf16Le, bom: false }.encode("hello world\n").unwrap();
        assert!(wide.is_ascii(), "English UTF-16LE is still ASCII bytes");
        fs::write(&p, &wide).unwrap();
        assert_eq!(doc.check(t.as_str()).unwrap(), Change::Reload("hello world\n".into()));
        assert_eq!(doc.encoding(), Encoding::Utf16Le);
        assert!(!doc.dirty("hello world\n"));
        assert_eq!(doc.save("hello world\nX").unwrap(), Saved::Written);
        let saved = fs::read(&p).unwrap();
        assert_eq!(saved, Form { enc: Encoding::Utf16Le, bom: false }.encode("hello world\nX").unwrap());
        assert_eq!(Form { enc: Encoding::Utf16Le, bom: false }.decode(&saved).as_deref(), Some("hello world\nX"));
    }

    #[test]
    fn a_utf16le_file_rewritten_as_even_length_ascii_is_read_as_ascii() {
        let d = Dir::new();
        let wide = Form { enc: Encoding::Utf16Le, bom: false }.encode("hello world\n").unwrap();
        let p = d.put(&wide);
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::Utf16Le, "hello world\n"));
        let ascii = b"hello world\n";
        assert_eq!(ascii.len() % 2, 0);
        fs::write(&p, ascii).unwrap();
        assert_eq!(doc.check(t.as_str()).unwrap(), Change::Reload("hello world\n".into()));
        assert!(matches!(doc.encoding(), Encoding::Utf8 | Encoding::Windows1252));
        assert!(!doc.dirty("hello world\n"));
        assert_eq!(doc.save("hello world\nX").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"hello world\nX");
    }

    #[test]
    fn a_utf16le_file_rewritten_as_utf16be_without_a_mark_is_read_as_be() {
        let d = Dir::new();
        let le = Form { enc: Encoding::Utf16Le, bom: false };
        let be = Form { enc: Encoding::Utf16Be, bom: false };
        let p = d.put(&le.encode("hello world\n").unwrap());
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::Utf16Le, "hello world\n"));
        fs::write(&p, be.encode("hello world\n").unwrap()).unwrap();
        assert_eq!(doc.check(t.as_str()).unwrap(), Change::Reload("hello world\n".into()));
        assert_eq!(doc.encoding(), Encoding::Utf16Be);
        assert_eq!(doc.save("hello world\nX").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), be.encode("hello world\nX").unwrap());
    }

    #[test]
    fn utf16_keeps_its_mark_and_byte_order() {
        let d = Dir::new();
        let f = Form { enc: Encoding::Utf16Be, bom: true };
        let p = d.put(&f.encode("# 日本\n").unwrap());
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::Utf16Be, "# 日本\n"));
        assert_eq!(doc.save(Text::from("# 日本 👩🏽‍💻\n")).unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), f.encode("# 日本 👩🏽‍💻\n").unwrap());
    }

    #[test]
    fn reopening_in_another_encoding() {
        let d = Dir::new();
        let sjis = Form { enc: Encoding::ShiftJis, bom: false }.encode("日本語のテキストです。\n").unwrap();
        let p = d.put(&sjis);
        let (mut doc, t) = d.open(&p);
        assert_eq!((doc.encoding(), t.as_str()), (Encoding::ShiftJis, "日本語のテキストです。\n"));
        // UTF-8 can't read these bytes, so nothing changes.
        assert_eq!(doc.reopen_as(Encoding::Utf8), None);
        assert_eq!(doc.encoding(), Encoding::ShiftJis);
        let wrong = doc.reopen_as(Encoding::Windows1252).unwrap();
        assert_ne!(wrong, t);
        assert_eq!(doc.encoding(), Encoding::Windows1252);
        assert!(!doc.dirty(&wrong));
        assert_eq!(doc.save(wrong.as_str()).unwrap(), Saved::Unchanged);
        assert_eq!(doc.reopen_as(Encoding::ShiftJis).as_deref(), Some(t.as_str()));
        assert_eq!(fs::read(&p).unwrap(), sjis);
    }

    fn stamp(len: u64, secs_ago: u64, now: SystemTime) -> Stamp {
        Stamp { dev: 1, ino: 2, len, modified: Some(now - Duration::from_secs(secs_ago)), changed: (0, 0) }
    }

    #[test]
    fn a_stamp_stands_for_the_bytes_only_when_it_is_safe() {
        let now = SystemTime::now();
        assert_eq!(trusted(stamp(5, 60, now), stamp(5, 60, now), now), Some(stamp(5, 60, now)));
        // Changed while it was read.
        assert_eq!(trusted(stamp(5, 60, now), stamp(6, 60, now), now), None);
        assert_eq!(trusted(stamp(5, 60, now), Stamp { ino: 3, ..stamp(5, 60, now) }, now), None);
        assert_eq!(trusted(stamp(5, 60, now), Stamp { changed: (1, 0), ..stamp(5, 60, now) }, now), None);
        // So new that a change in the same tick of a coarse clock could hide.
        assert_eq!(trusted(stamp(5, 1, now), stamp(5, 1, now), now), None);
        assert_eq!(trusted(Stamp { modified: None, ..stamp(5, 60, now) }, Stamp { modified: None, ..stamp(5, 60, now) }, now), None);
    }

    #[test]
    fn settling_needs_the_bytes_only_for_a_new_file_of_the_same_size() {
        let ms = Duration::from_millis;
        assert_eq!(settling_by(10, 10, ms(5000)), Some(false));
        assert_eq!(settling_by(11, 10, ms(50)), Some(true));
        assert_eq!(settling_by(10, 10, ms(50)), None);
        // Emptied: the other program gets longer to fill it again.
        assert_eq!(settling_by(0, 10, ms(1000)), Some(true));
        assert_eq!(settling_by(0, 10, ms(3000)), Some(false));
        assert_eq!(settling_by(0, 0, ms(1000)), Some(false));
    }

    fn age(p: &Path, secs: u64) {
        let f = OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
    }

    #[test]
    fn an_old_file_is_not_read_again_until_it_changes() {
        let d = Dir::new();
        let p = d.put("one\n");
        age(&p, 60);
        let (mut doc, t) = d.open(&p);
        assert!(doc.stamp.is_some() && doc.unmoved());
        assert_eq!(doc.check(&t).unwrap(), Change::None);
        // Same size, other bytes, and an old time again but not the same one.
        fs::write(&p, "two\n").unwrap();
        assert!(!doc.unmoved());
        assert_eq!(doc.check(&t).unwrap(), Change::Reload("two\n".into()));
        assert_eq!(doc.stamp, None, "too new to stand for its bytes");
        age(&p, 30);
        assert_eq!(doc.check("two\n").unwrap(), Change::None);
        assert!(doc.unmoved());
        // A save of an unmoved file still compares what it replaces.
        assert_eq!(doc.save("three\n").unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), b"three\n");
        assert_eq!(doc.stamp, None);
    }

    /// Written in place, same size, with the time of change put back, as
    /// `touch -r` or `cp -p` do.
    fn rewrite_keeping_time(p: &Path, b: &str) {
        let was = fs::metadata(p).unwrap().modified().unwrap();
        // The inode's own change time moves on in whole steps of the clock.
        std::thread::sleep(Duration::from_millis(20));
        fs::write(p, b).unwrap();
        OpenOptions::new().write(true).open(p).unwrap().set_modified(was).unwrap();
    }

    #[test]
    fn a_rewrite_with_the_time_put_back_is_seen() {
        let d = Dir::new();
        let p = d.put("one\n");
        age(&p, 60);
        let (mut doc, t) = d.open(&p);
        assert!(doc.unmoved());
        rewrite_keeping_time(&p, "two\n");
        assert!(!doc.unmoved());
        assert_eq!(doc.check(&t).unwrap(), Change::Reload("two\n".into()));
    }

    #[test]
    fn a_save_that_finds_the_disk_changed_reads_it_next_time() {
        let d = Dir::new();
        let p = d.put("one\n");
        age(&p, 60);
        let (mut doc, t) = d.open(&p);
        rewrite_keeping_time(&p, "two\n");
        // As if the stamp could not tell: the swap still finds the change.
        doc.stamp = Some(Stamp::of(&fs::metadata(&p).unwrap()));
        assert!(doc.unmoved());
        assert_eq!(doc.save("mine\n").unwrap(), Saved::DiskChanged);
        assert_eq!(fs::read(&p).unwrap(), b"two\n");
        assert_eq!(doc.stamp, None);
        // So the window is not left saving and finding nothing new.
        assert_eq!(doc.check(&t).unwrap(), Change::Reload("two\n".into()));
        assert_eq!(doc.save("two\n!").unwrap(), Saved::Written);
    }

    #[test]
    fn text_in_pieces_is_saved_and_compared_without_a_string() {
        let d = Dir::new();
        let p = d.put("\u{feff}start\n");
        let (mut doc, _) = d.open(&p);
        let big = "é and more\n".repeat(20_000);
        let mut t = Text::from("start\n");
        t.replace(6..6, big.as_bytes());
        assert!(t.pieces().count() > 1);
        assert_eq!(doc.save(&t).unwrap(), Saved::Written);
        assert_eq!(fs::read(&p).unwrap(), [b"\xEF\xBB\xBF".as_slice(), b"start\n", big.as_bytes()].concat());
        assert!(!doc.changed(&t));
        assert_eq!(doc.save(&t).unwrap(), Saved::Unchanged);
        assert_eq!(doc.check(&t).unwrap(), Change::None);
    }
}
