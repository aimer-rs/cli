//! The bar along the top: the search and the buttons.

use aimer::icons::Icons;
use aimer::input::TextEditingController;
use aimer::input::button::Button;
use aimer::input::input::TextField;
use aimer::style::*;
use aimer::svg::StaticSvg;
use aimer::text::Text;
use aimer::*;
use aimer_prendre::InspectorRequest;

use crate::hint::{Target, hinting};
use crate::theme::*;
use crate::view::{InspectorState, connect, reshape};

pub const HEIGHT: f32 = 46.0;
const PAD: f32 = 8.0;
/// A button is this wide and tall.
const SIDE: f32 = 30.0;

/// The buttons, in order from the right end of the bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Shows or hides the properties.
    Panel,
    Refresh,
    /// Whether elements that are not on screen are listed too.
    Offscreen,
    /// Whether presses in the app pick elements.
    Inspect,
    /// Whether each wrapped element has a line of its own.
    Unwrap,
    /// Closes every line of the tree, or opens them all.
    Collapse,
}

impl Tool {
    /// How far the button's right edge is from the window's.
    pub fn from_right(self) -> f32 {
        PAD + (SIDE + PAD) * self as u8 as f32
    }

    /// Whether what the button switches is switched on.
    pub fn is_on(self, state: &InspectorState) -> bool {
        match self {
            Self::Panel => state.details_open,
            Self::Refresh => false,
            Self::Offscreen => state.browser.show_offscreen(),
            Self::Inspect => state.picking,
            Self::Unwrap => !state.browser.folded(),
            Self::Collapse => state.browser.any_collapsed(),
        }
    }

    /// What pressing it would do.
    pub fn says(self, on: bool) -> &'static str {
        match (self, on) {
            (Self::Panel, true) => "Hide properties",
            (Self::Panel, false) => "Show properties",
            (Self::Refresh, _) => "Read the tree again",
            (Self::Offscreen, true) => "List only what is on screen",
            (Self::Offscreen, false) => "List off-screen elements too",
            (Self::Inspect, true) => "Stop inspecting: clicks use the app",
            (Self::Inspect, false) => "Inspect: clicks in the app select",
            (Self::Unwrap, true) => "Join wrappers on one line",
            (Self::Unwrap, false) => "Give each element its own line",
            (Self::Collapse, true) => "Expand the whole tree",
            (Self::Collapse, false) => "Collapse the whole tree",
        }
    }

    fn icon(self, on: bool) -> &'static StaticSvg {
        match self {
            Self::Panel => Icons::PANEL_RIGHT,
            Self::Refresh => Icons::REFRESH_CW,
            Self::Offscreen if on => Icons::EYE,
            Self::Offscreen => Icons::EYE_OFF,
            Self::Inspect => Icons::SQUARE_MOUSE_POINTER,
            Self::Unwrap => Icons::LIST_TREE,
            Self::Collapse if on => Icons::LIST_CHEVRONS_UP_DOWN,
            Self::Collapse => Icons::LIST_CHEVRONS_DOWN_UP,
        }
    }

    fn press(self, on: bool, updater: StateUpdater<InspectorState>) {
        match self {
            Self::Panel => updater.set_state(move |state| state.details_open = !on),
            Self::Refresh => updater.read_state().ask(InspectorRequest::Update),
            Self::Offscreen => updater.set_state(move |state| state.browser.set_show_offscreen(!on)),
            Self::Inspect => updater.set_state(move |state| state.pick(!on)),
            Self::Unwrap => reshape(updater, move |browser| browser.set_folded(on)),
            Self::Collapse if on => reshape(updater, |browser| browser.expand_all()),
            Self::Collapse => reshape(updater, |browser| browser.collapse_all()),
        }
    }
}

fn tool_button(tool: Tool, state: &InspectorState, updater: StateUpdater<InspectorState>) -> impl Widget + use<> {
    let on = tool.is_on(state);
    // Lit while what it switches is on; the others are things to do.
    let lit = on && tool != Tool::Collapse;
    let color = match tool {
        Tool::Refresh | Tool::Collapse => TEXT,
        _ if on => TEXT,
        _ => MUTED,
    };
    hinting(
        Target::Button(tool),
        updater,
        Button::new()
                .decoration(
                    BoxDecoration::new()
                        .background_color(if lit { PROPERTY_SELECTED } else { BAR })
                        .border_radius(6),
                )
                .on_press(move || tool.press(on, updater))
                .child(
                    Container::new()
                        .width(SIDE)
                        .height(SIDE)
                        .child(Align::new().alignment(Alignment::MidCenter).child(icon(tool.icon(on), color, 16))),
                ),
    )
}

pub fn field(controller: TextEditingController, hint: &'static str) -> TextField {
    TextField::new()
        .controller(controller)
        .hint(hint)
        .hint_style(style(MUTED))
        .text_style(style(TEXT))
        .padding(LayoutSpacing::all(6))
        .decoration(BoxDecoration::new().background_color(FIELD).border_radius(6))
}

fn connect_button(updater: StateUpdater<InspectorState>) -> impl Widget {
    // A button is as large as its child, so the child carries the size.
    Button::new()
        .decoration(BoxDecoration::new().background_color(LINE).border_radius(6))
        .on_press(move || connect(updater))
        .child(
            Container::new()
                .width(120.0)
                .height(SIDE)
                .child(Text::new("Connect").text_align(TextAlign::MidCenter).text_style(style(TEXT))),
        )
}

pub fn toolbar(state: &InspectorState, updater: StateUpdater<InspectorState>) -> impl Widget + use<> {
    let connected = state.endpoint.is_some();
    let input = if connected {
        field(state.search.clone(), "Search names and text")
            .on_changed(move |text: String| updater.set_state(move |state| state.browser.set_query(&text)))
    } else {
        field(state.address.clone(), "127.0.0.1:PORT TOKEN")
    };
    let mut children = vec![Expanded::new().child(input).boxed()];
    if connected {
        for tool in [Tool::Collapse, Tool::Unwrap, Tool::Inspect, Tool::Offscreen, Tool::Refresh, Tool::Panel] {
            children.push(tool_button(tool, state, updater).boxed());
        }
    } else {
        children.push(connect_button(updater).boxed());
    }
    let bar = Container::new()
        .height(HEIGHT)
        .color(BAR)
        .padding(LayoutSpacing::all(PAD))
        .child(Row::new().gaps(LayoutSpacing::all(PAD / 2.0)).children(children));
    Column::new().children(list![bar, separator()])
}
