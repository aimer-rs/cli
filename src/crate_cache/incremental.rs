//! The compiler's incremental data, kept with the newest version of a local
//! crate.
//!
//! A crate taken from the store leaves the project without this data, so the
//! first edit would compile it, and all that depend on it, from scratch. The
//! store therefore hands it over when such a crate has to be compiled again.
//! It is not touched when a crate is merely reused, which keeps that fast.
//!
//! The data may belong to other contents of the crate: the compiler compares
//! it with the sources and options, and drops what does not apply.
//!
//! Layout, as the compiler makes it: `<crate>-<id>/s-<time>-<random>-<hash>/`
//! for a finished session, with an empty `s-<time>-<random>.lock` beside it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where an entry keeps it.
pub(super) const DIRECTORY: &str = "incremental";

/// The directories of `crate_name` in `incremental`. There is more than one
/// when the crate is built for the host as well, or with other features.
fn crate_dirs(incremental: &Path, crate_name: &str) -> Vec<PathBuf> {
    subdirectories(incremental)
        .into_iter()
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            // The id has no `-`, and neither has a crate name.
            name.rsplit_once('-').is_some_and(|(name, _)| name == crate_name)
        })
        .collect()
}

fn subdirectories(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// The newest finished session of a crate directory and when it was finished.
fn latest_session(crate_dir: &Path) -> Option<(SystemTime, PathBuf)> {
    subdirectories(crate_dir)
        .into_iter()
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("s-") && !name.ends_with("-working") && name.matches('-').count() == 3
        })
        .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
        .max()
}

/// Copy the sessions written since `started` into the entry at `entry`.
pub(super) fn capture(
    incremental: &Path,
    crate_name: &str,
    started: SystemTime,
    entry: &Path,
) -> io::Result<()> {
    for crate_dir in crate_dirs(incremental, crate_name) {
        if let Some((finished, session)) = latest_session(&crate_dir)
            && finished >= started
        {
            let name = crate_dir.file_name().unwrap_or_default();
            copy_session(&session, &entry.join(DIRECTORY).join(name))?;
        }
    }
    Ok(())
}

/// Give the project the sessions of the entry at `entry` that it lacks.
pub(super) fn provide(entry: &Path, incremental: &Path) -> io::Result<()> {
    for stored in subdirectories(&entry.join(DIRECTORY)) {
        let crate_dir = incremental.join(stored.file_name().unwrap_or_default());
        if latest_session(&crate_dir).is_none()
            && let Some((_, session)) = latest_session(&stored)
        {
            copy_session(&session, &crate_dir)?;
        }
    }
    Ok(())
}

/// Copy one session. It gets its real name last, so an interrupted copy is
/// never taken for a finished session.
fn copy_session(session: &Path, crate_dir: &Path) -> io::Result<()> {
    let name = session.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some((lock, _)) = name.rsplit_once('-') else {
        return Ok(());
    };
    // The compiler's own name for an unfinished session, which it cleans up.
    let unfinished = crate_dir.join(format!("{lock}-working"));
    fs::create_dir_all(&unfinished)?;
    fs::write(crate_dir.join(format!("{lock}.lock")), "")?;
    for file in fs::read_dir(session)? {
        let file = file?;
        fs::copy(file.path(), unfinished.join(file.file_name()))?;
    }
    fs::rename(unfinished, crate_dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "s-time-random-hash";

    fn write_session(incremental: &Path, crate_dir: &str, session: &str) {
        let directory = incremental.join(crate_dir).join(session);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("dep-graph.bin"), crate_dir).unwrap();
    }

    #[test]
    fn a_session_moves_to_a_project_without_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        write_session(&path("one"), "demo-1", SESSION);
        write_session(&path("one"), "demo-2", "s-time-random-working");
        write_session(&path("one"), "demo_extra-3", SESSION);

        capture(&path("one"), "demo", SystemTime::UNIX_EPOCH, &path("entry")).unwrap();
        provide(&path("entry"), &path("two")).unwrap();

        let copied = path("two").join("demo-1");
        assert_eq!(fs::read_to_string(copied.join(SESSION).join("dep-graph.bin")).unwrap(), "demo-1");
        assert!(copied.join("s-time-random.lock").exists());
        assert!(!path("two").join("demo-2").exists(), "unfinished");
        assert!(!path("two").join("demo_extra-3").exists(), "another crate");
    }

    #[test]
    fn a_session_of_the_project_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        write_session(&path("one"), "demo-1", SESSION);
        capture(&path("one"), "demo", SystemTime::UNIX_EPOCH, &path("entry")).unwrap();
        write_session(&path("two"), "demo-1", "s-other-random-hash");

        provide(&path("entry"), &path("two")).unwrap();

        assert!(!path("two").join("demo-1").join(SESSION).exists());
    }

    #[test]
    fn sessions_from_before_the_call_are_not_captured() {
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name);
        write_session(&path("one"), "demo-1", SESSION);
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        capture(&path("one"), "demo", later, &path("entry")).unwrap();
        assert!(!path("entry").exists());
    }
}
