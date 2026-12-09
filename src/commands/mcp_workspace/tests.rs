use super::document_search::simple_glob;
use super::{CLIENT_ID, SourceFileChange, TextReplacement, WorkspaceEdits, unified_diff};
use serde_json::json;
use std::fs;
use std::path::Path;

#[test]
fn project_globs_support_recursive_directories() {
    assert!(simple_glob("src/**/*.rs", "src/main.rs"));
    assert!(simple_glob("src/**/*.rs", "src/core/lib.rs"));
    assert!(!simple_glob("src/*.rs", "src/core/lib.rs"));
}

#[test]
fn diff_contains_removed_and_added_lines() {
    let diff = unified_diff(b"fn old() {}\n", b"fn new() {}\n");
    assert!(diff.contains("-fn old() {}"));
    assert!(diff.contains("+fn new() {}"));
}

#[tokio::test]
async fn source_edit_preview_validates_rust_syntax_and_applies_once_for_owning_client() {
    let temporary = tempfile::tempdir().unwrap();
    let file = temporary.path().join("lib.rs");
    fs::write(&file, "fn old() {}\n").unwrap();
    let edits = WorkspaceEdits::new(temporary.path().to_path_buf(), false);

    let preview = CLIENT_ID
        .scope(
            "client-a".to_owned(),
            edits.prepare_source_edit_preview(vec![SourceFileChange::Edit {
                file: "lib.rs".to_owned(),
                replacements: vec![TextReplacement {
                    old_text: "fn old() {}".to_owned(),
                    new_text: "fn new() {}".to_owned(),
                }],
            }]),
        )
        .await
        .unwrap();
    assert_eq!(preview["changed"], true);
    assert_eq!(preview["source_validation"]["rust_files"][0]["status"], "valid");
    assert_eq!(fs::read(&file).unwrap(), b"fn old() {}\n");

    let preview_id = preview["preview_id"].as_str().unwrap();
    assert!(
        CLIENT_ID
            .scope("client-b".to_owned(), edits.apply_preview(preview_id))
            .await
            .is_err(),
        "another client must not consume client-a's preview"
    );

    let applied = CLIENT_ID
        .scope("client-a".to_owned(), edits.apply_preview(preview_id))
        .await
        .unwrap();
    assert_eq!(applied["applied"], true);
    assert!(applied.get("workspace_reload").is_none());
    assert_eq!(fs::read(&file).unwrap(), b"fn new() {}\n");
    assert!(
        CLIENT_ID
            .scope("client-a".to_owned(), edits.apply_preview(preview_id))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn failed_manifest_validation_prevents_apply_and_keeps_file_unchanged() {
    let temporary = tempfile::tempdir().unwrap();
    let manifest = temporary.path().join("Cargo.toml");
    let before = b"[package]\nname = \"sample\"\nversion = \"0.1.0\"\n";
    let after = b"[package]\nname = \"sample\"\nversion = \"invalid\"\n";
    fs::write(&manifest, before).unwrap();
    let edits = WorkspaceEdits::new(temporary.path().to_path_buf(), false);
    let preview = edits
        .prepare_manifest_content_preview(
            Path::new("Cargo.toml"),
            before,
            after,
            json!({ "status": "failed", "message": "candidate manifest is invalid" }),
            false,
        )
        .await
        .unwrap();
    assert_eq!(preview["applicable"], false);
    let preview_id = preview["preview_id"].as_str().unwrap();
    assert!(edits.apply_preview(preview_id).await.is_err());
    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert!(edits.apply_preview(preview_id).await.is_err());
}
