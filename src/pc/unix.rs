//! Linux, by the customs of its desktops: the XDG folders, an entry in the menu, the desktop's
//! portal and the Secret Service. Any other Unix gets the same.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use iced::Rectangle;
use iced::window::settings::PlatformSpecific;
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use zbus::blocking::{Connection, connection};
use zbus::zvariant::Value;

use crate::files::lock;
use crate::texts::{LATIN, Language};
use crate::{install, link, uninstall};

pub const SYSTEM: &str = if cfg!(target_os = "macos") { "macOS" } else { "Linux" };

/// The launcher's file, as a release has it.
pub const PROGRAM: &str = "LibreTRV-Launcher";

/// What the launcher for this system has after its name, where the updates are.
pub fn kind() -> String {
    format!("-{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Whether a program may place windows here, its own and those of others. Wayland lets none.
pub const PLACES: bool = false;

/// Whether two names that differ only in the case of their letters are two files.
pub const CASE: bool = true;

/// How OpenTRV names a screenshot, with a 0 for each digit.
pub const SHOT: &str = "0000-00-00_00-00-00";

/// The folders that the log has under another name, by what holds them.
pub const FOLDERS: [(&str, &str); 2] = [("XDG_DATA_HOME", "$XDG_DATA_HOME"), ("HOME", "~")];

/// What stands before a user's name in a path.
pub const HOMES: &[&str] = &["home/", "users/", "users\\"];

pub const FONT: &str = LATIN;
/// The font of the stars and eyes, which has them where Windows' own font for these has them.
pub const ICONS: &str = "LibreTRV Icons";
/// The fonts that the launcher brings along for this system alone.
pub const FONTS: &[&[u8]] = &[include_bytes!("icons.ttf")];

const ICON: &str = "icon.png";
/// What only this system has in the launcher's own folder.
pub const FILES: &[&str] = &[ICON];

/// What the desktop knows the launcher's window and its entry in the menu by.
const ID: &str = "libretrv-launcher";

/// The folder in the user's own data.
pub fn own_folder() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(ID)
}

/// Keeps the launcher's folder, `own`, from other users.
pub fn shut(own: &Path) {
    let _ = make_private(own);
    let _ = fs::set_permissions(own, Permissions::from_mode(0o700));
}

fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// How a file is opened that other users may not read.
pub fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.mode(0o600);
    options
}

/// What the launcher was started with, without the `--link` that the menu gives it when there is no
/// link to open.
pub fn arguments() -> impl Iterator<Item = OsString> {
    let all: Vec<OsString> = std::env::args_os().skip(1).collect();
    let bare = matches!(all.as_slice(), [only] if only == link::ASKED);
    all.into_iter().filter(move |_| !bare)
}

/// The names of the user and the PC, which stay out of what is sent.
pub fn names() -> Vec<String> {
    let own = ["USER", "LOGNAME"].into_iter().filter_map(|name| std::env::var(name).ok());
    let folder = dirs::home_dir().and_then(|home| Some(home.file_name()?.to_str()?.to_owned()));
    let host = sysinfo::System::host_name().unwrap_or_default();
    let short = host.split('.').next().unwrap_or_default().to_owned();
    own.chain(folder).chain([host, short]).filter(|name| !name.is_empty()).collect()
}

/// The language of the session.
pub fn language() -> Language {
    language_of(|name| std::env::var(name).ok())
}

fn language_of(get: impl Fn(&str) -> Option<String>) -> Language {
    let said = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(get);
    let said = said.into_iter().find(|said| !said.is_empty()).unwrap_or_default();
    let tag = said.split(['.', '@']).next().unwrap_or_default();
    Language::of_tag(&tag.replace('_', "-"))
}

/// An installed font that draws `language`; without one iced looks for a font by itself.
pub fn font(language: Language) -> &'static str {
    static INSTALLED: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let system = iced::advanced::graphics::text::font_system();
        let mut system = system.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let faces = system.raw().db().faces();
        faces.flat_map(|face| face.families.iter().map(|(name, _)| name.clone())).collect()
    });
    let fonts: &[&str] = match language {
        Language::Russian => {
            &["Noto Sans", "Open Sans", "Roboto", "DejaVu Sans", "Liberation Sans", "FreeSans"]
        }
        Language::Japanese => &[
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "Source Han Sans JP",
            "IPAPGothic",
            "VL PGothic",
            "TakaoPGothic",
            "Droid Sans Fallback",
        ],
        Language::Korean => &[
            "Noto Sans CJK KR",
            "Noto Sans KR",
            "Source Han Sans KR",
            "NanumGothic",
            "UnDotum",
            "Droid Sans Fallback",
        ],
        Language::Chinese => &[
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei",
            "Droid Sans Fallback",
        ],
        Language::Thai => {
            &["Noto Sans Thai", "Noto Sans Thai UI", "Loma", "Garuda", "Waree", "Droid Sans Thai"]
        }
        _ => return LATIN,
    };
    fonts.iter().find(|font| INSTALLED.contains(**font)).unwrap_or(&fonts[0])
}

pub fn window() -> PlatformSpecific {
    #[cfg(target_os = "linux")]
    let own = PlatformSpecific { application_id: ID.into(), ..PlatformSpecific::default() };
    #[cfg(not(target_os = "linux"))]
    let own = PlatformSpecific::default();
    own
}

/// The session's bus, on which nobody is waited for long.
fn bus() -> zbus::Result<Connection> {
    connection::Builder::session()?.method_timeout(Duration::from_secs(3)).build()
}

/// What the desktop asks of the looks of its programs.
#[derive(Clone, Copy, Default)]
struct Wish {
    light: bool,
    still: bool,
}

impl Wish {
    /// What the desktop's portal says; what it does not know stays as it was.
    fn ask(self, bus: &Connection) -> Self {
        let read = |key: &str| -> Option<u32> {
            let portal = "org.freedesktop.portal.Desktop";
            let settings = Some("org.freedesktop.portal.Settings");
            let what = ("org.freedesktop.appearance", key);
            let place = "/org/freedesktop/portal/desktop";
            let said = bus.call_method(Some(portal), place, settings, "Read", &what).ok()?;
            number(&said.body().deserialize::<Value>().ok()?)
        };
        // 0 is no wish, 1 dark and 2 light.
        let light = read("color-scheme").map_or(self.light, |scheme| scheme == 2);
        Self { light, still: read("reduced-motion").map_or(self.still, |less| less == 1) }
    }
}

/// The number in `value`, which the portal wraps twice.
fn number(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(said) => Some(*said),
        Value::Value(inner) => number(inner),
        _ => None,
    }
}

/// Asks the desktop for its wish on a thread of its own.
struct Asker {
    ask: SyncSender<()>,
    hear: Receiver<Wish>,
    last: Wish,
}

impl Asker {
    fn new() -> Self {
        let (ask, asked) = mpsc::sync_channel(1);
        let (say, hear) = mpsc::channel();
        std::thread::spawn(move || {
            let Ok(bus) = bus() else { return };
            let mut wish = Wish::default();
            for () in asked {
                wish = wish.ask(&bus);
                let _ = say.send(wish);
            }
        });
        let mut new = Self { ask, hear, last: Wish::default() };
        new.now(Duration::from_millis(300));
        new
    }

    /// The wish, or the last one heard when no answer comes in time: a slow desktop holds nothing up.
    fn now(&mut self, wait: Duration) -> Wish {
        let _ = self.ask.try_send(());
        if let Ok(wish) = self.hear.recv_timeout(wait) {
            // One that came too late before stands in front of the newest.
            self.last = self.hear.try_iter().last().unwrap_or(wish);
        }
        self.last
    }
}

fn wish() -> Wish {
    static ASKER: LazyLock<Mutex<Asker>> = LazyLock::new(|| Mutex::new(Asker::new()));
    lock(&ASKER).now(Duration::from_millis(50))
}

/// Whether the desktop asks for light colours.
pub fn is_light() -> bool {
    wish().light
}

/// Whether the desktop asks for less motion.
pub fn reduces_motion() -> bool {
    wish().still
}

/// Without a place of its own ([`PLACES`]) no window has to be brought back.
pub fn screens() -> Result<Vec<Rectangle>, String> {
    Ok(Vec::new())
}

pub fn arrange(_ids: &[u32]) -> Result<(), String> {
    Ok(())
}

/// Opens a web address in the browser, or a file or folder in the program for its kind.
pub fn open(what: &OsStr) -> Result<(), String> {
    let mut opens = Command::new("xdg-open");
    opens.arg(what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut opens = opens.spawn().map_err(|error| t!("shots.explorer_did_not_start", error))?;
    // One that is not waited for stays among the processes.
    std::thread::spawn(move || opens.wait());
    Ok(())
}

/// Shows the file `path` in its folder.
pub fn show(path: &Path) -> Result<(), String> {
    let manager = "org.freedesktop.FileManager1";
    let what = (vec![format!("file://{}", encoded(path))], "");
    let shown = bus().and_then(|bus| {
        let place = "/org/freedesktop/FileManager1";
        bus.call_method(Some(manager), place, Some(manager), "ShowItems", &what)
    });
    match shown {
        Ok(_) => Ok(()),
        Err(_) => open(path.parent().unwrap_or(path).as_os_str()),
    }
}

/// `path` as a web address writes it.
fn encoded(path: &Path) -> String {
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Where OpenTRV saves its screenshots.
pub fn shots() -> Option<PathBuf> {
    let settings = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let settings = settings.or_else(|| Some(dirs::home_dir()?.join(".config")))?;
    Some(settings.join("opentrv").join("screenshots"))
}

/// Copies the picture `path`. The launcher hands it out itself, so it is there while that runs.
pub fn copy_picture(path: &Path) -> Result<(), String> {
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
    let picture = image::open(path).map_err(|error| error.to_string())?.into_rgba8();
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let picture = arboard::ImageData { width, height, bytes: picture.into_raw().into() };
    let mut clipboard = lock(&CLIPBOARD);
    if clipboard.is_none() {
        *clipboard = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
    }
    let copied = clipboard.as_mut().map(|clipboard| clipboard.set_image(picture));
    copied.unwrap_or(Ok(())).map_err(|error| error.to_string())
}

/// Puts `path` in the trash.
pub fn recycle(path: &Path) -> Result<(), String> {
    let trash = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Trash");
    throw_away(path, &trash).map_err(|error| error.to_string())
}

/// Moves `path` to the folder `trash`, with the note beside it that puts it back.
fn throw_away(path: &Path, trash: &Path) -> io::Result<()> {
    let (files, notes) = (trash.join("files"), trash.join("info"));
    make_private(&files).and_then(|()| make_private(&notes))?;
    let whole = encoded(&std::path::absolute(path)?);
    let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    for number in 1.. {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        if number > 1 {
            name.push(format!(".{number}"));
        }
        let to = files.join(&name);
        name.push(".trashinfo");
        let note = notes.join(name);
        // The note comes first: it keeps the name for this one.
        let mut said = match private().write(true).create_new(true).open(&note) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            said => said?,
        };
        let moved = match said
            .write_all(format!("[Trash Info]\nPath={whole}\nDeletionDate={when}\n").as_bytes())
        {
            Ok(()) if to.exists() => Err(io::ErrorKind::AlreadyExists.into()),
            said => said.and_then(|()| relocate(path, &to)),
        };
        match moved {
            Err(error) => {
                let _ = fs::remove_file(note);
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(error);
                }
            }
            Ok(()) => return Ok(()),
        }
    }
    Ok(())
}

fn relocate(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            fs::copy(from, to).and_then(|_| fs::remove_file(from))
        }
        moved => moved,
    }
}

/// Where the player finds the launcher outside of it: its entry in the menu.
pub struct Known {
    entry: PathBuf,
}

impl Known {
    pub fn new() -> Self {
        let data = dirs::data_dir().unwrap_or_else(own_folder);
        Self { entry: data.join("applications").join(format!("{ID}.desktop")) }
    }

    /// Writes the entry for the program `home`, with the icon in `own`, unless it is there already.
    pub fn list(&self, home: &Path, own: &Path) -> io::Result<()> {
        let icon = own.join(ICON);
        let picture: &[u8] = include_bytes!("../../assets/icon.png");
        if fs::read(&icon).ok().as_deref() != Some(picture) {
            fs::write(&icon, picture)?;
        }
        let entry = entry_of(home, &icon)?;
        if fs::read_to_string(&self.entry).is_ok_and(|there| there == entry) {
            return Ok(());
        }
        fs::create_dir_all(self.folder())?;
        fs::write(&self.entry, entry)?;
        let _ = self.refresh();
        Ok(())
    }

    fn folder(&self) -> &Path {
        self.entry.parent().unwrap_or(&self.entry)
    }

    /// Lets the desktop read the entries again; some do by themselves.
    fn refresh(&self) -> io::Result<()> {
        let mut read = Command::new("update-desktop-database");
        read.arg(self.folder()).stdout(Stdio::null()).stderr(Stdio::null());
        read.status().map(drop)
    }

    /// The entry itself says that it opens the links.
    pub fn open_links(&self, _home: &Path) -> io::Result<()> {
        Ok(())
    }

    /// The entry is all there is.
    pub fn make_shortcuts(&self, _home: &Path) {}

    pub fn leave(&self, _home: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Removes the entry, and with it the way to open links.
    pub fn unlist(&self) -> Result<(), String> {
        match fs::remove_file(&self.entry) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(t!("uninstall.windows_list_of_apps_could_not", error))
            }
            _ => {
                let _ = self.refresh();
                Ok(())
            }
        }
    }
}

/// The entry in the menu for the program `home`. It goes from the menu with that file, and its own
/// menu removes the launcher.
fn entry_of(home: &Path, icon: &Path) -> io::Result<String> {
    let (Some(home), Some(icon)) = (home.to_str(), icon.to_str()) else {
        return Err(io::ErrorKind::InvalidFilename.into());
    };
    if [home, icon].iter().any(|path| path.contains(char::is_control)) {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let text = |text: &str| text.replace('\\', r"\\");
    let exec = text(&quoted(home));
    Ok(format!(
        "[Desktop Entry]
Type=Application
Name={title}
Exec={exec} {asked} %u
TryExec={try_exec}
Icon={icon}
Terminal=false
Categories=Game;
MimeType=x-scheme-handler/{scheme};
StartupWMClass={ID}
Actions=remove;

[Desktop Action remove]
Name={remove}
Exec={exec} {uninstall}
",
        title = install::TITLE,
        asked = link::ASKED,
        try_exec = text(home),
        icon = text(icon),
        scheme = link::SCHEME.trim_end_matches(':'),
        remove = t!("uninstall.remove_the_launcher"),
        uninstall = uninstall::ASKED,
    ))
}

/// `path` as one argument of an `Exec` line.
fn quoted(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        if "\"`$\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
        if c == '%' {
            out.push(c);
        }
    }
    out + "\""
}

/// This program's file, as it was at the first call: an update puts another in its place, and Linux
/// then calls this one deleted.
pub fn exe() -> io::Result<PathBuf> {
    static EXE: LazyLock<Option<PathBuf>> = LazyLock::new(|| std::env::current_exe().ok());
    EXE.clone().ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Where the launcher belongs: where the player put it.
pub fn home(own: &Path) -> PathBuf {
    exe().unwrap_or_else(|_| own.join(PROGRAM))
}

/// Removes the program `home`, and the folder `own` if that is then empty. A program may go while
/// it runs.
pub fn remove_program(home: &Path, own: &Path, _id: u32) -> io::Result<()> {
    fs::remove_file(home)?;
    let _ = fs::remove_dir(own);
    Ok(())
}

/// Whether `program` can be started by its name.
fn is_there(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|folder| folder.join(program).is_file())
}

/// Tells the player something without the launcher's window: on the terminal, and in a window that
/// Zenity or KDialog opens.
pub fn tell(level: MessageLevel, words: &str) {
    eprintln!("{words}");
    if is_there("zenity") {
        let dialog = MessageDialog::new().set_title(install::TITLE).set_description(words);
        dialog.set_level(level).show();
        return;
    }
    let kind = if matches!(level, MessageLevel::Error) { "--error" } else { "--msgbox" };
    let _ = Command::new("kdialog").args(["--title", install::TITLE, kind, words]).status();
}

pub fn ask(words: &str, buttons: MessageButtons) -> MessageDialogResult {
    if is_there("zenity") {
        let dialog = MessageDialog::new().set_title(install::TITLE).set_description(words);
        return dialog.set_level(MessageLevel::Warning).set_buttons(buttons).show();
    }
    let cancels = matches!(buttons, MessageButtons::YesNoCancel);
    let kind = if cancels { "--warningyesnocancel" } else { "--warningyesno" };
    let asked = Command::new("kdialog").args(["--title", install::TITLE, kind, words]).status();
    if let Err(error) = &asked {
        eprintln!("{words}\n\nNeither zenity nor kdialog is there to ask this: {error}");
    }
    match asked.ok().and_then(|answer| answer.code()) {
        Some(0) => MessageDialogResult::Yes,
        Some(1) => MessageDialogResult::No,
        _ => MessageDialogResult::Cancel,
    }
}

/// Whether the launcher may put another program in the place of `exe`: not where a package or
/// another user put it.
pub fn may_replace(exe: &Path) -> bool {
    let trial = exe.with_extension(format!("new{}", std::process::id()));
    let made = private().write(true).create_new(true).open(&trial).is_ok();
    made && fs::remove_file(trial).is_ok()
}

/// Puts the program `new` in the place of `exe`, with its rights. The one that runs goes on.
pub fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    fs::set_permissions(new, fs::metadata(exe)?.permissions())?;
    fs::rename(new, exe)
}

/// Nothing of a replaced program is left.
pub fn sweep(_exe: &Path) {}

/// Where Steam puts the game unless told otherwise.
pub fn game_places() -> Vec<PathBuf> {
    let below = ["", ".var/app/com.valvesoftware.Steam/"];
    let place = "/.local/share/Steam/steamapps/common/Trove/Games/Trove/Live";
    let place = place.trim_start_matches('/');
    dirs::home_dir()
        .iter()
        .flat_map(|home| below.map(|below| home.join(below).join(place)))
        .collect()
}

/// The program that starts the game, by the name that the server gives it, which is that for
/// Windows. A server without one has the original game alone.
pub fn client(named: Option<&str>, server: &str) -> Result<String, String> {
    let named = named.ok_or_else(|| t!("play.only_for_windows", server, system = SYSTEM))?;
    Ok(named.strip_suffix(".exe").unwrap_or(named).to_owned())
}

/// Where the program `name` is that starts the game in `folder`: there, or beside the launcher.
pub fn program(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let beside = exe().ok().and_then(|exe| find(exe.parent()?, name));
    let program = find(folder, name).or(beside);
    let program =
        program.ok_or_else(|| t!("play.is_in_neither", exe = name, folder = folder.display()))?;
    // Where the right to run it cannot be given, the start says why not.
    let _ = let_run(&program);
    Ok(program)
}

/// The program `name` of a client that is in a folder of its own, `folder`.
pub fn installed(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let program = find(folder, name);
    let program =
        program.ok_or_else(|| t!("play.is_missing_in", exe = name, folder = folder.display()))?;
    let _ = let_run(&program);
    Ok(program)
}

/// Lets whoever may read `program` run it, unless somebody may already: a download has no right to
/// be run.
fn let_run(program: &Path) -> io::Result<()> {
    let mode = fs::metadata(program)?.permissions().mode();
    if mode & 0o111 != 0 {
        return Ok(());
    }
    fs::set_permissions(program, Permissions::from_mode(mode | (mode & 0o444) >> 2))
}

/// Whether the game ended by a signal that nobody sends to end a program: not SIGHUP, SIGINT,
/// SIGKILL or SIGTERM.
pub fn is_crash(ended: ExitStatus) -> bool {
    ended.signal().is_some_and(|signal| ![1, 2, 9, 15].contains(&signal))
}

/// Makes `to` a link to the folder `from`.
pub fn join(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(std::path::absolute(from)?, to)
}

/// Where the link `path` leads.
pub fn joined(path: &Path) -> io::Result<PathBuf> {
    let target = fs::read_link(path)?;
    Ok(path.parent().map(|folder| folder.join(&target)).unwrap_or(target))
}

/// The file `name` in `folder`, whatever the case of its letters; first the one named just so.
pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let file = folder.join(name);
    if file.is_file() {
        return Some(file);
    }
    let small = name.to_lowercase();
    let inside = fs::read_dir(folder).ok()?.flatten();
    let same = inside.filter(|entry| entry.file_name().to_string_lossy().to_lowercase() == small);
    same.map(|entry| entry.path()).find(|file| file.is_file())
}

/// `path` as it is compared with others.
pub fn alike(path: &Path) -> PathBuf {
    path.to_owned()
}

/// The bytes that are free for `folder`, which need not be there yet, when that is known.
pub fn free(folder: &Path) -> Option<u64> {
    let whole = std::path::absolute(folder).ok()?;
    let disk = whole.ancestors().find_map(|folder| rustix::fs::statvfs(folder).ok())?;
    Some(disk.f_bavail.saturating_mul(disk.f_frsize))
}

/// An open socket to Discord.
pub type Pipe = UnixStream;

/// Discord's sockets, each with a number from 0 to 9 after it. The Discord of Flathub and that of
/// the Snap store have a folder of their own.
pub fn pipes() -> Vec<String> {
    let set = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].into_iter();
    let folders = set.filter_map(|name| std::env::var(name).ok()).chain(["/tmp".to_owned()]);
    let inside = ["", "app/com.discordapp.Discord/", "snap.discord/"];
    folders.flat_map(|at| inside.map(|inside| format!("{at}/{inside}discord-ipc-"))).collect()
}

pub fn pipe(name: &str) -> io::Result<Pipe> {
    UnixStream::connect(name)
}

/// An entry of the Secret Service, which GNOME Keyring and KWallet are.
pub type Entry = keyring_core::Entry;

pub fn entry(service: &str, name: &str) -> Result<Entry, keyring_core::Error> {
    #[cfg(test)]
    if std::env::var_os("TRV_SECRETS").is_none() {
        return tests::entry(service, name);
    }
    keyring::Entry::new(service, name).map(|entry| entry.inner)
}

#[cfg(test)]
pub mod tests {
    use std::io::Read;
    use std::os::unix::net::UnixListener;
    use std::sync::Once;

    use super::*;
    use crate::play;

    /// Puts a program in `folder` that takes the game's arguments and ends.
    pub fn put_client(folder: &Path) {
        let _ = fs::remove_file(folder.join("client"));
        std::os::unix::fs::symlink("/bin/true", folder.join("client")).unwrap();
    }

    /// What `launcher.json` calls that program.
    pub const CLIENT: Option<&str> = Some("client.exe");

    /// The folder of a user's own, and what the log has in its place.
    pub fn home_folder() -> (String, String) {
        (std::env::var("HOME").unwrap(), "~".into())
    }

    /// Kept in memory alone: a build machine has no Secret Service. `TRV_SECRETS` asks the real one.
    pub fn entry(service: &str, name: &str) -> Result<Entry, keyring_core::Error> {
        static STORE: Once = Once::new();
        STORE.call_once(|| {
            keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
        });
        // As on a PC without one.
        if name.contains("nowhere") {
            return Err(keyring_core::Error::NoDefaultStore);
        }
        Entry::new(service, name)
    }

    /// A stand-in for Discord at the socket `name`, which answers as Discord does and asks for a pong
    /// before it takes a status: what it hears, line by line, `ready` first.
    pub struct Discord(mpsc::Receiver<String>);

    impl Discord {
        pub fn new(name: &str) -> Self {
            let listener = UnixListener::bind(name).unwrap();
            let (say, said) = mpsc::channel();
            say.send("ready".into()).unwrap();
            std::thread::spawn(move || {
                let (pipe, _) = listener.accept().unwrap();
                let mut to = pipe.try_clone().unwrap();
                let hear = || -> Option<String> {
                    let mut from = &pipe;
                    let mut head = [0; 8];
                    from.read_exact(&mut head).ok()?;
                    let number =
                        |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
                    let mut body = vec![0; number(4) as usize];
                    from.read_exact(&mut body).ok()?;
                    let body = String::from_utf8(body).unwrap();
                    say.send(format!("{} {body}", number(0))).ok()?;
                    Some(body)
                };
                let mut tell = |kind: u32, body: &str| {
                    let long = body.len() as u32;
                    let frame =
                        [&kind.to_le_bytes(), &long.to_le_bytes(), body.as_bytes()].concat();
                    to.write_all(&frame).ok()
                };
                let mut talk = || {
                    hear()?;
                    tell(1, r#"{"cmd":"DISPATCH","evt":"READY","nonce":null}"#)?;
                    loop {
                        let asked: serde_json::Value = serde_json::from_str(&hear()?).ok()?;
                        tell(3, r#"{"ping":1}"#)?;
                        hear()?;
                        let nonce = &asked["nonce"];
                        tell(1, &format!(r#"{{"cmd":"SET_ACTIVITY","nonce":{nonce}}}"#))?;
                    }
                };
                let _: Option<()> = talk();
                let _ = say.send("closed".into());
            });
            Self(said)
        }
    }

    impl Iterator for Discord {
        type Item = String;

        fn next(&mut self) -> Option<String> {
            self.0.recv().ok()
        }
    }

    /// Where a test may have a socket.
    pub fn pipe_name(name: &str) -> String {
        let folder = std::env::temp_dir();
        format!("{}/libretrv-test-{name}-{}-", folder.display(), std::process::id())
    }

    impl Known {
        /// A place of a test's own.
        pub fn of_test(name: &str, folder: &Path) -> Self {
            Self { entry: folder.join(name).join("a.desktop") }
        }

        pub fn is_listed(&self) -> bool {
            self.entry.exists()
        }

        pub fn end(&self) {}
    }

    #[test]
    fn the_menu_has_the_launcher() {
        let all = tempfile::tempdir().unwrap();
        let known = Known::of_test("menu", all.path());
        let home = Path::new("/home/a b/100%/$x\\y/LibreTRV-Launcher");
        known.list(home, all.path()).unwrap();
        let entry = fs::read_to_string(&known.entry).unwrap();
        let has = |line: &str| assert!(entry.lines().any(|one| one == line), "{line}\n{entry}");
        // Twice escaped: as an argument of the line, and as any text of the file.
        let exec = r#"Exec="/home/a b/100%%/\\$x\\\\y/LibreTRV-Launcher""#;
        has(&format!("{exec} --link %u"));
        has(&format!("{exec} --uninstall"));
        has(r"TryExec=/home/a b/100%/$x\\y/LibreTRV-Launcher");
        has("MimeType=x-scheme-handler/libretrv;");
        has(&format!("Icon={}", all.path().join(ICON).display()));
        assert!(image::open(all.path().join(ICON)).is_ok());
        assert!(known.list(Path::new("/a\nExec=b"), all.path()).is_err());

        known.unlist().unwrap();
        assert!(!known.is_listed() && known.unlist().is_ok());
    }

    #[test]
    fn it_speaks_as_the_session() {
        let read = |set: &[(&str, &str)]| {
            language_of(|name| {
                set.iter().find(|(known, _)| *known == name).map(|(_, said)| (*said).to_owned())
            })
        };
        assert_eq!(read(&[("LANG", "pt_BR.UTF-8")]), Language::Portuguese);
        assert_eq!(read(&[("LANG", "de_DE.UTF-8"), ("LC_ALL", "")]), Language::German);
        assert_eq!(read(&[("LANG", "de_DE"), ("LC_MESSAGES", "fr_FR@euro")]), Language::French);
        assert_eq!(read(&[("LC_MESSAGES", "ja_JP"), ("LC_ALL", "C.UTF-8")]), Language::English);
        assert_eq!(read(&[]), Language::English);
    }

    #[test]
    fn the_client_is_found_and_may_run() {
        let all = tempfile::tempdir().unwrap();
        let put = |name: &str, mode| {
            fs::write(all.path().join(name), "").unwrap();
            fs::set_permissions(all.path().join(name), Permissions::from_mode(mode)).unwrap();
        };
        let mode =
            |name: &str| fs::metadata(all.path().join(name)).unwrap().permissions().mode() & 0o777;
        put(play::EXE, 0o644);
        assert!(client(None, "Example").unwrap_err().contains("Windows"));
        let name = client(Some("OpenTRV.exe"), "Example").unwrap();
        assert_eq!(name, "OpenTRV");
        put("OpenTRV.exe", 0o644);
        assert!(program(all.path(), &name).unwrap_err().contains("OpenTRV"), "that for Windows");
        put("opentrv", 0o640);
        assert_eq!(program(all.path(), &name), Ok(all.path().join("opentrv")));
        assert_eq!(mode("opentrv"), 0o750);
        put("OpenTRV", 0o700);
        assert_eq!(program(all.path(), &name), Ok(all.path().join("OpenTRV")), "named just so");
        assert_eq!((mode("OpenTRV"), mode("OpenTRV.exe")), (0o700, 0o644));
    }

    #[test]
    fn the_new_launcher_takes_the_place_of_the_old() {
        let all = tempfile::tempdir().unwrap();
        let (exe, new) = (all.path().join(PROGRAM), all.path().join("new"));
        fs::write(&exe, "old").unwrap();
        fs::set_permissions(&exe, Permissions::from_mode(0o755)).unwrap();
        assert!(swap(&exe, &new).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        assert!(may_replace(&exe) && !may_replace(&all.path().join("none/exe")));
        private().write(true).create(true).open(&new).unwrap().write_all(b"new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::metadata(&exe).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read_dir(all.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_icons_are_drawn() {
        let system = iced::advanced::graphics::text::font_system();
        let mut system = system.write().unwrap();
        system.load_font(FONTS[0].into());
        let id = system.raw().db().faces().find_map(|face| {
            face.families.iter().any(|(name, _)| name == ICONS).then_some(face.id)
        });
        let id = id.expect("the font is taken");
        let font = system.raw().get_font(id, Default::default()).unwrap();
        for icon in [crate::view::EYE, crate::view::EYE_SHUT, "\u{e734}", "\u{e735}"] {
            let there = font.as_swash().charmap().map(icon.chars().next().unwrap());
            assert_ne!(there, 0, "{icon:?}");
        }
    }

    #[test]
    fn a_crash_is_told_from_an_ordinary_end() {
        // An end by a signal has its number, and one with a code that in the second byte.
        let ends = [11, 6, 15, 9, 0, 1 << 8].map(|end| is_crash(ExitStatus::from_raw(end)));
        assert_eq!(ends, [true, true, false, false, false, false]);
    }

    #[test]
    fn a_picture_goes_to_the_trash_with_a_note() {
        let all = tempfile::tempdir().unwrap();
        let (path, trash) = (all.path().join("a picture.png"), all.path().join("Trash"));
        for text in ["one", "two"] {
            fs::write(&path, text).unwrap();
            throw_away(&path, &trash).unwrap();
            assert!(!path.exists());
        }
        let read = |path: &str| fs::read_to_string(trash.join(path)).unwrap();
        assert_eq!(read("files/a picture.png"), "one");
        assert_eq!(read("files/a picture.png.2"), "two");
        let note = read("info/a picture.png.2.trashinfo");
        assert!(note.starts_with("[Trash Info]\nPath=/") && note.contains("/a%20picture.png\n"));
        assert!(throw_away(&path, &trash).is_err());
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 2, "no note of nothing");
    }

    #[test]
    fn others_cannot_read_the_launchers_folder() {
        let all = tempfile::tempdir().unwrap();
        let own = all.path().join("own");
        fs::create_dir(&own).unwrap();
        shut(&own);
        let ticket = own.join("ticket");
        private().write(true).create_new(true).open(&ticket).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&own), mode(&ticket)), (0o700, 0o600));
        assert!(free(&own.join("not/there")).is_some_and(|free| free > 0));
    }
}
