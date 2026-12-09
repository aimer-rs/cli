use super::*;

#[tool_router(router = file_tool_router, vis = "pub(super)")]
impl AimerMcpServer {
    #[tool(
        name = "search_text",
        description = "Search project text, comments, and string literals. Set regex to interpret query as a Rust regular expression. Respects Git ignore rules when available and returns bounded matches."
    )]
    async fn rust_search_text(
        &self,
        Parameters(arguments): Parameters<RustTextSearchArguments>,
    ) -> CallToolResult {
        let result = search_text(
            &self.project_root,
            &arguments.query,
            arguments.file_glob.as_deref(),
            arguments.case_sensitive,
            arguments.regex,
            arguments.limit.unwrap_or(50),
        )
        .await;
        encode("search_text", result)
    }

    #[tool(
        name = "inspect_file",
        description = "Return numbered source lines and bounded literal or regex matches. Set format to json for structured ranges and matches."
    )]
    async fn rust_inspect_file(
        &self,
        Parameters(arguments): Parameters<RustInspectFileArguments>,
    ) -> CallToolResult {
        let ranges = arguments
            .ranges
            .into_iter()
            .map(|range| InspectFileRange {
                start_line: range.start_line,
                end_line: range.end_line,
            })
            .collect::<Vec<_>>();
        let searches = arguments
            .searches
            .into_iter()
            .map(|search| InspectFilePattern {
                pattern: search.query,
                regex: search.regex,
                case_sensitive: search.case_sensitive.unwrap_or(true),
                context_before: search.context_before.unwrap_or(0),
                context_after: search.context_after.unwrap_or(0),
            })
            .collect::<Vec<_>>();
        let result = inspect_file(&self.project_root, &arguments.file, &ranges, &searches).await;
        encode_inspect_file(result, arguments.format.as_deref())
    }
}
