//! `aimer inspect`: the widget tree of the running app, in the devtools window
//! or in this terminal.

use std::io::{BufRead, BufReader, IsTerminal, Write, stdin, stdout};
use std::sync::mpsc;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use aimer_prendre::{Client, Endpoint, PROTOCOL_VERSION};
use anyhow::{Context, bail};
use clap::Args;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::style::{Color, Style};
use serde_json::Value;
use uuid::Uuid;

use super::components;
use crate::inspector::{InspectorPane, Locate};
use crate::session::{ControlClient, GetLogsRequest, LogEntry, LogStream, LogsPage};
use crate::tui::RawModeGuard;

/// How long between looks at whether the app has moved or the window closed.
const TICK: Duration = Duration::from_secs(1);
/// How long between looks at the log.
const LOG_TICK: Duration = Duration::from_millis(250);
/// The line the window writes to have the app started again.
const RESTART: &str = "aimer-devtools: restart";
/// Where the "no" to building the window is remembered, under `~/.aimer`.
const DECLINED: &str = "inspector-declined";

/// Arguments of `aimer inspect`.
#[derive(Debug, Args)]
pub struct InspectArgs {
    /// Show the tree in this terminal, even where the window could open.
    #[arg(long)]
    tui: bool,
    /// Build the devtools window first, again if it is already there.
    #[arg(long, conflicts_with = "tui")]
    install: bool,
    /// Session to inspect (see `aimer sessions`). Defaults to the only live one.
    #[arg(long)]
    session: Option<Uuid>,
    /// Only consider sessions of this project when choosing the live one.
    #[arg(long, conflicts_with = "session")]
    project: Option<PathBuf>,
}

/// What to show the tree in.
#[derive(Debug, PartialEq, Eq)]
enum Front {
    Window,
    Terminal,
    /// Ask whether to build the window.
    Offer,
}

fn choose(tui: bool, display: bool, installed: bool, declined: bool, interactive: bool) -> Front {
    if tui || !display {
        Front::Terminal
    } else if installed {
        Front::Window
    } else if declined || !interactive {
        Front::Terminal
    } else {
        Front::Offer
    }
}

/// What to do about an inspector window built from another framework.
#[derive(Debug, PartialEq, Eq)]
enum OldWindow {
    /// Nothing is known that would help.
    Silent,
    /// It still reads the app, so only say that it is old.
    Mention,
    /// It cannot read the app and a rebuilt one could.
    OfferRebuild,
}

/// For a window speaking the protocol `built`, where a rebuilt one would speak
/// `current` and the app speaks `app`.
fn about_old_window(built: u32, current: u32, app: Option<u32>) -> OldWindow {
    match app {
        Some(app) if app == built => OldWindow::Mention,
        Some(app) if app == current => OldWindow::OfferRebuild,
        _ => OldWindow::Silent,
    }
}

/// The inspector protocol the app of `session` speaks, when it can be asked.
fn app_protocol(session: &ControlClient) -> Option<u32> {
    let at = endpoint(session).ok()?;
    Client::connect(&at).ok()?.protocol_version().ok()
}

/// Whether a window can open on the operating system `os`, given which
/// environment variables are `set`.
fn has_display(os: &str, set: impl Fn(&str) -> bool) -> bool {
    // A window opened from a remote shell would not be seen by whoever typed.
    if set("SSH_CONNECTION") {
        return false;
    }
    match os {
        "macos" | "windows" => true,
        _ => set("DISPLAY") || set("WAYLAND_DISPLAY"),
    }
}

/// Run `aimer inspect`.
pub fn execute(args: &InspectArgs) -> anyhow::Result<()> {
    let root = components::aimer_root()?;
    let declined = root.join(DECLINED);
    if args.install {
        components::install_inspector(&root)?;
        let _ = std::fs::remove_file(&declined);
    }
    let session = super::input::connect(args.session, args.project.clone())?;
    let interactive = stdin().is_terminal() && stdout().is_terminal();
    let display = has_display(std::env::consts::OS, |name| std::env::var_os(name).is_some());
    let mut binary = components::inspector_binary(&root);
    let mut front = choose(args.tui, display, binary.is_some(), declined.is_file(), interactive);
    if front == Front::Offer {
        let question = "Install the devtools window? This compiles the framework and takes a while.";
        front = match ask(question)? {
            Some(true) => match components::install_inspector(&root) {
                Ok(()) => {
                    binary = components::inspector_binary(&root);
                    Front::Window
                }
                Err(error) => {
                    eprintln!("{error:#}\nShowing the tree here instead.");
                    Front::Terminal
                }
            },
            Some(false) => {
                std::fs::create_dir_all(&root).and_then(|()| std::fs::write(&declined, ""))?;
                println!("Not asking again; `aimer inspect --install` builds it later.");
                Front::Terminal
            }
            None => Front::Terminal,
        };
    }
    // One just built by `--install` is not old.
    if front == Front::Window && components::inspector_outdated(&root) {
        let built = components::inspector_protocol(&root);
        match about_old_window(built, PROTOCOL_VERSION, app_protocol(&session)) {
            OldWindow::Silent => {}
            OldWindow::Mention => println!(
                "The devtools window is from an older Aimer and still reads this app; \
                 `aimer components update devtools` rebuilds it."
            ),
            OldWindow::OfferRebuild if !interactive => println!(
                "The devtools window cannot read this app; `aimer components update devtools` rebuilds it."
            ),
            OldWindow::OfferRebuild => {
                let question = "The devtools window is too old to read this app. Rebuild it now?";
                if ask(question)? != Some(true) {
                    front = Front::Terminal;
                } else if let Err(error) = components::install_inspector(&root) {
                    eprintln!("{error:#}\nShowing the tree here instead.");
                    front = Front::Terminal;
                }
            }
        }
    }
    match (front, binary) {
        (Front::Window, Some(binary)) => window(&binary, &session),
        _ if interactive => terminal(session),
        _ => bail!("this is not a terminal; use `aimer tree` to print the widget tree"),
    }
}

/// Asks `question`: yes, no, or not now.
fn ask(question: &str) -> anyhow::Result<Option<bool>> {
    print!("{question} [y/N] ");
    stdout().flush()?;
    let mut answer = String::new();
    stdin().read_line(&mut answer)?;
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Some(true),
        "n" | "no" => Some(false),
        _ => None,
    })
}

/// Where the app of `session` listens now.
fn endpoint(session: &ControlClient) -> Result<Endpoint, String> {
    let reply = session
        .request("inspect_endpoint", Value::Null)
        .map_err(|error| format!("{error:#}"))?;
    reply["endpoint"]
        .as_str()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| "the run session did not say where the app is".to_owned())
}

/// How the window is told of `entry`: `log STREAM LEVEL MESSAGE`, separated by
/// tabs, on one line.
fn log_line(entry: &LogEntry) -> String {
    let stream = match entry.stream {
        LogStream::App => "app",
        LogStream::Build => "build",
        LogStream::System | LogStream::All => "system",
    };
    format!("log\t{stream}\t{}\t{}", entry.level, entry.message.replace(['\n', '\r'], " "))
}

/// Writes the log lines of `session` after `cursor` to the window, and says
/// where they end.
fn pass_logs_on(session: &ControlClient, mut cursor: Option<u64>, window: &mut impl Write) -> Option<u64> {
    loop {
        let request = GetLogsRequest { cursor, limit: 1_000, ..GetLogsRequest::default() };
        let page = serde_json::to_value(request)
            .map_err(anyhow::Error::from)
            .and_then(|request| session.request("logs", request))
            .and_then(|page| Ok(serde_json::from_value::<LogsPage>(page)?));
        // A session that is busy or gone is asked again at the next look.
        let Ok(page) = page else { return cursor };
        for entry in &page.entries {
            // A window that has just closed is noticed on the next turn.
            let _ = writeln!(window, "{}", log_line(entry));
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return cursor,
        }
    }
}

/// Opens the devtools window on the app, tells it each time the app is started
/// again and what is logged, and restarts the app when it asks, until the window
/// is closed.
fn window(binary: &Path, session: &ControlClient) -> anyhow::Result<()> {
    let mut waiting_for = None;
    let mut at = loop {
        match endpoint(session) {
            Ok(endpoint) => break endpoint,
            Err(reason) => {
                if waiting_for.as_ref() != Some(&reason) {
                    eprintln!("Waiting for the app: {reason}");
                    waiting_for = Some(reason);
                }
                thread::sleep(TICK);
            }
        }
    };
    // The endpoint goes through the environment, which `ps` does not show.
    let mut child = Command::new(binary)
        .env("AIMER_INSPECT", at.to_string())
        .env("AIMER_INSPECT_FOLLOW", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not start {}", binary.display()))?;
    let mut follow = child.stdin.take().context("the window has no input")?;
    let said = child.stdout.take().context("the window has no output")?;
    let (ask, asked) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(said).lines().map_while(Result::ok) {
            if line != RESTART {
                println!("{line}");
            } else if ask.send(()).is_err() {
                return;
            }
        }
    });
    println!("DevTools window open; close it to return.");
    let mut logged = None;
    let mut located = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            bail!("the devtools window exited with {status}");
        }
        // Asking twice before it was done is asking once.
        if asked.try_iter().count() > 0
            && let Err(error) = session.request("restart", Value::Null)
        {
            eprintln!("The app was not restarted: {error:#}");
        }
        logged = pass_logs_on(session, logged, &mut follow);
        if located.elapsed() >= TICK {
            located = Instant::now();
            if let Ok(now) = endpoint(session)
                && now != at
            {
                // A window that has just closed is noticed on the next turn.
                let _ = writeln!(follow, "{now}");
                at = now;
            }
        }
        thread::sleep(LOG_TICK);
    }
}

/// Shows the tree in this terminal until `q`.
fn terminal(session: ControlClient) -> anyhow::Result<()> {
    let _guard = RawModeGuard::with_alternate_screen()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let mut pane = InspectorPane::default();
    pane.show(move || -> Locate { Box::new(move || endpoint(&session)) });
    loop {
        pane.poll();
        terminal.draw(|frame| pane.render(frame, frame.area(), Style::default().fg(Color::Cyan)))?;
        if !crossterm::event::poll(Duration::from_millis(100))? {
            continue;
        }
        let Event::Key(key) = crossterm::event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release || pane.handle_key(key) {
            continue;
        }
        match key.code {
            KeyCode::Char('q' | 'Q') => return Ok(()),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_entry_is_one_line_whatever_it_says() {
        let entry = LogEntry {
            seq: 1,
            run_id: 1,
            stream: LogStream::App,
            level: "info".into(),
            message: "two\nlines\there".into(),
            location: None,
        };
        assert_eq!(log_line(&entry), "log\tapp\tinfo\ttwo lines\there");
    }

    #[test]
    fn the_window_is_offered_once_to_someone_who_can_see_and_answer() {
        // (tui, display, installed, declined, interactive)
        assert_eq!(choose(false, true, false, false, true), Front::Offer);
        assert_eq!(choose(false, true, true, false, true), Front::Window);
        assert_eq!(choose(false, true, true, true, false), Front::Window, "installed is installed");
        assert_eq!(choose(false, true, false, true, true), Front::Terminal, "said no before");
        assert_eq!(choose(false, true, false, false, false), Front::Terminal, "nobody to ask");
        assert_eq!(choose(false, false, true, false, true), Front::Terminal, "no display");
        assert_eq!(choose(true, true, true, false, true), Front::Terminal, "asked for");
    }

    #[test]
    fn an_old_window_is_rebuilt_only_for_an_app_it_cannot_read() {
        // (what the window speaks, what a rebuilt one would, what the app speaks)
        assert_eq!(about_old_window(1, 1, Some(1)), OldWindow::Mention, "still reads it");
        assert_eq!(about_old_window(1, 2, Some(1)), OldWindow::Mention, "the app is old too");
        assert_eq!(about_old_window(1, 2, Some(2)), OldWindow::OfferRebuild);
        assert_eq!(about_old_window(1, 2, Some(3)), OldWindow::Silent, "no rebuild would help");
        assert_eq!(about_old_window(1, 2, None), OldWindow::Silent, "nobody to ask");
    }

    #[test]
    fn a_remote_shell_or_a_bare_linux_console_has_no_display() {
        let with = |names: &'static [&str]| move |name: &str| names.contains(&name);
        assert!(has_display("macos", with(&[])));
        assert!(!has_display("macos", with(&["SSH_CONNECTION"])));
        assert!(!has_display("linux", with(&[])));
        assert!(has_display("linux", with(&["WAYLAND_DISPLAY"])));
        assert!(has_display("linux", with(&["DISPLAY"])));
        assert!(!has_display("linux", with(&["DISPLAY", "SSH_CONNECTION"])));
    }
}
