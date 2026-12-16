//! Options every `aimer` command accepts, and `--env` in particular.
//!
//! `--env KEY=VALUE` is applied to the environment of the `aimer` process
//! itself, once, before anything is spawned. Everything `aimer` starts then
//! inherits it, whichever command that is: `cargo` (so `env!("KEY")` and
//! `option_env!("KEY")` in the app see it at compile time, and cargo rebuilds
//! the crates that read it when it changes), `xcodebuild`, `gradle`, `trunk`,
//! and the app on macOS and desktop (so `std::env::var("KEY")` sees it at run
//! time).
//!
//! A variable that the process already has wins over `--env`, so a value from
//! the shell, a CI job or a wrapper script is never overridden by a default
//! typed on the command line.

use std::ffi::{OsStr, OsString};

use clap::Args;

/// The prefix with which `xcrun simctl launch` hands a variable to the app it
/// starts in the iOS Simulator. The simulator app does not inherit the
/// environment of `simctl`, only the variables that carry this prefix.
const SIMCTL_CHILD_PREFIX: &str = "SIMCTL_CHILD_";

/// One `--env KEY=VALUE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

impl EnvVar {
    /// Parse `KEY=VALUE`, splitting at the first `=` so the value may hold
    /// more of them. An empty value (`KEY=`) is allowed; an empty key, a
    /// missing `=` and a NUL byte are not, since none can be put in an
    /// environment.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (key, value) = text
            .split_once('=')
            .ok_or_else(|| format!("'{text}' is not KEY=VALUE"))?;
        if key.is_empty() {
            return Err(format!("'{text}' has no name before '='"));
        }
        if text.contains('\0') {
            return Err("an environment variable cannot hold a NUL byte".to_string());
        }
        Ok(Self {
            key: key.to_string(),
            value: value.to_string(),
        })
    }
}

/// The options that are valid before or after any subcommand.
#[derive(Args, Debug, Default)]
pub struct GlobalArgs {
    /// Enable verbose (debug) logging
    #[arg(long, global = true)]
    pub verbose: bool,

    /// Set an environment variable, `KEY=VALUE`, for the build and the app.
    /// Repeat it for more than one. A variable already in the environment
    /// wins. The app sees it at run time on macOS, desktop and the iOS
    /// Simulator, and `env!` sees it at compile time on every target.
    #[arg(
        long = "env",
        value_name = "KEY=VALUE",
        global = true,
        value_parser = EnvVar::parse
    )]
    pub env: Vec<EnvVar>,
}

impl GlobalArgs {
    /// Put the `--env` variables into this process's environment.
    ///
    /// # Safety of the call
    ///
    /// Changing the environment races with any thread that reads it, so call
    /// this once from `main`, right after parsing the arguments and before the
    /// first thread is started.
    pub fn apply_env(&self) {
        let process_env = |key: &str| std::env::var_os(key);
        for (key, value) in env_to_set(&self.env, process_env) {
            // SAFETY: only `main` calls this, before any thread exists (see above).
            unsafe { std::env::set_var(key, value) };
        }
    }
}

/// What to put into the environment for `vars`, given how to read the
/// environment as it is.
///
/// * The last `--env` for a name wins over earlier ones.
/// * A name the environment already has is left alone.
/// * Each name also gets a `SIMCTL_CHILD_` twin, holding the value the name
///   ends up with (the one already in the environment, if there is one), so
///   the app in the iOS Simulator sees the same value as every other target.
///   The twin is itself left alone when the environment has it.
fn env_to_set(
    vars: &[EnvVar],
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Vec<(String, OsString)> {
    let mut last: Vec<&EnvVar> = Vec::with_capacity(vars.len());
    for var in vars {
        match last.iter_mut().find(|seen| seen.key == var.key) {
            Some(seen) => *seen = var,
            None => last.push(var),
        }
    }

    let mut to_set = Vec::with_capacity(last.len() * 2);
    for var in last {
        let existing = lookup(&var.key);
        let effective = existing.clone().unwrap_or_else(|| OsStr::new(&var.value).to_owned());
        if existing.is_none() {
            to_set.push((var.key.clone(), effective.clone()));
        }
        let twin = format!("{SIMCTL_CHILD_PREFIX}{}", var.key);
        if lookup(&twin).is_none() {
            to_set.push((twin, effective));
        }
    }
    to_set
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(key: &str, value: &str) -> EnvVar {
        EnvVar {
            key: key.to_string(),
            value: value.to_string(),
        }
    }

    fn set(vars: &[EnvVar], process: &[(&str, &str)]) -> Vec<(String, String)> {
        env_to_set(vars, |key| {
            process
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| OsString::from(value))
        })
        .into_iter()
        .map(|(key, value)| (key, value.to_string_lossy().into_owned()))
        .collect()
    }

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_string(), value.to_string())
    }

    #[test]
    fn a_pair_splits_at_the_first_equals_sign() {
        assert_eq!(EnvVar::parse("A=1"), Ok(var("A", "1")));
        assert_eq!(EnvVar::parse("A=b=c"), Ok(var("A", "b=c")));
        assert_eq!(EnvVar::parse("A="), Ok(var("A", "")));
        assert_eq!(
            EnvVar::parse("ROOT=/Users/me/My Projects"),
            Ok(var("ROOT", "/Users/me/My Projects"))
        );
        assert_eq!(EnvVar::parse("NAME=é漢字🙂"), Ok(var("NAME", "é漢字🙂")));
    }

    #[test]
    fn a_pair_without_a_name_or_an_equals_sign_is_refused() {
        assert!(EnvVar::parse("").is_err());
        assert!(EnvVar::parse("A").is_err());
        assert!(EnvVar::parse("=1").is_err());
        assert!(EnvVar::parse("A=\0").is_err());
    }

    #[test]
    fn a_new_variable_is_set_with_its_simulator_twin() {
        assert_eq!(
            set(&[var("REFRACTOR_ROOT", "/x")], &[]),
            [
                pair("REFRACTOR_ROOT", "/x"),
                pair("SIMCTL_CHILD_REFRACTOR_ROOT", "/x"),
            ]
        );
    }

    #[test]
    fn the_environment_wins_over_the_command_line() {
        // The name is kept, and the simulator is given the value that won.
        assert_eq!(
            set(&[var("A", "from-flag")], &[("A", "from-shell")]),
            [pair("SIMCTL_CHILD_A", "from-shell")]
        );
        // An environment that has the twin as well is left entirely alone.
        assert!(
            set(
                &[var("A", "from-flag")],
                &[("A", "x"), ("SIMCTL_CHILD_A", "y")]
            )
            .is_empty()
        );
    }

    #[test]
    fn an_empty_variable_in_the_environment_still_wins() {
        assert_eq!(
            set(&[var("A", "flag")], &[("A", "")]),
            [pair("SIMCTL_CHILD_A", "")]
        );
    }

    #[test]
    fn the_last_value_for_a_name_wins() {
        assert_eq!(
            set(&[var("A", "1"), var("B", "x"), var("A", "2")], &[]),
            [
                pair("A", "2"),
                pair("SIMCTL_CHILD_A", "2"),
                pair("B", "x"),
                pair("SIMCTL_CHILD_B", "x"),
            ]
        );
    }

    #[test]
    fn no_variables_changes_nothing() {
        assert!(set(&[], &[("A", "1")]).is_empty());
    }
}
