use super::*;

#[tool_router(router = edit_tool_router, vis = "pub(super)")]
impl AimerMcpServer {
    #[tool(
        name = "preview_edit",
        description = "Preview exact text edits and file create/delete operations in the selected Rust project. Edit anchors must match exactly once; the tool returns bounded diffs and a preview_id. Apply a reviewed preview with apply_edit."
    )]
    async fn rust_preview_edit(
        &self,
        Parameters(arguments): Parameters<RustPreviewEditArguments>,
    ) -> CallToolResult {
        let result = self
            .edits
            .prepare_source_edit_preview(arguments.changes)
            .await;
        encode("preview_edit", result)
    }

    #[tool(
        name = "apply_edit",
        description = "Apply a previously reviewed source-edit or Cargo.toml preview if its files are unchanged and any required manifest validation passed."
    )]
    async fn rust_apply_edit(
        &self,
        Parameters(arguments): Parameters<RustApplyEditArguments>,
    ) -> CallToolResult {
        let result = self.edits.apply_preview(&arguments.preview_id).await;
        encode("apply_edit", result)
    }
}
