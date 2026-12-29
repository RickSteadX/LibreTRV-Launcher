//! Windows: the registry, Explorer, and small jobs that PowerShell does.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use iced::Rectangle;
use iced::window::settings::PlatformSpecific;
pub use keyring::Entry;
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::texts::{LATIN, Language};
use crate::{VERSION, install, link, play, uninstall};

pub const SYSTEM: &str = "Windows";

/// The launcher's file.
pub const PROGRAM: &str = "LibreTRV-Launcher.exe";

/// What the launcher for this system has after its name, where the updates are.
pub fn kind() -> String {
    String::new()
}

/// Whether a program may place windows here, its own and those of others.
pub const PLACES: bool = true;

/// Whether two names that differ only in the case of their letters are two files.
pub const CASE: bool = false;

/// How the game names a screenshot, with a 0 for each digit.
pub const SHOT: &str = "0000-00-00 000000";

/// The folders that the log has under another name, by what holds them.
pub const FOLDERS: [(&str, &str); 2] =
    [("LOCALAPPDATA", "%LOCALAPPDATA%"), ("USERPROFILE", "%USERPROFILE%")];

/// What stands before a user's name in a path.
pub const HOMES: &[&str] = &["users\\", "users/"];

pub const FONT: &str = "Segoe UI";
/// The font of the stars and eyes.
pub const ICONS: &str = "Segoe MDL2 Assets";
/// The fonts that the launcher brings along for this system alone.
pub const FONTS: &[&[u8]] = &[];

/// What only this system has in the launcher's own folder.
pub const FILES: &[&str] = &[];

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs `script` with `given` in its environment, and returns what it wrote.
fn powershell(script: &str, given: &[(&str, &OsStr)]) -> Result<String, String> {
    let answer = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .envs(given.iter().copied())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| t!("pc.windows_powershell_did_not_start", error))?;
    if answer.status.success() {
        return Ok(String::from_utf8_lossy(&answer.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&answer.stderr);
    Err(why.lines().next().unwrap_or(t!("pc.powershell_failed")).trim().to_owned())
}

/// The folder in the user's local data, which other users of the PC cannot read.
pub fn own_folder() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("LibreTRV-Launcher")
}

/// Keeps the launcher's folder from other users, which its place does here.
pub fn shut(_own: &Path) {}

/// How a file is opened that other users may not read, which its folder sees to here.
pub fn private() -> OpenOptions {
    OpenOptions::new()
}

pub fn arguments() -> impl Iterator<Item = OsString> {
    std::env::args_os().skip(1)
}

/// The names of the user and the PC, which stay out of what is sent.
pub fn names() -> Vec<String> {
    // The folder's name is often not the user's.
    let folder = std::env::var("USERPROFILE").unwrap_or_default();
    let folder = folder.rsplit(['\\', '/']).find(|part| !part.is_empty()).map(str::to_owned);
    let own = ["USERNAME", "COMPUTERNAME"].into_iter().filter_map(|name| std::env::var(name).ok());
    own.chain(folder).collect()
}

/// The language that Windows shows itself in: the one its user chose, or else the one it was
/// installed with.
pub fn language() -> Language {
    let chosen = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Control Panel\Desktop")
        .and_then(|key| key.get_value::<Vec<String>, _>("PreferredUILanguages"));
    if let Some(tag) = chosen.ok().as_ref().and_then(|tags| tags.first()) {
        return Language::of_tag(tag);
    }
    let first = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Nls\Language")
        .and_then(|key| key.get_value::<String, _>("InstallLanguage"));
    let number = first.ok().and_then(|number| u32::from_str_radix(&number, 16).ok());
    number.map_or(Language::English, of_number)
}

/// The language of a Windows language number, whose low ten bits are the language.
fn of_number(number: u32) -> Language {
    match number & 0x3ff {
        0x04 => Language::Chinese,
        0x07 => Language::German,
        0x0a => Language::Spanish,
        0x0c => Language::French,
        0x11 => Language::Japanese,
        0x12 => Language::Korean,
        0x16 => Language::Portuguese,
        0x19 => Language::Russian,
        0x1e => Language::Thai,
        _ => Language::English,
    }
}

/// The font of Windows that draws `language` as its readers expect.
pub fn font(language: Language) -> &'static str {
    match language {
        Language::Russian => "Segoe UI",
        Language::Japanese => "Yu Gothic UI",
        Language::Korean => "Malgun Gothic",
        Language::Thai => "Leelawadee UI",
        Language::Chinese => "Microsoft YaHei UI",
        _ => LATIN,
    }
}

pub fn window() -> PlatformSpecific {
    PlatformSpecific::default()
}

/// Whether Windows shows apps in light colours.
pub fn is_light() -> bool {
    let place = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(place)
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"));
    light.is_ok_and(|light| light == 1)
}

/// Whether "Animation effects" is off in Windows' settings.
pub fn reduces_motion() -> bool {
    let mask = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Control Panel\Desktop")
        .and_then(|key| key.get_raw_value("UserPreferencesMask"));
    mask.is_ok_and(|mask| !animates(&mask.bytes))
}

/// Bit 33 of the mask is `SPI_GETCLIENTAREAANIMATION`.
fn animates(mask: &[u8]) -> bool {
    mask.get(4).is_none_or(|byte| byte & 0b10 != 0)
}

/// The parts of the screens that windows may use, the first screen's first.
pub fn screens() -> Result<Vec<Rectangle>, String> {
    let said = powershell(
        "Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Screen]::AllScreens | Sort-Object { -not $_.Primary } | ForEach-Object {
  $area = $_.WorkingArea
  \"$($area.X) $($area.Y) $($area.Width) $($area.Height)\"
}",
        &[],
    )?;
    Ok(said.lines().filter_map(screen).collect())
}

fn screen(line: &str) -> Option<Rectangle> {
    let numbers: Vec<f32> = line.split_whitespace().map_while(|part| part.parse().ok()).collect();
    let [x, y, width, height] = numbers.try_into().ok()?;
    Some(Rectangle { x, y, width, height })
}

/// Gives the first window of each of the programs `ids` its part of the first screen, and waits a
/// minute for the ones that have none yet. Windows are only moved, never brought to the front.
pub fn arrange(ids: &[u32]) -> Result<(), String> {
    let screen = *screens()?.first().ok_or(t!("pc.windows_names_no_screen"))?;
    let windows = ids.iter().zip(grid(ids.len(), screen));
    let places =
        windows.map(|(id, at)| format!("{id} {} {} {} {}", at.x, at.y, at.width, at.height));
    let places = places.collect::<Vec<_>>().join("|");
    powershell(ARRANGE, &[("TRV_WINDOWS", places.as_ref())]).map(drop)
}

const ARRANGE: &str = r#"$ErrorActionPreference = 'Stop'
Add-Type -Namespace Trv -Name Win -MemberDefinition '
[DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int how);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint how);'
$left = @($env:TRV_WINDOWS -split '\|')
$until = (Get-Date).AddSeconds(60)
while ($left.Count -and (Get-Date) -lt $until) {
  $left = @(foreach ($one in $left) {
    $id, $x, $y, $width, $height = $one -split ' '
    $program = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $program) { continue }
    $window = $program.MainWindowHandle
    if ($window -eq [IntPtr]::Zero) { $one; continue }
    [void][Trv.Win]::ShowWindowAsync($window, 9)
    Start-Sleep -Milliseconds 200
    [void][Trv.Win]::SetWindowPos($window, [IntPtr]::Zero, $x, $y, $width, $height, 0x14)
  })
  if ($left.Count) { Start-Sleep -Milliseconds 500 }
}"#;

/// `screen` in as many parts as there are windows, in rows that are as square as they can be.
fn grid(windows: usize, screen: Rectangle) -> Vec<Rectangle> {
    let columns = (1..).find(|columns| columns * columns >= windows).unwrap_or(1).max(1);
    let rows = windows.div_ceil(columns).max(1);
    let (width, height) = (screen.width / columns as f32, screen.height / rows as f32);
    let place = |n: usize| Rectangle {
        x: (screen.x + (n % columns) as f32 * width).round(),
        y: (screen.y + (n / columns) as f32 * height).round(),
        width: width.floor(),
        height: height.floor(),
    };
    (0..windows).map(place).collect()
}

/// Hands `arguments` to Windows' Explorer.
fn explorer(arguments: &[&OsStr]) -> Result<(), String> {
    let started = Command::new("explorer.exe").args(arguments).spawn();
    started.map(drop).map_err(|error| t!("shots.explorer_did_not_start", error))
}

/// Opens a web address in the browser, or a file in the program for its kind.
pub fn open(what: &OsStr) -> Result<(), String> {
    explorer(&[what])
}

/// Shows the file `path` in its folder.
pub fn show(path: &Path) -> Result<(), String> {
    explorer(&[OsStr::new("/select,"), path.as_os_str()])
}

/// Where the game saves its screenshots: the user's documents, wherever Windows has them.
pub fn shots() -> Option<PathBuf> {
    Some(dirs::document_dir()?.join("Trove"))
}

/// Makes `$data`: the picture itself, and its file for programs that take files.
const DATA: &str = "$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$data = New-Object System.Windows.Forms.DataObject
$data.SetImage([Drawing.Image]::FromFile($env:TRV_PICTURE))
$files = New-Object System.Collections.Specialized.StringCollection
[void]$files.Add($env:TRV_PICTURE)
$data.SetFileDropList($files)
";
const COPY: &str = "[Windows.Forms.Clipboard]::SetDataObject($data, $true, 10, 100)";

/// Windows asks first where there is no recycle bin.
const RECYCLE: &str = "$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName Microsoft.VisualBasic
[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($env:TRV_PICTURE, 'AllDialogs', 'SendToRecycleBin', 'DoNothing')";

fn with(path: &Path, script: &str) -> Result<String, String> {
    powershell(script, &[("TRV_PICTURE", path.as_os_str())])
}

pub fn copy_picture(path: &Path) -> Result<(), String> {
    with(path, &format!("{DATA}{COPY}")).map(drop)
}

/// Puts `path` in the recycle bin. It is still there when the player says no.
pub fn recycle(path: &Path) -> Result<(), String> {
    with(path, RECYCLE).map(drop)
}

/// Where Windows lists the apps of this user alone, which needs no admin rights.
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LibreTRV-Launcher";

/// Where Windows looks up the scheme of the links for this user alone.
const CLASS: &str = r"Software\Classes\libretrv";
const COMMAND: &str = r"shell\open\command";

/// Opens the shortcut `TRV_TITLE` to `TRV_EXE` in each of `TRV_PLACES`: names of Windows' folders, or
/// paths.
const EACH_SHORTCUT: &str = "$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
foreach ($place in ($env:TRV_PLACES -split '\\|' | Where-Object { $_ })) {
  if (-not [IO.Path]::IsPathRooted($place)) { $place = [Environment]::GetFolderPath($place) }
  $path = Join-Path $place ($env:TRV_TITLE + '.lnk')
  $link = $shell.CreateShortcut($path)
  $ours = (Test-Path -LiteralPath $path) -and $env:TRV_EXE, $env:TRV_LONG -contains $link.TargetPath
";

const MAKE: &str = "  $link.TargetPath = $env:TRV_EXE
  $link.WorkingDirectory = Split-Path $env:TRV_EXE
  $link.Save()
}";

const REMOVE: &str = "  if ($ours) { Remove-Item -LiteralPath $path }
}";

/// Where the player finds the launcher outside of it.
pub struct Known {
    /// The key among the installed apps.
    apps: String,
    /// The key of the links' scheme.
    links: String,
    /// The folders of the shortcuts, parted by `|`.
    places: String,
}

impl Known {
    pub fn new() -> Self {
        // The desktop and the Start menu, as Windows calls them.
        Self { apps: APPS.into(), links: CLASS.into(), places: "Desktop|Programs".into() }
    }

    /// Puts the installed launcher, `home`, in Windows' list of apps.
    pub fn list(&self, home: &Path, _own: &Path) -> io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&self.apps)?;
        let exe = home.display().to_string();
        key.set_value("DisplayName", &install::TITLE)?;
        key.set_value("DisplayVersion", &VERSION)?;
        key.set_value("DisplayIcon", &exe)?;
        key.set_value("Publisher", &"LibreTRV")?;
        key.set_value("InstallLocation", &home.parent().unwrap_or(home).display().to_string())?;
        key.set_value("UninstallString", &format!("\"{exe}\" {}", uninstall::ASKED))?;
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)
    }

    /// Lets Windows open the links with the installed launcher, `home`.
    pub fn open_links(&self, home: &Path) -> io::Result<()> {
        let (class, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&self.links)?;
        class.set_value("", &format!("URL:{}", install::TITLE))?;
        class.set_value("URL Protocol", &"")?;
        class.create_subkey(COMMAND)?.0.set_value("", &command(home))
    }

    /// Ends that, unless another program has taken the links over.
    fn end_links(&self, home: &Path) -> io::Result<()> {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let opens = user.open_subkey(format!(r"{}\{COMMAND}", self.links));
        let opens = opens.and_then(|key| key.get_value::<String, _>(""));
        if opens.is_ok_and(|opens| opens == command(home)) {
            return user.delete_subkey_all(&self.links);
        }
        Ok(())
    }

    pub fn make_shortcuts(&self, home: &Path) {
        let _ = self.each_shortcut(MAKE, home);
    }

    fn each_shortcut(&self, job: &str, home: &Path) -> Result<(), String> {
        // Windows writes a short folder name such as RUNNER~1 out in the shortcut.
        let long = home.canonicalize().unwrap_or_else(|_| home.to_owned());
        let long = long.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
        let given = [
            ("TRV_EXE", home.as_os_str()),
            ("TRV_LONG", long.as_ref()),
            ("TRV_PLACES", self.places.as_ref()),
            ("TRV_TITLE", install::TITLE.as_ref()),
        ];
        powershell(&format!("{EACH_SHORTCUT}{job}"), &given).map(drop)
    }

    /// Removes the shortcuts to `home`, and no other of the same name, and stops opening links.
    pub fn leave(&self, home: &Path) -> Result<(), String> {
        self.each_shortcut(REMOVE, home)
            .map_err(|why| t!("install.the_shortcuts_could_not_be_removed", why))?;
        self.end_links(home).map_err(|error| t!("link.links_could_not_be_removed", error))
    }

    /// Takes the launcher out of Windows' list of apps.
    pub fn unlist(&self) -> Result<(), String> {
        match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.apps) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(t!("uninstall.windows_list_of_apps_could_not", error))
            }
            _ => Ok(()),
        }
    }
}

fn command(home: &Path) -> String {
    format!("\"{}\" {} \"%1\"", home.display(), link::ASKED)
}

/// This program's file.
pub fn exe() -> io::Result<PathBuf> {
    std::env::current_exe()
}

/// Where the launcher belongs: in its own folder, `own`, where it installs itself.
pub fn home(own: &Path) -> PathBuf {
    own.join(PROGRAM)
}

/// Removes the program `home` once the process `id` has ended, and its folder if that is then empty.
pub fn remove_program(home: &Path, own: &Path, id: u32) -> io::Result<()> {
    let script = "Wait-Process -Id $env:TRV_ID -Timeout 60 -ErrorAction SilentlyContinue
foreach ($try in 1..40) {
  Remove-Item -LiteralPath $env:TRV_EXE -Force -ErrorAction SilentlyContinue
  if (-not (Test-Path -LiteralPath $env:TRV_EXE)) { break }
  Start-Sleep -Milliseconds 250
}
try { [IO.Directory]::Delete($env:TRV_OWN) } catch { }";
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TRV_ID", id.to_string())
        .env("TRV_EXE", home)
        .env("TRV_OWN", own)
        // A folder that a process is in cannot be removed.
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

/// Tells the player something without the launcher's window.
pub fn tell(level: MessageLevel, words: &str) {
    MessageDialog::new().set_title(install::TITLE).set_description(words).set_level(level).show();
}

pub fn ask(words: &str, buttons: MessageButtons) -> MessageDialogResult {
    let dialog = MessageDialog::new().set_title(install::TITLE).set_level(MessageLevel::Warning);
    dialog.set_description(words).set_buttons(buttons).show()
}

/// Whether the launcher may put another program in the place of `exe`.
pub fn may_replace(_exe: &Path) -> bool {
    true
}

const OLD_MAX: u32 = 10;

fn old_name(exe: &Path, n: u32) -> PathBuf {
    exe.with_extension(format!("old{n}"))
}

/// Puts the program `new` in the place of `exe`. Windows lets a running program be renamed, though
/// not replaced.
pub fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    let free = (0..OLD_MAX).map(|n| old_name(exe, n)).find(|old| !old.exists());
    let old = free.unwrap_or_else(|| old_name(exe, 0));
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

/// Removes the programs that [`swap`] replaced. One that still runs stays until the next start.
pub fn sweep(exe: &Path) {
    for old in (0..OLD_MAX).map(|n| old_name(exe, n)) {
        let _ = fs::remove_file(old);
    }
}

/// Where Glyph and Steam put the game unless told otherwise.
pub fn game_places() -> Vec<PathBuf> {
    let programs = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let below = ["Glyph/Games/Trove/Live", "Steam/steamapps/common/Trove/Games/Trove/Live"];
    programs.iter().flat_map(|programs| below.map(|below| programs.join(below))).collect()
}

/// The program that starts the game, by the name that the server gives it; the game's own without
/// one.
pub fn client(named: Option<&str>, _server: &str) -> Result<String, String> {
    Ok(named.unwrap_or(play::EXE).to_owned())
}

/// Where the program `name` is that starts the game in `folder`.
pub fn program(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let exe = folder.join(name);
    if exe.is_file() {
        return Ok(exe);
    }
    Err(t!("play.is_missing_in", exe = name, folder = folder.display()))
}

/// The program `name` of a client that is in a folder of its own, `folder`.
pub fn installed(folder: &Path, name: &str) -> Result<PathBuf, String> {
    program(folder, name)
}

/// Whether the game ended with a code that Windows gives for an error, such as 0xC0000005.
pub fn is_crash(ended: ExitStatus) -> bool {
    ended.code().is_some_and(|code| code as u32 >= 0xC000_0000 && code != -1)
}

/// Makes `to` a link to the folder `from`.
pub fn join(from: &Path, to: &Path) -> io::Result<()> {
    junction::create(from, to)
}

/// Where the link `path` leads.
pub fn joined(path: &Path) -> io::Result<PathBuf> {
    junction::get_target(path)
}

/// The file `name` in `folder`, whatever the case of its letters.
pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    Some(folder.join(name)).filter(|file| file.is_file())
}

/// `path` as it is compared with others.
pub fn alike(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

/// The bytes that are free for `folder`, when that is known.
pub fn free(folder: &Path) -> Option<u64> {
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    let disk = disks
        .iter()
        .filter(|disk| whole.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len());
    disk.map(sysinfo::Disk::available_space)
}

/// An open pipe to Discord.
pub type Pipe = File;

/// Discord's pipes, each with a number from 0 to 9 after it.
pub fn pipes() -> Vec<String> {
    vec![r"\\.\pipe\discord-ipc-".into()]
}

pub fn pipe(name: &str) -> io::Result<Pipe> {
    OpenOptions::new().read(true).write(true).open(name)
}

pub fn entry(service: &str, name: &str) -> Result<Entry, keyring::Error> {
    Entry::new(service, name)
}

#[cfg(test)]
pub mod tests {
    use std::io::{BufRead, BufReader, Lines};
    use std::os::windows::process::ExitStatusExt;
    use std::process::{Child, ChildStdout, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    /// Puts a program in `folder` that takes the game's arguments and ends.
    pub fn put_client(folder: &Path) {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let exe = folder.join(play::EXE);
        let _ = fs::remove_file(&exe);
        fs::copy(system.join("System32/where.exe"), exe).unwrap();
    }

    /// What `launcher.json` calls that program.
    pub const CLIENT: Option<&str> = None;

    /// The folder of a user's own, which the log has under another name.
    pub fn home_folder() -> (String, String) {
        (std::env::var("USERPROFILE").unwrap(), "%USERPROFILE%".into())
    }

    /// A pipe that answers as Discord does, asks for a pong before it takes a status, and writes
    /// down what it hears.
    const STAND_IN: &str = r#"
$ErrorActionPreference = 'Stop'
$pipe = New-Object IO.Pipes.NamedPipeServerStream($env:TRV_PIPE, 'InOut', 1)
[Console]::Out.WriteLine('ready')
$pipe.WaitForConnection()
$from = New-Object IO.BinaryReader($pipe)
$to = New-Object IO.BinaryWriter($pipe)
function Hear {
  $kind = $from.ReadUInt32()
  $body = [Text.Encoding]::UTF8.GetString($from.ReadBytes($from.ReadUInt32()))
  [Console]::Out.WriteLine("$kind $body")
  $body
}
function Say($kind, $body) {
  $bytes = [Text.Encoding]::UTF8.GetBytes($body)
  $to.Write([uint32]$kind); $to.Write([uint32]$bytes.Length); $to.Write($bytes); $to.Flush()
}
try {
  Hear | Out-Null
  Say 1 '{"cmd":"DISPATCH","evt":"READY","nonce":null}'
  while ($true) {
    $asked = Hear | ConvertFrom-Json
    Say 3 '{"ping":1}'
    Hear | Out-Null
    Say 1 ('{"cmd":"SET_ACTIVITY","nonce":"' + $asked.nonce + '"}')
  }
} catch [IO.EndOfStreamException] { [Console]::Out.WriteLine('closed') }
"#;

    /// A stand-in for Discord at the pipe `name`: the lines that it says, `ready` first.
    pub struct Discord(Child, Lines<BufReader<ChildStdout>>);

    impl Discord {
        pub fn new(name: &str) -> Self {
            let mut child = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", STAND_IN])
                .env("TRV_PIPE", name.trim_start_matches(r"\\.\pipe\"))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let said = BufReader::new(child.stdout.take().unwrap()).lines();
            Self(child, said)
        }
    }

    impl Iterator for Discord {
        type Item = String;

        fn next(&mut self) -> Option<String> {
            self.1.next()?.ok()
        }
    }

    impl Drop for Discord {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Where a test may have a pipe.
    pub fn pipe_name(name: &str) -> String {
        format!(r"\\.\pipe\libretrv-test-{name}-{}-", std::process::id())
    }

    impl Known {
        /// Places of a test's own, which go at the end.
        pub fn of_test(name: &str, places: &Path) -> Self {
            let key = |what| {
                let id = std::process::id();
                format!(r"Software\LibreTRV Launcher tests\{name} {what} {id}")
            };
            Self { apps: key("apps"), links: key("links"), places: places.display().to_string() }
        }

        fn open(&self, key: &str) -> Option<RegKey> {
            RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()
        }

        pub fn is_listed(&self) -> bool {
            self.open(&self.apps).is_some()
        }

        pub fn end(&self) {
            let user = RegKey::predef(HKEY_CURRENT_USER);
            let _ = user.delete_subkey_all(&self.apps);
            let _ = user.delete_subkey_all(&self.links);
            // The one above goes with the last test: it is not removed while it has others.
            let _ = user.delete_subkey(r"Software\LibreTRV Launcher tests");
        }
    }

    fn inside(folder: &Path) -> Vec<String> {
        let inside = fs::read_dir(folder).unwrap().flatten();
        inside.map(|entry| entry.file_name().into_string().unwrap()).collect()
    }

    #[test]
    fn windows_lists_the_launcher() {
        let known = Known::of_test("list", Path::new(""));
        known.list(Path::new(r"C:\A b\LibreTRV-Launcher.exe"), Path::new("")).unwrap();
        let read = |name| known.open(&known.apps).unwrap().get_value::<String, _>(name).unwrap();
        assert_eq!(read("UninstallString"), r#""C:\A b\LibreTRV-Launcher.exe" --uninstall"#);
        assert_eq!(
            (read("DisplayVersion").as_str(), read("InstallLocation").as_str()),
            (VERSION, r"C:\A b")
        );
        known.unlist().unwrap();
        assert!(!known.is_listed());
        known.end();
    }

    #[test]
    fn links_are_opened_until_another_program_takes_them() {
        let known = Known::of_test("links", Path::new(""));
        let exe = Path::new(r"C:\A b\LibreTRV-Launcher.exe");
        known.open_links(exe).unwrap();
        let class = known.open(&known.links).unwrap();
        assert!(class.get_value::<String, _>("URL Protocol").is_ok());
        let opens = class.open_subkey(COMMAND).unwrap().get_value::<String, _>("").unwrap();
        assert_eq!(opens, r#""C:\A b\LibreTRV-Launcher.exe" --link "%1""#);
        known.end_links(exe).unwrap();
        assert!(known.open(&known.links).is_none());
        known.open_links(Path::new(r"C:\other.exe")).unwrap();
        known.end_links(exe).unwrap();
        assert!(known.open(&known.links).is_some(), "another program has the links now");
        known.end();
    }

    #[test]
    fn a_shortcut_to_something_else_stays() {
        let all = tempfile::tempdir().unwrap();
        let known = Known::of_test("shortcuts", all.path());
        let (ours, other) = (all.path().join(PROGRAM), all.path().join("other.exe"));
        known.make_shortcuts(&ours);
        assert_eq!(inside(all.path()), ["LibreTRV Launcher.lnk"]);
        known.leave(&ours).unwrap();
        assert!(inside(all.path()).is_empty());
        known.make_shortcuts(&other);
        known.leave(&ours).unwrap();
        assert_eq!(inside(all.path()), ["LibreTRV Launcher.lnk"]);
        known.end();
    }

    #[test]
    fn the_program_goes_once_it_has_ended() {
        let all = tempfile::tempdir().unwrap();
        let system = std::env::var_os("SystemRoot").unwrap();
        for stays in [false, true] {
            let own = all.path().join(format!("own {stays}"));
            fs::create_dir(&own).unwrap();
            let exe = own.join(PROGRAM);
            fs::copy(Path::new(&system).join("System32/ping.exe"), &exe).unwrap();
            if stays {
                fs::create_dir(own.join("Game")).unwrap();
            }
            let mut runs = Command::new(&exe)
                .args(["-n", "3", "127.0.0.1"])
                .stdout(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap();
            remove_program(&exe, &own, runs.id()).unwrap();
            runs.wait().unwrap();
            let since = Instant::now();
            while (exe.exists() || (!stays && own.exists())) && since.elapsed().as_secs() < 30 {
                std::thread::sleep(Duration::from_millis(100));
            }
            assert!(!exe.exists());
            assert_eq!(own.join("Game").exists(), stays);
            assert_eq!(own.exists(), stays);
        }
    }

    #[test]
    fn the_new_launcher_takes_the_place_of_the_old() {
        let folder = tempfile::tempdir().unwrap();
        let exe = folder.path().join("Launcher.exe");
        let new = folder.path().join("Launcher.new1");
        fs::write(&exe, "old").unwrap();
        assert!(swap(&exe, &new).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::write(&new, "new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(old_name(&exe, 0)).unwrap(), b"old");
        sweep(&exe);
        assert!(!old_name(&exe, 0).exists() && exe.exists());
    }

    #[test]
    fn an_error_is_told_from_an_ordinary_end() {
        let codes = [0xC000_0005_u32, 0xC000_0409, 0, 1, u32::MAX];
        let crashes = codes.map(|code| is_crash(ExitStatus::from_raw(code)));
        assert_eq!(crashes, [true, true, false, false, false]);
    }

    #[test]
    fn a_language_number_is_read() {
        let read = [0x0409, 0x0816, 0x0413].map(of_number);
        assert_eq!(read, [Language::English, Language::Portuguese, Language::English]);
    }

    #[test]
    fn a_copy_holds_the_picture_and_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let picture = folder.path().join("a.png");
        ::image::RgbImage::new(320, 180).save(&picture).unwrap();
        let ask = format!("{DATA}\"$($data.GetImage().Width) $($data.GetFileDropList().Count)\"");
        assert_eq!(with(&picture, &ask).unwrap().trim(), "320 1");
        assert!(with(&folder.path().join("none.png"), &ask).is_err());
    }

    #[test]
    #[ignore = "leaves a file in the recycle bin"]
    fn a_deleted_one_is_in_the_recycle_bin() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("libretrv launcher test.png");
        fs::write(&path, "a test of the launcher").unwrap();
        recycle(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn windows_share_the_screen() {
        let screen = screen("0 40 1920 1000").unwrap();
        let grid = |windows| {
            let grid = grid(windows, screen);
            grid.iter().map(|at| (at.x, at.y, at.width, at.height)).collect::<Vec<_>>()
        };
        assert_eq!(grid(1), [(0.0, 40.0, 1920.0, 1000.0)]);
        assert_eq!(grid(2), [(0.0, 40.0, 960.0, 1000.0), (960.0, 40.0, 960.0, 1000.0)]);
        assert_eq!(grid(3)[2], (0.0, 540.0, 960.0, 500.0));
        assert_eq!(grid(5)[4], (640.0, 540.0, 640.0, 500.0));
        assert!(grid(0).is_empty());
    }

    #[test]
    #[ignore = "opens two small windows for a moment"]
    fn windows_are_arranged() {
        let window = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition '
public class Quiet : System.Windows.Forms.Form { protected override bool ShowWithoutActivation { get { return true; } } }'
$form = New-Object Quiet
$form.StartPosition = 'Manual'
$form.Size = New-Object Drawing.Size 300, 200
$form.Show()
foreach ($n in 1..150) {
  [Windows.Forms.Application]::DoEvents()
  Start-Sleep -Milliseconds 100
  if ($form.Width -gt 400) { break }
}
\"$($form.Left) $($form.Top) $($form.Width) $($form.Height)\"";
        let open = || {
            Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", window])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        };
        let programs = [open(), open()];
        let ids = [programs[0].id(), programs[1].id()];
        arrange(&ids).unwrap();
        let places = grid(2, screens().unwrap()[0]);
        for (program, place) in programs.into_iter().zip(places) {
            let said = program.wait_with_output().unwrap().stdout;
            let said = String::from_utf8_lossy(&said);
            assert_eq!(said.lines().last().and_then(screen), Some(place), "{said}");
        }
    }

    #[test]
    fn windows_answers() {
        assert!(screens().unwrap().iter().all(|screen| screen.width > 100.0));
        assert!(animates(&[158, 30, 7, 128, 18, 0, 0, 0]));
        assert!(!animates(&[158, 30, 7, 128, 16, 0, 0, 0]));
        assert!(powershell("exit 3", &[]).is_err());
        assert_eq!(powershell("$env:TRV_A", &[("TRV_A", "x y".as_ref())]).unwrap().trim(), "x y");
    }
}
