//! The tools of the window, down its left side.

use aimer::icons::Icons;
use aimer::input::button::Button;
use aimer::style::*;
use aimer::*;

use crate::theme::*;
use crate::view::InspectorState;

/// The rail's width, the line beside it included.
pub const WIDTH: f32 = 45.0;
const SIDE: f32 = 32.0;

/// What the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// The widget tree.
    #[default]
    Inspector,
    /// How long frames take.
    Performance,
    /// What the app costs its machine.
    Resources,
    /// What the app wrote.
    Logs,
    /// What the app runs on.
    App,
}

pub fn rail(open: Tab, updater: StateUpdater<InspectorState>) -> impl Widget {
    let button = |tab: Tab| {
        let svg = match tab {
            Tab::Inspector => Icons::LIST_TREE,
            Tab::Performance => Icons::ACTIVITY,
            Tab::Resources => Icons::CPU,
            Tab::Logs => Icons::SCROLL_TEXT,
            Tab::App => Icons::INFO,
        };
        let (fill, color) = if tab == open { (PROPERTY_SELECTED, TEXT) } else { (BAR, MUTED) };
        Button::new()
            .decoration(BoxDecoration::new().background_color(fill).border_radius(6))
            .on_press(move || updater.set_state(move |state| state.open(tab)))
            .child(
                Container::new()
                    .width(SIDE)
                    .height(SIDE)
                    .child(Align::new().alignment(Alignment::MidCenter).child(icon(svg, color, 18))),
            )
    };
    let buttons: Vec<AnyWidget> = [Tab::Inspector, Tab::Performance, Tab::Resources, Tab::Logs, Tab::App]
        .into_iter()
        .flat_map(|tab| [button(tab).boxed(), SizedBox::new().height(6.0).boxed()])
        .collect();
    Row::new().children(vec![
        Container::new()
            .width(WIDTH - 1.0)
            .height(Dimension::Percent(100.0))
            .color(BAR)
            .padding(LayoutSpacing::all(6))
            .child(Column::new().children(buttons))
            .boxed(),
        SizedBox::new().width(1.0).height(Dimension::Percent(100.0)).color(SEPARATOR).boxed(),
    ])
}
