//! Syncing the `[permissions]` of `Aimer.toml` into the platform files.
//!
//! `aimer assemble` (and `aimer run` / `aimer package`, which share its steps)
//! translates the portable table into `Info.plist` keys and Android
//! `<uses-permission>` elements, so the permissions are declared once.
//!
//! `Info.plist` and `AndroidManifest.xml` stay user-owned files. What Aimer
//! writes sits between `aimer:permissions:start` and `aimer:permissions:end`
//! comments and is rebuilt on every sync; everything outside is the user's. A
//! hand-written `Info.plist` entry that `Aimer.toml` replaces is commented out,
//! never deleted, and reported.
//!
//! The version of `[package]` (or `[profile.debug.package]` in a debug build) is
//! synced into the same files, see [`version`].
//!
//! The `[[documents]]` blocks of the same files are synced together with the
//! permissions, as one unit per file. `Aimer.lock` remembers what that unit was
//! made from and what it left behind, so a file that is already up to date is
//! neither re-read for changes nor reported on again.

mod android;
mod block;
mod documents;
mod documents_android;
mod plist;
mod scan;
#[cfg(test)]
mod tests;
mod version;

use std::path::Path;

use anyhow::Context;

use crate::commands::assemble::Reporter;
use crate::commands::lock::{Fingerprint, Lock};
use crate::config::{AimerManifest, AndroidUse};

/// The Android manifest, relative to the project root.
const ANDROID_MANIFEST: &str = "builds/android/app/src/main/AndroidManifest.xml";

/// The Android app's build script, relative to the project root.
const ANDROID_GRADLE: &str = "builds/android/app/build.gradle.kts";

/// Sync `[permissions]`, `[macos.permissions]` and `[[documents]]` into the macOS
/// `Info.plist`. `[[documents]]` are the kinds of file the app opens, which is
/// what makes the system offer it a file dropped on its icon.
pub(crate) fn sync_macos(
    pkg_name: &str,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(manifest) = AimerManifest::load()? else {
        return Ok(());
    };
    let version = version::apple_entries(&manifest.package_for(release).version);
    let extra = manifest.macos.map(|m| m.permissions).unwrap_or_default();
    let entries = manifest.permissions.apple_entries(&extra);
    let documents = manifest.documents;
    let path = format!("builds/macos/{pkg_name}/Info.plist");
    let path = Path::new(&path);
    let input = Fingerprint::new()
        .part(format!("{entries:?}"))
        .part(format!("{documents:?}"))
        .part(format!("{version:?}"))
        .finish();
    locked(Path::new("."), path, input, || {
        sync_plist_file(path, &entries, reporter)?;
        sync_documents_file(path, &documents, documents::Apple::Macos, reporter)?;
        version::sync_plist_file(path, &version, reporter)
    })
}

/// Sync `[permissions]`, `[ios.permissions]` and `[[documents]]` into the iOS
/// `Info.plist`. iOS identifies a kind of file by type identifier only, so a
/// document with no `utis` is skipped with a note.
pub(crate) fn sync_ios(
    pkg_name: &str,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(manifest) = AimerManifest::load()? else {
        return Ok(());
    };
    let version = version::apple_entries(&manifest.package_for(release).version);
    let extra = manifest.ios.map(|m| m.permissions).unwrap_or_default();
    let entries = manifest.permissions.apple_entries(&extra);
    let documents = manifest.documents;
    let path = format!("builds/ios/{pkg_name}/Info.plist");
    let path = Path::new(&path);
    let input = Fingerprint::new()
        .part(format!("{entries:?}"))
        .part(format!("{documents:?}"))
        .part(format!("{version:?}"))
        .finish();
    locked(Path::new("."), path, input, || {
        sync_plist_file(path, &entries, reporter)?;
        sync_documents_file(path, &documents, documents::Apple::Ios, reporter)?;
        version::sync_plist_file(path, &version, reporter)
    })
}

/// Sync `[permissions]`, `[android.permissions]` and `[[documents]]` into the
/// Android manifest. Documents become intent filters on the activity, which is
/// what makes Android offer the app a file.
pub(crate) fn sync_android(release: bool, reporter: &dyn Reporter) -> anyhow::Result<()> {
    let Some(manifest) = AimerManifest::load()? else {
        return Ok(());
    };
    let (version_name, version_code) = android_version(&manifest, release, reporter);
    let extra = manifest.android.and_then(|m| m.permissions);
    let uses = manifest.permissions.android_uses(extra.as_ref());
    let documents = manifest.documents;
    let path = Path::new(ANDROID_MANIFEST);
    let input = Fingerprint::new()
        .part(format!("{uses:?}"))
        .part(format!("{documents:?}"))
        .finish();
    locked(Path::new("."), path, input, || {
        sync_android_file(path, &uses, reporter)?;
        sync_documents_android_file(path, &documents, reporter)
    })?;

    let gradle = Path::new(ANDROID_GRADLE);
    let input = Fingerprint::new()
        .part(format!("{version_name:?}"))
        .part(format!("{version_code:?}"))
        .finish();
    locked(Path::new("."), gradle, input, || {
        version::sync_gradle_file(gradle, version_name.as_deref(), version_code, reporter)
    })
}

/// The `versionName` and `versionCode` the Android build is given: the version
/// of the build's `[package]`, and `version_code` from `[android]` or the number
/// `aimer package android` derives from it. A version that has no `versionCode`
/// is reported and leaves the project's own.
fn android_version(
    manifest: &AimerManifest,
    release: bool,
    reporter: &dyn Reporter,
) -> (Option<String>, Option<u32>) {
    let version = manifest.package_for(release).version;
    let version = version.trim();
    if version.is_empty() {
        return (None, None);
    }
    let explicit = manifest.android.as_ref().and_then(|a| a.version_code);
    match crate::commands::package::android::version_code(explicit, version) {
        Ok(code) => (Some(version.to_string()), Some(code)),
        Err(error) => {
            reporter.note(format!("warning: no Android versionCode: {error:#}"));
            (Some(version.to_string()), None)
        }
    }
}

/// Run `sync` on the file at `path` unless `Aimer.lock` says that exactly this
/// `input` already produced the file as it is now.
///
/// The file is part of the check, not just the input: a manifest that was
/// regenerated, hand-edited or restored from version control no longer matches
/// what was recorded, so it is synced again. A file that is missing is left to
/// `sync`, which reports it.
fn locked(
    root: &Path,
    path: &Path,
    input: String,
    sync: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let key = Lock::key("sync", path);
    let mut lock = Lock::load(root);
    if let Ok(bytes) = std::fs::read(path)
        && lock.is_fresh(&key, &input, &digest(&bytes))
    {
        return Ok(());
    }
    sync()?;
    if let Ok(bytes) = std::fs::read(path) {
        lock.record(&key, input, digest(&bytes));
        lock.save()?;
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    Fingerprint::new().part(bytes).finish()
}

fn sync_documents_file(
    path: &Path,
    documents: &[crate::config::DocumentMeta],
    platform: documents::Apple,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, !documents.is_empty(), reporter)? else {
        return Ok(());
    };
    let out = documents::sync(&text, documents, platform)
        .with_context(|| format!("syncing {}", path.display()))?;

    let shown = path.display();
    for name in &out.skipped {
        reporter.note(format!(
            "Documents: [[documents]] \"{name}\" is not written into {shown}: iOS names a kind of file by type identifier, so give it `utis`"
        ));
    }
    if out.kept_own {
        reporter.note(format!(
            "Documents: {shown} already declares CFBundleDocumentTypes, so [[documents]] was not written; remove that entry to let Aimer.toml declare it"
        ));
    }
    if out.wrote {
        reporter.note(format!(
            "Documents: wrote {} into {shown}",
            documents
                .iter()
                .filter(|d| !out.skipped.contains(&d.name))
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if documents.is_empty() && out.removed_block {
        reporter.note(format!(
            "Documents: removed the generated block from {shown}"
        ));
    }
    write_if_changed(path, &text, &out.text)
}

fn sync_documents_android_file(
    path: &Path,
    documents: &[crate::config::DocumentMeta],
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, !documents.is_empty(), reporter)? else {
        return Ok(());
    };
    let out = documents_android::sync(&text, documents)
        .with_context(|| format!("syncing {}", path.display()))?;

    let shown = path.display();
    for name in &out.skipped {
        reporter.note(format!(
            "Documents: [[documents]] \"{name}\" is not written into {shown}: Android needs `mime_types` or `extensions`"
        ));
    }
    if out.wrote {
        reporter.note(format!("Documents: wrote intent filters into {shown}"));
    }
    if documents.is_empty() && out.removed_block {
        reporter.note(format!("Documents: removed the generated block from {shown}"));
    }
    write_if_changed(path, &text, &out.text)
}

fn sync_plist_file(
    path: &Path,
    entries: &[(String, String)],
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, !entries.is_empty(), reporter)? else {
        return Ok(());
    };
    let out = plist::sync(&text, entries).with_context(|| format!("syncing {}", path.display()))?;

    let shown = path.display();
    for item in &out.overridden {
        reporter.note(format!(
            "Permissions: {shown}: {} was \"{}\", Aimer.toml sets \"{}\"; the previous entry is kept as a comment",
            item.key, item.previous, item.new
        ));
    }
    if !out.added.is_empty() {
        reporter.note(format!(
            "Permissions: wrote {} into {shown}",
            out.added.join(", ")
        ));
    }
    if entries.is_empty() && out.removed_block {
        reporter.note(format!(
            "Permissions: removed the generated block from {shown}"
        ));
    }
    write_if_changed(path, &text, &out.text)
}

fn sync_android_file(
    path: &Path,
    uses: &[AndroidUse],
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(text) = read(path, !uses.is_empty(), reporter)? else {
        return Ok(());
    };
    let out = android::sync(&text, uses).with_context(|| format!("syncing {}", path.display()))?;

    let shown = path.display();
    if !out.added.is_empty() {
        reporter.note(format!(
            "Permissions: wrote {} into {shown}",
            out.added.join(", ")
        ));
    }
    if uses.is_empty() && out.removed_block {
        reporter.note(format!(
            "Permissions: removed the generated block from {shown}"
        ));
    }
    write_if_changed(path, &text, &out.text)
}

/// The text of `path`, or `None` when there is no such file. A missing file is
/// only worth a warning when permissions are declared.
fn read(path: &Path, declared: bool, reporter: &dyn Reporter) -> anyhow::Result<Option<String>> {
    if !path.exists() {
        if declared {
            reporter.note(format!(
                "warning: {} not found; skipping its permissions",
                path.display()
            ));
        }
        return Ok(None);
    }
    std::fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("reading {}", path.display()))
}

/// Leave the file (and its modification time) alone when nothing changed.
fn write_if_changed(path: &Path, old: &str, new: &str) -> anyhow::Result<()> {
    if old != new {
        std::fs::write(path, new).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}
