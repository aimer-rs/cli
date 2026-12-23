//! One output directory per local crate, the same for every project.
//!
//! The compiler puts the path of its output in the debug information. With a
//! different `target` directory it would therefore generate most code again,
//! even with the incremental data of another project at hand. So a local crate
//! is compiled in a directory of the store, and each file goes on to the
//! project as soon as the compiler reports it.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::invocation::Invocation;
use super::store::{Places, place};

/// Names in the store that are not entries.
pub(super) const PREFIX: &str = ".work-";

pub(super) struct WorkDir<'a> {
    path: PathBuf,
    target: &'a Path,
    delivered: HashSet<OsString>,
    /// Held while the directory is in use.
    _lock: File,
}

/// What the compiler reports about a file it finished.
#[derive(Deserialize)]
struct Artifact {
    artifact: PathBuf,
}

impl<'a> WorkDir<'a> {
    /// Claim the directory of the crate in `slot`. `None` when another build is
    /// compiling the crate right now, or the directory can't be made; the crate
    /// is then compiled in the project.
    pub(super) fn claim(store: &Path, slot: &str, target: &'a Path) -> Option<Self> {
        fs::create_dir_all(store).ok()?;
        let lock = File::create(store.join(format!("{PREFIX}{slot}.lock"))).ok()?;
        lock.try_lock().ok()?;
        let path = store.join(format!("{PREFIX}{slot}"));
        // Left behind by a build that was stopped.
        if path.exists() {
            fs::remove_dir_all(&path).ok()?;
        }
        fs::create_dir(&path).ok()?;
        Some(Self {
            path,
            target,
            delivered: HashSet::new(),
            _lock: lock,
        })
    }

    /// `args` with the output going here.
    pub(super) fn redirect(&self, args: &[OsString]) -> Vec<OsString> {
        let mut args = args.to_vec();
        for index in 0..args.len() {
            if args[index] == "--out-dir" && index + 1 < args.len() {
                args[index + 1] = self.path.clone().into();
            } else if args[index].to_str().is_some_and(|arg| arg.starts_with("--out-dir=")) {
                let mut arg = OsString::from("--out-dir=");
                arg.push(&self.path);
                args[index] = arg;
            }
        }
        args
    }

    /// Handle one line from the compiler: when it reports a file, put that file
    /// in the project first. Returns the line for cargo.
    pub(super) fn forward(&mut self, line: String) -> io::Result<String> {
        if !line.contains("\"artifact\"") {
            return Ok(line);
        }
        if let Ok(Artifact { artifact }) = serde_json::from_str(&line)
            && let Some(name) = artifact.strip_prefix(&self.path).ok().and_then(Path::file_name)
        {
            self.deliver(name)?;
        }
        Ok(self.here().take_out_for(&self.there(), &line))
    }

    /// Put what `call` made without reporting it in the project, once the compiler is done.
    pub(super) fn finish(mut self, call: &Invocation) -> io::Result<()> {
        for file in fs::read_dir(&self.path)? {
            let name = file?.file_name();
            if name.to_str().is_some_and(|name| call.owns(name)) {
                self.deliver(&name)?;
            }
        }
        Ok(())
    }

    /// Put a finished file in the project, once: a later date would make cargo
    /// rebuild the dependents that already started with it.
    fn deliver(&mut self, name: &OsStr) -> io::Result<()> {
        if !self.delivered.insert(name.to_owned()) {
            return Ok(());
        }
        let (from, to) = (self.path.join(name), self.target.join(name));
        if to.extension().is_none_or(|extension| extension != "d") {
            // The file itself rather than a copy, which would have to be read
            // from the disk again to link the app.
            let _ = fs::remove_file(&to);
            if fs::hard_link(&from, &to).is_ok() {
                return Ok(());
            }
        }
        place(&from, &to, |text| self.here().take_out_for(&self.there(), text))
    }

    fn here(&self) -> Places<'_> {
        Places { out_dir: &self.path, build_out: None }
    }

    fn there(&self) -> Places<'_> {
        Places { out_dir: self.target, build_out: None }
    }
}

impl Drop for WorkDir<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_messages_arrive_in_the_project() {
        let directory = tempfile::Builder::new().prefix("a b ").tempdir().unwrap();
        let (store, target) = (directory.path().join("store"), directory.path().join("target"));
        fs::create_dir(&target).unwrap();
        let mut work = WorkDir::claim(&store, "slot", &target).unwrap();
        let args = work.redirect(&["--out-dir".into(), "/p/out".into(), "x".into()]);
        let out = PathBuf::from(&args[1]);
        assert!(out.starts_with(&store));

        fs::write(out.join("libdemo-1.rmeta"), "metadata").unwrap();
        let message = format!("{{\"artifact\":\"{}/libdemo-1.rmeta\"}}", out.display());
        let forwarded = work.forward(message).unwrap();
        assert_eq!(forwarded, format!("{{\"artifact\":\"{}/libdemo-1.rmeta\"}}", target.display()));
        assert_eq!(fs::read_to_string(target.join("libdemo-1.rmeta")).unwrap(), "metadata");

        let escaped = |path: &Path| path.to_string_lossy().replace(' ', "\\ ");
        fs::write(out.join("demo-1.d"), format!("{}/x: lib.rs\n", escaped(&out))).unwrap();
        fs::write(out.join("demo-1.x.rcgu.o"), "").unwrap();
        let call = Invocation {
            crate_name: "demo".into(),
            out_dir: target.clone(),
            extra_filename: "-1".into(),
            local: true,
            incremental: None,
            build_script: false,
            externs: Vec::new(),
            key_args: Vec::new(),
        };
        work.finish(&call).unwrap();
        let dep_info = fs::read_to_string(target.join("demo-1.d")).unwrap();
        assert_eq!(dep_info, format!("{}/x: lib.rs\n", escaped(&target)));
        assert!(!target.join("demo-1.x.rcgu.o").exists());
        assert!(!out.exists());
    }

    #[test]
    fn a_directory_in_use_is_not_shared() {
        let directory = tempfile::tempdir().unwrap();
        let claim = || WorkDir::claim(directory.path(), "slot", Path::new("/p"));
        let first = claim();
        assert!(first.is_some());
        assert!(claim().is_none());
        drop(first);
        assert!(claim().is_some());
    }
}
