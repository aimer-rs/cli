//! Rendering the `[icons]` source image into every platform's app icon.
//!
//! `aimer assemble` (and `aimer run` / `aimer package`, which share its steps)
//! turns the one image declared in `Aimer.toml` into the files each platform
//! reads: the `AppIcon` asset catalogs, the Android launcher icons, the Linux
//! and Windows application icons and the web favicon.
//!
//! The generated files are written under the names the project scaffold already
//! ships, so everything that points at them keeps working. A project without
//! `[icons]` keeps whatever icon files it has and is never touched.
//!
//! `Aimer.lock` records what each platform's icons were rendered from and what
//! they came out as. While the source image, the layout and the files on disk all
//! match, nothing is decoded, resized or written; delete or change a generated
//! file, or the source, and the platform is rendered again.

mod layout;
mod render;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::Context;

use crate::commands::assemble::Reporter;
use crate::commands::lock::{Fingerprint, Lock};
use crate::config::AimerManifest;
use crate::targets::Targets;
use layout::Layout;
use render::Source;

/// Render the macOS `AppIcon` set of the project at `root`.
pub(crate) fn sync_macos(
    root: &Path,
    pkg_name: &str,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    sync(root, "macos", layout::macos(pkg_name), reporter)
}

/// Render the iOS `AppIcon` set of the project at `root`.
pub(crate) fn sync_ios(root: &Path, pkg_name: &str, reporter: &dyn Reporter) -> anyhow::Result<()> {
    sync(root, "ios", layout::ios(pkg_name), reporter)
}

/// Render the Android launcher icons of the project at `root`.
pub(crate) fn sync_android(root: &Path, reporter: &dyn Reporter) -> anyhow::Result<()> {
    sync(root, "android", layout::android(), reporter)
}

/// Render the application icon of a desktop `target`. Other targets have no
/// desktop icon and are left alone.
pub(crate) fn sync_desktop(
    root: &Path,
    target: Targets,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    match target {
        Targets::Linux => sync(root, "linux", layout::linux(), reporter),
        Targets::Windows => sync(root, "windows", layout::windows(), reporter),
        _ => Ok(()),
    }
}

/// Render the web favicon and touch icon of the project at `root`.
pub(crate) fn sync_web(root: &Path, reporter: &dyn Reporter) -> anyhow::Result<()> {
    sync(root, "web", layout::web(), reporter)
}

fn sync(
    root: &Path,
    platform: &str,
    layout: Layout,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    let Some(manifest) = AimerManifest::load_from(root)? else {
        return Ok(());
    };
    let key = Lock::key("icons", Path::new(platform));
    let mut lock = Lock::load(root);
    let Some(icons) = manifest.icons else {
        // `[icons]` was removed: forget what was rendered, keep the files.
        if lock.forget(&key) {
            lock.save()?;
        }
        return Ok(());
    };

    let anchor = root.join(&layout.anchor);
    if !anchor.is_dir() {
        reporter.note(format!(
            "warning: {} not found; skipping its icons",
            layout.anchor.display()
        ));
        return Ok(());
    }

    let source_path = root.join(&icons.source);
    let bytes = std::fs::read(&source_path).with_context(|| {
        format!(
            "reading {}, the [icons] source in Aimer.toml",
            source_path.display()
        )
    })?;
    let input = Fingerprint::new()
        .part(&bytes)
        .part(layout.describe())
        .finish();
    if let Some(output) = digest_outputs(&anchor, &layout)
        && lock.is_fresh(&key, &input, &output)
    {
        return Ok(());
    }

    let source =
        Source::decode(&bytes).with_context(|| format!("reading {}", source_path.display()))?;
    if source.size() < layout.largest() {
        reporter.note(format!(
            "warning: {} is {}px, smaller than the {}px {platform} shows; it is scaled up",
            icons.source,
            source.size(),
            layout.largest()
        ));
    }
    if layout.opaque && source.has_transparency() {
        reporter.note(format!(
            "warning: {} has transparent pixels; App Store Connect rejects an iOS icon with transparency. Give the icon an opaque background",
            icons.source
        ));
    }
    let mut written = 0;
    for (name, format) in &layout.outputs {
        let data = source.render(*format)?;
        written += usize::from(write_if_changed(&anchor.join(name), &data)?);
    }
    reporter.note(format!(
        "Icons: rendered {} for {platform} from {} ({written} written)",
        layout.outputs.len(),
        icons.source
    ));

    if let Some(output) = digest_outputs(&anchor, &layout) {
        lock.record(&key, input, output);
        lock.save()?;
    }
    Ok(())
}

/// A fingerprint of every generated file as it is on disk, or `None` when one is
/// missing and the set has to be rendered again.
fn digest_outputs(anchor: &Path, layout: &Layout) -> Option<String> {
    let mut fingerprint = Fingerprint::new();
    for (name, _) in &layout.outputs {
        let bytes = std::fs::read(anchor.join(name)).ok()?;
        fingerprint = fingerprint.part(name).part(bytes);
    }
    Some(fingerprint.finish())
}

/// Write `data` unless the file already holds it, which keeps the modification
/// time of an identical icon so build tools do not see a change. Returns whether
/// the file was written.
fn write_if_changed(path: &Path, data: &[u8]) -> anyhow::Result<bool> {
    if std::fs::read(path).is_ok_and(|existing| existing == data) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(path, data).with_context(|| format!("writing {}", path.display()))?;
    Ok(true)
}
