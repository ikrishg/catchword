//! Catchword > Install Command in Terminal…: links the `catchword` command
//! into `~/.local/bin`. It happens only when asked, needs no password, and
//! never replaces a file that is not Catchword's own link.

use std::io;
use std::path::{Path, PathBuf};

/// Where the command is linked from, and into.
pub fn place(home: &Path) -> PathBuf {
    home.join(".local/bin/catchword")
}

/// The command inside an app: `Catchword.app/Contents/Resources/catchword`.
pub fn script_in(exe: &Path) -> Option<PathBuf> {
    let s = exe.parent()?.parent()?.join("Resources/catchword");
    s.is_file().then_some(s)
}

/// A link that was made by this menu item is to a file called `catchword`
/// in the Resources of an app.
fn ours(link: &Path) -> bool {
    std::fs::read_link(link).is_ok_and(|to| to.file_name().is_some_and(|n| n == "catchword") && to.parent().is_some_and(|d| d.file_name().is_some_and(|n| n == "Resources")))
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    /// Not there.
    Absent,
    /// Linked to this app.
    Installed,
    /// Linked to another copy of Catchword.
    Other,
    /// Something that is not Catchword's is there.
    Taken,
}

pub fn state(home: &Path, script: &Path) -> State {
    let at = place(home);
    match std::fs::symlink_metadata(&at) {
        Err(_) => State::Absent,
        Ok(_) if !ours(&at) => State::Taken,
        Ok(_) if std::fs::read_link(&at).is_ok_and(|t| t == script) => State::Installed,
        Ok(_) => State::Other,
    }
}

/// Why a copy of the app is no place to link from: it is on a disk image or
/// being run from where the Mac moves it away from.
pub fn unsettled(script: &Path) -> Option<&'static str> {
    let s = script.to_string_lossy();
    if s.contains("/AppTranslocation/") || s.starts_with("/Volumes/") {
        Some("Catchword is being run from a disk image, a download or another disk. Move it to Applications, open it from there, and try again.")
    } else {
        None
    }
}

/// Links the command in, making `~/.local/bin` if need be. An old link to
/// another copy of Catchword is taken over.
pub fn install(home: &Path, script: &Path) -> io::Result<State> {
    match state(home, script) {
        State::Taken => return Ok(State::Taken),
        State::Installed => return Ok(State::Installed),
        State::Other => std::fs::remove_file(place(home))?,
        State::Absent => {}
    }
    let at = place(home);
    std::fs::create_dir_all(at.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    std::os::unix::fs::symlink(script, &at)?;
    Ok(State::Absent)
}

/// Takes the link away, if it is Catchword's own.
pub fn remove(home: &Path) -> io::Result<bool> {
    let at = place(home);
    if std::fs::symlink_metadata(&at).is_ok() && ours(&at) {
        std::fs::remove_file(&at)?;
        return Ok(true);
    }
    Ok(false)
}

/// Whether a folder is among the ones a shell looks in, given `$PATH`.
pub fn on_path(dir: &Path, path: &str) -> bool {
    std::env::split_paths(path).any(|d| d == dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let home = std::env::temp_dir().join(format!("catchword-cmdline-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let script = home.join("Apps/Catchword.app/Contents/Resources/catchword");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        (home, script)
    }

    #[test]
    fn nothing_is_put_in_place_until_asked() {
        let (home, script) = scratch("ask");
        assert_eq!(state(&home, &script), State::Absent);
        assert!(!home.join(".local").exists());
        assert_eq!(install(&home, &script).unwrap(), State::Absent);
        assert_eq!(state(&home, &script), State::Installed);
        assert_eq!(std::fs::read_link(place(&home)).unwrap(), script);
        assert_eq!(install(&home, &script).unwrap(), State::Installed);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn it_can_be_taken_away_again() {
        let (home, script) = scratch("remove");
        install(&home, &script).unwrap();
        assert!(remove(&home).unwrap());
        assert_eq!(state(&home, &script), State::Absent);
        assert!(script.exists(), "the app's own file stays");
        assert!(!remove(&home).unwrap());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_file_of_another_kind_is_never_replaced() {
        let (home, script) = scratch("taken");
        std::fs::create_dir_all(place(&home).parent().unwrap()).unwrap();
        std::fs::write(place(&home), "mine").unwrap();
        assert_eq!(state(&home, &script), State::Taken);
        assert_eq!(install(&home, &script).unwrap(), State::Taken);
        assert!(!remove(&home).unwrap());
        assert_eq!(std::fs::read_to_string(place(&home)).unwrap(), "mine");
        // A link to some other program is not Catchword's either.
        std::fs::remove_file(place(&home)).unwrap();
        std::os::unix::fs::symlink("/bin/ls", place(&home)).unwrap();
        assert_eq!(install(&home, &script).unwrap(), State::Taken);
        assert!(!remove(&home).unwrap());
        assert_eq!(std::fs::read_link(place(&home)).unwrap(), Path::new("/bin/ls"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_link_to_another_copy_of_the_app_is_taken_over() {
        let (home, script) = scratch("other");
        let old = home.join("Old/Catchword.app/Contents/Resources/catchword");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "").unwrap();
        install(&home, &old).unwrap();
        assert_eq!(state(&home, &script), State::Other);
        install(&home, &script).unwrap();
        assert_eq!(state(&home, &script), State::Installed);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_copy_on_a_disk_image_is_no_place_to_link_from() {
        assert!(unsettled(Path::new("/Volumes/Catchword 1.0/Catchword.app/Contents/Resources/catchword")).is_some());
        assert!(unsettled(Path::new("/private/var/folders/x/AppTranslocation/ABC/d/Catchword.app/Contents/Resources/catchword")).is_some());
        assert!(unsettled(Path::new("/Applications/Catchword.app/Contents/Resources/catchword")).is_none());
    }

    #[test]
    fn the_path_is_read_as_a_shell_does() {
        assert!(on_path(Path::new("/Users/a/.local/bin"), "/usr/bin:/Users/a/.local/bin"));
        assert!(!on_path(Path::new("/Users/a/.local/bin"), "/usr/bin:/bin"));
    }
}
