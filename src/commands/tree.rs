//! `aimer tree`: the widget tree of the app a run session launched, as an
//! outline.

use std::path::PathBuf;

use aimer_prendre::{Outline, Tree};
use anyhow::Context;
use clap::Args;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

/// Arguments of `aimer tree`.
#[derive(Debug, Args)]
pub struct TreeArgs {
    /// Only the element with this id (the number after `#`) and what is in it.
    #[arg(long)]
    root: Option<u64>,
    /// Only elements whose name, text or value holds this, ignoring case, with
    /// their ancestors.
    #[arg(long)]
    find: Option<String>,
    /// The deepest line level to print; what is left out is counted.
    #[arg(long)]
    depth: Option<u32>,
    /// Include elements that are scrolled away or otherwise off screen.
    #[arg(long)]
    all: bool,
    /// One element per line, instead of folding chains of wrappers into one.
    #[arg(long)]
    expand: bool,
    /// Session to read it from (see `aimer sessions`). Defaults to the only live one.
    #[arg(long)]
    session: Option<Uuid>,
    /// Only consider sessions of this project when choosing the live one.
    #[arg(long, conflicts_with = "session")]
    project: Option<PathBuf>,
}

/// Which part of a tree is wanted, as the run session is asked for it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TreeRequest {
    root: Option<u64>,
    find: Option<String>,
    depth: Option<u32>,
    all: bool,
    expand: bool,
}

/// The outline of the part asked for.
#[derive(Debug, PartialEq)]
pub(crate) struct View {
    pub(crate) outline: String,
    /// How many elements the outline covers.
    pub(crate) shown: usize,
}

impl TreeRequest {
    /// Narrows `tree` to what was asked for and prints it.
    ///
    /// Off-screen elements go first, judged against the whole window, then what
    /// does not match, then everything outside `root`.
    pub(crate) fn view(&self, tree: &Tree) -> Result<View, String> {
        let mut view = if self.all {
            tree.clone()
        } else {
            tree.on_screen()
        };
        if let Some(query) = &self.find {
            view = view.matching(query);
        }
        if let Some(id) = self.root {
            view = view.subtree(id).ok_or_else(|| {
                format!("no element #{id} here: it may be gone, off screen, or filtered out")
            })?;
        }
        let outline = view.outline(Outline {
            max_depth: self.depth,
            compact: !self.expand,
            ..Outline::default()
        });
        Ok(View {
            outline,
            shown: view.nodes.len(),
        })
    }
}

/// Run `aimer tree`.
pub fn execute(args: &TreeArgs) -> anyhow::Result<()> {
    let client = super::input::connect(args.session, args.project.clone())?;
    let reply = client
        .request(
            "tree",
            json!({
                "root": args.root,
                "find": args.find,
                "depth": args.depth,
                "all": args.all,
                "expand": args.expand,
            }),
        )
        .context("reading the widget tree")?;
    print!("{}", reply["outline"].as_str().unwrap_or(""));
    eprintln!("{} of {} elements", reply["shown"], reply["elements"]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aimer_prendre::{Bounds, Node};
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        tree: TreeArgs,
    }

    fn node(depth: u32, id: u64, name: &str, y: f32) -> Node {
        Node {
            depth,
            id: Some(id),
            name: name.into(),
            bounds: Some(Bounds {
                x: 0.0,
                y,
                width: 10.0,
                height: 10.0,
            }),
            ..Node::default()
        }
    }

    fn sample() -> Tree {
        Tree {
            nodes: vec![
                node(0, 1, "App", 0.0),
                node(1, 2, "Seen", 0.0),
                node(1, 3, "Away", 500.0),
            ],
        }
    }

    #[test]
    fn only_what_is_on_screen_is_listed_unless_all_is_asked_for() {
        let request = TreeRequest::default();
        assert_eq!(request.view(&sample()).unwrap().shown, 2);
        let all = TreeRequest {
            all: true,
            ..TreeRequest::default()
        };
        assert_eq!(all.view(&sample()).unwrap().shown, 3);
    }

    #[test]
    fn a_root_that_was_filtered_out_is_an_error_that_says_so() {
        let request = TreeRequest {
            root: Some(3),
            ..TreeRequest::default()
        };
        assert!(request.view(&sample()).unwrap_err().contains("off screen"));
    }

    #[test]
    fn a_search_keeps_the_way_to_what_it_finds() {
        let request = TreeRequest {
            find: Some("seen".into()),
            ..TreeRequest::default()
        };
        let view = request.view(&sample()).unwrap();
        assert_eq!(view.shown, 2);
        // One rectangle and one child: the two share a line, under the outer identity.
        assert_eq!(view.outline, "App › Seen #1 [0,0 10x10]\n");
    }

    #[test]
    fn the_options_are_read() {
        let cli = Cli::try_parse_from(["tree", "--root", "7", "--find", "ok", "--all"]).unwrap();
        assert_eq!((cli.tree.root, cli.tree.all), (Some(7), true));
        assert_eq!(cli.tree.find.as_deref(), Some("ok"));
    }
}
