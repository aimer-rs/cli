//! Syncing the version of `[package]` into the platform files.
//!
//! The scaffolds ship with a placeholder version (`1.0` in `Info.plist`, `1.0`
//! and `1` in `build.gradle.kts`). `aimer assemble`, `aimer run` and `aimer
//! package` replace it with the version `Aimer.toml` declares for the build:
//! `[package]`, or `[profile.debug.package]` laid over it for a debug build.
//!
//! `Info.plist` gets `CFBundleShortVersionString` in a generated block, the
//! way `[permissions]` does, and the scaffold's own entry stays as a comment.
//! The Android `versionName` and `versionCode` are lines of `build.gradle.kts`
//! with no room for a block, so those two lines are rewritten in place. The
//! build number, `CFBundleVersion`, is left to the project.

use std::path::Path;

use anyhow::Context;

use super::{block, plist, read, write_if_changed};
use crate::commands::assemble::Reporter;

/// The key `Aimer.toml`'s version is written under in an `Info.plist`.
const APPLE_VERSION_KEY: &str = "CFBundleShortVersionString";

/// The `Info.plist` entries for `version`: none when the version is empty.
///
/// Apple wants numbers and dots, so `1.2.3-beta+4` becomes `1.2.3`.
pub(super) fn apple_entries(version: &str) -> Vec<(String, String)> {
    let core = version.split(['-', '+']).next().unwrap_or_default().trim();
    if core.is_empty() {
        return Vec::new();
    }
    vec![(APPLE_VERSION_KEY.to_string(), core.to_string())]
}

/// Make the `Info.plist` at `path` carry `entries` (see [`apple_entries`]).
pub(super) fn sync_plist_file(
    path: &Path,
    entries: &[(String, String)],
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, false, reporter)? else {
        return Ok(());
    };
    let out = plist::sync_marked(&text, entries, block::VERSION)
        .with_context(|| format!("syncing {}", path.display()))?;

    let shown = path.display();
    for item in &out.overridden {
        reporter.note(format!(
            "Version: {shown}: {} was \"{}\", Aimer.toml sets \"{}\"; the previous entry is kept as a comment",
            item.key, item.previous, item.new
        ));
    }
    if !out.added.is_empty() {
        reporter.note(format!("Version: wrote {} into {shown}", out.added.join(", ")));
    }
    if entries.is_empty() && out.removed_block {
        reporter.note(format!("Version: removed the generated block from {shown}"));
    }
    write_if_changed(path, &text, &out.text)
}

/// What [`gradle`] did to a build script.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct GradleSync {
    pub text: String,
    /// Settings that were written, as `versionName 1.2.3`.
    pub wrote: Vec<String>,
    /// Settings that were asked for but have no line to change.
    pub missing: Vec<&'static str>,
}

/// `text` with the `versionName` and `versionCode` lines set to the values
/// given. A value that is `None` leaves its line alone.
pub(super) fn gradle(text: &str, name: Option<&str>, code: Option<u32>) -> GradleSync {
    let mut sync = GradleSync {
        text: String::with_capacity(text.len()),
        wrote: Vec::new(),
        missing: Vec::new(),
    };
    let (mut name_done, mut code_done) = (false, false);
    for line in text.split_inclusive('\n') {
        let replacement = match (name, code) {
            (Some(name), _) if !name_done && setting(line, "versionName") => {
                name_done = true;
                sync.wrote.push(format!("versionName {name}"));
                Some(format!("versionName = \"{}\"", kotlin_escape(name)))
            }
            (_, Some(code)) if !code_done && setting(line, "versionCode") => {
                code_done = true;
                sync.wrote.push(format!("versionCode {code}"));
                Some(format!("versionCode = {code}"))
            }
            _ => None,
        };
        match replacement {
            Some(setting) => {
                let indent = &line[..line.len() - line.trim_start().len()];
                let ending = &line[line.trim_end_matches(['\r', '\n']).len()..];
                sync.text.push_str(&format!("{indent}{setting}{ending}"));
            }
            None => sync.text.push_str(line),
        }
    }
    if name.is_some() && !name_done {
        sync.missing.push("versionName");
    }
    if code.is_some() && !code_done {
        sync.missing.push("versionCode");
    }
    sync
}

/// Whether `line` assigns `key`, in the Kotlin (`key = x`) or Groovy
/// (`key x`) form, and is not a comment or a longer name like `versionNameSuffix`.
fn setting(line: &str, key: &str) -> bool {
    line.trim_start()
        .strip_prefix(key)
        .is_some_and(|rest| rest.starts_with([' ', '\t', '=']))
}

fn kotlin_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
}

/// Set the version in the build script at `path`.
pub(super) fn sync_gradle_file(
    path: &Path,
    name: Option<&str>,
    code: Option<u32>,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, false, reporter)? else {
        return Ok(());
    };
    let out = gradle(&text, name, code);

    let shown = path.display();
    for key in &out.missing {
        reporter.note(format!(
            "warning: {shown} has no {key} line, so the version of Aimer.toml is not written there"
        ));
    }
    if out.text != text && !out.wrote.is_empty() {
        reporter.note(format!("Version: wrote {} into {shown}", out.wrote.join(", ")));
    }
    write_if_changed(path, &text, &out.text)
}

#[cfg(test)]
mod tests;
