//! The `zig` component: Zig's compiler, downloaded from ziglang.org into
//! `~/.aimer/zig`.
//!
//! `cargo zigbuild` (the `zigbuild` component) uses zig as the C compiler and
//! as the source of the target's libc headers, which is what lets a Linux
//! target be checked from macOS or Windows (`aimer check --target ...`).
//!
//! Zig cannot live in `~/.aimer/bin` beside the cargo tools: it finds its
//! standard library in the `lib` directory next to the executable. The whole
//! release is unpacked into `~/.aimer/zig` instead, and `expose_on_path` puts
//! that directory on `PATH`.
//!
//! Installing reads ziglang.org's release index, picks the newest stable
//! release (or the one asked for, `zig@0.15`) for this host, checks the
//! archive's SHA-256 against the index and unpacks it with `tar`, which reads
//! the `.tar.xz` of Linux and macOS and the `.zip` of Windows alike.

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use colored::Colorize;
use serde_json::Value;
use sha2::{Digest, Sha256};

const INDEX_URL: &str = "https://ziglang.org/download/index.json";

/// Where Zig is unpacked inside the install `root`.
pub(crate) fn dir(root: &Path) -> PathBuf {
    root.join("zig")
}

/// Zig's executable inside the install `root`.
pub(super) fn executable(root: &Path) -> PathBuf {
    dir(root).join(if cfg!(windows) { "zig.exe" } else { "zig" })
}

/// The version of the Zig installed in the install `root`, if there is one.
pub(super) fn installed_version(root: &Path) -> Option<String> {
    let executable = executable(root);
    if !executable.is_file() {
        return None;
    }
    let output = Command::new(executable).arg("version").output().ok()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !version.is_empty()).then_some(version)
}

/// The key the release index files the downloads for an OS and CPU under,
/// e.g. `aarch64-macos`. The names are Rust's (`std::env::consts`).
pub(super) fn host_key(os: &str, arch: &str) -> anyhow::Result<String> {
    if !matches!(os, "macos" | "linux" | "windows") {
        bail!("Zig has no download for the '{os}' operating system");
    }
    if !matches!(arch, "x86_64" | "aarch64" | "x86" | "arm" | "riscv64") {
        bail!("Zig has no download for the '{arch}' architecture");
    }
    Ok(format!("{arch}-{os}"))
}

/// One Zig release's download for the host.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Release {
    pub(super) version: String,
    pub(super) url: String,
    pub(super) sha256: String,
    pub(super) size: u64,
}

/// Whether the release `version` is what `wanted` names: the same version, or
/// a prefix of it ending at a dot (`0.15` matches `0.15.2`).
fn matches(version: &str, wanted: &str) -> bool {
    let wanted = wanted.strip_prefix('v').unwrap_or(wanted);
    version == wanted
        || version
            .strip_prefix(wanted)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// Choose the release to install from the parsed release `index`: the newest
/// stable one, or the newest stable one `wanted` names. Development builds
/// (`master`) are never picked.
pub(super) fn pick(index: &Value, wanted: Option<&str>, host: &str) -> anyhow::Result<Release> {
    let mut stable: Vec<(semver::Version, &str)> = index
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, _)| {
            let version = semver::Version::parse(key).ok()?;
            version.pre.is_empty().then_some((version, key.as_str()))
        })
        .collect();
    stable.sort_by(|left, right| right.0.cmp(&left.0));

    let (_, key) = match wanted {
        None => stable.first(),
        Some(wanted) => stable.iter().find(|(_, key)| matches(key, wanted)),
    }
    .with_context(|| match wanted {
        Some(wanted) => format!("no Zig release matches '{wanted}'"),
        None => "the Zig release index lists no stable release".to_string(),
    })?;

    let download = index[*key]
        .get(host)
        .with_context(|| format!("Zig {key} has no download for {host}"))?;
    let field = |name: &str| {
        download
            .get(name)
            .and_then(Value::as_str)
            .with_context(|| format!("the Zig release index has no '{name}' for {key} on {host}"))
    };
    let url = field("tarball")?.to_string();
    if !url.starts_with("https://") {
        bail!("refusing to download Zig from {url}");
    }
    Ok(Release {
        version: (*key).to_string(),
        url,
        sha256: field("shasum")?.to_string(),
        size: field("size")?.parse().unwrap_or_default(),
    })
}

/// Install Zig into the install `root`, replacing any Zig that is there.
pub(super) fn install(root: &Path, wanted: Option<&str>) -> anyhow::Result<()> {
    let host = host_key(std::env::consts::OS, std::env::consts::ARCH)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the async runtime")?;

    println!("Reading ziglang.org's release index…");
    let text = runtime.block_on(fetch_text(INDEX_URL))?;
    let index: Value = serde_json::from_str(&text).context("reading the Zig release index")?;
    let release = pick(&index, wanted, &host)?;

    if installed_version(root).as_deref() == Some(release.version.as_str()) {
        println!("Zig {} is already installed", release.version);
        return Ok(());
    }

    std::fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
    // Unpacked beside the final location so the last step is a rename, and a
    // failed or interrupted install leaves nothing behind.
    let staging = tempfile::Builder::new()
        .prefix(".zig-download-")
        .tempdir_in(root)
        .context("creating a download directory")?;
    let archive = staging.path().join("zig.archive");
    println!(
        "{} Zig {} ({} MB)",
        "Downloading".bold(),
        release.version,
        release.size / (1024 * 1024)
    );
    runtime.block_on(download(&release, &archive))?;

    println!("{}", "Unpacking…".bold());
    let unpacked = staging.path().join("unpacked");
    std::fs::create_dir(&unpacked)?;
    extract(&archive, &unpacked)?;
    let release_dir =
        unpacked_zig(&unpacked).context("the downloaded archive does not contain Zig")?;

    let target = dir(root);
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("replacing {}", target.display()))?;
    }
    std::fs::rename(&release_dir, &target)
        .with_context(|| format!("moving Zig to {}", target.display()))?;
    println!("Installed Zig {} in {}", release.version, target.display());
    Ok(())
}

/// Remove the Zig in the install `root`. `Ok(false)` means there was none.
pub(super) fn remove(root: &Path) -> anyhow::Result<bool> {
    let dir = dir(root);
    if !dir.exists() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
    Ok(true)
}

/// The Zig directory inside the freshly unpacked `dir`
/// (`zig-aarch64-macos-0.17.1`).
fn unpacked_zig(dir: &Path) -> Option<PathBuf> {
    let executable = if cfg!(windows) { "zig.exe" } else { "zig" };
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.join(executable).is_file())
}

/// The command that unpacks `archive` into `dest`. `tar` picks the
/// decompression from the file's content, so it reads both release formats.
fn extract_command(archive: &Path, dest: &Path) -> Command {
    let mut cmd = Command::new("tar");
    cmd.arg("-xf").arg(archive).arg("-C").arg(dest);
    cmd
}

fn extract(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    let status = extract_command(archive, dest)
        .status()
        .context("running `tar` (is it installed?)")?;
    if !status.success() {
        bail!(
            "`tar` failed to unpack {} (reading `.tar.xz` needs xz support, \
             from the `xz` package on Linux)",
            archive.display()
        );
    }
    Ok(())
}

fn client() -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("aimer/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("creating the HTTP client")
}

async fn fetch_text(url: &str) -> anyhow::Result<String> {
    client()?
        .get(url)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .with_context(|| format!("requesting {url}"))?
        .text()
        .await
        .with_context(|| format!("reading {url}"))
}

/// Download the release's archive into `dest`, checking its SHA-256.
async fn download(release: &Release, dest: &Path) -> anyhow::Result<()> {
    let mut response = client()?
        .get(&release.url)
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .with_context(|| format!("requesting {}", release.url))?;
    let total = response.content_length().unwrap_or(release.size);
    let mut file = File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut hasher = Sha256::new();
    let (mut done, mut shown) = (0u64, 101u64);
    while let Some(chunk) = response.chunk().await.context("downloading Zig")? {
        hasher.update(&chunk);
        file.write_all(&chunk)
            .with_context(|| format!("writing {}", dest.display()))?;
        done += chunk.len() as u64;
        let percent = (done * 100).checked_div(total).unwrap_or(0).min(100);
        if percent != shown {
            print!("\r  {percent:>3}%");
            let _ = std::io::stdout().flush();
            shown = percent;
        }
    }
    println!();
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(&release.sha256) {
        bail!(
            "the downloaded Zig is corrupt (SHA-256 {actual}, expected {})",
            release.sha256
        );
    }
    Ok(())
}
