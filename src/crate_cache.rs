//! Compiled dependencies shared between projects, in `~/.aimer/cache/crates`.
//!
//! Cargo plans the build and hands each compiler call to `aimer`, which is set
//! as its `RUSTC_WRAPPER` for that one build. [`wrapper`] then either puts the
//! stored output of an identical call in place, or calls `rustc` and stores what
//! it made. Cargo keeps doing everything else, so features, build order, build
//! scripts and freshness are its own and never second-guessed here.
//!
//! * [`invocation`] decides whether a call may be cached at all. Only libraries
//!   and proc macros are: those cargo downloaded, whose source does not change,
//!   and path dependencies from outside the workspace. Anything unusual is
//!   compiled normally.
//! * [`build_script`] covers the few build scripts that compile a C library.
//! * [`key`] identifies a call by everything that can change its output.
//! * [`store`] owns the files. For a path dependency it also keeps a digest of
//!   every source file, and only reuses the output while all of them match.
//! * [`incremental`] and [`work_dir`] keep edits to a reused path dependency
//!   fast.

mod build_script;
mod incremental;
mod invocation;
mod key;
mod store;
mod work_dir;
mod wrapper;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::commands::components::aimer_root;
use store::Store;

pub(crate) use wrapper::run_if_wrapper;

/// The store to use. Its presence is also what makes `aimer` act as a wrapper.
const STORE_ENV: &str = "AIMER_CRATE_CACHE_STORE";
/// Identifies the compiler, so a wrapper call does not have to ask it.
const TOOLCHAIN_ENV: &str = "AIMER_CRATE_CACHE_TOOLCHAIN";
/// Where each wrapper call notes what it did, one line each.
const LOG_ENV: &str = "AIMER_CRATE_CACHE_LOG";

/// The least recently used entries go once the store is larger than this.
const MAX_BYTES: u64 = 10 * 1024 * 1024 * 1024;

fn store_dir() -> anyhow::Result<PathBuf> {
    Ok(aimer_root()?.join("cache").join("crates"))
}

/// Delete every stored crate. Returns the directory when there was one.
pub(crate) fn clear() -> anyhow::Result<Option<PathBuf>> {
    let dir = store_dir()?;
    if !dir.exists() {
        return Ok(None);
    }
    fs::remove_dir_all(&dir)?;
    Ok(Some(dir))
}

/// The cache's part in one cargo build.
pub(crate) struct CachedBuild {
    store: Store,
    log: tempfile::NamedTempFile,
}

impl CachedBuild {
    /// Route the compiler calls of `cargo` through the cache.
    pub(crate) fn attach(cargo: &mut Command) -> Result<Self, String> {
        for name in ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"] {
            if std::env::var_os(name).is_some_and(|value| !value.is_empty()) {
                return Err(format!("{name} is already set"));
            }
        }
        Self::attach_to(cargo, store_dir().map_err(|error| error.to_string())?)
    }

    fn attach_to(cargo: &mut Command, dir: PathBuf) -> Result<Self, String> {
        let aimer = std::env::current_exe().map_err(|error| error.to_string())?;
        let log = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
        cargo
            .env("RUSTC_WRAPPER", aimer)
            .env(STORE_ENV, &dir)
            .env(TOOLCHAIN_ENV, toolchain_id()?)
            .env(LOG_ENV, log.path());
        Ok(Self {
            store: Store::new(dir),
            log,
        })
    }

    /// Bring the store back under its size limit and describe what it did for
    /// the build, or `None` when no dependency had to be built.
    pub(crate) fn finish(self) -> Option<String> {
        self.store.prune(MAX_BYTES);
        summary(&fs::read_to_string(self.log.path()).unwrap_or_default())
    }
}

fn summary(log: &str) -> Option<String> {
    let count = |outcome: &str| log.lines().filter(|line| line.starts_with(outcome)).count();
    let (reused, stored, skipped) = (
        count(wrapper::REUSED),
        count(wrapper::STORED),
        count(wrapper::SKIPPED),
    );
    (reused + stored + skipped > 0).then(|| {
        format!("Crate cache: {reused} reused, {stored} compiled and stored, {skipped} not cacheable")
    })
}

/// A digest of `rustc -vV`, run in the project so its toolchain file applies.
fn toolchain_id() -> Result<String, String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|error| format!("failed to run `rustc -vV`: {error}"))?;
    if !output.status.success() {
        return Err("`rustc -vV` failed".to_string());
    }
    Ok(hex::encode(Sha256::digest(&output.stdout)))
}

/// Cargo's home, whose `registry` and `git` directories hold downloaded crates.
fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".cargo")))
}

/// Whether `path` is part of a crate cargo downloaded.
fn is_downloaded(path: &Path, cargo_home: &Path) -> bool {
    path.starts_with(cargo_home.join("registry").join("src"))
        || path.starts_with(cargo_home.join("git").join("checkouts"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_each_outcome() {
        assert_eq!(summary(""), None);
        assert_eq!(
            summary("reused\ta\nreused\tb\nstored\tc\nskipped\td\n").as_deref(),
            Some("Crate cache: 2 reused, 1 compiled and stored, 1 not cacheable")
        );
    }

    #[test]
    fn only_registry_and_git_sources_are_downloaded() {
        let home = Path::new("/h/.cargo");
        assert!(is_downloaded(Path::new("/h/.cargo/registry/src/x/a-1/src/lib.rs"), home));
        assert!(is_downloaded(Path::new("/h/.cargo/git/checkouts/a/1/lib.rs"), home));
        assert!(!is_downloaded(Path::new("/h/work/a/src/lib.rs"), home));
    }
}
