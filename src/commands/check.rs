//! `aimer check`: `cargo check`, with cross targets that work.
//!
//! `aimer check` runs in the current Cargo workspace and does not need an
//! `Aimer.toml`, so it works on the framework itself as well as on apps. With
//! `--target <triple>` it also sets up the C toolchain the target's build
//! scripts need; see [`toolchain`] for what that is per target.

mod toolchain;

use std::ffi::OsString;
use std::process::Command;

use anyhow::{Context, bail};

use crate::commands::components::ensure_ndk;
use crate::commands::doctor::is_tool_available;
use crate::commands::doctor::rust_targets::installed_targets;
use toolchain::{Helper, Host, Route, missing_rust_target, route};

#[cfg(test)]
mod tests;

/// Arguments of `aimer check`.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct CheckArgs {
    /// Rust target triple to check for, e.g. x86_64-unknown-linux-gnu,
    /// x86_64-pc-windows-msvc or aarch64-linux-android
    #[arg(short, long, value_name = "TRIPLE")]
    pub target: Option<String>,

    /// Check only this package
    #[arg(short, long, conflicts_with = "workspace")]
    pub package: Option<String>,

    /// Check every package in the workspace
    #[arg(long)]
    pub workspace: bool,

    /// Check every target: libraries, binaries, examples, tests and benches
    #[arg(long, conflicts_with = "tests")]
    pub all_targets: bool,

    /// Check the tests too
    #[arg(long)]
    pub tests: bool,

    /// Features to enable, comma separated
    #[arg(short = 'F', long, value_delimiter = ',')]
    pub features: Vec<String>,

    /// Enable every feature
    #[arg(long)]
    pub all_features: bool,

    /// Disable the default features
    #[arg(long)]
    pub no_default_features: bool,

    /// Check with the release profile
    #[arg(short, long)]
    pub release: bool,

    /// Fail instead of updating Cargo.lock
    #[arg(long)]
    pub locked: bool,

    /// More arguments for `cargo check`, after `--`
    #[arg(last = true)]
    pub cargo_args: Vec<String>,
}

/// Non-interactive check entry point used by `aimer check`.
///
/// Stdio is inherited, so cargo's diagnostics reach the terminal (or CI log)
/// exactly as `cargo check` prints them.
pub fn execute(args: CheckArgs) -> anyhow::Result<()> {
    if let Some(triple) = args.target.as_deref() {
        let installed = installed_targets();
        if let Some(hint) = missing_rust_target(installed.as_deref(), triple) {
            bail!("the Rust target '{triple}' is not installed; run `{hint}`");
        }
    }

    let route = route(args.target.as_deref(), Host::current(), |helper| {
        let (program, probe) = helper.probe(&cargo_program());
        is_tool_available(&program.to_string_lossy(), probe)
    });
    let mut command = match route {
        Route::Cargo | Route::Unequipped(_) => cargo_check(&args, None),
        Route::Helper(helper) => cargo_check(&args, Some(helper)),
        Route::Android(target) => {
            // Found up front (offering to install it when missing) so a
            // missing NDK is reported as such and not as a compiler lookup
            // failure inside a build script.
            let ndk = ensure_ndk()?;
            let mut command = cargo_check(&args, None);
            command.envs(ndk_envs(&ndk, target));
            command
        }
    };

    println!("Checking{}...", target_suffix(&args));
    let status = command
        .status()
        .with_context(|| format!("failed to start cargo for{}", target_suffix(&args)))?;
    if status.success() {
        println!("Check finished successfully{}.", target_suffix(&args));
        return Ok(());
    }

    if let Route::Unequipped(helper) = route {
        eprintln!(
            "\nThis is a cross check from {} and `{}` is not installed. If the errors \
             above are a missing C compiler or header (`aws-lc-sys`, `ring` and other build \
             scripts compile C for the target), install it with `{}`",
            std::env::consts::OS,
            helper.display_name(),
            helper.install_hint()
        );
    }
    bail!("check failed{}", target_suffix(&args))
}

fn target_suffix(args: &CheckArgs) -> String {
    args.target
        .as_deref()
        .map(|triple| format!(" for target '{triple}'"))
        .unwrap_or_default()
}

fn cargo_program() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// The NDK environment for `target`, without the linker page-size flag.
///
/// A check never links, so the flag would only make cargo rebuild everything
/// that an ordinary `cargo check` of the same target already compiled.
fn ndk_envs(
    ndk: &crate::commands::aimer_ndk::Ndk,
    target: crate::commands::aimer_ndk::NdkTarget,
) -> impl Iterator<Item = (String, OsString)> {
    ndk.envs(target, crate::commands::aimer_ndk::DEFAULT_PLATFORM)
        .into_iter()
        .filter(|(key, _)| !key.ends_with("_RUSTFLAGS"))
}

/// `cargo check`, or the helper's own `check`, with the options of `args`.
fn cargo_check(args: &CheckArgs, helper: Option<Helper>) -> Command {
    let (program, leading) = match helper {
        Some(helper) => helper.invocation(&cargo_program()),
        None => (cargo_program(), &["check"][..]),
    };
    let mut cargo = Command::new(program);
    cargo.args(leading);
    if let Some(package) = &args.package {
        cargo.args(["--package", package]);
    }
    if args.workspace {
        cargo.arg("--workspace");
    }
    if args.all_targets {
        cargo.arg("--all-targets");
    }
    if args.tests {
        cargo.arg("--tests");
    }
    if let Some(triple) = &args.target {
        cargo.args(["--target", triple]);
    }
    if !args.features.is_empty() {
        cargo.args(["--features", &args.features.join(",")]);
    }
    if args.all_features {
        cargo.arg("--all-features");
    }
    if args.no_default_features {
        cargo.arg("--no-default-features");
    }
    if args.release {
        cargo.arg("--release");
    }
    if args.locked {
        cargo.arg("--locked");
    }
    cargo.args(&args.cargo_args);
    cargo
}
