//! The files behind the cache.
//!
//! An entry is a directory named after its key, holding the compiler's output
//! and a readable `meta.json`. It is written under a temporary name and renamed
//! into place, so parallel builds never see half an entry. There is no central
//! index to corrupt: the directory names are the index.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, FileTimes};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::invocation::Invocation;
use super::{incremental, is_downloaded, key, work_dir};

pub(super) const META: &str = "meta.json";
const TEMPORARY: &str = ".tmp-";
const LOCAL: &str = "local-";

/// How many contents of one local crate are kept. Every edit makes a new one.
const LOCAL_VERSIONS: usize = 3;

pub(super) struct Store {
    root: PathBuf,
}

/// Where to look for a call's output.
pub(super) struct Key {
    /// See [`key::compute`].
    pub(super) id: String,
    /// See [`key::slot`]. Set for local crates only.
    pub(super) slot: Option<String>,
}

/// What decides whether the files a crate was made from are still the same.
pub(super) struct Sources<'a> {
    pub(super) cwd: &'a Path,
    pub(super) cargo_home: &'a Path,
    /// When the compiler was started.
    pub(super) started: SystemTime,
}

/// What `meta.json` says about an entry.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Meta {
    pub(super) name: String,
    pub(super) version: String,
    pub(super) features: Vec<String>,
    pub(super) target: Option<String>,
    /// The `-C` options, which hold the profile.
    pub(super) codegen: Vec<String>,
    /// Digests of the variables the crate read at compile time, `None` when
    /// unset. Digests, because the values may be secret.
    pub(super) env: BTreeMap<String, Option<String>>,
    pub(super) files: BTreeMap<String, u64>,
    /// [`Key::id`] of a local crate, whose directory is named after more.
    #[serde(default)]
    pub(super) id: String,
    /// Content digests of the files a local crate was made from.
    #[serde(default)]
    pub(super) inputs: BTreeMap<PathBuf, String>,
    /// What the compiler reported, with this project's paths taken out.
    pub(super) messages: Vec<String>,
}

/// The two directories that differ between projects.
pub(super) struct Places<'a> {
    pub(super) out_dir: &'a Path,
    pub(super) build_out: Option<&'a Path>,
}

impl Places<'_> {
    /// Each placeholder with the text it stands for. A dependency file escapes
    /// spaces, JSON escapes backslashes and quotes.
    fn substitutions(&self) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        for (name, path) in [("OUT", Some(self.out_dir)), ("BUILD", self.build_out)] {
            let Some(path) = path else { continue };
            let plain = path.to_string_lossy().into_owned();
            let json = serde_json::Value::from(plain.as_str()).to_string();
            pairs.push((format!("@AIMER_{name}_DEP@"), plain.replace(' ', "\\ ")));
            pairs.push((format!("@AIMER_{name}_JSON@"), json[1..json.len() - 1].to_string()));
            pairs.push((format!("@AIMER_{name}@"), plain));
        }
        pairs
    }

    pub(super) fn take_out(&self, text: &str) -> String {
        self.substitutions()
            .iter()
            .fold(text.to_string(), |text, (token, path)| text.replace(path, token))
    }

    pub(super) fn put_in(&self, text: &str) -> String {
        self.substitutions()
            .iter()
            .fold(text.to_string(), |text, (token, path)| text.replace(token, path))
    }

    /// `text` with these places replaced by `others`.
    pub(super) fn take_out_for(&self, others: &Places, text: &str) -> String {
        others.put_in(&self.take_out(text))
    }
}

impl Store {
    pub(super) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The entries that may hold the output for `key`, in no particular order.
    fn candidates(&self, key: &Key) -> Vec<PathBuf> {
        match &key.slot {
            None => vec![self.root.join(&key.id)],
            Some(slot) => self.versions(slot),
        }
    }

    fn versions(&self, slot: &str) -> Vec<PathBuf> {
        let prefix = format!("{LOCAL}{slot}-");
        fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
            .map(|entry| entry.path())
            .collect()
    }

    /// Put the output stored under `key` in place and return the compiler's
    /// messages. `None` means there is no usable entry and the crate has to be
    /// compiled, which also overwrites anything that was already put in place.
    pub(super) fn restore(
        &self,
        key: &Key,
        places: &Places,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Option<Vec<String>> {
        self.candidates(key)
            .iter()
            .find_map(|entry| Self::restore_entry(entry, key, places, &env))
    }

    fn restore_entry(
        entry: &Path,
        key: &Key,
        places: &Places,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Option<Vec<String>> {
        let meta: Meta = serde_json::from_slice(&fs::read(entry.join(META)).ok()?).ok()?;
        if key.slot.is_some() && meta.id != key.id {
            return None;
        }
        let same_env = meta.env.iter().all(|(name, digest)| digest_of(env(name)) == *digest);
        let complete = meta.files.iter().all(|(name, size)| {
            fs::metadata(entry.join(name)).is_ok_and(|metadata| metadata.len() == *size)
        });
        if !same_env || !complete {
            return None;
        }
        // Last, because it reads every source file of a local crate.
        if !meta.inputs.iter().all(|(path, digest)| content(path).as_ref() == Some(digest)) {
            return None;
        }
        fs::create_dir_all(places.out_dir).ok()?;
        for name in meta.files.keys() {
            place(&entry.join(name), &places.out_dir.join(name), |text| places.put_in(text)).ok()?;
        }
        // The time of the last use, which `prune` goes by.
        let _ = touch(&entry.join(META));
        Some(meta.messages.iter().map(|line| places.put_in(line)).collect())
    }

    /// Store what `call` just made, described by `meta` with the messages as the
    /// compiler wrote them. Returns `false` when it can't be shared:
    /// the output names this project's `OUT_DIR`, a downloaded crate read a file
    /// from elsewhere, or a source file changed while it was being compiled.
    pub(super) fn save(
        &self,
        key: &Key,
        call: &Invocation,
        places: &Places,
        mut meta: Meta,
        sources: &Sources,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> io::Result<bool> {
        let temporary = self.temporary()?;
        let mut has_dep_info = false;
        for file in fs::read_dir(places.out_dir)? {
            let file = file?;
            let Some(name) = file.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !call.owns(&name) {
                continue;
            }
            let stored = temporary.path().join(&name);
            if name.ends_with(".d") {
                has_dep_info = true;
                let text = fs::read_to_string(file.path())?;
                let inputs = DepInfo::parse(&text);
                for source in inputs.sources {
                    let source = sources.cwd.join(source);
                    // Neither can differ under this key.
                    if is_downloaded(&source, sources.cargo_home)
                        || places.build_out.is_some_and(|out| source.starts_with(out))
                    {
                        continue;
                    }
                    // Read before the check, so a change in between is noticed.
                    let digest = content(&source);
                    let (true, true, Some(digest)) =
                        (call.local, unchanged_since(&source, sources.started), digest)
                    else {
                        return Ok(false);
                    };
                    meta.inputs.insert(source, digest);
                }
                for name in inputs.env {
                    // Its contents are part of the key and its path is not in
                    // the output, see below.
                    if name != "OUT_DIR" {
                        let digest = digest_of(env(&name));
                        meta.env.insert(name, digest);
                    }
                }
                fs::write(&stored, places.take_out(&text))?;
            } else {
                if let Some(build_out) = places.build_out
                    && mentions(&file.path(), build_out)?
                {
                    return Ok(false);
                }
                // A clone on APFS, which takes no space of its own.
                fs::copy(file.path(), &stored)?;
            }
            meta.files.insert(name, fs::metadata(&stored)?.len());
        }
        if !has_dep_info || meta.files.len() < 2 {
            return Ok(false);
        }
        let name = match &key.slot {
            None => key.id.clone(),
            Some(slot) => {
                meta.id = key.id.clone();
                format!("{LOCAL}{slot}-{}", key::with_inputs(&key.id, &meta.inputs))
            }
        };
        meta.messages = meta.messages.iter().map(|line| places.take_out(line)).collect();
        fs::write(temporary.path().join(META), serde_json::to_vec_pretty(&meta)?)?;
        if let Some(data) = &call.incremental
            && incremental::capture(data, &call.crate_name, sources.started, temporary.path())
                .is_err()
        {
            // Only makes a later edit slower.
            let _ = fs::remove_dir_all(temporary.path().join(incremental::DIRECTORY));
        }
        self.publish(temporary, &name)?;
        if let Some(slot) = &key.slot {
            self.drop_old_versions(slot);
        }
        Ok(true)
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// A directory to put a new entry together in.
    pub(super) fn temporary(&self) -> io::Result<TempDir> {
        fs::create_dir_all(&self.root)?;
        tempfile::Builder::new().prefix(TEMPORARY).tempdir_in(&self.root)
    }

    /// Make a finished entry available under `name`.
    pub(super) fn publish(&self, temporary: TempDir, name: &str) -> io::Result<()> {
        let entry = self.root.join(name);
        if entry.exists() {
            // Damaged, or made with other values of the variables it reads.
            fs::remove_dir_all(&entry)?;
        }
        match fs::rename(temporary.path(), &entry) {
            Ok(()) => {
                // Moved away, so there is nothing left to clean up.
                let _ = temporary.keep();
                Ok(())
            }
            // Another build stored the same output in the meantime.
            Err(_) if entry.exists() => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn drop_old_versions(&self, slot: &str) {
        let mut versions = self.versions(slot);
        versions.sort_by_key(|entry| std::cmp::Reverse(last_used(entry)));
        for (index, entry) in versions.into_iter().enumerate().skip(1) {
            let _ = if index < LOCAL_VERSIONS {
                // One set is enough: it is only a starting point.
                fs::remove_dir_all(entry.join(incremental::DIRECTORY))
            } else {
                fs::remove_dir_all(entry)
            };
        }
    }

    /// Give a local crate that has to be compiled the incremental data of a
    /// stored version, unless the project has its own.
    pub(super) fn provide_incremental(&self, key: &Key, call: &Invocation) {
        let (Some(slot), Some(data)) = (&key.slot, &call.incremental) else {
            return;
        };
        for entry in self.versions(slot) {
            // Without it the crate is compiled from scratch.
            let _ = incremental::provide(&entry, data);
        }
    }

    /// Remove the least recently used entries until at most `max_bytes` are
    /// left, along with what interrupted builds left behind.
    pub(super) fn prune(&self, max_bytes: u64) {
        const ABANDONED_AFTER_SECS: u64 = 60 * 60;
        let mut entries = Vec::new();
        for entry in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with(work_dir::PREFIX) {
                continue;
            }
            if entry.file_name().to_string_lossy().starts_with(TEMPORARY) {
                let age = entry.metadata().and_then(|data| data.modified());
                if age.is_ok_and(|time| {
                    time.elapsed().is_ok_and(|age| age.as_secs() > ABANDONED_AFTER_SECS)
                }) {
                    let _ = fs::remove_dir_all(&path);
                }
                continue;
            }
            let used = last_used(&path);
            let mut files = Vec::new();
            let _ = key::collect_files(&path, &mut files);
            let size: u64 =
                files.iter().filter_map(|file| fs::metadata(file).ok()).map(|data| data.len()).sum();
            entries.push((used, size, path));
        }
        entries.sort();
        let mut total: u64 = entries.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in entries {
            if total <= max_bytes {
                break;
            }
            if fs::remove_dir_all(&path).is_ok() {
                total -= size;
            }
        }
    }
}

/// Copy one compiler output to `target`, dated now: cargo compares the times of
/// crates with those of their dependencies. `translate` adapts the paths in a dependency file.
pub(super) fn place(
    stored: &Path,
    target: &Path,
    translate: impl Fn(&str) -> String,
) -> io::Result<()> {
    // Cargo hard-links some outputs, so an old file is replaced, not rewritten.
    match fs::remove_file(target) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if target.extension().is_some_and(|extension| extension == "d") {
        fs::write(target, translate(&fs::read_to_string(stored)?))
    } else {
        fs::copy(stored, target)?;
        touch(target)
    }
}

fn last_used(entry: &Path) -> SystemTime {
    fs::metadata(entry.join(META))
        .and_then(|data| data.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// The digest of a source file, or `None` when it can't be read.
fn content(path: &Path) -> Option<String> {
    key::file_digest(path).ok().map(hex::encode)
}

/// Whether the file was left alone since `started`. On Unix the time of the
/// last status change counts too, which a tool that restores the modification
/// time of a file can't set back.
fn unchanged_since(path: &Path, started: SystemTime) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let changed = std::time::Duration::new(
            u64::try_from(metadata.ctime()).unwrap_or(0),
            u32::try_from(metadata.ctime_nsec()).unwrap_or(0),
        );
        if SystemTime::UNIX_EPOCH + changed >= started {
            return false;
        }
    }
    metadata.modified().is_ok_and(|modified| modified < started)
}

pub(super) fn touch(path: &Path) -> io::Result<()> {
    let now = FileTimes::new().set_modified(SystemTime::now());
    File::options().append(true).open(path)?.set_times(now)
}

pub(super) fn digest_of(value: Option<OsString>) -> Option<String> {
    value.map(|value| hex::encode(Sha256::digest(value.as_encoded_bytes())))
}

/// Whether the file contains the text of `path`.
pub(super) fn mentions(file: &Path, path: &Path) -> io::Result<bool> {
    let pattern = regex::escape(&path.to_string_lossy());
    let pattern = regex::bytes::Regex::new(&pattern).map_err(io::Error::other)?;
    Ok(pattern.is_match(&fs::read(file)?))
}

/// The inputs the compiler lists in its dependency file.
struct DepInfo {
    sources: Vec<PathBuf>,
    env: Vec<String>,
}

impl DepInfo {
    fn parse(text: &str) -> Self {
        let mut info = Self {
            sources: Vec::new(),
            env: Vec::new(),
        };
        for line in text.lines() {
            if let Some(variable) = line.strip_prefix("# env-dep:") {
                let name = variable.split_once('=').map_or(variable, |(name, _)| name);
                info.env.push(name.to_string());
            } else if let Some(source) = line.strip_suffix(':')
                && !line.starts_with('#')
            {
                // Every input is repeated as a target without dependencies.
                info.sources.push(PathBuf::from(source.replace("\\ ", " ")));
            }
        }
        info
    }
}

#[cfg(test)]
mod tests;
