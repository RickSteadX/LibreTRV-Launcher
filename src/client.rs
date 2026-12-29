//! The client that a server hands out beside the game, from a host of its own. `launcher.json` names
//! the host and the public key of the client's releases, so whoever holds the host cannot hand out a
//! program of their own. The launcher keeps the client in its own folder, by that key and the
//! release's version, and never in the game's.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use ureq::Agent;

use crate::files::{self, FileEntry, FileList, OWN, Progress};
use crate::server::{self, ServerInfo};
use crate::update;

/// The clients of all servers, in the launcher's own folder.
pub const FOLDER: &str = "Clients";

/// The list of a release as it was served, in the launcher's own folder beside its files.
const KEPT: &str = "client.json";

const LIST_MAX: u64 = 1024 * 1024;

/// For which system a release is.
fn system() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Where a server's client comes from, and who makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    base: String,
    key: String,
}

impl Source {
    /// None when the client is among the game's files.
    pub fn of(info: &ServerInfo) -> Option<Self> {
        let (base, key) = info.client_files.as_ref().zip(info.client_key.as_ref())?;
        Some(Self { base: base.trim_end_matches('/').to_owned(), key: key.to_lowercase() })
    }

    /// The folder of all versions, one for each key: servers that share a key share the client.
    fn folder(&self, own: &Path) -> PathBuf {
        own.join(FOLDER).join(self.key.get(..32).unwrap_or(&self.key))
    }

    fn list(&self, agent: &Agent) -> Result<Vec<u8>, String> {
        server::get(agent, &format!("{}/client-{}.json", self.base, system()), LIST_MAX)
    }

    /// The version that the host has now, as long as it is signed.
    pub fn version(&self, agent: &Agent) -> Option<String> {
        read(&self.list(agent).ok()?, &self.key).ok().map(|release| release.build)
    }
}

/// A client's version as something to compare: numbers with dots, `2026.12.29` or `2026.12.29.2`.
fn number(version: &str) -> Option<Vec<u32>> {
    let fits = version.len() <= 40;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let part = |part: &str| if digits(part) { part.parse().ok() } else { None };
    version.split('.').map(part).collect::<Option<Vec<u32>>>().filter(|_| fits)
}

pub fn newer(version: &str, than: &str) -> bool {
    number(version) > number(than)
}

/// What a release's signature is over: `LibreTRV-client <system> <version>`, and a line
/// `<size> <sha256> <path>` for each file, by path.
fn signed_text(system: &str, list: &FileList) -> String {
    let mut files: Vec<&FileEntry> = list.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut text = format!("LibreTRV-client {system} {}\n", list.build);
    for file in files {
        text.push_str(&format!("{} {} {}\n", file.size, file.sha256, file.path));
    }
    text
}

/// The release that `bytes` list, refused unless `key` signed it for this system.
fn read(bytes: &[u8], key: &str) -> Result<FileList, String> {
    read_for(&system(), bytes, key)
}

fn read_for(system: &str, bytes: &[u8], key: &str) -> Result<FileList, String> {
    #[derive(Deserialize)]
    struct Release {
        version: String,
        files: Vec<FileEntry>,
        #[serde(default)]
        signature: String,
    }
    let unread = || t!("client.its_list_cannot_be_read").to_owned();
    let Release { version, files, signature } =
        serde_json::from_slice(bytes).map_err(|_| unread())?;
    // Nothing of a client changes by itself, and the signature says nothing about that.
    let files = files.into_iter().map(|file| FileEntry { changes: false, ..file }).collect();
    let list = FileList { build: version, files };
    let version = number(&list.build).map(|_| list.build.clone()).ok_or_else(unread)?;
    let list = files::checked(list, &version)?;
    let once: HashSet<String> = list.files.iter().map(|file| file.path.to_lowercase()).collect();
    if list.files.is_empty() || once.len() != list.files.len() {
        return Err(unread());
    }
    if !update::verified(key, &signed_text(system, &list), &signature) {
        return Err(t!("client.is_not_signed", version));
    }
    Ok(list)
}

/// A release, where it is or goes, and what is missing there.
pub struct Client {
    source: Source,
    list: FileList,
    pub folder: PathBuf,
}

impl Client {
    pub fn version(&self) -> &str {
        &self.list.build
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    /// What it lacks; `every` hashes each file again.
    pub fn missing(&self, every: bool, progress: &Progress) -> Result<Vec<&FileEntry>, String> {
        files::missing(&self.list, &self.folder, every, progress)
    }

    pub fn fetch(&self, agent: &Agent, progress: &Progress) -> Result<(), String> {
        let lacking = self.missing(false, &Progress::default())?;
        if lacking.is_empty() {
            return Ok(());
        }
        files::fits(&self.folder, &lacking)?;
        files::fetch(agent, &self.source.base, &self.folder, &lacking, progress)
    }
}

/// What came of looking for a client.
pub struct Looked {
    pub client: Client,
    /// No version is installed yet.
    pub first: bool,
    /// Why the host's own is not taken, when an installed one is there to play with.
    pub refused: Option<String>,
}

/// The newest client of `source`: the host's, or an installed one that is whole when the host has no
/// better or cannot be asked.
pub fn look(agent: &Agent, source: &Source, own: &Path) -> Result<Looked, String> {
    let here = source.folder(own);
    let client =
        |list: FileList| Client { source: source.clone(), folder: here.join(&list.build), list };
    let installed = || installed(&here, &source.key).map(client);
    let bytes = match source.list(agent) {
        Ok(bytes) => bytes,
        Err(why) => {
            let why = t!("client.could_not_be_looked_for", why);
            let there = installed();
            return there.map(|client| Looked { client, first: false, refused: None }).ok_or(why);
        }
    };
    match read(&bytes, &source.key) {
        Ok(list) => {
            // Whoever holds the host could go back to a version whose faults are known.
            let there = installed();
            let first = there.is_none();
            if let Some(client) = there.filter(|there| newer(there.version(), &list.build)) {
                return Ok(Looked { client, first, refused: None });
            }
            let client = client(list);
            let kept = client.folder.join(OWN);
            fs::create_dir_all(&kept)
                .and_then(|()| fs::write(kept.join(KEPT), bytes))
                .map_err(|error| files::cannot_write(&kept, &error))?;
            Ok(Looked { client, first, refused: None })
        }
        Err(why) => match installed() {
            Some(client) => Ok(Looked { client, first: false, refused: Some(why) }),
            None => Err(why),
        },
    }
}

/// The versions in `here`, the newest first.
fn versions(here: &Path) -> Vec<String> {
    let inside = fs::read_dir(here).into_iter().flatten().flatten();
    let names = inside.filter_map(|entry| entry.file_name().into_string().ok());
    let mut versions: Vec<String> = names.filter(|name| number(name).is_some()).collect();
    versions.sort_by_key(|version| Reverse(number(version)));
    versions
}

/// The newest version in `here` that is signed and whole.
fn installed(here: &Path, key: &str) -> Option<FileList> {
    versions(here).into_iter().find_map(|version| {
        let folder = here.join(&version);
        let list = read(&fs::read(folder.join(OWN).join(KEPT)).ok()?, key).ok()?;
        let lacking = files::missing(&list, &folder, false, &Progress::default()).ok()?;
        (list.build == version && lacking.is_empty()).then_some(list)
    })
}

/// Removes the versions older than the one in `folder`, but none of `used`, the folders of the clients
/// that run.
pub fn tidy(folder: &Path, used: &[PathBuf]) {
    let (Some(here), Some(now)) =
        (folder.parent(), folder.file_name().and_then(|now| now.to_str()))
    else {
        return;
    };
    for version in versions(here).into_iter().filter(|version| newer(now, version)) {
        let old = here.join(version);
        if used.contains(&old) {
            continue;
        }
        // Under another name first: that fails on Windows while a program in it runs, and then nothing
        // of it is gone.
        let gone = here.join("old");
        let _ = fs::remove_dir_all(&gone);
        if fs::rename(old, &gone).is_ok() {
            let _ = fs::remove_dir_all(gone);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;
    use crate::files::tests::{entry, gzip, pages};

    /// A host with this version of a client named `client`, and its public key.
    pub fn serve(version: &str) -> (String, String) {
        let (key, public) = maker(1);
        let files: [(&str, &[u8]); 2] = [("client", b"program"), ("client.exe", b"program")];
        (pages(release(&key, version, &files)).0, public)
    }

    fn maker(seed: u8) -> (SigningKey, String) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let public = files::hex(key.verifying_key().as_bytes());
        (key, public)
    }

    /// The pages of a release's host.
    fn release(key: &SigningKey, version: &str, all: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
        let mut list = FileList { build: version.into(), files: Vec::new() };
        let mut pages = Vec::new();
        for (path, body) in all {
            let copy = gzip(body);
            let file = FileEntry { packed: Some(copy.len() as u64), ..entry(path, body) };
            pages.push((format!("{}.packed", file.sha256), copy));
            pages.push((file.sha256.clone(), body.to_vec()));
            list.files.push(file);
        }
        let signature = files::hex(&key.sign(signed_text(&system(), &list).as_bytes()).to_bytes());
        let list = serde_json::json!({
            "version": version, "files": list.files, "signature": signature,
        });
        pages.push((format!("client-{}.json", system()), serde_json::to_vec(&list).unwrap()));
        pages
    }

    fn source(base: &str, key: &str) -> Source {
        Source { base: base.into(), key: key.into() }
    }

    #[test]
    fn a_release_is_taken_only_as_signed() {
        let (key, public) = maker(1);
        let pages = release(&key, "2026.12.29", &[("b", b"two"), ("a", b"one")]);
        let bytes = &pages.last().unwrap().1;
        let list = read(bytes, &public).unwrap();
        assert_eq!((list.build.as_str(), list.files.len()), ("2026.12.29", 2));
        assert!(read_for("plan9-mips", bytes, &public).is_err(), "it is for another system");
        assert!(read(bytes, &maker(2).1).unwrap_err().contains("2026.12.29"));

        let with = |change: fn(&mut serde_json::Value)| {
            let mut list = serde_json::from_slice(bytes).unwrap();
            change(&mut list);
            read(&serde_json::to_vec(&list).unwrap(), &public)
        };
        // In what order they come and how small their copies are is not signed, nor are they trusted.
        assert!(with(|list| list["files"].as_array_mut().unwrap().reverse()).is_ok());
        let changes = with(|list| list["files"][0]["changes"] = true.into()).unwrap();
        assert!(changes.files.iter().all(|file| !file.changes));
        let bad: [fn(&mut serde_json::Value); 9] = [
            |list| list["version"] = "2026.12.30".into(),
            |list| list["version"] = "../x".into(),
            |list| list["files"][0]["path"] = "c".into(),
            |list| list["files"][0]["path"] = "../b".into(),
            |list| list["files"][0]["size"] = 4.into(),
            |list| list["files"][0]["sha256"] = "0".repeat(64).into(),
            |list| list["files"].as_array_mut().unwrap().truncate(1),
            |list| list["files"] = serde_json::json!([]),
            |list| list["signature"] = "".into(),
        ];
        for (at, change) in bad.into_iter().enumerate() {
            assert!(with(change).is_err(), "{at}");
        }
    }

    #[test]
    fn what_the_release_tool_signs_is_read() {
        // Made by tools/release.py of the client with a key that was thrown away.
        const KEY: &str = include_str!("client/test.key");
        let list = include_bytes!("client/test.json");
        let read = read_for("linux-x86_64", list, KEY.trim()).unwrap();
        assert_eq!(read.build, "2026.12.29.2");
        let paths: Vec<&str> = read.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["TERMS.txt", "deep/ü b.txt", "opentrv"]);
        assert!(read_for("windows-x86_64", list, KEY.trim()).is_err());
    }

    #[test]
    fn versions_compare() {
        let order = ["2026.9.1", "2026.12.29", "2026.12.29.2", "2026.12.29.10", "2027.1.1"];
        assert!(order.windows(2).all(|two| newer(two[1], two[0]) && !newer(two[0], two[1])));
        for bad in ["", "2026.12.29a", "2026..1", ".", "-1", "+1.2", "..", "1/2"] {
            assert_eq!(number(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_client_is_installed_updated_and_kept() {
        let own = tempfile::tempdir().unwrap();
        let (key, public) = maker(1);
        let agent = server::agent();
        let serve = |all: Vec<_>| pages(all).0;
        let long = b"program ".repeat(9_000);
        let look = |base: &str| look(&agent, &source(base, &public), own.path());

        let nobody = "http://127.0.0.1:9";
        assert!(look(nobody).is_err(), "nothing is here to play with");
        let first = serve(release(&key, "2026.12.29", &[("opentrv", &long), ("TERMS.txt", b"t")]));
        let one = look(&first).unwrap().client;
        assert_eq!(one.missing(false, &Progress::default()).unwrap().len(), 2);
        assert!(look(nobody).is_err(), "half of one is none");
        one.fetch(&agent, &Progress::default()).unwrap();
        assert_eq!(fs::read(one.folder.join("opentrv")).unwrap(), long);
        assert!(one.folder.starts_with(own.path().join(FOLDER)));
        assert_eq!(look(nobody).unwrap().client.version(), "2026.12.29", "without its host");

        let second = serve(release(&key, "2026.12.30", &[("opentrv", b"newer")]));
        let two = look(&second).unwrap().client;
        assert_eq!(
            look(nobody).unwrap().client.version(),
            "2026.12.29",
            "the new one is not whole"
        );
        two.fetch(&agent, &Progress::default()).unwrap();
        let back = look(&first).unwrap();
        assert_eq!((back.client.version(), back.refused), ("2026.12.30", None), "never back");

        // Somebody else's: what is installed stays, and nothing of theirs is fetched.
        let theirs = serve(release(&maker(2).0, "2026.12.31", &[("opentrv", b"evil")]));
        let kept = look(&theirs).unwrap();
        assert_eq!(kept.client.version(), "2026.12.30");
        assert!(kept.refused.unwrap().contains("2026.12.31"));
        assert!(!two.folder.with_file_name("2026.12.31").exists());

        // A damaged one is no longer whole.
        tidy(&two.folder, std::slice::from_ref(&one.folder));
        assert!(one.folder.exists(), "a game runs from it");
        tidy(&two.folder, &[]);
        assert_eq!(versions(two.folder.parent().unwrap()), ["2026.12.30"]);
        fs::write(two.folder.join("opentrv"), "other").unwrap();
        assert!(look(nobody).is_err());
        let again = look(&second).unwrap().client;
        assert_eq!(again.missing(false, &Progress::default()).unwrap().len(), 1);
    }

    #[test]
    fn a_wrong_file_is_never_put_in_place() {
        let own = tempfile::tempdir().unwrap();
        let (key, public) = maker(1);
        let mut all = release(&key, "2026.12.29", &[("opentrv", b"program")]);
        for (_, body) in &mut all[..2] {
            *body = b"harmful".to_vec();
        }
        let (base, _) = pages(all);
        let client = look(&server::agent(), &source(&base, &public), own.path()).unwrap().client;
        assert!(client.fetch(&server::agent(), &Progress::default()).is_err());
        assert!(!client.folder.join("opentrv").exists());
    }
}
