//! Tells when a file on disk changes, moves or goes away.

use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    /// Something happened: compare the file with what you have.
    Changed,
    /// Nothing is at the old path; the same file is now here.
    Moved(PathBuf),
}

/// Stops watching when dropped.
pub struct Watch {
    _stop: Sender<()>,
}

const EVERY: Duration = Duration::from_millis(250);

fn open(path: &Path) -> Option<File> {
    let p = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: the string is NUL-terminated; a non-negative result is a descriptor we own.
    unsafe {
        let fd = libc::open(p.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC);
        (fd >= 0).then(|| File::from_raw_fd(fd))
    }
}

fn path_of(f: &File) -> Option<PathBuf> {
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, the size of the buffer.
    if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    let n = buf.iter().position(|b| *b == 0)?;
    Some(Path::new(std::ffi::OsStr::from_bytes(&buf[..n])).to_owned())
}

struct Queue(OwnedFd);

impl Queue {
    fn new() -> Option<Queue> {
        // SAFETY: a non-negative result is a descriptor we own.
        unsafe {
            let fd = libc::kqueue();
            (fd >= 0).then(|| Queue(OwnedFd::from_raw_fd(fd)))
        }
    }

    fn add(&self, f: &File) {
        let e = libc::kevent {
            ident: f.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE | libc::NOTE_EXTEND | libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_ATTRIB,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: one valid change is passed in and no events are read out.
        unsafe { libc::kevent(self.0.as_raw_fd(), &e, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
    }

    fn wait(&self) -> bool {
        // SAFETY: an all-zero kevent is a valid value, and one is what we make room for.
        unsafe {
            let mut e: libc::kevent = std::mem::zeroed();
            let t = libc::timespec { tv_sec: 0, tv_nsec: EVERY.as_nanos() as i64 };
            libc::kevent(self.0.as_raw_fd(), std::ptr::null(), 0, &mut e, 1, &t) > 0
        }
    }
}

/// `tell` runs on a background thread.
pub fn watch(path: &Path, tell: impl Fn(Seen) + Send + 'static) -> Watch {
    let (stop, stopped) = mpsc::channel::<()>();
    let path = path.to_owned();
    let over = move |r: Result<(), RecvTimeoutError>| r != Err(RecvTimeoutError::Timeout);
    let _ = std::thread::Builder::new().name("watch".into()).stack_size(256 << 10).spawn(move || {
        let Some(q) = Queue::new() else { return };
        let mut file = open(&path);
        if let Some(f) = &file {
            q.add(f);
        }
        let mut gone = 0;
        loop {
            if over(stopped.recv_timeout(Duration::ZERO)) {
                return;
            }
            let Some(f) = &file else {
                // Deleted or moved. Most programs save by putting a new file here, so look again.
                if over(stopped.recv_timeout(EVERY)) {
                    return;
                }
                file = open(&path);
                if let Some(f) = &file {
                    q.add(f);
                    tell(Seen::Changed);
                }
                continue;
            };
            if q.wait() {
                // Let a save that takes several steps finish.
                if over(stopped.recv_timeout(Duration::from_millis(40))) {
                    return;
                }
                while q.wait_now() {}
            } else if gone == 0 {
                continue;
            }
            match open(&path) {
                Some(new) => {
                    gone = 0;
                    file = Some(new);
                    if let Some(f) = &file {
                        q.add(f);
                    }
                    tell(Seen::Changed);
                }
                None => {
                    gone += 1;
                    if gone < 3 {
                        continue;
                    }
                    let to = path_of(f).filter(|p| *p != path && p.is_file() && !p.components().any(|c| c.as_os_str() == ".Trash"));
                    match to {
                        Some(to) => {
                            tell(Seen::Moved(to));
                            return;
                        }
                        None => {
                            gone = 0;
                            file = None;
                            tell(Seen::Changed);
                        }
                    }
                }
            }
        }
    });
    Watch { _stop: stop }
}

impl Queue {
    fn wait_now(&self) -> bool {
        // SAFETY: as in `wait`, with no waiting.
        unsafe {
            let mut e: libc::kevent = std::mem::zeroed();
            let t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            libc::kevent(self.0.as_raw_fd(), std::ptr::null(), 0, &mut e, 1, &t) > 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn sees_writes_replacements_deletes_and_moves() {
        let d = std::env::temp_dir().join(format!("cw-watch-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let d = fs::canonicalize(d).unwrap();
        let p = d.join("a.md");
        fs::write(&p, "1").unwrap();
        let (tx, rx) = mpsc::channel();
        let w = watch(&p, move |s| tx.send(s).unwrap());
        let next = || rx.recv_timeout(Duration::from_secs(4)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        fs::write(&p, "2").unwrap();
        assert_eq!(next(), Seen::Changed);
        fs::write(d.join("b"), "3").unwrap();
        fs::rename(d.join("b"), &p).unwrap();
        assert_eq!(next(), Seen::Changed);
        std::thread::sleep(Duration::from_millis(500));
        while rx.try_recv().is_ok() {}
        fs::remove_file(&p).unwrap();
        assert_eq!(next(), Seen::Changed);
        fs::write(&p, "4").unwrap();
        assert_eq!(next(), Seen::Changed);
        std::thread::sleep(Duration::from_millis(500));
        while rx.try_recv().is_ok() {}
        fs::rename(&p, d.join("c.md")).unwrap();
        assert_eq!(next(), Seen::Moved(d.join("c.md")));
        drop(w);
        fs::remove_dir_all(d).unwrap();
    }
}
