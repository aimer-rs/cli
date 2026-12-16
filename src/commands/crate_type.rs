//! The one crate type each platform build asks cargo for.
//!
//! A project's `[lib] crate-type` lists everything the package may be built
//! as (`aimer init` writes `cdylib`, `staticlib` and `rlib`), but a platform
//! build consumes exactly one artifact: Xcode links the `staticlib`, the APK
//! packages the `cdylib`. Building the rest is wasted work, and listing `rlib`
//! next to `staticlib` made a release macOS archive 5.4 times larger (588 MB
//! against 109 MB) and the linked app 38% bigger in one measured project.
//!
//! `cargo rustc --crate-type` replaces the manifest's list for that one
//! invocation, so the manifest stays as the user wrote it. It is only
//! accepted by `cargo rustc`, which is why the library builds go through it
//! and not through `cargo build`.

use std::process::Command;

/// What a platform build links or packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CrateType {
    /// `lib<name>.a`, linked into the Xcode app of macOS and iOS.
    Staticlib,
    /// `lib<name>.so`, loaded by the Android activity.
    Cdylib,
}

impl CrateType {
    /// The value of `--crate-type`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Staticlib => "staticlib",
            Self::Cdylib => "cdylib",
        }
    }

    /// The type the library for the Rust `triple` is built as, or `None` for a
    /// triple that has no platform shell to feed (the manifest decides there).
    pub(crate) fn for_triple(triple: &str) -> Option<Self> {
        if triple.ends_with("-apple-darwin") || triple.contains("-apple-ios") {
            Some(Self::Staticlib)
        } else if triple.ends_with("-linux-android") || triple.ends_with("-linux-androideabi") {
            Some(Self::Cdylib)
        } else {
            None
        }
    }
}

/// Add `--crate-type` for `triple` to a `cargo rustc` command.
///
/// Call it before the `--` that starts the compiler's own arguments: cargo
/// reads `--crate-type`, rustc never sees it as an argument of its own.
pub(crate) fn apply(cargo: &mut Command, triple: &str) {
    if let Some(crate_type) = CrateType::for_triple(triple) {
        cargo.arg("--crate-type").arg(crate_type.as_str());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(triple: &str) -> Vec<String> {
        let mut cargo = Command::new("cargo");
        apply(&mut cargo, triple);
        cargo
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn apple_triples_build_the_static_library_xcode_links() {
        for triple in ["aarch64-apple-darwin", "aarch64-apple-ios", "aarch64-apple-ios-sim", "x86_64-apple-ios"] {
            assert_eq!(args(triple), ["--crate-type", "staticlib"], "{triple}");
        }
    }

    #[test]
    fn android_triples_build_the_shared_object_the_apk_packages() {
        for triple in [
            "aarch64-linux-android",
            "x86_64-linux-android",
            "i686-linux-android",
            "armv7-linux-androideabi",
        ] {
            assert_eq!(args(triple), ["--crate-type", "cdylib"], "{triple}");
        }
    }

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    /// Every library build that `aimer run` and `aimer build` start must go
    /// through `cargo rustc`, the only subcommand that accepts the flag.
    #[test]
    fn the_run_and_build_commands_ask_for_one_crate_type() {
        use crate::commands::run::cargo_build::{CargoBuildTarget, cargo_command};

        let ios = "aarch64-apple-ios".to_string();
        let android = "aarch64-linux-android".to_string();
        let runs = [
            (cargo_command(&CargoBuildTarget::Darwin, false), "staticlib"),
            (
                cargo_command(&CargoBuildTarget::Ios { rust_target: ios.clone() }, true),
                "staticlib",
            ),
            (
                cargo_command(&CargoBuildTarget::IosSim { rust_target: ios }, false),
                "staticlib",
            ),
            (
                cargo_command(&CargoBuildTarget::Android { rust_target: android }, true),
                "cdylib",
            ),
        ];
        for (command, expected) in &runs {
            let args = args_of(command);
            assert_eq!(args[0], "rustc", "{args:?}");
            let at = args.iter().position(|arg| arg == "--crate-type").expect("--crate-type");
            assert_eq!(args[at + 1], *expected, "{args:?}");
            assert_eq!(args.iter().filter(|arg| *arg == "--crate-type").count(), 1, "{args:?}");
            if let Some(rustc_args) = args.iter().position(|arg| arg == "--") {
                assert!(at < rustc_args, "{args:?}");
            }
        }
    }

    #[test]
    fn other_triples_keep_the_manifest_crate_types() {
        for triple in ["x86_64-unknown-linux-gnu", "wasm32-unknown-unknown", "", "apple"] {
            assert!(args(triple).is_empty(), "{triple}");
        }
    }
}
