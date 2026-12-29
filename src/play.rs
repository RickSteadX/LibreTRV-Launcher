//! Signing in and starting the game. The server's answer to a sign-in is a ticket; the game reads
//! it from the file that `[User] Ticket` names and skips its login window.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::Agent;
use zeroize::Zeroizing;

use crate::pc;
use crate::server::{self, ServerInfo};
use crate::texts::language;

/// The game's own program, by which a folder with a game is known on every system.
pub const EXE: &str = "Trove_x64.exe";

/// Where the game is below the folders that players take for its own: Glyph's, Steam's.
const BELOW: [&str; 5] = ["", "Live", "Trove/Live", "Games/Trove/Live", "Trove/Games/Trove/Live"];

/// The game's folder in or below `folder`.
pub fn game_in(folder: &Path) -> Option<PathBuf> {
    let places =
        BELOW.iter().map(|below| if below.is_empty() { folder.into() } else { folder.join(below) });
    places.into_iter().find(|place: &PathBuf| place.join(EXE).is_file())
}

/// The version of the game that Glyph or Steam put in `folder`: `STABLE-103-475-A-340518`.
pub fn version_of(folder: &Path) -> Option<String> {
    let text = fs::read(folder.join("manifest.txt")).ok()?;
    let line = text.split(|byte| *byte == b'\n').next()?;
    let version = str::from_utf8(line).ok()?.trim().strip_prefix("version ")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (version.len() <= 60 && version.chars().all(plain)).then(|| version.to_owned())
}
const CHANNEL: &str = "131";
const TICKET_MAX: u64 = 16 * 1024;
/// The header of a refusal that asks for the account's code: `app` or `email`.
const CODE: &str = "X-LibreTRV-Code";
/// The header of a refusal that ends a kept sign-in.
const ENDED: &str = "X-LibreTRV-Ended";
const TICKET_PREFIX: &str = "sign-in-";

/// How long the ticket's file stays for a game that is slow to start.
const TICKET_STAYS: Duration = Duration::from_secs(180);

/// A sign-in for the game, good for some hours. Never shown or logged.
#[derive(Clone)]
pub struct Ticket(Zeroizing<String>);

/// What the server answers to a sign-in.
#[derive(Clone)]
pub struct SignedIn {
    pub name: String,
    /// The In-Game Name, once there is one.
    pub shown: Option<String>,
    pub ticket: Ticket,
    /// What signs in next time in place of the password, when the player keeps the sign-in.
    pub token: Option<Zeroizing<String>>,
}

#[cfg(test)]
impl SignedIn {
    pub fn made_up(name: &str, shown: Option<&str>) -> Self {
        let (name, shown) = (name.to_owned(), shown.map(str::to_owned));
        Self { name, shown, ticket: Ticket(Zeroizing::new("t".into())), token: None }
    }
}

#[derive(Deserialize)]
struct Answer {
    name: String,
    #[serde(default)]
    shown: Option<String>,
    ticket: Zeroizing<String>,
    #[serde(default)]
    token: Option<Zeroizing<String>>,
}

/// Why a sign-in failed.
#[derive(Clone)]
pub enum Refused {
    /// The server refused it.
    Told(String),
    /// The kept sign-in works no longer.
    Ended(String),
    /// The password is right and the account asks for a code too, which the server mails or an app
    /// shows.
    /// `wrong` when one was sent and refused.
    Code { mailed: bool, wrong: bool, why: String },
    /// The server did not answer as it should; the sign-in may still be good.
    Failed(String),
}

pub fn sign_in(
    agent: &Agent,
    info: &ServerInfo,
    name: &str,
    password: &str,
    code: &str,
    keep: bool,
) -> Result<SignedIn, Refused> {
    let keep = if keep { "1" } else { "0" };
    let form = [("username", name), ("password", password), ("code", code), ("keep", keep)];
    ask(agent, info, "signin", &form)
}

/// Signs in with the token of a kept sign-in.
pub fn resume(agent: &Agent, info: &ServerInfo, token: &str) -> Result<SignedIn, Refused> {
    ask(agent, info, "resume", &[("token", token)])
}

/// Tells the server to forget a kept sign-in.
pub fn sign_out(agent: &Agent, info: &ServerInfo, token: &str) {
    let _ = agent.post(url(info, "signout")).send_form([("token", token)]);
}

fn url(info: &ServerInfo, what: &str) -> String {
    format!("{}/launcher/{what}", info.login.trim_end_matches('/'))
}

/// What a server answers to a player of the Network.
pub enum Entered {
    In(SignedIn),
    /// They have no account there; `new` is `open` or `invite` when they may have a new one.
    New {
        claim: String,
        new: Option<String>,
    },
}

#[derive(Deserialize)]
struct NewHere {
    claim: String,
    new: Option<String>,
}

pub fn ask_network(
    agent: &Agent,
    info: &ServerInfo,
    what: &str,
    form: &[(&str, &str)],
) -> Result<Entered, Refused> {
    let (status, text, code, _) = post(agent, info, what, form)?;
    if status == 202 {
        let new: Option<NewHere> = serde_json::from_str(&text).ok();
        let unread = || Refused::Failed(t!("play.the_servers_answer_cannot_be_used").into());
        return new.map(|NewHere { claim, new }| Entered::New { claim, new }).ok_or_else(unread);
    }
    // 409: somebody has that account already. 410: it took too long.
    let read = read_answer(if matches!(status, 409 | 410) { 403 } else { status }, &text);
    match (read, code) {
        (Ok(signed), _) => Ok(Entered::In(signed)),
        (Err(Refused::Told(why)), Some(mailed)) => {
            Err(Refused::Code { mailed, wrong: status == 401, why })
        }
        (Err(refused), _) => Err(refused),
    }
}

/// The status, the text, whether a code that it asks for is mailed, and whether it ended a kept
/// sign-in.
type Said = (u16, Zeroizing<String>, Option<bool>, bool);

fn post(
    agent: &Agent,
    info: &ServerInfo,
    what: &str,
    form: &[(&str, &str)],
) -> Result<Said, Refused> {
    let request = agent.post(url(info, what)).header("Accept-Language", language().tag());
    let sent = request.send_form(form.iter().copied());
    let mut answer = sent.map_err(|error| Refused::Failed(server::unreachable(&error)))?;
    let status = answer.status().as_u16();
    let ended = answer.headers().contains_key(ENDED);
    let from = answer.headers().get(CODE).map(|from| from == "email");
    let body = answer.body_mut().with_config().limit(TICKET_MAX);
    let text = Zeroizing::new(body.read_to_string().unwrap_or_default());
    Ok((status, text, from, ended))
}

fn ask(
    agent: &Agent,
    info: &ServerInfo,
    what: &str,
    form: &[(&str, &str)],
) -> Result<SignedIn, Refused> {
    let (status, text, from, ended) = post(agent, info, what, form)?;
    match (read_answer(status, &text), from) {
        (Err(Refused::Told(why)), Some(mailed)) => {
            Err(Refused::Code { mailed, wrong: status == 401, why })
        }
        (Err(Refused::Told(why)), None) if ended => Err(Refused::Ended(why)),
        (answer, _) => answer,
    }
}

fn read_answer(status: u16, text: &str) -> Result<SignedIn, Refused> {
    let whole = |ticket: &str| ticket.contains("Signature:") && ticket.contains("</authTicket>");
    let told = !text.trim().is_empty() && text.len() < 300 && !text.contains('<');
    match status {
        200 => match serde_json::from_str::<Answer>(text) {
            Ok(Answer { name, shown, ticket, token }) if whole(&ticket) => {
                Ok(SignedIn { name, shown, ticket: Ticket(ticket), token })
            }
            _ => Err(Refused::Failed(t!("play.the_servers_answer_cannot_be_used").into())),
        },
        400 | 401 | 403 if told => Err(Refused::Told(text.trim().to_owned())),
        401 | 403 => Err(Refused::Told(t!("play.the_server_refused_the_sign_in").into())),
        429 if told => Err(Refused::Failed(text.trim().to_owned())),
        _ => Err(Refused::Failed(t!("play.the_server_could_not_sign_you").into())),
    }
}

enum Process {
    Own(Child),
    /// One that an earlier launcher started.
    Found(Trace),
}

/// A running game as the launcher remembers it past its own end.
#[derive(Clone, Serialize, Deserialize)]
struct Trace {
    #[serde(default)]
    server: String,
    name: String,
    id: u32,
    started: u64,
    /// The folder of its client, when that is not the game's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client: Option<PathBuf>,
}

impl Trace {
    fn of(name: &str, id: u32) -> Option<Self> {
        let (server, name) = (String::new(), name.to_owned());
        Some(Self { server, name, id, started: started(id)?, client: None })
    }

    fn runs(&self) -> bool {
        started(self.id) == Some(self.started)
    }
}

/// When the program `id` started, none when it does not run.
fn started(id: u32) -> Option<u64> {
    let id = sysinfo::Pid::from_u32(id);
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[id]), true);
    system.process(id).map(sysinfo::Process::start_time)
}

const GAMES: &str = "games.json";

/// Writes down which games run, for the next launcher.
pub fn remember<'a>(own: &Path, games: impl Iterator<Item = (&'a str, &'a Game)>) {
    let traces: Vec<Trace> = games
        .filter_map(|(server, game)| {
            let trace = match &game.process {
                Process::Own(child) => Trace::of(&game.name, child.id())?,
                Process::Found(trace) => trace.clone(),
            };
            Some(Trace { server: server.to_owned(), client: game.client.clone(), ..trace })
        })
        .collect();
    let _ = fs::write(own.join(GAMES), serde_json::to_vec(&traces).unwrap_or_default());
}

/// The games of an earlier launcher that still run, each with its server's address, which is empty
/// when that launcher knew only one.
pub fn running(own: &Path) -> Vec<(String, Game)> {
    let text = fs::read(own.join(GAMES)).unwrap_or_default();
    let traces: Vec<Trace> = serde_json::from_slice(&text).unwrap_or_default();
    let found = traces.into_iter().filter(Trace::runs).map(|trace| {
        let game = Game {
            name: trace.name.clone(),
            client: trace.client.clone(),
            process: Process::Found(trace.clone()),
            ticket: None,
            since: Instant::now().checked_sub(TICKET_STAYS).unwrap_or_else(Instant::now),
            crashed: false,
        };
        (trace.server, game)
    });
    found.collect()
}

/// A game and the account that plays it.
pub struct Game {
    pub name: String,
    /// The folder of its client, when that is not the game's.
    pub client: Option<PathBuf>,
    process: Process,
    ticket: Option<PathBuf>,
    since: Instant,
    /// The system ended the game for an error in it.
    pub crashed: bool,
}

impl Game {
    /// Whether the game still runs. The ticket's file goes once the game has had time to read it.
    pub fn runs(&mut self) -> bool {
        let runs = match &mut self.process {
            Process::Own(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(ended)) => {
                    self.crashed = pc::is_crash(ended);
                    false
                }
                Err(_) => false,
            },
            Process::Found(trace) => trace.runs(),
        };
        if !runs || self.since.elapsed() > TICKET_STAYS {
            self.forget();
        }
        runs
    }

    pub fn id(&self) -> u32 {
        match &self.process {
            Process::Own(child) => child.id(),
            Process::Found(trace) => trace.id,
        }
    }

    pub fn age(&self) -> Duration {
        self.since.elapsed()
    }

    fn forget(&mut self) {
        if let Some(path) = self.ticket.take()
            && fs::remove_file(&path).is_err()
            && path.exists()
        {
            self.ticket = Some(path);
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.forget();
    }
}

/// The name of the program that starts the game here, or why there is none.
pub fn client(info: &ServerInfo) -> Result<String, String> {
    pc::client(info.client.as_deref(), &info.name)
}

/// Starts the game in `folder` for `signed`, its files in `own`, the launcher's data folder. The
/// program is in `from` when the server hands it out by itself (`crate::client`).
pub fn start(
    folder: &Path,
    own: &Path,
    info: &ServerInfo,
    signed: &SignedIn,
    from: Option<&Path>,
) -> Result<Game, String> {
    let name = client(info)?;
    let exe = match from {
        Some(from) => pc::installed(from, &name)?,
        None => pc::program(folder, &name)?,
    };
    let failed = |error: std::io::Error| t!("play.the_game_could_not_be_started", error);
    fs::create_dir_all(own).map_err(failed)?;
    sweep(own);
    let key = match &info.public_key {
        Some(pem) => {
            // By its contents: a game that is starting may still have to read another server's.
            let hash = crate::files::hex(&Sha256::digest(pem));
            let path = own.join(format!("server-{}.pem", &hash[..16]));
            fs::write(&path, pem).map_err(failed)?;
            Some(path)
        }
        None => None,
    };
    let file = write_ticket(own, &signed.ticket).map_err(failed)?;
    let child =
        Command::new(&exe).current_dir(folder).args(arguments(info, key.as_deref(), &file)).spawn();
    match child {
        Ok(child) => Ok(Game {
            name: signed.name.clone(),
            client: from.map(Path::to_owned),
            process: Process::Own(child),
            ticket: Some(file),
            since: Instant::now(),
            crashed: false,
        }),
        Err(error) => {
            let _ = fs::remove_file(&file);
            Err(failed(error))
        }
    }
}

fn arguments(info: &ServerInfo, key: Option<&Path>, ticket: &Path) -> Vec<String> {
    let mut settings = vec![
        format!("[Auth] ServerAddress = {}", info.login),
        format!("[Auth] ChannelId = {CHANNEL}"),
        format!("[AuthServer] Address = {}", info.game),
        format!("[User] Ticket = {}", ticket.display()),
    ];
    if let Some(key) = key {
        settings.push(format!("[KeyExchange] PublicKeyFile = {}", key.display()));
    }
    settings.into_iter().flat_map(|setting| ["-C".to_owned(), setting]).collect()
}

fn write_ticket(own: &Path, ticket: &Ticket) -> std::io::Result<PathBuf> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let unique = now.unwrap_or_default().as_nanos();
    let path = own.join(format!("{TICKET_PREFIX}{}-{unique}.txt", std::process::id()));
    let mut file = pc::private().write(true).create_new(true).open(&path)?;
    file.write_all(ticket.0.as_bytes())?;
    file.sync_data()?;
    Ok(path)
}

/// Removes the tickets that a launcher closed too early left behind.
pub fn sweep(own: &Path) {
    for entry in fs::read_dir(own).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let old = entry
            .metadata()
            .and_then(|about| about.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > TICKET_STAYS));
        if old && name.to_string_lossy().starts_with(TICKET_PREFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
pub fn signed(name: &str) -> SignedIn {
    let ticket = Ticket(Zeroizing::new(String::new()));
    SignedIn { name: name.into(), shown: Some(name.into()), ticket, token: None }
}

#[cfg(test)]
impl Game {
    /// A game that this test itself plays.
    pub fn running(name: &str) -> Self {
        let trace = Trace::of(name, std::process::id()).unwrap();
        let (process, since) = (Process::Found(trace), Instant::now());
        Self { name: name.into(), client: None, process, ticket: None, since, crashed: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(public_key: Option<String>) -> ServerInfo {
        ServerInfo {
            name: "Example".into(),
            login: "https://login.example.org".into(),
            game: "play.example.org:37000".into(),
            public_key,
            files: None,
            build: "B".into(),
            version: None,
            notice: None,
            banner: None,
            banner_link: None,
            sign_up: None,
            join: None,
            make_account: None,
            network: None,
            api: None,
            account: false,
            bug_reports: false,
            theme: None,
            colours: None,
            client: None,
            client_files: None,
            client_key: None,
            discord_app: None,
            next_build: None,
            news: Vec::new(),
            banned_mods: crate::rules::Rules::default(),
        }
    }

    #[test]
    fn the_game_gets_one_setting_per_argument() {
        let given =
            arguments(&info(None), Some(Path::new("C:/a b/server.pem")), Path::new("C:/a b/t.txt"));
        let want = [
            "-C",
            "[Auth] ServerAddress = https://login.example.org",
            "-C",
            "[Auth] ChannelId = 131",
            "-C",
            "[AuthServer] Address = play.example.org:37000",
            "-C",
            "[User] Ticket = C:/a b/t.txt",
            "-C",
            "[KeyExchange] PublicKeyFile = C:/a b/server.pem",
        ];
        assert_eq!(given, want);
    }

    #[test]
    fn a_ticket_is_written_whole_and_an_old_one_swept() {
        let dir = tempfile::tempdir().unwrap();
        let ticket = Ticket(Zeroizing::new("Signature: x\n<authTicket></authTicket>".into()));
        let path = write_ticket(dir.path(), &ticket).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), *ticket.0);
        sweep(dir.path());
        assert!(path.exists(), "a new one stays");
        let old = std::time::SystemTime::now() - TICKET_STAYS * 2;
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        sweep(dir.path());
        assert!(!path.exists());
    }

    #[test]
    fn answers_are_read_and_refusals_told() {
        let ticket = "<authTicket>x</authTicket>\nSignature: y";
        let body =
            serde_json::json!({"name": "Someone", "shown": "Hero", "ticket": ticket, "token": "t"});
        let read = read_answer(200, &body.to_string()).ok().unwrap();
        assert_eq!((read.name.as_str(), read.ticket.0.as_str()), ("Someone", ticket));
        assert_eq!((read.token.unwrap().as_str(), read.shown.as_deref()), ("t", Some("Hero")));
        let told = |status, text| match read_answer(status, text) {
            Err(Refused::Told(why) | Refused::Ended(why)) => (true, why),
            Err(Refused::Failed(why) | Refused::Code { why, .. }) => (false, why),
            Ok(_) => panic!("taken"),
        };
        assert_eq!(told(401, "Sign in again."), (true, "Sign in again.".into()));
        assert!(told(403, "").0 && !told(429, "Wait.").0 && !told(503, "down").0);
        assert!(!told(200, "<html>").0 && !told(502, "<html>").0);
        assert!(!told(200, r#"{"name": "x", "ticket": "none"}"#).0);
    }

    #[test]
    fn a_missing_game_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let told = |client: Option<&str>| {
            let info = ServerInfo { client: client.map(str::to_owned), ..info(None) };
            start(dir.path(), dir.path(), &info, &signed("a"), None).err().unwrap()
        };
        let none = told(None);
        assert!(none.contains(EXE) || none.contains("Example"), "{none}");
        fs::write(dir.path().join(EXE), "").unwrap();
        assert!(told(Some("client.exe")).contains("client"));
        fs::remove_file(dir.path().join(EXE)).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn running_games_are_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut gone = Game::running("b");
        if let Process::Found(trace) = &mut gone.process {
            trace.started -= 60;
        }
        let mut there = Game::running("a");
        there.client = Some("Clients/k/1.2".into());
        remember(dir.path(), [("s", &there), ("s", &gone)].into_iter());
        let mut found = running(dir.path());
        assert_eq!((found.len(), found[0].0.as_str(), found[0].1.name.as_str()), (1, "s", "a"));
        assert!(found[0].1.runs());
        assert_eq!(found[0].1.client.as_deref(), Some(Path::new("Clients/k/1.2")));
        // As a launcher that knew one server wrote it.
        let text = fs::read_to_string(dir.path().join(GAMES)).unwrap();
        fs::write(dir.path().join(GAMES), text.replace(r#""server":"s","#, "")).unwrap();
        assert_eq!(running(dir.path())[0].0, "");
    }
}
