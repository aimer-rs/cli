//! The separator between the tree and the properties, dragged to resize them.

use aimer::events::pointer::PointerInfo;
use aimer::input::gesture::DragUpdateData;
use aimer::input::gesture::gesture_detector::GestureDetector;
use aimer::input::mouse_region::MouseRegion;
use aimer::quiver::winit::window::CursorIcon;
use aimer::style::Color;
use aimer::*;

use crate::theme::*;
use crate::view::InspectorState;

/// How wide the place to grab is; the line in it is one pixel.
pub const WIDTH: f32 = 7.0;

pub fn splitter(updater: StateUpdater<InspectorState>) -> impl Widget {
    MouseRegion::new().cursor(CursorIcon::ColResize).child(
        GestureDetector::new()
            // Measured from where the press was: adding up the moves would lose
            // the ones made before the drag was one.
            .on_drag_start(move |from: PointerInfo| {
                let x = from.pos.x;
                updater.set_state(move |state| state.grab_splitter(x));
            })
            .on_drag_update(move |drag: DragUpdateData| {
                let x = drag.position.pos.x;
                updater.set_state(move |state| state.drag_splitter(x));
            })
            // Each side of the line has its own pane's colour.
            .child(
                Row::new().children(list![
                    side(TREE),
                    SizedBox::new().width(1.0).height(Dimension::Percent(100.0)).color(SEPARATOR),
                    side(PROPERTIES)
                ]),
            ),
    )
}

fn side(color: Color) -> impl Widget {
    SizedBox::new().width((WIDTH - 1.0) / 2.0).height(Dimension::Percent(100.0)).color(color)
}
