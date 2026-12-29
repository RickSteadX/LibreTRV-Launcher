//! The address of the game's files that a build was given in `LIBRETRV_FILES`. It is for servers
//! that name none themselves. The program neither holds it as text nor shows it, though whoever
//! runs it can see where it connects.

use std::hint::black_box;

use crate::mix::mix;

// SEED and MIXED, from the build script.
include!(concat!(env!("OUT_DIR"), "/files.rs"));

pub fn files() -> Option<String> {
    // Not known to the compiler, which would put the text itself in the program otherwise.
    String::from_utf8(mix(black_box(SEED), black_box(MIXED))).ok().filter(|url| !url.is_empty())
}

/// `text` without the host of that address.
pub fn clean(text: &str) -> String {
    without(text, files().as_deref())
}

fn without(text: &str, url: Option<&str>) -> String {
    let host = url.and_then(|url| url.split_once("://")?.1.split(['/', ':']).next());
    host.filter(|host| !host.is_empty()).map_or_else(|| text.into(), |host| text.replace(host, "…"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_mixed_and_comes_back() {
        let url = "https://files.example.org/game";
        let mixed = mix(7, url.as_bytes());
        assert!(!mixed.windows(4).any(|four| url.as_bytes().windows(4).any(|same| same == four)));
        assert_eq!(mix(7, &mixed), url.as_bytes());
    }

    #[test]
    fn an_error_does_not_name_the_host() {
        let error = "certificate not valid for \"files.example.org\"";
        let url = Some("https://files.example.org:8443/game");
        assert_eq!(without(error, url), "certificate not valid for \"…\"");
        assert_eq!(without(error, None), error);
    }
}
