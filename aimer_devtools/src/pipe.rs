//! What `aimer devtools` and this window say to each other over the window's
//! own input and output.
//!
//! In come the app's endpoint, each time it changes, and `log` lines of its run
//! session. Out goes [`RESTART`], to have the session start the app again.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// The line that asks for a restart. `aimer devtools` looks for it.
const RESTART: &str = "aimer-devtools: restart";
/// More than this waiting to be shown would be dropped by the panel anyway.
const WAITING: usize = 5_000;

static LINKED: AtomicBool = AtomicBool::new(false);
static ARRIVED: Mailbox = Mailbox::new();

/// The lines between the thread that reads them and the one that waits for them.
struct Mailbox {
    /// `None` once nobody will show them.
    waiting: Mutex<Option<VecDeque<Entry>>>,
    changed: Condvar,
}

impl Mailbox {
    const fn new() -> Self {
        Self { waiting: Mutex::new(Some(VecDeque::new())), changed: Condvar::new() }
    }

    fn put(&self, entry: Entry) {
        if let Some(waiting) = self.waiting.lock().expect("nothing panics while holding it").as_mut() {
            if waiting.len() == WAITING {
                waiting.pop_front();
            }
            waiting.push_back(entry);
            self.changed.notify_one();
        }
    }

    fn take(&self) -> Vec<Entry> {
        let waiting = self.waiting.lock().expect("nothing panics while holding it");
        let mut waiting = self
            .changed
            .wait_while(waiting, |waiting| waiting.as_ref().is_some_and(VecDeque::is_empty))
            .expect("nothing panics while holding it");
        waiting.as_mut().map_or_else(Vec::new, |waiting| waiting.drain(..).collect())
    }

    fn close(&self) {
        *self.waiting.lock().expect("nothing panics while holding it") = None;
        self.changed.notify_all();
    }
}

/// Held by the window while it shows the log. Dropping it ends [`wait`]: the
/// framework waits for its worker threads as it quits, so one left waiting here
/// would keep the closed window's process alive.
pub struct Listening(());

impl Listening {
    pub fn start() -> Self {
        Self(())
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        ARRIVED.close();
    }
}

/// How serious a line is, least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// A line of the run session's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub level: Level,
    /// Whether the app said it, and not the tools that built and ran it.
    pub from_app: bool,
    pub message: String,
}

/// Whether a run session is at the other end.
pub fn is_linked() -> bool {
    LINKED.load(Ordering::Relaxed)
}

pub fn set_linked() {
    LINKED.store(true, Ordering::Relaxed);
}

pub fn restart() {
    println!("{RESTART}");
}

/// Reads `log STREAM LEVEL MESSAGE`, its parts separated by tabs.
pub fn parse_log(line: &str) -> Option<Entry> {
    let mut parts = line.strip_prefix("log\t")?.splitn(3, '\t');
    let (stream, level, message) = (parts.next()?, parts.next()?, parts.next()?);
    let message = plain(message);
    // The session knows only which of the outputs a line came from.
    let level = said_level(&message).unwrap_or(if level == "error" { Level::Error } else { Level::Info });
    Some(Entry { level, from_app: stream == "app", message })
}

/// The level a line starts with, as `[WARN ]`.
fn said_level(message: &str) -> Option<Level> {
    let (said, _) = message.trim_start().strip_prefix('[')?.split_once(']')?;
    Some(match said.trim() {
        "DEBUG" | "TRACE" => Level::Debug,
        "INFO" => Level::Info,
        "WARN" | "WARNING" => Level::Warn,
        "ERROR" => Level::Error,
        _ => return None,
    })
}

/// `text` without the terminal's colour codes.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            plain.push(letter);
        } else if letters.next() == Some('[') {
            // Up to the letter that ends the code.
            letters.by_ref().find(|letter| ('@'..='~').contains(letter));
        }
    }
    plain
}

pub fn arrived(entry: Entry) {
    ARRIVED.put(entry);
}

/// Waits for lines to arrive, and takes them. Empty once nothing listens.
pub fn wait() -> Vec<Entry> {
    ARRIVED.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_its_own_level_better_than_the_session_does() {
        let of = |line: &str| parse_log(line).map(|entry| (entry.level, entry.from_app, entry.message));
        assert_eq!(
            of("log\tapp\tinfo\t\u{1b}[1;33m[WARN ]\u{1b}[0m low\ton space"),
            Some((Level::Warn, true, "[WARN ] low\ton space".to_owned()))
        );
        assert_eq!(of("log\tbuild\terror\tno such file"), Some((Level::Error, false, "no such file".to_owned())));
        assert_eq!(of("log\tapp\tinfo\t[frame] 3"), Some((Level::Info, true, "[frame] 3".to_owned())));
        assert_eq!(of("log\tapp\tinfo\t"), Some((Level::Info, true, String::new())));
        for line in ["127.0.0.1:4001 abcd", "log\tapp", "logs"] {
            assert_eq!(of(line), None, "{line}");
        }
    }

    #[test]
    fn a_closed_window_ends_the_wait_and_takes_no_more() {
        let mailbox = std::sync::Arc::new(Mailbox::new());
        let waiting = mailbox.clone();
        let waiter = std::thread::spawn(move || waiting.take());
        std::thread::sleep(std::time::Duration::from_millis(20));
        mailbox.close();
        assert!(waiter.join().expect("it returns").is_empty());
        mailbox.put(Entry { level: Level::Info, from_app: true, message: "late".into() });
        assert!(mailbox.take().is_empty());
    }

    #[test]
    fn what_arrived_is_taken_once_in_order() {
        let mailbox = Mailbox::new();
        for message in ["one", "two"] {
            mailbox.put(Entry { level: Level::Info, from_app: true, message: message.into() });
        }
        assert_eq!(mailbox.take().iter().map(|entry| entry.message.as_str()).collect::<Vec<_>>(), ["one", "two"]);
    }
}
