//! A picture's file, from the picture's menu on the page: renamed, moved, put
//! in the Bin or uploaded, and the text follows as one step that Undo takes
//! back. Other files that show the picture are named before anything is done,
//! and are never changed.

use crate::editor::TextView;
use crate::pictures::{self, Place};
use crate::window::{Page, ask_name, choose_folder, explain, run_ask};
use catchword::markdown::front_matter;
use catchword::named::{self, Named};
use catchword::pattern::units;
use catchword::upload;
use objc2::MainThreadOnly;
use objc2_app_kit::*;
use objc2_foundation::*;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub enum Act {
    Rename,
    Move,
    Bin,
    Upload,
}

/// The command that uploads, as the person wrote it in Settings.
pub const COMMAND: &str = "UploadCommand";
/// The command the person last agreed to run.
const AGREED: &str = "UploadAgreed";
/// How long other files are looked through before giving up.
const LOOKING: Duration = Duration::from_secs(2);
/// How long an upload may take before it is stopped.
const UPLOAD_LIMIT: Duration = Duration::from_secs(60);

pub fn act(p: &Page, file: PathBuf, what: Act) {
    if !p.view.isEditable() {
        NSBeep();
        return;
    }
    match what {
        Act::Rename => {
            let old = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let ext = file.extension().map(|e| e.to_string_lossy().into_owned());
            if let Some(name) = ask_name(p.view.mtm(), &old, ext) {
                move_to(p, &file, &file.with_file_name(name), "Rename Picture");
            }
        }
        Act::Move => {
            let Some(dir) = choose_folder(p.view.mtm(), "Move", file.parent()) else { return };
            let to = dir.join(file.file_name().unwrap_or_default());
            if same(&dir, file.parent().unwrap_or(&dir)) {
                return;
            }
            move_to(p, &file, &to, "Move Picture");
        }
        Act::Bin => bin(p, &file),
        Act::Upload => ask_upload(p, &file),
    }
}

/// The same file or folder on disk, however it is written.
fn same(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.ino() == y.ino() && x.dev() == y.dev(),
        _ => false,
    }
}

/// Where a text in `dir` names `file`.
fn naming(text: &str, dir: &Path, file: &Path) -> Vec<Named> {
    let root = front_matter(text, "typora-root-url");
    named::named(text).into_iter().filter(|n| matches!(pictures::place(&n.address, dir, root.as_deref()), Some(Place::File(f)) if same(&f, file))).collect()
}

/// The page's text and the folder its pictures are found from.
fn text_of(v: &TextView) -> (String, PathBuf) {
    (v.whole().whole(), v.core().folder.borrow().clone())
}

/// Other Markdown files in the folder that show `file`, and whether every one
/// was looked at in time.
fn others(p: &Page, file: &Path) -> (Vec<PathBuf>, PathBuf, bool) {
    let root = crate::app::folder().or_else(|| p.path().parent().map(Path::to_owned)).unwrap_or_default();
    let start = Instant::now();
    let late = || start.elapsed() > LOOKING;
    let all = catchword::find::walk(&root, &late);
    let mut complete = !late();
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = Vec::new();
    for f in all {
        if late() {
            complete = false;
            break;
        }
        if same(&f, &p.path()) || std::fs::metadata(&f).is_ok_and(|m| m.len() > 8 << 20) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&f) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        if named::may_name(&text, &name) && !naming(&text, f.parent().unwrap_or(&root), file).is_empty() {
            out.push(f);
        }
    }
    (out, root, complete)
}

/// Files as a list to read, named from the folder, and a word for the rest.
fn listed(files: &[PathBuf], root: &Path) -> String {
    const SHOWN: usize = 6;
    let mut s: Vec<String> = files.iter().take(SHOWN).map(|f| f.strip_prefix(root).unwrap_or(f).to_string_lossy().into_owned()).collect();
    if files.len() > SHOWN {
        s.push(format!("and {} more", files.len() - SHOWN));
    }
    s.join("\n")
}

/// What the other files mean for the file about to change.
fn about_others(others: &[PathBuf], root: &Path, complete: bool, shown: &str) -> String {
    match (others.is_empty(), complete) {
        (false, c) => format!(
            "{}These files in the folder also show it, and {shown}. They are not changed:\n\n{}",
            if c { "" } else { "Not every file in the folder could be looked at in time. " },
            listed(others, root)
        ),
        (true, true) => "No other file in the folder shows it.".into(),
        (true, false) => "Not every file in the folder could be looked at in time, so others may show it.".into(),
    }
}

/// Changes the text as one step, or says why not.
fn apply(v: &TextView, text: &str, changes: &[(std::ops::Range<usize>, String)], step: &str) -> bool {
    let Some((r, new)) = named::batch(text, changes) else { return true };
    let (a, z) = (units(text, r.start), units(text, r.end));
    v.close_step();
    let done = if v.is_long() { v.change(a..z, &new, Some(step)) } else { v.edit_here(NSRange::new(a, z - a), &new, Some(step)) };
    v.close_step();
    done
}

fn ask(title: &str, text: &str, yes: &str) -> bool {
    let mtm = objc2::MainThreadMarker::new().expect("window code runs on the main thread");
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    a.addButtonWithTitle(&NSString::from_str(yes));
    a.addButtonWithTitle(ns_string!("Cancel"));
    run_ask(&a) == NSAlertFirstButtonReturn
}

fn tell(title: &str, text: &str) {
    let mtm = objc2::MainThreadMarker::new().expect("window code runs on the main thread");
    let a = NSAlert::new(mtm);
    a.setMessageText(&NSString::from_str(title));
    a.setInformativeText(&NSString::from_str(text));
    run_ask(&a);
}

fn links(n: usize) -> String {
    if n == 1 { "1 link".into() } else { format!("{n} links") }
}

/// Moves or renames the file, then writes its new place in every link to it.
/// If the text can't be changed, the file goes back.
fn move_to(p: &Page, from: &Path, to: &Path, step: &str) {
    let v = &p.view;
    let (text, dir) = text_of(v);
    let uses = naming(&text, &dir, from);
    let (others, root, complete) = others(p, from);
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let verb = if step == "Rename Picture" { "Rename" } else { "Move" };
    let failed = format!("“{name}” can’t be {}.", if verb == "Rename" { "renamed" } else { "moved" });
    let taken = |to: &Path| format!("There is already a file named “{}” there, and it is not replaced.", to.file_name().unwrap_or_default().to_string_lossy());
    // Only the same file in other letters may be there already.
    if std::fs::symlink_metadata(to).is_ok() && !same(from, to) {
        return tell(&failed, &taken(to));
    }
    if !others.is_empty() || !complete {
        let said = about_others(&others, &root, complete, "their links will not follow");
        if !ask(&format!("{verb} “{name}”?"), &said, &format!("{verb} Anyway")) {
            return;
        }
    }
    if let Err(e) = catchword::doc::move_file(from, to) {
        let why = if e.kind() == std::io::ErrorKind::AlreadyExists { taken(to) } else { format!("{}.", explain(&e)) };
        return tell(&failed, &why);
    }
    let root_url = front_matter(&text, "typora-root-url");
    let here = from.parent() == to.parent();
    let new_name = to.file_name().unwrap_or_default().to_string_lossy();
    let changes: Vec<_> = uses
        .iter()
        .map(|n| {
            let written = if here {
                named::renamed(&text[n.at.clone()], n.angled, &new_name)
            } else {
                // Both as the disk has them, so /tmp and /private/tmp are one place.
                let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
                let way = pictures::relative(&real(&dir), &real(to));
                // A path from the root of the disk would be read from the root the front matter names.
                if way.starts_with('/') && root_url.is_some() { format!("file://{}", named::write(&way, n.angled)) } else { named::write(&way, n.angled) }
            };
            (n.at.clone(), written)
        })
        .collect();
    if !apply(v, &text, &changes, step) {
        let back = catchword::doc::move_file(to, from);
        tell("The text can’t be changed.", if back.is_ok() { "The picture’s file was put back where it was." } else { "The picture’s file could not be put back where it was." });
        return;
    }
    let n = changes.iter().map(|c| &c.0).collect::<std::collections::HashSet<_>>().len();
    p.note(&format!("{}: {} to it {} the new {}.", if here { "Renamed" } else { "Moved" }, links(n), if n == 1 { "follows" } else { "follow" }, if here { "name" } else { "place" }));
}

/// Puts the file in the Bin, after saying what shows it, and takes the
/// picture out of this text.
fn bin(p: &Page, file: &Path) {
    let v = &p.view;
    let (text, dir) = text_of(v);
    let uses = naming(&text, &dir, file);
    let shown: Vec<_> = uses.iter().filter_map(|n| n.picture.clone()).collect();
    let (others, root, complete) = others(p, file);
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let mut said = Vec::new();
    if !shown.is_empty() {
        said.push(format!("It is taken out of this file{}. Undo puts it back in the text.", if shown.len() > 1 { format!(" in {} places", shown.len()) } else { String::new() }));
    }
    said.push(about_others(&others, &root, complete, "will show it as not found"));
    said.push("You can take it out of the Bin in the Finder.".into());
    if !ask(&format!("Move “{name}” to the Bin?"), &said.join("\n\n"), "Move to Bin") {
        return;
    }
    let u = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
    if let Err(e) = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&u, None) {
        tell(&format!("“{name}” can’t be moved to the Bin."), &e.localizedDescription().to_string());
        return;
    }
    let changes: Vec<_> = shown.into_iter().map(|r| (r, String::new())).collect();
    if !apply(v, &text, &changes, "Move Picture to Bin") {
        tell(&format!("“{name}” is in the Bin."), "The text can’t be changed, so the picture shows as not found.");
        return;
    }
    p.note(&format!("“{name}” is in the Bin."));
}

fn command() -> String {
    crate::settings::store().stringForKey(&NSString::from_str(COMMAND)).map(|s| s.to_string().trim().to_owned()).unwrap_or_default()
}

/// Runs the person's upload command on the file, once they have agreed to it.
fn ask_upload(p: &Page, file: &Path) {
    let mtm = p.view.mtm();
    let cmd = command();
    if cmd.is_empty() {
        let text = "Catchword sends pictures nowhere until you name a command for it in Settings. The command is run with the picture’s path added at the end, and the web address it prints last takes the picture’s place in the text.";
        if ask("No upload command is set.", text, "Open Settings") {
            crate::settings::show(mtm);
        }
        return;
    }
    let mut words = match upload::split(&cmd) {
        Ok(w) => w,
        Err(why) => return tell("The upload command can’t be read.", &why),
    };
    words.push(file.to_string_lossy().into_owned());
    let store = crate::settings::store();
    let agreed = store.stringForKey(&NSString::from_str(AGREED)).is_some_and(|s| s.to_string() == cmd);
    if !agreed {
        let a = NSAlert::new(mtm);
        a.setMessageText(ns_string!("Run the upload command?"));
        a.setInformativeText(&NSString::from_str(&format!(
            "This runs:\n\n{}\n\nIt runs as you, can do anything you can on this Mac, and sends the picture wherever it sends it. Catchword asks again whenever the command changes.",
            upload::shown(&words)
        )));
        a.setAlertStyle(NSAlertStyle::Warning);
        // Cancel first, so Return does not run it.
        a.addButtonWithTitle(ns_string!("Cancel"));
        a.addButtonWithTitle(ns_string!("Run"));
        if run_ask(&a) != NSAlertSecondButtonReturn {
            return;
        }
        // SAFETY: a string is a property list.
        unsafe { store.setObject_forKey(Some(&NSString::from_str(&cmd)), &NSString::from_str(AGREED)) };
    }
    let page = p.path();
    let file = file.to_owned();
    p.note(&format!("Uploading “{}”…", file.file_name().unwrap_or_default().to_string_lossy()));
    let limit = if cfg!(feature = "dev") { std::env::var("CATCHWORD_UPLOAD_SECONDS").ok().and_then(|s| s.parse().ok()).map_or(UPLOAD_LIMIT, Duration::from_secs) } else { UPLOAD_LIMIT };
    std::thread::spawn(move || {
        let got = run(&words, limit);
        dispatch2::DispatchQueue::main().exec_async(move || uploaded(&page, &file, got));
    });
}

/// Runs a program with its words, and no shell, for at most `limit`. What it printed, or why it failed.
fn run(words: &[String], limit: Duration) -> Result<String, String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new(&words[0])
        .args(&words[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Its own group, so whatever it starts is stopped with it.
        .process_group(0)
        .spawn()
        .map_err(|e| format!("“{}” can’t be run: {}.", words[0], explain(&e)))?;
    let take = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = Vec::new();
            if let Some(r) = r {
                let _ = r.take(1 << 20).read_to_end(&mut s);
            }
            String::from_utf8_lossy(&s).into_owned()
        })
    };
    let out = take(child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
    let err = take(child.stderr.take().map(|o| Box::new(o) as Box<dyn Read + Send>));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > limit => {
                // SAFETY: a signal to the group this program leads.
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                let _ = child.wait();
                return Err(format!("It took longer than {} seconds, so it was stopped.", limit.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(explain(&e)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
        let why = err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("it gave no reason");
        return Err(format!("It stopped with an error: {why}"));
    }
    Ok(out)
}

/// The command finished: the picture's links now lead to where it was put.
fn uploaded(page: &Path, file: &Path, got: Result<String, String>) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let printed = match got {
        Ok(s) => s,
        Err(why) => return crate::app::alert(&format!("“{name}” was not uploaded."), &why),
    };
    let Some(address) = upload::address(&printed) else {
        return crate::app::alert(&format!("“{name}” may not have been uploaded."), "The upload command did not print an https address as its last line, so the text is not changed.");
    };
    let Some(p) = crate::app::pages().into_iter().find(|p| p.path() == page) else { return };
    let v = &p.view;
    let (text, dir) = text_of(v);
    let changes: Vec<_> = naming(&text, &dir, file).into_iter().map(|n| (n.at, upload::for_link(&address))).collect();
    if changes.is_empty() {
        p.note(&format!("Uploaded to {address}"));
        return;
    }
    if !v.isEditable() || !apply(v, &text, &changes, "Upload Picture") {
        crate::app::alert(&format!("“{name}” was uploaded."), &format!("The text can’t be changed. It is at {address}"));
        return;
    }
    p.note(&format!("Uploaded: the picture is now at {address}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_runs_with_its_words_and_no_shell() {
        let dir = std::env::temp_dir().join(format!("catchword-upload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mark = dir.join("ran");
        // A name a shell would run, given as one word: nothing is run.
        let words: Vec<String> = vec!["/bin/echo".into(), format!("$(touch {})", mark.display()), "; touch".into(), mark.display().to_string()];
        let out = run(&words, Duration::from_secs(5)).unwrap();
        assert!(out.contains("$(touch") && !mark.exists(), "{out}");
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_command_that_takes_too_long_is_stopped() {
        let start = Instant::now();
        let r = run(&["/bin/sleep".into(), "30".into()], Duration::from_millis(300));
        assert!(r.is_err_and(|e| e.contains("stopped")) && start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_command_that_fails_says_why() {
        let r = run(&["/bin/sh".into(), "-c".into(), "echo nope >&2; exit 3".into()], Duration::from_secs(5));
        assert_eq!(r, Err("It stopped with an error: nope".into()));
        assert!(run(&["/no/such/program".into()], Duration::from_secs(1)).is_err());
    }
}
