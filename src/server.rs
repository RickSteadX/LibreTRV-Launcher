//! What the launcher learns from the server: `launcher.json` at the address in the server file.

use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ureq::Agent;

use crate::rules::Rules;
use crate::{discord, hidden, update};

const INFO_MAX: u64 = 1024 * 1024;
const PICTURE_MAX: u64 = 8 * 1024 * 1024;
const PICTURES_MAX: usize = 10;
const POSTS_MAX: usize = 5;

/// `launcher.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// The server's name, the window's title.
    pub name: String,
    /// The address of the login site, the game's `[Auth] ServerAddress`.
    pub login: String,
    /// `host:port` of the game server, the game's `[AuthServer] Address`.
    pub game: String,
    /// The public key of the key exchange, as PEM.
    #[serde(default)]
    pub public_key: Option<String>,
    /// Where the game files are served.
    #[serde(default)]
    pub files: Option<String>,
    /// The build that the server plays.
    pub build: String,
    /// The version of the server itself, when it tells.
    #[serde(default, deserialize_with = "version")]
    pub version: Option<String>,
    #[serde(default)]
    pub notice: Option<String>,
    /// A picture, or a JSON list of pictures that take turns.
    #[serde(default)]
    pub banner: Option<String>,
    /// The page that the banner opens.
    #[serde(default)]
    pub banner_link: Option<String>,
    /// The page to make an account at, when the server takes sign-ups there.
    #[serde(default)]
    pub sign_up: Option<String>,
    /// `open` or `invite` when an account can be made in the launcher too.
    #[serde(default)]
    pub join: Option<String>,
    /// The same for a server that mails no code: a login name and a password are enough.
    #[serde(default)]
    pub make_account: Option<String>,
    /// The Network whose accounts the server takes.
    #[serde(default)]
    pub network: Option<String>,
    /// The address that `/api/v1/` of the server's public API follows. Without it there is no
    /// Home tab.
    #[serde(default)]
    pub api: Option<String>,
    /// Whether the server has its account page for the launcher too.
    #[serde(default)]
    pub account: bool,
    /// Whether the server takes bug reports (`crate::bug`).
    #[serde(default)]
    pub bug_reports: bool,
    /// The season or event that the launcher dresses for, one of [`crate::seasons::ALL`]. Without
    /// it the calendar says.
    #[serde(default)]
    pub theme: Option<String>,
    /// The program of the game's folder to start; without it the game's own.
    #[serde(default, deserialize_with = "client")]
    pub client: Option<String>,
    /// Where that program is served, when it is not among the game's files (`crate::client`).
    #[serde(default)]
    pub client_files: Option<String>,
    /// The public key of its releases, as hex.
    #[serde(default)]
    pub client_key: Option<String>,
    /// The server's own colours for the launcher.
    #[serde(default, deserialize_with = "colours")]
    pub colours: Option<Colours>,
    /// The application id that Discord shows the server under. Without it there is no status.
    #[serde(default, deserialize_with = "discord_app")]
    pub discord_app: Option<String>,
    /// The build that the server moves to, to download ahead (`crate::ahead`).
    #[serde(default, deserialize_with = "next_build")]
    pub next_build: Option<String>,
    /// The last posts on the server's website.
    #[serde(default, deserialize_with = "posts")]
    pub news: Vec<Post>,
    /// The mods that nobody may play with here.
    #[serde(default, skip_serializing)]
    pub banned_mods: Rules,
}

/// A post on the server's website.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub title: String,
    /// `patch_notes`, or anything else for news.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub posted_at: Option<String>,
    /// Its page.
    pub url: String,
}

/// A post that cannot be read or opened is left out.
fn posts<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Post>, D::Error> {
    let serde_json::Value::Array(all) = serde_json::Value::deserialize(from)? else {
        return Ok(Vec::new());
    };
    let read = all.into_iter().filter_map(|post| serde_json::from_value(post).ok());
    Ok(read.filter(|post: &Post| secure(&post.url).is_ok()).take(POSTS_MAX).collect())
}

/// Anything that is no application id is as good as none.
fn discord_app<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let app = serde_json::Value::deserialize(from)?;
    Ok(app.as_str().filter(|app| discord::is_app(app)).map(str::to_owned))
}

/// Anything that is no name of a build is as good as none.
/// A version that cannot be shown in a line is left out.
fn version<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c);
    let version = serde_json::Value::deserialize(from)?;
    let fits = |v: &&str| (1..=40).contains(&v.len()) && v.chars().all(plain);
    Ok(version.as_str().filter(fits).map(str::to_owned))
}

fn next_build<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let is_build =
        |build: &&str| !build.is_empty() && !build.starts_with('.') && build.chars().all(plain);
    let build = serde_json::Value::deserialize(from)?;
    Ok(build.as_str().filter(is_build).map(str::to_owned))
}

/// Only a program right in the game's folder.
fn client<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let client = serde_json::Value::deserialize(from)?;
    let fits = |name: &&str| {
        let stem = name.strip_suffix(".exe").unwrap_or_default();
        (1..=60).contains(&stem.len()) && !stem.starts_with('.') && stem.chars().all(plain)
    };
    Ok(client.as_str().filter(fits).map(str::to_owned))
}

/// The accent and the main colour that a server picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Colours {
    #[serde(serialize_with = "written")]
    pub accent: u32,
    #[serde(serialize_with = "written")]
    pub main: u32,
}

fn written<S: Serializer>(colour: &u32, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&format!("#{colour:06x}"))
}

/// Colours that cannot be read are none.
fn colours<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Colours>, D::Error> {
    let given = serde_json::Value::deserialize(from)?;
    let read = |name: &str| {
        let digits = given[name].as_str()?.strip_prefix('#')?;
        let plain = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        plain.then(|| u32::from_str_radix(digits, 16).ok())?
    };
    Ok(read("accent").zip(read("main")).map(|(accent, main)| Colours { accent, main }))
}

impl ServerInfo {
    /// Whether an account is made for an invite code alone.
    pub fn wants_invite(&self) -> bool {
        self.join.as_ref().or(self.make_account.as_ref()).is_some_and(|how| how == "invite")
    }

    /// Whether an account can be made in the launcher.
    pub fn makes_accounts(&self) -> bool {
        self.join.is_some() || self.make_account.is_some()
    }

    /// Refuses values that would reach the game's command line as more than one setting, and
    /// addresses that are not HTTPS.
    fn check(self) -> Result<Self, String> {
        let one_line = |value: &str| !value.is_empty() && !value.contains(['"', '\r', '\n', '\0']);
        if !one_line(&self.game) || !one_line(&self.build) || self.build.contains(['/', '\\']) {
            return Err(t!("server.the_server_sent_details_that_this").into());
        }
        // A client of its own needs a name to start it by and a key to know it by.
        let known = self.client.is_some() && self.client_key.as_deref().is_some_and(update::is_key);
        if self.client_files.is_some() && !known {
            return Err(t!("server.the_server_sent_details_that_this").into());
        }
        secure(&self.login)?;
        let others = [
            &self.files,
            &self.client_files,
            &self.banner,
            &self.banner_link,
            &self.sign_up,
            &self.api,
        ];
        for url in others.into_iter().flatten() {
            secure(url)?;
        }
        Ok(self)
    }
}

/// `url` when it is HTTPS, or HTTP to this PC.
pub fn secure(url: &str) -> Result<&str, String> {
    let local = |rest: &str| {
        let host = rest.split(['/', ':']).next().unwrap_or_default();
        matches!(host, "localhost" | "127.0.0.1")
    };
    let clean = !url.contains(|c: char| c.is_control() || c.is_whitespace() || c == '"');
    let fits = match url.split_once("://") {
        Some(("https", rest)) => !rest.is_empty(),
        Some(("http", rest)) => local(rest),
        _ => false,
    };
    if clean && fits { Ok(url) } else { Err(t!("server.is_not_an_https_address", url)) }
}

/// The address typed or kept in the server file, with `https://` put in front when it has no
/// scheme.
pub fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_end_matches('/');
    let url = if typed.contains("://") { typed.to_owned() } else { format!("https://{typed}") };
    secure(&url).map(str::to_owned)
}

/// The client for everything the launcher asks for. It follows no redirect, so a password goes to
/// the address in the server file alone.
pub fn agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(concat!("LibreTRV-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn info(agent: &Agent, server: &str) -> Result<ServerInfo, String> {
    let bytes = get(agent, &format!("{server}/launcher.json"), INFO_MAX)?;
    let info: ServerInfo = serde_json::from_slice(&bytes)
        .map_err(|_| t!("server.the_address_answered_but_not_as").to_owned())?;
    info.check()
}

/// The banner's pictures: `url`'s own, or those that it lists. One that cannot be had is left out.
pub fn pictures(agent: &Agent, url: &str) -> Vec<Vec<u8>> {
    let Ok(bytes) = get(agent, url, PICTURE_MAX) else { return Vec::new() };
    match listed(&bytes) {
        Some(urls) => urls.iter().filter_map(|url| get(agent, url, PICTURE_MAX).ok()).collect(),
        None => vec![bytes],
    }
}

/// The addresses in a list of pictures, none when `bytes` are not one.
fn listed(bytes: &[u8]) -> Option<Vec<String>> {
    let mut urls: Vec<String> = serde_json::from_slice(bytes).ok()?;
    urls.retain(|url| secure(url).is_ok());
    urls.truncate(PICTURES_MAX);
    Some(urls)
}

pub fn get(agent: &Agent, url: &str, most: u64) -> Result<Vec<u8>, String> {
    let found = found(agent, url, most)?;
    found.ok_or_else(not_there)
}

/// What [`get`] says when nothing is at the address.
pub fn not_there() -> String {
    t!("server.the_server_answered_with_error", status = 404)
}

/// What is at `url`, none when nothing is there.
pub fn found(agent: &Agent, url: &str, most: u64) -> Result<Option<Vec<u8>>, String> {
    let mut answer = agent.get(url).call().map_err(|error| unreachable(&error))?;
    if answer.status() == 404 {
        return Ok(None);
    }
    if answer.status() != 200 {
        return Err(t!("server.the_server_answered_with_error", status = answer.status().as_u16()));
    }
    let body = answer.body_mut().with_config().limit(most);
    body.read_to_vec().map(Some).map_err(|error| unreachable(&error))
}

pub fn unreachable(error: &ureq::Error) -> String {
    use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
    match error {
        Io(_) | Timeout(_) | HostNotFound | ConnectionFailed => {
            t!("server.the_server_cannot_be_reached_check").to_owned()
        }
        other => {
            t!("server.the_server_cannot_be_reached", other = hidden::clean(&other.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_pictures_keeps_the_secure_ones() {
        let list = br#"["https://example.org/a.webp", "http://example.org/b.webp"]"#;
        assert_eq!(listed(list), Some(vec!["https://example.org/a.webp".to_owned()]));
        assert_eq!(listed(b"\x89PNG"), None);
    }

    fn sample() -> ServerInfo {
        ServerInfo {
            name: "Example".into(),
            login: "https://login.example.org".into(),
            game: "play.example.org:37000".into(),
            public_key: None,
            files: Some("https://files.example.org".into()),
            build: "STABLE-1-2-A-3".into(),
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
            banned_mods: Rules::default(),
        }
    }

    #[test]
    fn a_version_is_one_short_word() {
        let version = |value: &str| {
            let text = format!(
                r#"{{"name":"a","login":"https://example.org","game":"a:1","build":"X","version":{value}}}"#
            );
            serde_json::from_str::<ServerInfo>(&text).unwrap().version
        };
        assert_eq!(version(r#""0.1.0+cfb31f70""#).as_deref(), Some("0.1.0+cfb31f70"));
        for bad in ["\"\"", "\"a b\"", "7", "null", &format!("\"{}\"", "1".repeat(41))] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn takes_https_and_this_pc_alone() {
        for good in ["https://example.org", "http://127.0.0.1:8791/x", "http://localhost"] {
            assert!(secure(good).is_ok(), "{good}");
        }
        let bad = [
            "http://example.org",
            "http://localhost.example.org",
            "https://",
            "file:///c:/x",
            "https://a b",
            "https://a\"b",
            "example.org",
            "",
        ];
        for bad in bad {
            assert!(secure(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn typed_addresses_get_a_scheme() {
        assert_eq!(address(" example.org/ ").unwrap(), "https://example.org");
        assert_eq!(address("https://example.org").unwrap(), "https://example.org");
        assert!(address("http://example.org").is_err());
        assert!(address("").is_err());
    }

    #[test]
    fn a_wrong_rule_leaves_the_server_usable() {
        let text = |rules: &str| {
            format!(
                r#"{{"name":"a","login":"https://example.org","game":"a:1","build":"X"{rules}}}"#
            )
        };
        let read = |rules: &str| serde_json::from_str::<ServerInfo>(&text(rules)).unwrap();
        assert_eq!(read("").banned_mods, Rules::default());
        let some = read(r#","banned_mods":[7,{"name":"Hat","path":"ui/a"}]"#).banned_mods;
        assert_eq!((some.all.len(), some.ignored), (1, 1));
        assert_eq!(read(r#","banned_mods":"none""#).banned_mods.ignored, 1);
        assert_eq!(read(r#","discord_app":12"#).discord_app, None);
        let app = read(r#","discord_app":"123456789012345678""#).discord_app;
        assert_eq!(app.as_deref(), Some("123456789012345678"));
        let next = |json: &str| read(&format!(r#","next_build":{json}"#)).next_build;
        assert_eq!(next(r#""LIVE-2-A.3""#).as_deref(), Some("LIVE-2-A.3"));
        let client = |name: &str| read(&format!(r#","client":"{name}""#)).client;
        assert_eq!(client("new-client.exe").as_deref(), Some("new-client.exe"));
        for bad in ["../a.exe", "a/b.exe", ".exe", "cmd", "a.bat", "c:a.exe", ""] {
            assert_eq!(client(bad), None, "{bad}");
        }
        let news = read(
            r#","news":[7,{"title":"a","url":"file:///c:/x"},{"title":"b","url":"https://example.org/news/1"}]"#,
        );
        assert_eq!(news.news.iter().map(|post| post.title.as_str()).collect::<Vec<_>>(), ["b"]);
        assert!(read(r#","news":"none""#).news.is_empty());
        for bad in ["7", "null", r#""../x""#, r#""""#, r#"".x""#, r#""a b""#] {
            assert_eq!(next(bad), None, "{bad}");
        }
    }

    #[test]
    fn refuses_details_that_smuggle_a_setting() {
        assert!(sample().check().is_ok());
        let quoted = ServerInfo { game: "a:1\" -C \"[X] y = z".into(), ..sample() };
        assert!(quoted.check().is_err());
        let climbing = ServerInfo { build: "../x".into(), ..sample() };
        assert!(climbing.check().is_err());
        let plain = ServerInfo { files: Some("http://example.org".into()), ..sample() };
        assert!(plain.check().is_err());
    }

    #[test]
    fn a_client_of_its_own_needs_a_name_and_a_key() {
        const KEY: &str = "a563297690061eb754c062833cddd53a0f5cbd9249e5cd3ff7072aeda2649c86";
        let with = |files: &str, name: Option<&str>, key: Option<&str>| {
            let own = |text: &str| Some(text.to_owned());
            let info = ServerInfo {
                client: name.and_then(own),
                client_files: own(files),
                client_key: key.and_then(own),
                ..sample()
            };
            info.check().is_ok()
        };
        let (at, name) = ("https://files.example.org/opentrv", Some("opentrv.exe"));
        assert!(with(at, name, Some(KEY)) && with(at, name, Some(&KEY.to_uppercase())));
        assert!(!with(at, None, Some(KEY)) && !with(at, name, None));
        assert!(!with(at, name, Some("abc")) && !with(at, name, Some(&"0".repeat(63))));
        assert!(!with("http://files.example.org", name, Some(KEY)));
    }
}
