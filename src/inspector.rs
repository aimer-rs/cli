//! The widget tree of a running app in the terminal: a pane that `aimer run
//! --tui` and `aimer inspect` draw.
//!
//! What is listed, folded and searched is `aimer_prendre`'s `Browser`, and the
//! app is followed by its `InspectorWatch`, the same ones the inspector window
//! uses; this adds the keys and the drawing.

mod pane;

pub(crate) use pane::InspectorPane;
pub(crate) use aimer_prendre::Locate;
