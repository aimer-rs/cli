//! Features that are still being tried out: `aimer +nightly run -Z <FEATURE>`.
//!
//! The `+nightly` selector is an explicit acknowledgement that a feature may
//! change or disappear. It selects nothing about the Rust toolchain.

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::ValueEnum;

const SELECTOR: &str = "+nightly";

/// One value of `-Z`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Feature {
    /// Reuse compiled crates.io and git dependencies between projects (macOS
    /// debug builds).
    CrateCache,
}

impl Feature {
    fn cli_name(self) -> &'static str {
        match self {
            Self::CrateCache => "crate-cache",
        }
    }
}

/// Take `+nightly` out of the command line when it directly follows the program
/// name. Clap never sees it, so its errors and suggestions for mistyped
/// subcommands stay as they are.
pub fn take_selector(args: impl IntoIterator<Item = OsString>) -> (bool, Vec<OsString>) {
    let mut args: Vec<OsString> = args.into_iter().collect();
    let selected = args.get(1).is_some_and(|arg| arg == SELECTOR);
    if selected {
        args.remove(1);
    }
    (selected, args)
}

/// Refuse a feature without the selector, and the selector without a feature.
pub fn validate(selected: bool, features: &[Feature]) -> anyhow::Result<()> {
    match (selected, features.first()) {
        (false, Some(feature)) => anyhow::bail!(
            "'-Z {name}' requires the nightly selector; use 'aimer +nightly run -Z {name}'",
            name = feature.cli_name()
        ),
        (true, None) => anyhow::bail!(
            "'+nightly' is reserved for unstable Aimer features; use 'aimer +nightly run -Z crate-cache'"
        ),
        _ => Ok(()),
    }
}

static CRATE_CACHE: AtomicBool = AtomicBool::new(false);

/// Turn features on for the rest of this process, restarts of the app included.
pub fn enable(features: &[Feature]) {
    for feature in features {
        match feature {
            Feature::CrateCache => CRATE_CACHE.store(true, Ordering::Relaxed),
        }
    }
}

pub fn is_enabled(feature: Feature) -> bool {
    match feature {
        Feature::CrateCache => CRATE_CACHE.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(args: &[&str]) -> (bool, Vec<OsString>) {
        take_selector(args.iter().map(OsString::from))
    }

    #[test]
    fn the_selector_is_taken_only_right_after_the_program() {
        assert_eq!(
            take(&["aimer", "+nightly", "run"]),
            (true, vec!["aimer".into(), "run".into()])
        );
        let (selected, args) = take(&["aimer", "run", "+nightly"]);
        assert!(!selected);
        assert_eq!(args.len(), 3);
    }

    #[test]
    fn a_feature_and_the_selector_need_each_other() {
        assert!(validate(true, &[Feature::CrateCache]).is_ok());
        assert!(validate(false, &[]).is_ok());
        assert!(validate(true, &[]).is_err());
        let error = validate(false, &[Feature::CrateCache]).unwrap_err();
        assert!(error.to_string().contains("aimer +nightly run -Z crate-cache"));
    }
}
