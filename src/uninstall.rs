//! The launcher's way out: it asks once and removes only what the launcher made. The system's list of
//! apps starts it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rfd::{MessageButtons, MessageDialogResult, MessageLevel};

use crate::files::{self, Made, OWN};
use crate::settings::{self, Settings};
use crate::{apart, client, install, kept, link, moving, one, pc, play};

pub const ASKED: &str = "--uninstall";

pub fn asked() -> bool {
    std::env::args().skip(1).any(|arg| arg == ASKED)
}

/// Asks, and removes the launcher.
pub fn run() {
    let own = settings::own_folder();
    let say = pc::tell;
    // Only the installed one: another copy would remove an install that it is not.
    if !install::is_home() {
        return say(MessageLevel::Info, t!("uninstall.remove_the_launcher_in_windows_settings"));
    }
    let lock = match one::claim(&own, Duration::ZERO) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            return say(MessageLevel::Info, t!("uninstall.the_launcher_is_open_close_it"));
        }
        Err(why) => return say(MessageLevel::Error, &why),
    };
    if !play::running(&own).is_empty() {
        return say(MessageLevel::Info, t!("uninstall.the_game_is_running_close_it"));
    }
    let settings = Settings::load(&own);
    let Some(with_game) = ask(&settings, &own) else { return };
    drop(lock);
    let home = pc::home(&own);
    let out = Out { own: &own, home: &home, known: &pc::Known::new() };
    match out.remove(&settings, with_game) {
        Ok(None) => {}
        Ok(Some(left)) => say(MessageLevel::Info, &left),
        Err(why) => return say(MessageLevel::Error, &why),
    }
    if let Err(error) = pc::remove_program(&home, &own, std::process::id()) {
        let why = t!("uninstall.is_still_there_you_can_delete", path = home.display(), error);
        say(MessageLevel::Error, &why);
    }
}

/// Whether the game goes too; none when nothing goes.
fn ask(settings: &Settings, own: &Path) -> Option<bool> {
    let launcher = t!("uninstall.remove_libretrv_launcher_and_its_saved");
    let games = settings.game_folders(own);
    let what: Vec<String> =
        games.iter().filter_map(|game| what_goes(settings, own, game)).collect();
    if what.is_empty() {
        let answer = pc::ask(launcher, MessageButtons::YesNo);
        return (answer == MessageDialogResult::Yes).then_some(false);
    }
    let too = t!("uninstall.should_this_go_too_it_cannot");
    let buttons = t!("uninstall.yes_removes_both_no_keeps_the");
    let words = [launcher, too, &what.join("\n"), buttons].join("\n\n");
    match pc::ask(&words, MessageButtons::YesNoCancel) {
        MessageDialogResult::Yes => Some(true),
        MessageDialogResult::No => Some(false),
        _ => None,
    }
}

/// How the launcher made the game's folder. The one it makes by itself needs no mark.
fn made(settings: &Settings, own: &Path, game: &Path) -> Option<Made> {
    files::made(game).or_else(|| settings.is_default(own, game).then_some(Made::Folder))
}

/// What of the game the launcher may remove, in words; none when that is nothing.
fn what_goes(settings: &Settings, own: &Path, game: &Path) -> Option<String> {
    if !game.join(OWN).is_dir() || settings::may_hold_game(game).is_err() {
        return None;
    }
    let folder = game.display();
    Some(match made(settings, own, game) {
        Some(_) => t!("uninstall.the_game_and_its_mods_with", folder),
        None => t!("uninstall.the_games_files_in", folder),
    })
}

/// What is removed besides the game.
struct Out<'a> {
    own: &'a Path,
    /// The program.
    home: &'a Path,
    known: &'a pc::Known,
}

impl Out<'_> {
    /// Removes everything but the running program. Tells what stayed, if something did. The game
    /// goes first: when it cannot, the launcher is still there to try again.
    fn remove(&self, settings: &Settings, with_game: bool) -> Result<Option<String>, String> {
        let own = self.own;
        let mut left = Vec::new();
        for game in settings.game_folders(own).into_iter().filter(|_| with_game) {
            if what_goes(settings, own, &game).is_none() {
                continue;
            }
            let made = made(settings, own, &game);
            let all = remove_game(&game, made).map_err(|error| {
                t!("uninstall.the_game_in_could_not_be", folder = game.display(), error)
            })?;
            if !all {
                let folder = game.display();
                left.push(t!("uninstall.what_the_launcher_did_not_put", folder));
            }
        }
        let left = (!left.is_empty()).then(|| left.join("\n"));
        for account in &settings.accounts {
            kept::forget(&account.server, &account.name)?;
            kept::forget(&account.server, "")?;
        }
        for server in settings.server.iter().chain(settings.added.iter().map(|one| &one.address)) {
            kept::forget(server, "")?;
        }
        self.known.leave(self.home)?;
        let clients = own.join(client::FOLDER);
        apart::unlink(&clients).map_err(|error| {
            t!("uninstall.could_not_be_removed", path = clients.display(), error)
        })?;
        for file in own_files(own) {
            fs::remove_file(&file).map_err(|error| {
                t!("uninstall.could_not_be_removed", path = file.display(), error)
            })?;
        }
        self.known.unlist().map(|()| left)
    }
}

/// The launcher's files in its own folder, by the names it gives them, without the program.
fn own_files(own: &Path) -> Vec<PathBuf> {
    let known = [
        "launcher.json",
        "launcher.before.json",
        "launcher.new.json",
        "launcher.damaged.json",
        "launcher.lock",
        "launcher.log",
        "launcher.before.log",
        "show",
        link::FILES[0],
        link::FILES[1],
        "games.json",
        "server.pem",
        settings::SERVER_FILE,
        install::VERSION_FILE,
    ];
    let program = format!("{}.", pc::PROGRAM.trim_end_matches(".exe"));
    let ours = |name: &str| {
        let ticket = name.starts_with("sign-in-") && name.ends_with(".txt");
        let key = name.starts_with("server-") && name.ends_with(".pem");
        let old = name.strip_prefix(&program).is_some_and(|end| {
            let number = end.strip_prefix("old").or_else(|| end.strip_prefix("new"));
            number.is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
        });
        known.contains(&name) || pc::FILES.contains(&name) || ticket || key || old
    };
    let inside = fs::read_dir(own).into_iter().flatten().flatten();
    let files = inside.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    files.filter(|entry| entry.file_name().to_str().is_some_and(ours)).map(|e| e.path()).collect()
}

/// Removes the game in `folder`. False when something is left there that is not the launcher's.
fn remove_game(folder: &Path, made: Option<Made>) -> io::Result<bool> {
    match made {
        Some(made) => {
            moving::clear(folder)?;
            if made == Made::Folder {
                fs::remove_dir(folder)?;
            }
            Ok(true)
        }
        None => {
            apart::remove_all(folder)?;
            for (path, sha256) in files::fetched(folder) {
                files::remove_fetched(folder, &path, &sha256)?;
            }
            apart::unlink(&folder.join(OWN))?;
            Ok(fs::read_dir(folder)?.next().is_none())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(folder: &Path, path: &str, text: &str) {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(folder: &Path) -> Vec<String> {
        let inside = fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<_> =
            inside.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// An install in `all/own`, its game in `game`, with one account signed in.
    fn installed(all: &Path, game: Option<PathBuf>, known: &pc::Known) -> (PathBuf, Settings) {
        let own = all.join("own");
        let folder = all.file_name().unwrap().to_string_lossy().replace('.', "");
        let server = format!("https://test-out-{}-{folder}.invalid", std::process::id());
        let mut settings = Settings { folder: game, ..Settings::default() };
        settings.add_account(&server, "anna");
        settings.save(&own).unwrap();
        kept::save(&server, "anna", "token").unwrap();
        for name in ["launcher.log", "launcher.lock", "sign-in-12.txt", "version.txt"] {
            put(&own, name, "x");
        }
        for name in [pc::PROGRAM, "LibreTRV-Launcher.old0", "LibreTRV-Launcher.new77"] {
            put(&own, name, "x");
        }
        known.list(&own.join(pc::PROGRAM), &own).unwrap();
        assert!(known.is_listed());
        (own, settings)
    }

    #[test]
    fn it_removes_what_is_the_launchers() {
        let all = tempfile::tempdir().unwrap();
        let known = pc::Known::of_test("remove", all.path());
        let (own, mut settings) = installed(all.path(), None, &known);
        settings.open_server("https://second.example.org");
        put(&own, "notes.txt", "the player's");
        put(&own, "server-0123456789abcdef.pem", "key");
        put(&own, "Game second.example.org/.libretrv/list.json", "{}");
        put(&own, "Game/.libretrv/list.json", "{}");
        put(&own, "Clients/0123/2026.12.29/opentrv", "client");
        put(&own, "Game/Trove_x64.exe", "game");
        link::hand_over(&own, "libretrv:pack/amy/hat").unwrap();

        let out = Out { own: &own, home: &own.join(pc::PROGRAM), known: &known };
        assert_eq!(out.remove(&settings, false), Ok(None));
        let games = ["Game", "Game second.example.org"];
        assert_eq!(names(&own), [&games[..], &[pc::PROGRAM, "notes.txt"]].concat());
        assert!(!known.is_listed());
        assert!(own.join("Game/Trove_x64.exe").exists());
        let account = &settings.accounts[0];
        assert!(kept::load(&account.server, &account.name).is_none());

        assert_eq!(out.remove(&settings, true), Ok(None));
        assert_eq!(names(&own), [pc::PROGRAM, "notes.txt"]);
        known.end();
    }

    #[test]
    fn folders_that_the_launcher_did_not_make_stay() {
        let all = tempfile::tempdir().unwrap();
        let known = pc::Known::of_test("stay", all.path());
        let folder = all.path().join("Mine");
        let (own, settings) = installed(all.path(), Some(folder.clone()), &known);
        let out = Out { own: &own, home: &own.join(pc::PROGRAM), known: &known };

        // A game that was there first.
        put(&folder, "Trove_x64.exe", "theirs");
        assert_eq!(what_goes(&settings, &own, &folder), None);
        put(&folder, ".libretrv/found", "");
        assert_eq!(what_goes(&settings, &own, &folder), None);
        assert_eq!(out.remove(&settings, true), Ok(None));
        assert!(folder.join("Trove_x64.exe").exists());

        // A folder with things of the player's, and the launcher's game among them.
        fs::remove_file(folder.join(".libretrv/found")).unwrap();
        put(&folder, "photos/a.png", "theirs");
        put(&folder, "ui/a.swf", "changed");
        put(&folder, "mods/x.tmod", "mod");
        let game = files::hash_of(&folder.join("Trove_x64.exe")).unwrap();
        let other = "0".repeat(64);
        let fetched = format!(r#"{{"Trove_x64.exe": "{game}", "ui/a.swf": "{other}"}}"#);
        put(&folder, ".libretrv/fetched.json", &fetched);
        apart::prepare(&folder, "anna").unwrap();
        assert!(what_goes(&settings, &own, &folder).unwrap().contains("The game's files"));
        assert!(out.remove(&settings, true).unwrap().unwrap().contains("is still there"));
        assert_eq!(names(&folder), ["mods", "photos", "ui"]);
        assert!(folder.join("photos/a.png").exists() && folder.join("ui/a.swf").exists());

        // An empty folder of the player's, which the launcher filled.
        for name in names(&folder) {
            fs::remove_dir_all(folder.join(name)).unwrap();
        }
        files::write_made(&folder, Made::Inside).unwrap();
        put(&folder, "Trove_x64.exe", "game");
        assert_eq!(out.remove(&settings, true), Ok(None));
        assert!(names(&folder).is_empty());
        known.end();
    }
}
