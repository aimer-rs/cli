//! Choosing what drives a `cargo check` for a target triple.
//!
//! `cargo check` compiles no object code for the crates themselves, but it does
//! run every build script, and the `-sys` crates in the dependency tree
//! (`aws-lc-sys`, `ring`, ...) compile C for the *target* there. A bare
//! `cargo check --target <triple>` therefore only works while the machine has a
//! C toolchain for that triple:
//!
//! * Android needs the NDK's clang, which [`Ndk`](crate::commands::aimer_ndk::Ndk)
//!   already knows how to export, so no extra tool is involved.
//! * Linux and Windows from another host need a C compiler plus the target's
//!   libc headers. `cargo-zigbuild` (zig ships them) and `cargo-xwin` (it
//!   downloads the Windows SDK and CRT) provide that and wrap `cargo check`.
//!
//! [`route`] is a pure function of the triple, the host and which helpers are
//! installed, so every decision is unit tested without touching the machine.

use std::ffi::{OsStr, OsString};

use crate::commands::aimer_ndk::NdkTarget;

/// A tool that runs `cargo check` with the C toolchain `cargo` lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Helper {
    /// `cargo-zigbuild`: zig as the C compiler, for Linux and `windows-gnu`.
    Zigbuild,
    /// `cargo-xwin`: the Windows SDK and CRT, for `windows-msvc`.
    Xwin,
}

impl Helper {
    /// The name shown to the user.
    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Zigbuild => "cargo-zigbuild",
            Self::Xwin => "cargo-xwin",
        }
    }

    /// The program that runs `check` through this helper, and the arguments
    /// that come first. `cargo` is the program that runs cargo.
    ///
    /// `cargo-zigbuild` is run directly: cargo starts a plugin as
    /// `cargo-zigbuild zigbuild <args>`, and there `zigbuild` means *build*,
    /// so `cargo zigbuild check` is refused. `check` is its own subcommand of
    /// the binary. `cargo-xwin` has no such split: `xwin` is the plugin name
    /// and `check` follows it.
    pub(crate) fn invocation(self, cargo: &OsStr) -> (OsString, &'static [&'static str]) {
        match self {
            Self::Zigbuild => ("cargo-zigbuild".into(), &["check"]),
            Self::Xwin => (cargo.to_owned(), &["xwin", "check"]),
        }
    }

    /// The program and arguments that succeed only when the helper is
    /// installed.
    ///
    /// `--help` and not `--version`: `cargo-zigbuild` rejects the latter.
    pub(crate) fn probe(self, cargo: &OsStr) -> (OsString, &'static [&'static str]) {
        match self {
            Self::Zigbuild => ("cargo-zigbuild".into(), &["--help"]),
            Self::Xwin => (cargo.to_owned(), &["xwin", "--help"]),
        }
    }

    /// The command that installs this helper.
    pub(crate) const fn install_hint(self) -> &'static str {
        match self {
            Self::Zigbuild => "aimer components add zig zigbuild",
            Self::Xwin => "aimer components add xwin",
        }
    }
}

/// How a check for one target is run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// Plain `cargo check`: the host toolchain is enough.
    Cargo,
    /// `cargo check` with the NDK's compilers exported.
    Android(NdkTarget),
    /// The helper is installed and wraps `cargo check`.
    Helper(Helper),
    /// The target is foreign to the host and the helper is missing. The check
    /// still runs as plain `cargo check`, since a package without C build
    /// scripts passes anyway; the helper is only named if it fails.
    Unequipped(Helper),
}

/// The machine the check runs on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Host {
    pub(crate) os: &'static str,
    pub(crate) arch: &'static str,
}

impl Host {
    pub(crate) const fn current() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }
}

/// Pick how to check `triple` (`None` is the host's own default target).
///
/// `installed` reports whether a helper is available; it is only
/// asked about the one helper the triple needs.
pub(crate) fn route(
    triple: Option<&str>,
    host: Host,
    installed: impl Fn(Helper) -> bool,
) -> Route {
    let Some(triple) = triple else {
        return Route::Cargo;
    };
    if triple.contains("-linux-android")
        && let Some(target) = NdkTarget::parse(triple)
    {
        return Route::Android(target);
    }
    match helper_for(triple, host) {
        None => Route::Cargo,
        Some(helper) if installed(helper) => Route::Helper(helper),
        Some(helper) => Route::Unequipped(helper),
    }
}

/// The helper `triple` needs on `host`, or `None` when the host toolchain
/// covers it (or no helper could).
fn helper_for(triple: &str, host: Host) -> Option<Helper> {
    let arch = triple.split('-').next().unwrap_or_default();
    if triple.ends_with("-windows-msvc") {
        // Visual Studio cross-compiles between Windows architectures itself.
        (host.os != "windows").then_some(Helper::Xwin)
    } else if triple.contains("-windows-gnu") {
        (host.os != "windows").then_some(Helper::Zigbuild)
    } else if triple.contains("-linux-") {
        (host.os != "linux" || arch != host.arch).then_some(Helper::Zigbuild)
    } else {
        None
    }
}

/// The `rustup target add` line when `triple` is not among the installed
/// targets in `installed_stdout`, or `None` when it is (or rustup could not
/// be asked, so cargo's own error is left to speak).
pub(crate) fn missing_rust_target(installed_stdout: Option<&str>, triple: &str) -> Option<String> {
    use crate::commands::doctor::rust_targets::{install_hint, parse_installed};

    let installed = parse_installed(installed_stdout?);
    if installed.contains(&triple) {
        return None;
    }
    install_hint(&[triple])
}
