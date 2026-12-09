use super::*;

#[derive(Debug)]
pub(super) struct PreviewFile {
    pub(super) path: PathBuf,
    pub(super) relative: String,
    pub(super) before: Option<Vec<u8>>,
    pub(super) after: Option<Vec<u8>>,
    pub(super) before_permissions: Option<std::fs::Permissions>,
    pub(super) diff_truncated: bool,
}

pub(super) enum SourceEdit {
    Edit(Vec<TextReplacement>),
    Create(String),
    Delete,
}

pub(super) fn preview_file_action(file: &PreviewFile) -> &'static str {
    match (&file.before, &file.after) {
        (None, Some(_)) => "create",
        (Some(_), None) => "delete",
        (Some(_), Some(_)) => "edit",
        (None, None) => "unchanged",
    }
}

#[derive(Debug)]
pub(super) struct EditPreview {
    pub(super) files: Vec<PreviewFile>,
    pub(super) manifest_validation: Option<Value>,
    pub(super) source_validation: Option<Value>,
    pub(super) applicable: bool,
    pub(super) created_at: Instant,
    /// Client that created the preview; only that client may apply it.
    pub(super) owner: String,
}

pub(super) fn unified_diff(before: &[u8], after: &[u8]) -> String {
    unified_diff_with_flag(before, after).0
}

pub(super) fn unified_diff_with_flag(before: &[u8], after: &[u8]) -> (String, bool) {
    const MAX_DIFF_BYTES: usize = 24 * 1024;
    const MAX_DIFF_LINES: usize = 300;
    let before = String::from_utf8_lossy(before);
    let after = String::from_utf8_lossy(after);
    let old = before.lines().collect::<Vec<_>>();
    let new = after.lines().collect::<Vec<_>>();
    let mut prefix = 0;
    while prefix < old.len().min(new.len()) && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix
        < old
            .len()
            .saturating_sub(prefix)
            .min(new.len().saturating_sub(prefix))
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_changed = &old[prefix..old.len().saturating_sub(suffix)];
    let new_changed = &new[prefix..new.len().saturating_sub(suffix)];
    let mut lines = vec![format!("@@ line {} @@", prefix + 1)];
    lines.extend(old_changed.iter().map(|line| format!("-{line}")));
    lines.extend(new_changed.iter().map(|line| format!("+{line}")));
    let mut diff = lines.join("\n");
    let truncated = diff.len() > MAX_DIFF_BYTES || lines.len() > MAX_DIFF_LINES;
    if diff.len() > MAX_DIFF_BYTES {
        diff.truncate(MAX_DIFF_BYTES);
    }
    if lines.len() > MAX_DIFF_LINES {
        diff = lines
            .into_iter()
            .take(MAX_DIFF_LINES)
            .collect::<Vec<_>>()
            .join("\n");
    }
    (diff, truncated)
}

async fn replace_file_atomically(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("file has no parent directory"))?;
    let id = Uuid::new_v4();
    let temporary = parent.join(format!(".aimer-edit-{id}.tmp"));
    let backup = parent.join(format!(".aimer-edit-{id}.bak"));
    let permissions = tokio::fs::metadata(path).await?.permissions();
    tokio::fs::write(&temporary, bytes).await?;
    tokio::fs::set_permissions(&temporary, permissions).await?;
    if let Err(error) = tokio::fs::rename(path, &backup).await {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(error.into());
    }
    if let Err(error) = tokio::fs::rename(&temporary, path).await {
        let _ = tokio::fs::rename(&backup, path).await;
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(error.into());
    }
    let _ = tokio::fs::remove_file(&backup).await;
    Ok(())
}

async fn create_file_atomically(
    path: &Path,
    bytes: &[u8],
    permissions: Option<&std::fs::Permissions>,
) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("file has no parent directory"))?;
    let temporary = parent.join(format!(".aimer-edit-{}.tmp", Uuid::new_v4()));
    tokio::fs::write(&temporary, bytes)
        .await
        .context("writing a temporary file for the edit")?;
    if let Some(permissions) = permissions {
        if let Err(error) = tokio::fs::set_permissions(&temporary, permissions.clone()).await {
            let _ = tokio::fs::remove_file(&temporary).await;
            return Err(error).context("restoring file permissions during edit rollback");
        }
    }
    if let Err(error) = tokio::fs::hard_link(&temporary, path).await {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(error).context("creating file atomically (target may already exist)");
    }
    let _ = tokio::fs::remove_file(&temporary).await;
    Ok(())
}

async fn delete_file_atomically(path: &Path) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("file has no parent directory"))?;
    let backup = parent.join(format!(".aimer-edit-{}.bak", Uuid::new_v4()));
    tokio::fs::rename(path, &backup)
        .await
        .context("moving the file aside for atomic deletion")?;
    if let Err(error) = tokio::fs::remove_file(&backup).await {
        if let Err(restore_error) = tokio::fs::rename(&backup, path).await {
            return Err(error).context(format!(
                "could not remove the deletion backup and could not restore it: {restore_error}"
            ));
        }
        return Err(error).context("could not remove the deletion backup; original file restored");
    }
    Ok(())
}

pub(super) async fn apply_preview_file(file: &PreviewFile) -> anyhow::Result<()> {
    match (&file.before, &file.after) {
        (Some(_), Some(after)) => replace_file_atomically(&file.path, after).await,
        (None, Some(after)) => create_file_atomically(&file.path, after, None).await,
        (Some(_), None) => delete_file_atomically(&file.path).await,
        (None, None) => bail!("edit preview contains an empty file operation"),
    }
}

pub(super) async fn path_entry_exists(path: &Path) -> anyhow::Result<bool> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn restore_preview_file(file: &PreviewFile) -> anyhow::Result<()> {
    match &file.before {
        Some(before) => {
            if tokio::fs::try_exists(&file.path).await? {
                replace_file_atomically(&file.path, before).await
            } else {
                create_file_atomically(&file.path, before, file.before_permissions.as_ref()).await
            }
        }
        None => match tokio::fs::remove_file(&file.path).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        },
    }
}
