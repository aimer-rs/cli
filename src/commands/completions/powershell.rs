use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context;

/// Marker that identifies the block `--install` adds to a PowerShell profile.
const MARKER: &str = "# aimer completions";

/// PowerShell executables whose `$PROFILE` should load the completions:
/// PowerShell 7+ and Windows PowerShell 5.1.
const HOSTS: [&str; 2] = ["pwsh", "powershell"];

/// Ask every installed PowerShell host for its current-user profile path.
///
/// Asking the host (instead of guessing `Documents\...`) keeps this correct
/// when the Documents folder is redirected, e.g. to OneDrive.
pub(super) fn profile_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for host in HOSTS {
        let Ok(output) = Command::new(host)
            .args([
                "-NoProfile",
                "-NoLogo",
                "-NonInteractive",
                "-Command",
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $PROFILE.CurrentUserCurrentHost",
            ])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let path = PathBuf::from(line);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Add a block dot-sourcing `script` to each profile. Returns the profiles that
/// were modified; profiles that already contain the block are left untouched.
pub(super) fn register_profiles(profiles: &[PathBuf], script: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut changed = Vec::new();
    for profile in profiles {
        let existing = match std::fs::read_to_string(profile) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                return Err(e).with_context(|| format!("reading profile {}", profile.display()));
            }
        };
        let Some(block) = block_to_append(&existing, script) else {
            continue;
        };
        if let Some(parent) = profile.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(profile)
            .and_then(|mut f| f.write_all(block.as_bytes()))
            .with_context(|| format!("updating profile {}", profile.display()))?;
        changed.push(profile.clone());
    }
    Ok(changed)
}

/// Text to append to a profile whose current content is `existing`, or `None`
/// if the completions block is already present.
fn block_to_append(existing: &str, script: &Path) -> Option<String> {
    if existing.contains(MARKER) {
        return None;
    }
    let quoted = script.display().to_string().replace('\'', "''");
    let separator = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\r\n"
    };
    Some(format!(
        "{separator}\r\n{MARKER}\r\nif (Test-Path -LiteralPath '{quoted}') {{ . '{quoted}' }}\r\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_block_once() {
        let script = Path::new(r"C:\Users\o'neil\aimer.ps1");
        let block = block_to_append("", script).unwrap();
        assert!(block.contains(r"'C:\Users\o''neil\aimer.ps1'"));
        assert!(block_to_append(&block, script).is_none());
    }

    #[test]
    fn separates_from_unterminated_profile() {
        let block = block_to_append("Set-Alias a b", Path::new("x.ps1")).unwrap();
        assert!(block.starts_with("\r\n\r\n# aimer completions"));
    }
}
