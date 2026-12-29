//! The token of a kept sign-in, one per account, where the system keeps secrets for its user:
//! Windows' Credential Manager, or the Secret Service on Linux. Without that no sign-in is kept.

use std::sync::{Mutex, PoisonError};

use keyring::Error;
use zeroize::Zeroizing;

use crate::pc::{self, Entry};

const SERVICE: &str = "LibreTRV-Launcher";

/// Runs `job` on an entry alone: Windows mixes up what several threads ask of it at once.
fn with<T>(
    server: &str,
    name: &str,
    job: impl FnOnce(Entry) -> Result<T, Error>,
) -> Result<T, Error> {
    static ONE: Mutex<()> = Mutex::new(());
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    job(pc::entry(SERVICE, format!("{server} {name}").trim_end())?)
}

pub fn load(server: &str, name: &str) -> Option<Zeroizing<String>> {
    let token = with(server, name, |entry| entry.get_password()).ok()?;
    Some(Zeroizing::new(token))
}

pub fn save(server: &str, name: &str, token: &str) -> Result<(), String> {
    let saved = with(server, name, |entry| entry.set_password(token));
    saved.map_err(|error| match error {
        Error::NoDefaultStore => t!("kept.there_is_no_store").to_owned(),
        error => t!("kept.windows_could_not_keep_the_sign", error),
    })
}

/// Moves the one sign-in that older launchers kept for a server to its account, `name`.
pub fn adopt(server: &str, name: &str) -> bool {
    let old = load(server, "").filter(|_| !name.is_empty());
    let moved = old.is_some_and(|token| save(server, name, &token).is_ok());
    moved && forget(server, "").is_ok()
}

pub fn forget(server: &str, name: &str) -> Result<(), String> {
    match with(server, name, |entry| entry.delete_credential()) {
        Ok(()) | Err(Error::NoEntry | Error::NoDefaultStore) => Ok(()),
        Err(error) => Err(t!("kept.windows_could_not_forget_the_sign", error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_kept_until_forgotten() {
        let server = format!("https://test-{}.invalid", std::process::id());
        forget(&server, "a").unwrap();
        assert!(load(&server, "a").is_none());
        save(&server, "a", "one").unwrap();
        save(&server, "a", "two").unwrap();
        save(&server, "b", "three").unwrap();
        assert_eq!(load(&server, "a").unwrap().as_str(), "two");
        forget(&server, "a").unwrap();
        forget(&server, "a").unwrap();
        assert!(load(&server, "a").is_none());
        assert_eq!(load(&server, "b").unwrap().as_str(), "three");
        forget(&server, "b").unwrap();
    }

    #[test]
    fn an_older_sign_in_moves_to_its_account() {
        let server = format!("https://test-old-{}.invalid", std::process::id());
        save(&server, "", "one").unwrap();
        assert!(!adopt(&server, ""));
        assert!(adopt(&server, "a") && !adopt(&server, "a"));
        assert_eq!(load(&server, "a").unwrap().as_str(), "one");
        forget(&server, "a").unwrap();
    }
}
