use std::io::Cursor;

use super::*;
use crate::commands::run::utilities::StyledLog;
use crate::console::state::strip_ansi;

/// The arguments `cargo_command` passes for `target` in `release` mode.
fn cargo_args(target: &CargoBuildTarget, release: bool) -> Vec<String> {
    cargo_command(target, release)
        .get_args()
        .map(|a| a.to_string_lossy().to_string())
        .collect()
}

#[test]
fn a_debug_build_carries_no_profile_flag() {
    for target in [
        CargoBuildTarget::Darwin,
        CargoBuildTarget::Ios {
            rust_target: "aarch64-apple-ios".to_string(),
        },
        CargoBuildTarget::IosSim {
            rust_target: "aarch64-apple-ios-sim".to_string(),
        },
        CargoBuildTarget::Android {
            rust_target: "aarch64-linux-android".to_string(),
        },
        CargoBuildTarget::Desktop {
            bin_name: "my_app".to_string(),
        },
    ] {
        let args = cargo_args(&target, false);
        assert!(!args.contains(&"--release".to_string()), "{args:?}");
    }
}

#[test]
fn a_release_build_asks_cargo_for_the_release_profile() {
    for target in [
        CargoBuildTarget::Darwin,
        CargoBuildTarget::Ios {
            rust_target: "aarch64-apple-ios".to_string(),
        },
        CargoBuildTarget::Android {
            rust_target: "aarch64-linux-android".to_string(),
        },
        CargoBuildTarget::Desktop {
            bin_name: "my_app".to_string(),
        },
    ] {
        let args = cargo_args(&target, true);
        assert!(args.contains(&"--release".to_string()), "{args:?}");
    }
}

#[test]
fn the_web_build_swaps_the_wasm_pack_profile_flag() {
    assert_eq!(
        cargo_args(&CargoBuildTarget::Web, false),
        vec![
            "build",
            "--debug",
            "--target",
            "web",
            "--out-dir",
            "builds/web/pkg"
        ]
    );
    assert_eq!(
        cargo_args(&CargoBuildTarget::Web, true),
        vec![
            "build",
            "--release",
            "--target",
            "web",
            "--out-dir",
            "builds/web/pkg"
        ]
    );
}

#[test]
fn every_cargo_driven_build_still_asks_for_json_messages() {
    for target in [
        CargoBuildTarget::Darwin,
        CargoBuildTarget::Ios {
            rust_target: "aarch64-apple-ios".to_string(),
        },
        CargoBuildTarget::Desktop {
            bin_name: "my_app".to_string(),
        },
    ] {
        let args = cargo_args(&target, true);
        assert!(
            args.contains(&cargo_message::MESSAGE_FORMAT.to_string()),
            "{args:?}"
        );
    }
}

#[test]
fn the_desktop_build_asks_cargo_for_the_application_binary() {
    let args = cargo_args(
        &CargoBuildTarget::Desktop {
            bin_name: "my-cool-app".to_string(),
        },
        false,
    );

    assert_eq!(
        args,
        vec![
            "build".to_string(),
            "--bin".to_string(),
            "my-cool-app".to_string(),
            cargo_message::MESSAGE_FORMAT.to_string(),
        ]
    );
    // A host build: cargo's default triple is the one the bundle runs on.
    assert!(!args.iter().any(|a| a == "--target"), "{args:?}");
    assert!(!args.iter().any(|a| a == "--lib"), "{args:?}");
}

#[test]
fn the_android_build_asks_cargo_for_json_messages() {
    let target = CargoBuildTarget::Android {
        rust_target: "aarch64-linux-android".to_string(),
    };
    assert_eq!(
        cargo_args(&target, false),
        [
            "rustc",
            "--lib",
            "--target",
            "aarch64-linux-android",
            "--crate-type",
            "cdylib",
            cargo_message::MESSAGE_FORMAT
        ]
    );
    let release = cargo_args(&target, true);
    assert_eq!(release.last().map(String::as_str), Some("--release"));
}

/// Collect every app log the reader thread produces for `input`, as the
/// console draws them with source locations shown.
fn app_logs(input: &str) -> Vec<String> {
    styled_app_logs(input)
        .iter()
        .map(|line| line.render(true))
        .collect()
}

/// Collect every app log the reader thread produces for `input`.
fn styled_app_logs(input: &str) -> Vec<StyledLog> {
    let (tx, rx) = crossbeam::channel::unbounded();
    stream_stdout_as_app_log(Cursor::new(input.to_string()), tx);
    let mut lines = Vec::new();
    while let Ok(event) = rx.recv() {
        match event {
            RunnerEvent::AppLog(line) => lines.push(line),
            _ => panic!("expected an app log"),
        }
    }
    lines
}

#[test]
fn reader_thread_renders_json_records() {
    let logs = app_logs(
        "{\"__aimer\":1,\"level\":\"error\",\"message\":\"boom\",\"file\":\"src/main.rs\",\"line\":3}\n",
    );

    assert_eq!(logs.len(), 1);
    assert!(logs[0].contains("[ERROR] boom"));
    assert!(logs[0].contains("(src/main.rs:3)"));
    assert!(!logs[0].contains("__aimer"));
}

#[test]
fn reader_thread_keeps_the_source_location_toggleable() {
    let logs = styled_app_logs(
        "{\"__aimer\":1,\"level\":\"error\",\"message\":\"boom\",\"file\":\"src/main.rs\",\"line\":3}\nplain\n",
    );

    assert!(logs[0].has_location());
    assert!(!logs[0].render(false).contains("src/main.rs"));
    assert!(!logs[1].has_location());
}

#[test]
fn reader_thread_passes_plain_output_through() {
    let logs = app_logs("plain println output\n");

    assert_eq!(logs, vec!["plain println output".to_string()]);
}

#[test]
fn reader_thread_keeps_unparsable_json_verbatim() {
    let broken = r#"{"level":"info","message":oops}"#;
    let logs = app_logs(&format!("{broken}\n"));

    assert_eq!(logs, vec![broken.to_string()]);
}

#[test]
fn reader_thread_preserves_line_order() {
    let logs = app_logs("first\n{\"level\":\"info\",\"message\":\"second\"}\nthird\n");

    assert_eq!(logs.len(), 3);
    assert_eq!(logs[0], "first");
    assert!(logs[1].contains("[INFO] second"));
    assert_eq!(logs[2], "third");
}

// ── Cargo JSON build output ──────────────────────────────────────

/// Collect the build log lines the JSON reader thread produces for `input`,
/// plus the report it hands back, as plain text.
fn cargo_json_build(input: &str) -> (Vec<String>, Vec<String>) {
    let (tx, rx) = crossbeam::channel::unbounded();
    let reader = stream_cargo_json(Cursor::new(input.to_string()), tx, thread::spawn(|| 0));
    let report = reader.join().expect("reader thread");
    let mut lines = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            RunnerEvent::BuildLog(line) => lines.push(strip_ansi(&line)),
            // Progress is checked on its own; this helper is about the log.
            RunnerEvent::StatusChange(_) => {}
            _ => panic!("expected a build log"),
        }
    }
    (
        lines,
        report.lines().iter().map(|l| strip_ansi(l)).collect(),
    )
}

/// A `compiler-message` line as cargo writes it, rendered the way rustc
/// would print it.
fn compiler_message(level: &str, message: &str, code: &str) -> String {
    format!(
        r#"{{"reason":"compiler-message","target":{{"name":"app","kind":["lib"]}},"message":{{"level":"{level}","message":"{message}","code":{{"code":"{code}"}},"spans":[{{"file_name":"src/lib.rs","line_start":4,"column_start":9,"is_primary":true}}],"rendered":"{level}[{code}]: {message}\n --> src/lib.rs:4:9\n"}}}}"#
    )
}

#[test]
fn cargo_json_reader_replays_diagnostics_like_cargo() {
    let (lines, _) = cargo_json_build(&format!(
        "{}\n",
        compiler_message("error", "mismatched types", "E0308")
    ));

    assert_eq!(
        lines,
        vec![
            "error[E0308]: mismatched types".to_string(),
            " --> src/lib.rs:4:9".to_string(),
            // Cargo separates diagnostics with a blank line.
            String::new(),
        ]
    );
}

#[test]
fn cargo_json_reader_hides_the_json_bookkeeping() {
    let (lines, report) = cargo_json_build(concat!(
        r#"{"reason":"compiler-artifact","target":{"name":"app","kind":["lib"]}}"#,
        "\n",
        r#"{"reason":"build-script-executed","package_id":"app"}"#,
        "\n",
        r#"{"reason":"build-finished","success":true}"#,
        "\n",
    ));

    assert!(lines.is_empty(), "{lines:?}");
    assert!(report.is_empty());
}

#[test]
fn cargo_json_reader_forwards_output_that_is_not_a_cargo_message() {
    let (lines, report) = cargo_json_build("build script says hello\n");

    assert_eq!(lines, vec!["build script says hello".to_string()]);
    assert!(report.is_empty());
}

#[test]
fn cargo_json_reader_collects_every_error_into_the_report() {
    let (lines, report) = cargo_json_build(&format!(
        "{}\n{}\n{}\n{}\n",
        compiler_message("warning", "unused variable", "W0001"),
        compiler_message("error", "mismatched types", "E0308"),
        compiler_message("error", "cannot find function", "E0425"),
        r#"{"reason":"build-finished","success":false}"#
    ));

    // Everything is still streamed as it arrives, in cargo's own shape.
    assert!(lines.iter().any(|l| l.contains("warning[W0001]")));
    assert!(lines.iter().any(|l| l.contains("error[E0308]")));

    // And the errors — only the errors — come back grouped.
    assert!(report.iter().any(|l| l.contains("Compile Error")));
    assert!(report.iter().any(|l| l.contains("mismatched types")));
    assert!(report.iter().any(|l| l.contains("cannot find function")));
    assert!(!report.iter().any(|l| l.contains("unused variable")));
    assert!(report.last().unwrap().contains("2 errors"));
}

#[test]
fn cargo_json_reader_reports_nothing_for_a_clean_build() {
    let (_, report) = cargo_json_build(&format!(
        "{}\n{}\n",
        compiler_message("warning", "unused variable", "W0001"),
        r#"{"reason":"build-finished","success":true}"#
    ));

    assert!(report.is_empty());
}

#[test]
fn cargo_json_reader_preserves_line_order() {
    let (lines, _) = cargo_json_build(&format!(
        "first\n{}\nlast\n",
        compiler_message("error", "boom", "E0001")
    ));

    assert_eq!(lines.first().unwrap(), "first");
    assert!(lines[1].contains("error[E0001]: boom"));
    assert_eq!(lines.last().unwrap(), "last");
    assert_eq!(lines.len(), 5, "{lines:?}");
}

#[test]
fn cargo_json_is_requested_for_cargo_driven_targets_only() {
    assert!(CargoBuildTarget::Darwin.speaks_cargo_json());
    assert!(
        CargoBuildTarget::Ios {
            rust_target: "aarch64-apple-ios".to_string()
        }
        .speaks_cargo_json()
    );
    assert!(
        CargoBuildTarget::IosSim {
            rust_target: "aarch64-apple-ios-sim".to_string()
        }
        .speaks_cargo_json()
    );
    assert!(
        CargoBuildTarget::Desktop {
            bin_name: "my_app".to_string()
        }
        .speaks_cargo_json()
    );
    assert!(
        CargoBuildTarget::Android {
            rust_target: "aarch64-linux-android".to_string()
        }
        .speaks_cargo_json()
    );
    // wasm-pack drives cargo itself and drops the flag, so it renders its
    // diagnostics as text, which the stderr reader scrapes back into a
    // report.
    assert!(!CargoBuildTarget::Web.speaks_cargo_json());
}

/// The report the stderr reader builds for `input`, and the build log lines
/// it forwarded.
fn stderr_build(input: &str, collect: bool) -> (Vec<String>, Vec<String>) {
    let (tx, rx) = crossbeam::channel::unbounded();
    let reader = stream_stderr_with_cargo_progress(Cursor::new(input.to_string()), tx, collect);
    let report = reader.join().expect("reader thread");
    let mut lines = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let RunnerEvent::BuildLog(line) = event {
            lines.push(strip_ansi(&line));
        }
    }
    (
        lines,
        report.lines().iter().map(|l| strip_ansi(l)).collect(),
    )
}

/// The rendering cargo writes on stderr when it, rather than the console,
/// formats the diagnostics — the case for `wasm-pack`.
const RENDERED_STDERR: &str = concat!(
    "   Compiling demo v0.1.0 (/tmp/demo)\n",
    "error[E0308]: mismatched types\n",
    " --> src/lib.rs:1:21\n",
    "  |\n",
    "\n",
    "error: could not compile `demo` (lib) due to 1 previous error\n",
);

#[test]
fn the_stderr_reader_recovers_the_report_of_a_rendered_build() {
    let (lines, report) = stderr_build(RENDERED_STDERR, true);

    // The output itself is still forwarded verbatim ...
    assert!(lines.iter().any(|l| l.contains("Compiling demo")));
    assert!(lines.iter().any(|l| l.contains("error[E0308]")));
    // ... and the errors come back as the same grouped block the JSON path
    // produces for the other targets.
    assert!(report.iter().any(|l| l.contains("Compile Error")));
    assert!(report.iter().any(|l| l.contains("mismatched types")));
    assert!(report.last().unwrap().contains("1 error"));
}

#[test]
fn the_stderr_reader_reports_nothing_when_the_diagnostics_come_as_json() {
    // The JSON reader owns the report then; scraping the same errors off
    // stderr as well would list every one of them twice.
    let (lines, report) = stderr_build(RENDERED_STDERR, false);

    assert!(lines.iter().any(|l| l.contains("error[E0308]")));
    assert!(report.is_empty());
}

#[test]
fn compile_progress_is_proportional_with_known_total() {
    assert_eq!(compile_progress(0, 100), 0);
    assert_eq!(compile_progress(1, 100), 1);
    assert_eq!(compile_progress(50, 100), 50);
    assert_eq!(compile_progress(99, 100), 99);
}

#[test]
fn finished_units_advance_the_compile_percentage_even_when_fresh() {
    let artifact = |name: &str, kind: &str| {
        format!(
            r#"{{"reason":"compiler-artifact","package_id":"{name}","target":{{"name":"{name}","kind":["{kind}"]}},"fresh":true}}"#
        )
    };
    // `a` has a build script and a second build: it still counts once.
    let input = [
        artifact("a", "custom-build"),
        artifact("a", "lib"),
        artifact("a", "lib"),
        artifact("b", "lib"),
        artifact("c", "lib"),
    ]
    .join("\n");
    let (tx, rx) = crossbeam::channel::unbounded();

    stream_cargo_json(Cursor::new(input), tx, thread::spawn(|| 4))
        .join()
        .unwrap();

    let percentages: Vec<u8> = rx
        .try_iter()
        .filter_map(|event| match event {
            RunnerEvent::StatusChange(Status::Compiling(pct)) => Some(pct),
            _ => None,
        })
        .collect();
    assert_eq!(percentages, [25, 50, 75], "one update per finished package");
}

#[test]
fn a_download_summary_is_told_apart_from_a_single_crate() {
    assert!(is_download_summary(
        "  Downloaded 12 crates (3.4MiB) in 2.1s"
    ));
    assert!(!is_download_summary("  Downloaded serde v1.0.228"));
    assert!(!is_download_summary("  Downloading crates ..."));
}

#[test]
fn download_progress_follows_the_registry_package_count() {
    assert_eq!(download_progress(0, 200), 0);
    assert_eq!(download_progress(50, 200), 25);
    assert_eq!(download_progress(500, 200), 99);
}

#[test]
fn cargo_reports_downloads_as_their_own_status() {
    let (tx, rx) = crossbeam::channel::unbounded();
    let stderr = std::io::Cursor::new(
        "Downloading crates ...\n Downloaded serde v1.0.228\n Downloaded 1 crates (10KiB) in 1s\n",
    );

    stream_stderr_with_cargo_progress(stderr, tx, false)
        .join()
        .unwrap();

    let statuses: Vec<Status> = rx
        .try_iter()
        .filter_map(|event| match event {
            RunnerEvent::StatusChange(status) => Some(status),
            _ => None,
        })
        .collect();
    assert!(matches!(statuses.first(), Some(Status::Downloading(0))));
    assert_eq!(statuses.last(), Some(&Status::Downloading(100)));
    assert!(!statuses.iter().any(|s| matches!(s, Status::Fetching(_))));
}

#[test]
fn compile_progress_never_reaches_100_before_finished() {
    // Even when the compiled count matches or exceeds the estimate, the bar
    // stays below 100 until the explicit `Finished` line sets it to 100.
    assert_eq!(compile_progress(100, 100), 99);
    assert!(compile_progress(200, 100) < 100);
    assert_eq!(compile_progress(1000, 100), 99);
}

#[test]
fn compile_progress_climbs_smoothly_without_a_total() {
    // total == 0 (unknown): denominator grows with `compiled`, so the value
    // climbs toward 99 instead of sticking immediately.
    assert_eq!(compile_progress(0, 0), 0);
    assert_eq!(compile_progress(1, 0), 50);
    assert_eq!(compile_progress(3, 0), 75);
    assert!(compile_progress(50, 0) < compile_progress(200, 0));
    assert!(compile_progress(200, 0) <= 99);
}

#[test]
fn compile_progress_grows_when_total_underestimates() {
    // Underestimated total must not pin the bar; it keeps climbing.
    let early = compile_progress(10, 5);
    let later = compile_progress(40, 5);
    assert!(later > early);
    assert!(later <= 99);
}
