//! The output of build scripts that compile a whole C library.
//!
//! A build script may look at anything on the machine, so in general its output
//! can't be cached. The ones in [`CACHED`] were checked: they turn downloaded
//! sources into files in `OUT_DIR` and depend on nothing but the variables,
//! compiler and SDK in the key. Anything out of the ordinary, such as custom
//! compiler settings, runs the script normally.
//!
//! Cargo runs build scripts itself, so once `aimer` has compiled one of these it
//! puts a small shell script in its place ([`install`]) that asks `aimer` first
//! ([`run`]). Outside a cached build, or when `aimer` is gone, that script just
//! runs the original.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde::{Deserialize, Serialize};

use super::invocation::Invocation;
use super::key::{self, Fields};
use super::store::{META, Places, Store, digest_of, mentions, touch};

/// Packages whose build script is known to be safe to cache.
const CACHED: &[&str] = &["aws-lc-sys"];

/// The first argument of `aimer` when a replaced build script calls it.
pub(super) const ARGUMENT: &str = "__cached-build-script";

const OUTPUT: &str = "out";

/// Variables that shape the output, besides those the script declares.
const VARIABLES: &[&str] = &[
    "CARGO_ENCODED_RUSTFLAGS", "CARGO_MANIFEST_DIR", "DEBUG", "DEVELOPER_DIR", "HOST",
    "MACOSX_DEPLOYMENT_TARGET", "OPT_LEVEL", "PATH", "PROFILE", "RUSTC", "SDKROOT", "TARGET",
    "TOOLCHAINS",
];
const VARIABLE_PREFIXES: &[&str] = &["CARGO_CFG_", "CARGO_FEATURE_", "CARGO_PKG_", "DEP_"];

/// Settings that point the script at other compilers, flags or libraries.
const CUSTOM: &[&str] = &[
    "AR", "ARFLAGS", "CC", "CFLAGS", "CPPFLAGS", "CXX", "CXXFLAGS", "LDFLAGS", "CPATH",
    "C_INCLUDE_PATH", "LIBRARY_PATH",
];
const CUSTOM_PREFIXES: &[&str] = &["AWS_LC", "CMAKE", "OPENSSL", "PKG_CONFIG"];

#[derive(Serialize, Deserialize)]
struct Meta {
    name: String,
    version: String,
    /// Digests of the variables the script asked cargo to watch.
    env: BTreeMap<String, Option<String>>,
    files: BTreeMap<PathBuf, u64>,
    stdout: String,
    stderr: String,
}

pub(super) fn is_cached(package: &str) -> bool {
    cfg!(target_os = "macos") && CACHED.contains(&package)
}

/// Replace the build script `call` just compiled. `key` identifies its code.
pub(super) fn install(call: &Invocation, key: &str) -> io::Result<()> {
    let name = format!("{}{}", call.crate_name, call.extra_filename);
    let script = call.out_dir.join(&name);
    let original = format!("{name}.original");
    fs::rename(&script, call.out_dir.join(&original))?;
    let result = write_launcher(&script, &original, &env::current_exe()?, key);
    if result.is_err() {
        // The build goes on with the script as it was.
        fs::rename(call.out_dir.join(&original), &script)?;
    }
    result
}

fn write_launcher(script: &Path, original: &str, aimer: &Path, key: &str) -> io::Result<()> {
    let aimer = aimer.to_string_lossy().replace('\'', r"'\''");
    let text = format!(
        "#!/bin/sh\n\
         # Written by `aimer run -Z crate-cache`, see `aimer clean --crate-cache`.\n\
         original=\"${{0%/*}}/{original}\"\n\
         if [ -n \"${store}\" ] && [ -x '{aimer}' ]; then\n\
         \x20   exec '{aimer}' {ARGUMENT} \"$original\" {key}\n\
         fi\n\
         exec \"$original\"\n",
        store = super::STORE_ENV,
    );
    fs::write(script, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(script, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// What running a build script came to.
pub(super) enum Outcome {
    Reused,
    Stored,
    NotCacheable,
    Failed(i32),
}

/// Stand in for the build script at `original`.
pub(super) fn run(store: &Store, original: &Path, code: &str) -> io::Result<Outcome> {
    let out_dir = env::var_os("OUT_DIR").map(PathBuf::from).unwrap_or_default();
    let places = Places {
        out_dir: &out_dir,
        build_out: None,
    };
    let read = |name: &str| env::var_os(name);
    let entry = key_of_run(code, env::vars_os(), &c_toolchain())
        .filter(|_| out_dir.is_absolute())
        .map(|key| format!("script-{key}"));

    if let Some(entry) = &entry
        && let Some((stdout, stderr)) = restore(&store.root().join(entry), &places, read)
    {
        io::stderr().write_all(stderr.as_bytes())?;
        io::stdout().write_all(stdout.as_bytes())?;
        return Ok(Outcome::Reused);
    }

    let output = Command::new(original).output()?;
    io::stderr().write_all(&output.stderr)?;
    io::stdout().write_all(&output.stdout)?;
    if !output.status.success() {
        return Ok(Outcome::Failed(output.status.code().unwrap_or(1)));
    }
    let stored = match (&entry, String::from_utf8(output.stdout), String::from_utf8(output.stderr)) {
        // The script did its work either way; a full disk only costs the entry.
        (Some(entry), Ok(stdout), Ok(stderr)) => {
            save(store, entry, &places, &stdout, &stderr, read).unwrap_or(false)
        }
        _ => false,
    };
    Ok(if stored { Outcome::Stored } else { Outcome::NotCacheable })
}

/// The C compiler and SDK in use, or nothing when they can't be told.
fn c_toolchain() -> Option<Vec<u8>> {
    let mut identity = Vec::new();
    for command in [
        &["cc", "--version"][..],
        &["xcrun", "--show-sdk-path"],
        &["xcrun", "--show-sdk-build-version"],
    ] {
        let output = Command::new(command[0]).args(&command[1..]).output().ok()?;
        if !output.status.success() {
            return None;
        }
        identity.extend(output.stdout);
    }
    Some(identity)
}

/// The key of a run, or `None` when the script has to run normally.
fn key_of_run(
    code: &str,
    variables: impl Iterator<Item = (OsString, OsString)>,
    c_toolchain: &Option<Vec<u8>>,
) -> Option<String> {
    let mut relevant = BTreeMap::new();
    for (name, value) in variables {
        let Some(name) = name.to_str() else { continue };
        if is_custom(name) && !value.is_empty() {
            return None;
        }
        if VARIABLES.contains(&name) || VARIABLE_PREFIXES.iter().any(|p| name.starts_with(p)) {
            relevant.insert(name.to_string(), value);
        }
    }
    let mut key = Fields::new();
    key.add(code);
    key.add(c_toolchain.as_ref()?);
    for (name, value) in relevant {
        key.add(name);
        key.add(value.as_encoded_bytes());
    }
    Some(key.finish())
}

/// Whether `name` is a C setting, in any of the spellings the `cc` crate takes:
/// `CC`, `HOST_CC`, `TARGET_CC` and `CC_<target>`.
fn is_custom(name: &str) -> bool {
    let base = name.strip_prefix("HOST_").or(name.strip_prefix("TARGET_")).unwrap_or(name);
    CUSTOM_PREFIXES.iter().any(|prefix| base.starts_with(prefix))
        || CUSTOM.iter().any(|setting| {
            base.strip_prefix(setting)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        })
}

fn restore(
    entry: &Path,
    places: &Places,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<(String, String)> {
    let meta: Meta = serde_json::from_slice(&fs::read(entry.join(META)).ok()?).ok()?;
    let stored = entry.join(OUTPUT);
    let same_env = meta.env.iter().all(|(name, digest)| digest_of(env(name)) == *digest);
    let complete = meta.files.iter().all(|(file, size)| {
        fs::metadata(stored.join(file)).is_ok_and(|metadata| metadata.len() == *size)
    });
    if !same_env || !complete {
        return None;
    }
    // What an earlier run left there is not part of this output.
    if places.out_dir.exists() {
        fs::remove_dir_all(places.out_dir).ok()?;
    }
    fs::create_dir_all(places.out_dir).ok()?;
    copy_files(&stored, places.out_dir, meta.files.keys()).ok()?;
    let _ = touch(&entry.join(META));
    Some((places.put_in(&meta.stdout), places.put_in(&meta.stderr)))
}

/// Store the output, unless it is tied to this project or this machine's setup.
fn save(
    store: &Store,
    entry: &str,
    places: &Places,
    stdout: &str,
    stderr: &str,
    env: impl Fn(&str) -> Option<OsString>,
) -> io::Result<bool> {
    if !links_only_to(places.out_dir, stdout) {
        return Ok(false);
    }
    let mut paths = Vec::new();
    key::collect_files(places.out_dir, &mut paths)?;
    let mut files = BTreeMap::new();
    for path in paths {
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || mentions(&path, places.out_dir)? {
            return Ok(false);
        }
        let name = path.strip_prefix(places.out_dir).map_err(io::Error::other)?;
        files.insert(name.to_path_buf(), metadata.len());
    }

    let temporary = store.temporary()?;
    copy_files(places.out_dir, &temporary.path().join(OUTPUT), files.keys())?;
    let watched = directives(stdout, "rerun-if-env-changed");
    let meta = Meta {
        name: env("CARGO_PKG_NAME").unwrap_or_default().to_string_lossy().into_owned(),
        version: env("CARGO_PKG_VERSION").unwrap_or_default().to_string_lossy().into_owned(),
        env: watched.map(|name| (name.to_string(), digest_of(env(name)))).collect(),
        files,
        stdout: places.take_out(stdout),
        stderr: places.take_out(stderr),
    };
    fs::write(temporary.path().join(META), serde_json::to_vec_pretty(&meta)?)?;
    store.publish(temporary, entry)?;
    Ok(true)
}

/// The values of one `cargo:` directive in a build script's output.
fn directives<'a>(stdout: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    stdout.lines().filter_map(move |line| {
        let line = line.strip_prefix("cargo::").or(line.strip_prefix("cargo:"))?;
        line.strip_prefix(name)?.strip_prefix('=')
    })
}

/// Whether every library directory lies in `out_dir`. One elsewhere belongs to
/// a library installed on this machine, which can change or go away.
fn links_only_to(out_dir: &Path, stdout: &str) -> bool {
    let mut directories = directives(stdout, "rustc-link-search").peekable();
    directories.peek().is_some()
        && directories.all(|value| {
            let path = value.split_once('=').map_or(value, |(_, path)| path);
            Path::new(path).starts_with(out_dir)
        })
}

fn copy_files<'a>(
    from: &Path,
    to: &Path,
    files: impl Iterator<Item = &'a PathBuf>,
) -> io::Result<()> {
    for file in files {
        let target = to.join(file);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from.join(file), target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
