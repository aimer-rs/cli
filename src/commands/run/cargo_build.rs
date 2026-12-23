use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crossbeam::channel::Sender;

use crate::commands::assemble::link_flags;
use crate::commands::crate_type;
use crate::commands::run::capability_sources::configure_command;
use crate::commands::run::cargo_message::{self, CargoMessage, ErrorReport, RenderedDiagnostics};
use crate::commands::run::cargo_units::{self, UnitTracker};
use crate::commands::run::console::{RunnerEvent, Status};
use crate::commands::run::utilities::LogStyling;
use crate::crate_cache::CachedBuild;
use crate::nightly;

pub enum CargoBuildTarget {
    Darwin,
    /// Windows/Linux host build of the application binary.
    ///
    /// Desktop apps are launched as a real executable rather than linked into
    /// a platform shell, so this is the one leg that asks cargo for a `--bin`
    /// instead of `--lib`.
    Desktop {
        bin_name: String,
    },
    Ios {
        rust_target: String,
    },
    IosSim {
        rust_target: String,
    },
    Android {
        rust_target: String,
    },
    Web,
}

impl CargoBuildTarget {
    /// Whether the build is driven by cargo itself, and can therefore be asked
    /// for the JSON messages [`stream_cargo_json`] understands.
    ///
    /// Only the `wasm-pack` build can't be asked for JSON: it drives its own
    /// cargo invocation without forwarding `--message-format`. Its output goes
    /// through [`RenderedDiagnostics`] instead, which recovers the very same
    /// [`ErrorReport`] from cargo's rendering. The Android build is a plain
    /// cargo invocation built by `aimer_ndk`, so it is asked for JSON like the
    /// Apple and desktop ones.
    fn speaks_cargo_json(&self) -> bool {
        !matches!(self, CargoBuildTarget::Web)
    }

    /// The target triple the build compiles for, or `None` for the host.
    fn platform(&self) -> Option<String> {
        match self {
            CargoBuildTarget::Darwin => Some("aarch64-apple-darwin".to_string()),
            CargoBuildTarget::Ios { rust_target }
            | CargoBuildTarget::IosSim { rust_target }
            | CargoBuildTarget::Android { rust_target } => Some(rust_target.clone()),
            CargoBuildTarget::Desktop { .. } => None,
            CargoBuildTarget::Web => Some("wasm32-unknown-unknown".to_string()),
        }
    }
}

/// The compiler invocation for `target`, in debug or release mode.
///
/// The profile flag is the only difference between an `aimer run` and an
/// `aimer run --release` build; the resulting artifact then lives under the
/// matching `target/<triple>/<profile>` directory the assemble steps read from.
pub fn cargo_command(target: &CargoBuildTarget, release: bool) -> Command {
    let mut cmd = match target {
        CargoBuildTarget::Web => {
            let mut c = Command::new("wasm-pack");
            c.arg("build")
                .arg(if release { "--release" } else { "--debug" })
                .arg("--target")
                .arg("web")
                .arg("--out-dir")
                .arg("builds/web/pkg");
            return c;
        }
        CargoBuildTarget::Android { rust_target } => {
            // A plain `cargo build` with the NDK environment; `--release` follows below.
            let mut c = crate::commands::aimer_ndk::build_command(rust_target, false);
            c.arg(cargo_message::MESSAGE_FORMAT);
            c
        }
        CargoBuildTarget::Darwin => {
            let mut c = Command::new("cargo");
            c.arg("rustc")
                .args(["--target", "aarch64-apple-darwin", "--lib"]);
            crate_type::apply(&mut c, "aarch64-apple-darwin");
            c.arg(cargo_message::MESSAGE_FORMAT);
            c
        }
        CargoBuildTarget::Desktop { bin_name } => {
            // No `--target`: the desktop bundle is a host build, so cargo's
            // default triple is exactly the one the bundle is launched on.
            let mut c = Command::new("cargo");
            c.arg("build")
                .args(["--bin", bin_name])
                .arg(cargo_message::MESSAGE_FORMAT);
            c
        }
        CargoBuildTarget::Ios { rust_target } | CargoBuildTarget::IosSim { rust_target } => {
            let mut c = Command::new("cargo");
            c.arg("rustc").arg("--lib").arg("--target").arg(rust_target);
            crate_type::apply(&mut c, rust_target);
            c.arg(cargo_message::MESSAGE_FORMAT).env("RUSTFLAGS","-C link-arg=-Wl,-U,_aimer_ios_request_frame -C link-arg=-Wl,-U,_aimer_ios_pause_frames");
            c
        }
    };

    if release {
        cmd.arg("--release");
    }
    // `cargo rustc` takes the compiler arguments last, after the profile flag.
    if let CargoBuildTarget::Ios { rust_target } | CargoBuildTarget::IosSim { rust_target } = target
        && let Ok(print) = link_flags::print_arg(rust_target, release)
    {
        // Record which system frameworks the crate graph links against, so
        // `package_ios` can hand the same list to Xcode. A failure here only
        // means the app keeps the link flags of the previous build.
        cmd.arg("--").arg("--print").arg(print);
    }
    cmd
}

pub fn spawn_cargo_build(
    target: &CargoBuildTarget,
    tx: &Sender<RunnerEvent>,
    current_child: &Arc<Mutex<Option<Child>>>,
    release: bool,
) -> Option<ExitStatus> {
    if matches!(target, CargoBuildTarget::Android { .. })
        && let Err(error) = crate::commands::aimer_ndk::Ndk::locate()
    {
        let _ = tx.send(RunnerEvent::BuildLog(format!("{error:#}")));
        let _ = tx.send(RunnerEvent::StatusChange(Status::Error));
        return None;
    }
    let mut cmd = cargo_command(target, release);

    if let Err(error) = configure_command(&mut cmd) {
        let _ = tx.send(RunnerEvent::BuildLog(error));
        let _ = tx.send(RunnerEvent::StatusChange(Status::Error));
        return None;
    }
    let cache = attach_crate_cache(&mut cmd, target, release, tx);

    let mut child = match cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            let label = match target {
                CargoBuildTarget::Web => "wasm-pack build",
                _ => "cargo build",
            };
            let _ = tx.send(RunnerEvent::BuildLog(format!(
                "Failed to run {}: {}",
                label, e
            )));
            let _ = tx.send(RunnerEvent::StatusChange(Status::Error));
            return None;
        }
    };

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    *current_child.lock().unwrap() = Some(child);

    // Cargo writes its diagnostics as JSON on stdout while keeping the
    // `Compiling` / `Finished` status lines on stderr, so the progress reader
    // below is unaffected by the message format.
    let speaks_json = target.speaks_cargo_json();
    let json_reader = if speaks_json {
        let expected = cargo_units::estimate_in_background(target.platform());
        Some(stream_cargo_json(stdout, tx.clone(), expected))
    } else {
        let _ = stream_stdout_as_build_log(stdout, tx.clone());
        None
    };
    // A driver that owns the message format renders its diagnostics on stderr,
    // so that is where the errors of the build have to be collected from.
    let stderr_reader = stream_stderr_with_cargo_progress(stderr, tx.clone(), !speaks_json);
    let status = wait_for_child(current_child);

    // Both pipes are drained to their end before the report is written, so the
    // errors of a failed build are the very last thing in the pane instead of
    // something to scroll back for.
    let scraped = stderr_reader.join().unwrap_or_default();
    let report = match json_reader.and_then(|reader| reader.join().ok()) {
        Some(parsed) => parsed,
        None => scraped,
    };
    if let Some(summary) = cache.and_then(CachedBuild::finish) {
        let _ = tx.send(RunnerEvent::BuildLog(summary));
    }
    if !report.is_empty() {
        // Sent whole rather than line by line: the block fills the pane it lands
        // in, so only the console knows how wide to lay it out.
        let _ = tx.send(RunnerEvent::BuildReport(report));
    }
    status
}

/// Let the build share compiled dependencies with other projects when
/// `-Z crate-cache` asks for it. Without the cache the build is merely slower,
/// so a problem with it is reported and the build goes on.
fn attach_crate_cache(
    cargo: &mut Command,
    target: &CargoBuildTarget,
    release: bool,
    tx: &Sender<RunnerEvent>,
) -> Option<CachedBuild> {
    if !nightly::is_enabled(nightly::Feature::CrateCache) {
        return None;
    }
    let attached = if matches!(target, CargoBuildTarget::Darwin) && !release {
        CachedBuild::attach(cargo)
    } else {
        Err("it only covers macOS debug builds for now".to_string())
    };
    attached
        .inspect_err(|reason| {
            let _ = tx.send(RunnerEvent::BuildLog(format!("Crate cache is off: {reason}.")));
        })
        .ok()
}

/// Stream cargo's JSON messages as build log lines, collecting the errors on the
/// way.
///
/// Every diagnostic is replayed exactly as `cargo build` renders it, so the pane
/// keeps looking like a normal cargo build. Output that is not a cargo message —
/// a build script's own `println!` — is forwarded verbatim, so nothing is
/// swallowed.
///
/// The [`ErrorReport`] the thread returns is what [`spawn_cargo_build`] appends
/// once the build is over.
///
/// `expected` resolves to the number of packages the build compiles, the
/// denominator of the compile percentage; the percentage counts each package
/// once, however many units cargo builds for it.
pub fn stream_cargo_json(
    stdout: impl Read + Send + 'static,
    tx: Sender<RunnerEvent>,
    expected: thread::JoinHandle<usize>,
) -> thread::JoinHandle<ErrorReport> {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        let mut report = ErrorReport::new();
        // Cargo announces every unit it finishes, including the ones it found
        // fresh, so counting the packages they belong to measures the walk
        // through the dependency graph even when almost everything was already
        // built.
        let mut expected = Some(expected);
        let mut tracker: Option<(UnitTracker, usize)> = None;
        for l in reader.lines().map_while(Result::ok) {
            match CargoMessage::parse(&l) {
                Some(CargoMessage::Artifact {
                    package_id,
                    build_script,
                    ..
                }) => {
                    let (tracker, total) = tracker.get_or_insert_with(|| {
                        let total = expected.take().and_then(|h| h.join().ok());
                        (UnitTracker::default(), total.unwrap_or(0))
                    });
                    if let Some(done) = tracker.finish(&package_id, build_script) {
                        let pct = compile_progress(done, *total);
                        let _ = tx.send(RunnerEvent::StatusChange(Status::Compiling(pct)));
                    }
                }
                Some(CargoMessage::Diagnostic(diagnostic)) => {
                    report.record(&diagnostic);
                    for line in diagnostic.render_lines() {
                        let _ = tx.send(RunnerEvent::BuildLog(line));
                    }
                    // Cargo leaves a blank line between diagnostics.
                    let _ = tx.send(RunnerEvent::BuildLog(String::new()));
                }
                // The build outcome is bookkeeping; cargo already announced it on
                // stderr.
                Some(_) => {}
                None => {
                    let _ = tx.send(RunnerEvent::BuildLog(l));
                }
            }
        }
        report
    })
}

pub fn stream_stdout_as_build_log(
    stdout: impl Read + Send + 'static,
    tx: Sender<RunnerEvent>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for l in reader.lines().map_while(Result::ok) {
            let _ = tx.send(RunnerEvent::BuildLog(l));
        }
    })
}

/// Stream cargo's status output as build log lines, tracking the compile
/// progress on the way.
///
/// When `collect_diagnostics` is set, the stream is also fed through
/// [`RenderedDiagnostics`], which is how a build driver that renders its own
/// diagnostics (`cargo ndk`, `wasm-pack`) still ends with the `Compile Error`
/// block. The returned report is empty otherwise, the diagnostics then arriving
/// as JSON on stdout instead.
pub fn stream_stderr_with_cargo_progress(
    stderr: impl Read + Send + 'static,
    tx: Sender<RunnerEvent>,
    collect_diagnostics: bool,
) -> thread::JoinHandle<ErrorReport> {
    thread::spawn(move || {
        let reader = BufReader::new(stderr);
        // Resolved package count gives the compile progress a real denominator,
        // so the percentage tracks the build instead of sticking at 99%.
        let total_units = cargo_units::lock_package_count();
        // Upper bound for the crates a build can download: those from a registry.
        let total_downloads = cargo_units::lock_registry_count();
        let mut scraper = RenderedDiagnostics::new();
        let mut fetch_count = 0;
        let mut download_count: usize = 0;
        let mut compile_count: usize = 0;
        for l in reader.lines().map_while(Result::ok) {
            if collect_diagnostics {
                scraper.push(&l);
            }
            if l.contains("Locking") || l.contains("Updating") {
                let _ = tx.send(RunnerEvent::StatusChange(Status::Locking));
            } else if l.contains("Fetching") {
                fetch_count = (fetch_count + 1).min(99);
                let _ = tx.send(RunnerEvent::StatusChange(Status::Fetching(fetch_count)));
            } else if l.contains("Downloading") || l.contains("Downloaded") {
                // `Downloading crates ...` opens the phase, each `Downloaded <crate>`
                // is one finished download, and a closing `Downloaded N crates`
                // summary ends it.
                let pct = if is_download_summary(&l) {
                    100
                } else {
                    if l.contains("Downloaded") {
                        download_count += 1;
                    }
                    download_progress(download_count, total_downloads)
                };
                let _ = tx.send(RunnerEvent::StatusChange(Status::Downloading(pct)));
            } else if l.contains("Compiling") {
                // When cargo speaks JSON, its stdout counts finished units, fresh
                // ones included, which tracks the build far better than the
                // handful of crates that print a `Compiling` line.
                if collect_diagnostics {
                    compile_count += 1;
                    let pct = compile_progress(compile_count, total_units);
                    let _ = tx.send(RunnerEvent::StatusChange(Status::Compiling(pct)));
                }
            } else if l.contains("Finished") {
                let _ = tx.send(RunnerEvent::StatusChange(Status::Compiling(100)));
            }
            let _ = tx.send(RunnerEvent::BuildLog(l));
        }
        scraper.finish()
    })
}

/// Whether `line` is cargo's closing `Downloaded 12 crates (3.4MiB) in 2.1s`
/// summary rather than the notice for a single crate.
fn is_download_summary(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("Downloaded ")
        .and_then(|rest| rest.split_whitespace().next())
        .is_some_and(|word| word.parse::<usize>().is_ok())
}

/// Map a number of downloaded crates to a 0–99 percentage; the closing summary
/// sets 100. `total` is an upper bound, so the value climbs smoothly instead of
/// sticking when fewer crates than that need downloading.
fn download_progress(downloaded: usize, total: usize) -> u8 {
    compile_progress(downloaded, total)
}

/// Map a number of compiled crates to a 0–99 percentage.
///
/// Using `total` (the resolved package count) as the denominator keeps the bar
/// proportional on full builds. When `total` is unknown (0) or underestimates
/// the work, the denominator grows with `compiled` so the value climbs smoothly
/// toward 99 instead of sticking there for the rest of the build.
fn compile_progress(compiled: usize, total: usize) -> u8 {
    let denom = total.max(compiled + 1);
    ((compiled * 100) / denom).min(99) as u8
}

pub fn stream_stderr_as_build_log(stderr: impl Read + Send + 'static, tx: Sender<RunnerEvent>) {
    thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for l in reader.lines().map_while(Result::ok) {
            let _ = tx.send(RunnerEvent::BuildLog(l));
        }
    });
}

/// Stream the application's stdout as app logs, turning each line into a styled
/// console line on this reader thread.
///
/// Parsing the JSON records the app emits under
/// [`JSON_OUTPUT_FLAG`](aimer_utils::log::JSON_OUTPUT_FLAG) — and applying the
/// resulting colors — happens here rather than in the console event loop, so the
/// UI thread only stores ready-to-draw lines. Output that is not a log record is
/// forwarded unchanged.
pub fn stream_stdout_as_app_log(stdout: impl Read + Send + 'static, tx: Sender<RunnerEvent>) {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for l in reader.lines().map_while(Result::ok) {
            let _ = tx.send(l.process_app_output().into());
        }
    });
}

/// Same as [`stream_stdout_as_app_log`], for the application's stderr.
pub fn stream_stderr_as_app_log(stderr: impl Read + Send + 'static, tx: Sender<RunnerEvent>) {
    thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for l in reader.lines().map_while(Result::ok) {
            let _ = tx.send(l.process_app_output().into());
        }
    });
}

/// Stream a pipe that packs several records into one line separated by carriage
/// returns (`devicectl --console`), styling every part individually.
pub fn stream_as_app_log_split_cr(pipe: impl Read + Send + 'static, tx: Sender<RunnerEvent>) {
    thread::spawn(move || {
        let reader = BufReader::new(pipe);
        for l in reader.lines().map_while(Result::ok) {
            for part in l.split('\r') {
                if !part.is_empty() {
                    let _ = tx.send(part.to_string().process_app_output().into());
                }
            }
        }
    });
}

pub fn stream_stdout_with_xcode_progress(
    stdout: impl Read + Send + 'static,
    tx: Sender<RunnerEvent>,
) {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        let mut build_count = 0;
        for l in reader.lines().map_while(Result::ok) {
            if l.contains("Compile") || l.contains("Process") || l.contains("Link") {
                build_count = (build_count + 2).min(99);
                let _ = tx.send(RunnerEvent::StatusChange(Status::Building(build_count)));
            } else if l.contains("** BUILD SUCCEEDED **") {
                let _ = tx.send(RunnerEvent::StatusChange(Status::Building(100)));
            }
            let _ = tx.send(RunnerEvent::BuildLog(l));
        }
    });
}

pub fn stream_stdout_with_gradle_progress(
    stdout: impl Read + Send + 'static,
    tx: Sender<RunnerEvent>,
) {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        let mut build_count = 0;
        for l in reader.lines().map_while(Result::ok) {
            if l.contains("Task :") {
                build_count = (build_count + 2).min(99);
                let _ = tx.send(RunnerEvent::StatusChange(Status::Building(build_count)));
            } else if l.contains("BUILD SUCCESSFUL") {
                let _ = tx.send(RunnerEvent::StatusChange(Status::Building(100)));
            }
            let _ = tx.send(RunnerEvent::BuildLog(l));
        }
    });
}

pub fn wait_for_child(current_child: &Arc<Mutex<Option<Child>>>) -> Option<ExitStatus> {
    loop {
        let mut guard = current_child.lock().unwrap();

        let child = guard.as_mut()?;

        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }

        drop(guard);
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests;
