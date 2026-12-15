//! The widget tree inspector window: an Aimer app that looks at another one.

mod breadcrumb;
mod details;
mod endpoint;
mod hint;
mod splitter;
mod theme;
mod toolbar;
mod tree_pane;
mod view;

use aimer::quiver::{AimerApp, WindowAttr};

/// Names the app to inspect, as `ADDRESS TOKEN` or its whole announcement line.
/// An environment variable rather than an argument, which `ps` would show.
const ENDPOINT_VARIABLE: &str = "AIMER_INSPECT";

/// Set by `aimer inspect`, which then writes the app's endpoint to stdin each
/// time the app is started again.
const FOLLOW_VARIABLE: &str = "AIMER_INSPECT_FOLLOW";

#[aimer::main]
fn main() {
    let endpoint = std::env::var(ENDPOINT_VARIABLE).ok().and_then(|text| endpoint::parse(&text));
    if std::env::var_os(FOLLOW_VARIABLE).is_some() {
        std::thread::spawn(|| endpoint::follow(std::io::stdin().lock()));
    }
    AimerApp::new()
        .window(WindowAttr::new().title("Aimer Inspector").inner_size(1100, 760))
        .child(view::Inspector { endpoint })
        .run();
}
