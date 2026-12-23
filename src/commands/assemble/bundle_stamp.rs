//! Knowing that a packaged app is still up to date, so a restart without any
//! change opens it instead of having Xcode make the same one again.
//!
//! Cargo has already said by then whether the library is current: it leaves the
//! file untouched when there was nothing to compile. What is left to compare is
//! everything Xcode and the asset step put into the bundle, and the bundle
//! itself. When in doubt the answer is no, which costs a build and nothing else.

use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use crate::commands::lock::Fingerprint;
use crate::config::AimerManifest;

/// Parts of an Xcode project directory that say nothing about the sources:
/// what the build writes, the staged copy of the library, and what Finder and
/// the Xcode window remember.
const NOT_SOURCES: [&str; 4] = ["build", "Libraries", ".DS_Store", "xcuserdata"];

/// Things in a `project.pbxproj` that let a build read files this module does
/// not look at.
const READS_ELSEWHERE: [&str; 6] = [
    "PBXShellScriptBuildPhase",
    "PBXBuildRule",
    "XCLocalSwiftPackageReference",
    "path = ../",
    "path = \"../",
    "sourceTree = \"<absolute>\"",
];

/// What a bundle is made from, as it was before it was packaged.
pub(super) struct BundleStamp {
    bundle: PathBuf,
    /// `None` when the inputs can't be told completely.
    inputs: Option<String>,
}

impl BundleStamp {
    /// Look at what `xcode` would package into `bundle`, for the project whose
    /// files are under `root`.
    pub(super) fn new(
        root: &Path,
        bundle: &str,
        library: &str,
        pkg_name: &str,
        xcode: &Command,
    ) -> Self {
        Self {
            bundle: root.join(bundle),
            inputs: inputs(root, Path::new(library), pkg_name, xcode),
        }
    }

    /// Whether the bundle is there, untouched, and made from the same inputs.
    pub(super) fn is_current(&self) -> bool {
        self.text().is_some_and(|text| {
            fs::read_to_string(stamp_path(&self.bundle)).is_ok_and(|saved| saved == text)
        })
    }

    /// Record that the bundle now is what these inputs make. Without the record
    /// the next run packages again, so a failure to write it is not reported.
    pub(super) fn save(&self) {
        if let Some(text) = self.text() {
            let _ = fs::write(stamp_path(&self.bundle), text);
        }
    }

    fn text(&self) -> Option<String> {
        let bundle = tree(Fingerprint::new(), &self.bundle, &[])?.finish();
        Some(format!("{}\n{bundle}\n", self.inputs.as_ref()?))
    }
}

/// Have the next run package `bundle` again.
pub(crate) fn forget(bundle: &str) {
    let _ = fs::remove_file(stamp_path(Path::new(bundle)));
}

/// Beside the bundle, for a file inside it would break its signature.
fn stamp_path(bundle: &Path) -> PathBuf {
    let mut path = OsString::from(bundle);
    path.push(".aimer-stamp");
    PathBuf::from(path)
}

fn inputs(root: &Path, library: &Path, pkg_name: &str, xcode: &Command) -> Option<String> {
    let project = root.join(xcode.get_current_dir()?);
    let description =
        fs::read_to_string(project.join(format!("{pkg_name}.xcodeproj/project.pbxproj"))).ok()?;
    if READS_ELSEWHERE
        .iter()
        .any(|mark| description.contains(mark))
    {
        return None;
    }

    let mut print = Fingerprint::new().part(format!("{xcode:?}"));
    print = file(print, &fs::metadata(root.join(library)).ok()?)?;
    print = tree(print, &project, &NOT_SOURCES)?;
    for asset in AimerManifest::load_from(root)
        .ok()?
        .map(|manifest| manifest.asset_files())
        .unwrap_or_default()
    {
        print = print.part(&asset);
        // An asset that is missing now has to be noticed once it is there.
        print = match fs::metadata(root.join(&asset)) {
            Ok(metadata) => file(print, &metadata)?,
            Err(_) => print.part("missing"),
        };
    }
    Some(xcode_version(print).finish())
}

/// The Xcode in use, which a bundle is made by as much as by its sources.
fn xcode_version(print: Fingerprint) -> Fingerprint {
    let developer = std::env::var_os("DEVELOPER_DIR")
        .map(PathBuf::from)
        .or_else(|| fs::read_link("/var/db/xcode_select_link").ok())
        .unwrap_or_default();
    let version = fs::read(developer.join("../version.plist")).unwrap_or_default();
    print
        .part(developer.as_os_str().as_encoded_bytes())
        .part(version)
}

/// Add every file under `directory` by its path, size and time, leaving out
/// entries named in `skip`. A folder counts only through the files in it.
/// `None` when something can't be read.
fn tree(mut print: Fingerprint, directory: &Path, skip: &[&str]) -> Option<Fingerprint> {
    let mut entries = fs::read_dir(directory)
        .ok()?
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        if skip.iter().any(|skipped| name == *skipped) {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            print = tree(print, &path, skip)?;
            continue;
        }
        print = print.part(path.as_os_str().as_encoded_bytes());
        print = if kind.is_symlink() {
            // Frameworks link within themselves; a folder elsewhere is not
            // followed, so nothing is known about what is in it.
            let target = fs::read_link(&path).ok()?;
            if target.is_absolute() || target.starts_with("..") {
                return None;
            }
            print.part(target.as_os_str().as_encoded_bytes())
        } else {
            file(print, &entry.metadata().ok()?)?
        };
    }
    Some(print)
}

fn file(print: Fingerprint, metadata: &Metadata) -> Option<Fingerprint> {
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(
        print
            .part(metadata.len().to_le_bytes())
            .part(modified.as_nanos().to_le_bytes()),
    )
}

#[cfg(test)]
mod tests;
