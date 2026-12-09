//! Workspace file search, bounded file inspection, and previewed edits for the MCP server.

mod document_search;
mod file_inspection;
mod previews;
mod source_edits;

use source_edits::*;

pub use document_search::search_text;
pub use file_inspection::inspect_file;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use regex::RegexBuilder;
use rmcp::model::{ProgressNotificationParam, ProgressToken};
use rmcp::service::RequestContext;
use rmcp::{Peer, RoleServer, schemars};
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::Mutex;
use uuid::Uuid;

const MAX_RESULTS: usize = 200;
const MAX_INSPECT_RANGES: usize = 10;
const MAX_INSPECT_SEARCHES: usize = 10;
const MAX_INSPECT_RANGE_LINES: usize = 300;
const MAX_INSPECT_MATCHES: usize = 100;
const MAX_INSPECT_CONTEXT_LINES: usize = 5;
const MAX_INSPECT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_INSPECT_LINE_CHARS: usize = 500;

/// Sends MCP progress notifications while a long-running Cargo tool executes.
pub struct McpProgressReporter {
    peer: Peer<RoleServer>,
    token: Option<ProgressToken>,
    next_progress: AtomicU64,
}

impl McpProgressReporter {
    pub fn from_context(context: &RequestContext<RoleServer>) -> Self {
        Self {
            peer: context.peer.clone(),
            token: context.meta.get_progress_token(),
            next_progress: AtomicU64::new(1),
        }
    }

    pub async fn report(&self, message: impl Into<String>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let progress = self.next_progress.fetch_add(1, Ordering::Relaxed) as f64;
        let notification = ProgressNotificationParam::new(token, progress).with_message(message);
        if let Err(error) = self.peer.notify_progress(notification).await {
            tracing::debug!(error = %error, "could not report MCP progress to client");
        }
    }
}

#[derive(Clone)]
pub struct WorkspaceEdits {
    project_root: PathBuf,
    allow_network: bool,
    previews: Arc<Mutex<HashMap<String, EditPreview>>>,
}

tokio::task_local! {
    /// Identity of the MCP client whose request is being served. Previews are
    /// only usable by the client that created them.
    pub static CLIENT_ID: String;
}

/// The current client's identity, or an empty string outside a client scope.
pub(crate) fn current_client() -> String {
    CLIENT_ID.try_with(Clone::clone).unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct InspectFileRange {
    pub start_line: u32,
    pub end_line: u32,
}

#[derive(Clone, Debug)]
pub struct InspectFilePattern {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub context_before: usize,
    pub context_after: usize,
}

/// A project file operation requested by the preview_edit MCP tool.
#[derive(Clone, Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SourceFileChange {
    /// Replace exact text anchors in an existing file. Each anchor must occur once.
    Edit {
        /// Project-relative file path.
        file: String,
        /// Exact old and new text pairs, all matched against the original file.
        replacements: Vec<TextReplacement>,
    },
    /// Create a new file in an existing project directory.
    Create {
        /// Project-relative file path that does not already exist.
        file: String,
        /// Complete UTF-8 file contents.
        content: String,
    },
    /// Delete an existing project file.
    Delete {
        /// Project-relative file path.
        file: String,
    },
}

/// One exact text replacement inside a source edit.
#[derive(Clone, Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct TextReplacement {
    /// Non-empty exact text that must occur once in the original file.
    pub old_text: String,
    /// Replacement text. An empty value removes the matched text.
    pub new_text: String,
}

#[cfg(test)]
mod tests;
