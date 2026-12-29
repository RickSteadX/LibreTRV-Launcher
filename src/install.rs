//! The launcher's own place. On Windows it installs itself in the user's local data: no admin rights
//! to install or update it. On Linux it stays where the player put it and has an entry in the menu.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use crate::{VERSION, log, pc, settings, update};

/// What the window, the shortcuts and the system's list of apps call the launcher.
pub const TITLE: &str = "LibreTRV Launcher";

/// The installed launcher's version, beside it.
pub const VERSION_FILE: &str = "version.txt";

/// Goes on in the installed launcher, put there or renewed from this one. False when this one is
/// it, or when it cannot be installed: then this one runs where it is.
pub fn settle() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(exe) = pc::exe() else { return false };
    let own = settings::own_folder();
    let home = pc::home(&own);
    let known = pc::Known::new();
    if is_home() {
        let _ = fs::write(own.join(VERSION_FILE), VERSION);
        if let Err(error) = known.list(&home, &own) {
            let why = t!("install.the_launcher_is_not_among_windows", error);
            log::Log::new(&own).error(&why, &[]);
        }
        if let Err(error) = known.open_links(&home) {
            log::Log::new(&own).error(&t!("link.links_do_not_open", error), &[]);
        }
        return false;
    }
    let installed = fs::read_to_string(own.join(VERSION_FILE)).unwrap_or_default();
    if !home.is_file() || update::newer(VERSION, installed.trim()) {
        if place(&exe, &home).is_err() {
            return false;
        }
        known.make_shortcuts(&home);
    }
    let server = exe.with_file_name(settings::SERVER_FILE);
    if server.is_file() && copy(&server, &own.join(settings::SERVER_FILE)).is_err() {
        return false;
    }
    Command::new(&home).spawn().is_ok()
}

fn place(exe: &Path, home: &Path) -> io::Result<()> {
    fs::create_dir_all(home.parent().unwrap_or(home))?;
    let new = home.with_extension(format!("new{}", std::process::id()));
    copy(exe, &new)?;
    if home.is_file() { pc::swap(home, &new) } else { fs::rename(&new, home) }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::write(to, fs::read(from)?)
}

/// Whether this program is the installed one.
pub fn is_home() -> bool {
    let home = pc::home(&settings::own_folder()).canonicalize();
    let exe = pc::exe().and_then(|exe| exe.canonicalize());
    home.is_ok_and(|home| exe.is_ok_and(|exe| exe == home))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_is_placed_and_renewed() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("download.exe");
        let home = folder.path().join("own").join(pc::PROGRAM);
        for content in ["one", "two"] {
            fs::write(&exe, content).unwrap();
            place(&exe, &home).unwrap();
            assert_eq!(fs::read_to_string(&home).unwrap(), content);
        }
    }
}
