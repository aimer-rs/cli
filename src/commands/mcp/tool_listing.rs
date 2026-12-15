//! Which tools the server lists, given what the connection can currently use.

use std::collections::HashSet;
use std::sync::OnceLock;

use rmcp::model::Tool;

use super::AimerMcpServer;

/// What the connection can use right now, which decides the tools it is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct ToolAvailability {
    /// A running app takes input, so the tools that drive it can act.
    pub app_connected: bool,
}

/// The names of the tools that act on the running app, which are exactly the
/// input tools.
pub(super) fn app_tool_names() -> &'static HashSet<String> {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        AimerMcpServer::input_tool_router()
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect()
    })
}

/// `tools` without the ones that drive the app unless one is connected.
pub(super) fn offered_tools(mut tools: Vec<Tool>, availability: ToolAvailability) -> Vec<Tool> {
    tools.retain(|tool| availability.app_connected || !app_tool_names().contains(tool.name.as_ref()));
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(app_connected: bool) -> Vec<String> {
        offered_tools(
            AimerMcpServer::tool_router().list_all(),
            ToolAvailability { app_connected },
        )
        .into_iter()
        .map(|tool| tool.name.to_string())
        .collect()
    }

    fn all_names() -> HashSet<String> {
        AimerMcpServer::tool_router()
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect()
    }

    #[test]
    fn without_a_connected_app_the_tools_that_drive_it_are_not_listed() {
        let names = offered(false);
        for tool in [
            "left_click",
            "right_click",
            "double_click",
            "mouse_move",
            "scroll",
            "key",
            "type",
            "tap",
            "swipe",
            "pinch",
            "send_input",
            "screenshot",
            "tree",
        ] {
            assert!(!names.iter().any(|n| n == tool), "{tool} needs an app");
        }
    }

    #[test]
    fn workspace_cargo_session_and_file_tools_are_always_listed() {
        for connected in [false, true] {
            let names = offered(connected);
            for tool in [
                "restart_project",
                "stop_project",
                "get_logs",
                "cargo_check",
                "search_text",
                "inspect_file",
                "preview_edit",
                "apply_edit",
                "list_sessions",
                "attach_session",
                "detach_session",
            ] {
                assert!(
                    names.iter().any(|n| n == tool),
                    "{tool} (app: {connected})"
                );
            }
        }
    }

    #[test]
    fn removed_lsp_tools_are_not_registered() {
        let all = all_names();
        for tool in [
            "start_lsp",
            "search_symbols",
            "get_document_symbols",
            "completion",
            "get_code_lenses",
            "find_definition",
            "find_declaration",
            "find_references",
            "find_implementations",
            "type_definition",
            "hover",
            "document_highlights",
            "signature_help",
            "prepare_rename",
            "inlay_hints",
            "get_diagnostics",
            "get_call_hierarchy",
            "expand_macro",
            "get_code_actions",
            "rename_symbol",
            "preview_code_action",
            "format",
        ] {
            assert!(!all.contains(tool), "{tool} should be removed");
        }
    }

    #[test]
    fn with_a_connected_app_every_tool_is_listed() {
        let all = all_names();
        assert_eq!(offered(true).len(), all.len());
        assert!(offered(false).len() < all.len());
        assert!(offered(true).iter().any(|n| n == "left_click"));
    }

    #[test]
    fn the_app_tools_are_exactly_the_input_tools() {
        let input: HashSet<String> = AimerMcpServer::input_tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(&input, app_tool_names());
        assert!(!input.is_empty());
    }
}
