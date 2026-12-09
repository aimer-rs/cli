use super::*;

#[test]
fn log_payload_omits_unspecified_fields() {
    let payload = logs_payload(LogsArguments {
        stream: Some("app".to_string()),
        ..LogsArguments::default()
    });
    assert_eq!(payload["stream"], "app");
    assert!(payload.get("cursor").is_none());
}

#[test]
fn log_payload_treats_all_as_the_default_stream() {
    let payload = logs_payload(LogsArguments {
        stream: Some("all".to_string()),
        limit: Some(5),
        ..LogsArguments::default()
    });

    assert!(payload.get("stream").is_none());
    assert_eq!(payload["limit"], 5);
}

#[test]
fn global_mcp_discovery_uses_the_nearest_aimer_manifest() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let nested = project.join("src/deep");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(project.join("Aimer.toml"), "[package]\nname = \"demo\"\n").unwrap();

    assert_eq!(
        discover_project_root(&nested).unwrap(),
        project.canonicalize().unwrap()
    );
}

#[test]
fn global_mcp_discovery_uses_a_cargo_manifest_for_rust_projects() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("rust-project");
    let nested = project.join("src/deep");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(project.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

    assert_eq!(
        discover_project_root(&nested).unwrap(),
        project.canonicalize().unwrap()
    );
}

#[test]
fn global_mcp_discovery_rejects_directories_without_project_manifest() {
    let temp = tempfile::tempdir().unwrap();

    let error = discover_project_root(temp.path()).unwrap_err().to_string();

    assert!(error.contains("no Aimer.toml or Cargo.toml found"));
}

#[test]
fn encode_returns_compact_markdown_and_structured_errors() {
    let success = encode(
        "search_text",
        Ok(json!({ "results": [], "truncated": false })),
    );
    assert_eq!(success.structured_content, None);
    assert_eq!(success.is_error, Some(false));
    assert_eq!(
        success.content[0].as_text().map(|text| text.text.as_str()),
        Some("- results: []\n- truncated: false")
    );

    let error = encode(
        "check",
        Err(anyhow!("cargo clippy timed out after 300 seconds")),
    );
    assert_eq!(error.is_error, Some(true));
    assert_eq!(error.structured_content, None);
    assert_eq!(
        error.content[0].as_text().map(|text| text.text.as_str()),
        Some("**Error `timeout`** (check, phase: execution): cargo clippy timed out after 300 seconds")
    );
}

#[test]
fn inspect_file_defaults_to_text_and_keeps_json_opt_in() {
    let value = json!({
        "file": "src/lib.rs",
        "ranges": [{ "start_line": 3, "text": "fn main() {}" }]
    });

    let default = encode_inspect_file(Ok(value.clone()), None);
    assert_eq!(default.structured_content, None);
    assert!(
        default.content[0]
            .as_text()
            .is_some_and(|text| text.text.contains("    3 | fn main() {}"))
    );

    let structured = encode_inspect_file(Ok(value.clone()), Some("json"));
    assert_eq!(structured.structured_content, Some(value));
}

#[test]
fn inspect_file_search_accepts_query_and_the_legacy_pattern_name() {
    for key in ["query", "pattern"] {
        let search: RustInspectFileSearchArguments =
            serde_json::from_value(json!({ key: "TIMEOUT" })).unwrap();
        assert_eq!(search.query, "TIMEOUT");
    }
}

#[test]
fn the_session_tools_only_change_this_connection_so_they_do_not_wait_for_other_agents() {
    for tool in ["list_sessions", "attach_session", "detach_session"] {
        assert_eq!(access_class(tool), access::Access::Read, "{tool}");
    }
}
