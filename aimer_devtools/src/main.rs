//! The devtools window: an Aimer app that looks at another one.

mod breadcrumb;
mod details;
mod endpoint;
mod hint;
mod logs;
mod performance;
mod pipe;
mod rail;
mod resources;
mod splitter;
mod theme;
mod toolbar;
mod tree_pane;
mod view;

use aimer::quiver::{AimerApp, WindowAttr};

/// Names the app to inspect, as `ADDRESS TOKEN` or its whole announcement line.
/// An environment variable rather than an argument, which `ps` would show.
const ENDPOINT_VARIABLE: &str = "AIMER_INSPECT";

/// Set by `aimer devtools`, which then talks to this window over its input and
/// output; see [`pipe`].
const FOLLOW_VARIABLE: &str = "AIMER_INSPECT_FOLLOW";

#[aimer::main]
fn main() {
    let endpoint = std::env::var(ENDPOINT_VARIABLE).ok().and_then(|text| endpoint::parse(&text));
    if std::env::var_os(FOLLOW_VARIABLE).is_some() {
        pipe::set_linked();
        std::thread::spawn(|| endpoint::follow(std::io::stdin().lock()));
    }
    AimerApp::new()
        .window(WindowAttr::new().title("Aimer DevTools").inner_size(1100, 760))
        .child(view::Inspector { endpoint })
        .run();
}
