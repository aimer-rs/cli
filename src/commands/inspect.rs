//! `aimer inspect`: the widget tree of the running app, in the inspector window
//! or in this terminal.

use std::io::{IsTerminal, Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use aimer_prendre::Endpoint;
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
use crate::session::ControlClient;
use crate::tui::RawModeGuard;

/// How long between looks at whether the app has moved or the window closed.
const TICK: Duration = Duration::from_secs(1);
/// Where the "no" to building the window is remembered, under `~/.aimer`.
const DECLINED: &str = "inspector-declined";

/// Arguments of `aimer inspect`.
#[derive(Debug, Args)]
pub struct InspectArgs {
    /// Show the tree in this terminal, even where the window could open.
    #[arg(long)]
    tui: bool,
    /// Build the inspector window first, again if it is already there.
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
        front = match ask()? {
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
    match (front, binary) {
        (Front::Window, Some(binary)) => window(&binary, &session),
        _ if interactive => terminal(session),
        _ => bail!("this is not a terminal; use `aimer tree` to print the widget tree"),
    }
}

/// Asks whether to build the window: yes, no, or not now.
fn ask() -> anyhow::Result<Option<bool>> {
    print!("Install the inspector window? This compiles the framework and takes a while. [y/N] ");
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

/// Opens the inspector window on the app and tells it each time the app is
/// started again, until the window is closed.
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
        .spawn()
        .with_context(|| format!("could not start {}", binary.display()))?;
    let mut follow = child.stdin.take().context("the window has no input")?;
    println!("Inspector window open; close it to return.");
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            bail!("the inspector window exited with {status}");
        }
        if let Ok(now) = endpoint(session)
            && now != at
        {
            // A window that has just closed is noticed on the next turn.
            let _ = writeln!(follow, "{now}");
            at = now;
        }
        thread::sleep(TICK);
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
