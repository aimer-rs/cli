//! What makes two compiler calls the same.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use super::invocation::Invocation;

/// Changes whenever entries written before must not be used any more.
const FORMAT: &str = "1";

/// Variables the compiler or the linker reads without reporting it.
const ENVIRONMENT: &[&str] = &[
    "MACOSX_DEPLOYMENT_TARGET",
    "SDKROOT",
    "DEVELOPER_DIR",
    "RUSTC_BOOTSTRAP",
    "RUST_TARGET_PATH",
];

/// A digest over fields that cannot run into each other.
pub(super) struct Fields(Sha256);

impl Fields {
    pub(super) fn new() -> Self {
        Self(Sha256::new())
    }

    pub(super) fn add(&mut self, field: impl AsRef<[u8]>) {
        let field = field.as_ref();
        self.0.update((field.len() as u64).to_le_bytes());
        self.0.update(field);
    }

    pub(super) fn finish(self) -> String {
        hex::encode(self.0.finalize())
    }
}

/// Groups the versions of one local crate: the same for every content of its
/// sources and dependencies.
pub(super) fn slot(call: &Invocation, toolchain: &str, cwd: &Path) -> String {
    let mut slot = Fields::new();
    slot.add(toolchain);
    slot.add(cwd.as_os_str().as_encoded_bytes());
    for arg in &call.key_args {
        slot.add(arg);
    }
    slot.finish()
}

/// The digest that names a local crate made from exactly these `inputs`.
pub(super) fn with_inputs(key: &str, inputs: &BTreeMap<PathBuf, String>) -> String {
    let mut digest = Fields::new();
    digest.add(key);
    for (path, content) in inputs {
        digest.add(path.as_os_str().as_encoded_bytes());
        digest.add(content);
    }
    digest.finish()
}

/// The key of `call`, or an error when one of its inputs can't be read.
///
/// It does not cover the sources themselves: downloaded ones don't change, and
/// which files a local crate is made of is only known once it was compiled.
pub(super) fn compute(
    call: &Invocation,
    rustc: &Path,
    toolchain: &str,
    cwd: &Path,
    build_out: Option<&Path>,
    env: impl Fn(&str) -> Option<OsString>,
) -> io::Result<String> {
    let mut key = Fields::new();
    key.add(FORMAT);
    key.add(toolchain);
    key.add(rustc.as_os_str().as_encoded_bytes());
    // A toolchain that was rebuilt in place reports the same version.
    if let Ok(metadata) = fs::metadata(rustc) {
        key.add(metadata.len().to_le_bytes());
        let modified = metadata.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
        key.add(modified.as_nanos().to_le_bytes());
    }
    // Names the package and its version, and ends up in debug information.
    key.add(cwd.as_os_str().as_encoded_bytes());

    key.add(call.key_args.len().to_le_bytes());
    for arg in &call.key_args {
        key.add(arg);
    }
    key.add(call.externs.len().to_le_bytes());
    for dependency in &call.externs {
        key.add(&dependency.name);
        key.add(dependency.path.file_name().unwrap_or_default().as_encoded_bytes());
        key.add(file_digest(&interface(&dependency.path))?);
    }
    for name in ENVIRONMENT {
        match env(name) {
            Some(value) => key.add([b"=", value.as_encoded_bytes()].concat()),
            None => key.add(""),
        }
    }
    if let Some(build_out) = build_out {
        key.add(directory_digest(build_out)?);
    }
    Ok(key.finish())
}

/// The file that identifies a dependency. The metadata of a library names the
/// hashes of its own dependencies, so it stands for everything below it; it is
/// also all that exists while the library itself is still being compiled.
fn interface(path: &Path) -> PathBuf {
    let metadata = path.with_extension("rmeta");
    if metadata.exists() { metadata } else { path.to_path_buf() }
}

pub(super) fn file_digest(path: &Path) -> io::Result<[u8; 32]> {
    let mut digest = Sha256::new();
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let read = io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            return Ok(digest.finalize().into());
        }
        digest.update(&buffer[..read]);
    }
}

/// A digest of the names and contents of everything below `directory`.
///
/// Generated code often includes its neighbours by their full path. That path
/// differs between projects, so it is left out: the files it leads to are part
/// of the digest, and output that still holds the path is never stored.
fn directory_digest(directory: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    collect_files(directory, &mut files)?;
    files.sort();
    let own_path = regex::escape(&directory.to_string_lossy());
    let own_path = regex::bytes::Regex::new(&own_path).map_err(io::Error::other)?;
    let mut digest = Fields::new();
    for file in files {
        let name = file.strip_prefix(directory).unwrap_or(&file);
        digest.add(name.as_os_str().as_encoded_bytes());
        digest.add(own_path.replace_all(&fs::read(&file)?, &b"@OUT_DIR@"[..]));
    }
    Ok(digest.finish())
}

pub(super) fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::invocation::Extern;
    use super::*;

    struct Fixture {
        directory: tempfile::TempDir,
        call: Invocation,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            fs::write(directory.path().join("libdep-1.rmeta"), "interface").unwrap();
            fs::create_dir(directory.path().join("out")).unwrap();
            let call = Invocation {
                crate_name: "demo".into(),
                out_dir: "/p/out".into(),
                extra_filename: "-abc".into(),
                local: false,
                incremental: None,
                build_script: false,
                externs: vec![Extern {
                    name: "dep".into(),
                    path: directory.path().join("libdep-1.rlib"),
                }],
                key_args: vec!["--cfg".into(), "a".into()],
            };
            Self { directory, call }
        }

        fn key(&self) -> String {
            self.key_with(|_| None)
        }

        fn key_with(&self, env: impl Fn(&str) -> Option<OsString>) -> String {
            let out = self.directory.path().join("out");
            compute(&self.call, Path::new("rustc"), "t", Path::new("/c"), Some(&out), env).unwrap()
        }
    }

    #[test]
    fn the_key_is_stable_and_ignores_where_the_output_goes() {
        let mut fixture = Fixture::new();
        let key = fixture.key();
        fixture.call.out_dir = "/elsewhere".into();
        assert_eq!(fixture.key(), key);
    }

    #[test]
    fn every_input_changes_the_key() {
        let mut fixture = Fixture::new();
        let mut keys = vec![fixture.key()];
        keys.push(fixture.key_with(|name| (name == "SDKROOT").then(|| "/sdk".into())));
        // Unset and empty are different to the compiler.
        keys.push(fixture.key_with(|name| (name == "SDKROOT").then(OsString::new)));
        fs::write(fixture.directory.path().join("libdep-1.rmeta"), "changed").unwrap();
        keys.push(fixture.key());
        fs::write(fixture.directory.path().join("out/generated.rs"), "x").unwrap();
        keys.push(fixture.key());
        fixture.call.key_args = vec!["--cfg".into(), "b".into()];
        keys.push(fixture.key());
        let count = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    #[test]
    fn generated_files_may_name_their_own_directory() {
        let digest = |text: &str| {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().to_string_lossy();
            fs::write(directory.path().join("a.rs"), text.replace("HERE", &path)).unwrap();
            directory_digest(directory.path()).unwrap()
        };
        assert_eq!(digest("include!(\"HERE/b.rs\")"), digest("include!(\"HERE/b.rs\")"));
        assert_ne!(digest("include!(\"HERE/b.rs\")"), digest("include!(\"HERE/c.rs\")"));
    }

    #[test]
    fn a_missing_dependency_is_an_error() {
        let mut fixture = Fixture::new();
        fixture.call.externs[0].path = "/nowhere/libx.rlib".into();
        assert!(compute(&fixture.call, Path::new("rustc"), "t", Path::new("/c"), None, |_| None).is_err());
    }
}
