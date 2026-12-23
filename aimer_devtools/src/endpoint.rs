//! Which app to look at.

use std::io::BufRead;
use std::sync::Mutex;

use aimer_prendre::Endpoint;

use crate::pipe;

/// Where the app is now, when whoever started the inspector keeps saying.
static LATEST: Mutex<Option<Endpoint>> = Mutex::new(None);

/// Reads an endpoint from what a person would paste: the app's whole
/// `listening, endpoint is ...` line, or just `ADDRESS TOKEN`.
pub fn parse(text: &str) -> Option<Endpoint> {
    Endpoint::from_announcement(text).or_else(|| text.trim().trim_matches('`').parse().ok())
}

/// Takes each line of `lines` that is an endpoint as where the app is now: an
/// app that is started again listens somewhere else. Its log lines go to the
/// logs tab. Returns when `lines` ends.
pub fn follow(lines: impl BufRead) {
    for line in lines.lines() {
        let Ok(line) = line else { return };
        if let Some(entry) = pipe::parse_log(&line) {
            pipe::arrived(entry);
        } else if let Some(endpoint) = parse(&line) {
            *LATEST.lock().expect("nothing panics while holding it") = Some(endpoint);
        }
    }
}

/// Where the app was last said to be.
pub fn latest() -> Option<Endpoint> {
    LATEST.lock().expect("nothing panics while holding it").clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_is_read_from_a_log_line_or_on_its_own() {
        for text in [
            "[INFO] aimer_prendre: listening, endpoint is `127.0.0.1:4001 abcd` (server.rs:1)",
            " 127.0.0.1:4001 abcd\n",
            "`127.0.0.1:4001 abcd`",
        ] {
            let endpoint = parse(text).unwrap_or_else(|| panic!("{text:?}"));
            assert_eq!(endpoint.to_string(), "127.0.0.1:4001 abcd");
        }
        assert_eq!(parse("127.0.0.1:4001"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_last_endpoint_followed_is_where_the_app_is() {
        follow("127.0.0.1:4001 abcd\nnot one\n127.0.0.1:4002 efgh\n".as_bytes());
        assert_eq!(latest().map(|at| at.to_string()).as_deref(), Some("127.0.0.1:4002 efgh"));
    }
}
