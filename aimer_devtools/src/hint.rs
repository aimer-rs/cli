//! What the thing the pointer rests on says about itself, in a box over the
//! window.

use std::thread;
use std::time::{Duration, Instant};

use aimer::input::mouse_region::MouseRegion;
use aimer::style::*;
use aimer::venus::{spawn_blocking, spawn_local};
use aimer::*;

use crate::breadcrumb::{self, count_said};
use crate::theme::*;
use crate::toolbar::{self, Tool};
use crate::view::InspectorState;

/// How long the pointer rests before anything is said.
const REST: Duration = Duration::from_millis(450);
/// Room for one line of the box, and around the lines.
const LINE_HEIGHT: f32 = 18.0;
const AROUND: f32 = 8.0;

/// What has something to say.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A button of the toolbar.
    Button(Tool),
    /// The count at the end of the bar along the bottom.
    Count,
}

/// What the pointer is on, and since when.
#[derive(Default)]
pub struct Hint {
    over: Option<(Target, Instant)>,
    said: bool,
}

impl Hint {
    fn arrive(&mut self, target: Target) {
        *self = Self { over: Some((target, Instant::now())), said: false };
    }

    fn leave(&mut self, target: Target) {
        // The next one's arrival may have been heard first.
        if self.over.is_some_and(|(over, _)| over == target) {
            *self = Self::default();
        }
    }

    /// Speaks up, if the pointer is still resting.
    fn rest(&mut self) {
        self.said = self.over.is_some_and(|(_, since)| since.elapsed() >= REST);
    }

    fn said(&self) -> Option<Target> {
        self.over.filter(|_| self.said).map(|(target, _)| target)
    }
}

fn point_at(updater: StateUpdater<InspectorState>, target: Target) {
    updater.set_state(move |state| state.hint.arrive(target));
    spawn_local(async move {
        // A little longer, so the arrival is certainly that old.
        if let Some(rested) = spawn_blocking(|| thread::sleep(REST + Duration::from_millis(20))) {
            rested.await;
            updater.set_state(|state| state.hint.rest());
        }
    });
}

/// `child`, which says what `target` has to say while the pointer rests on it.
pub fn hinting(target: Target, updater: StateUpdater<InspectorState>, child: impl Widget + 'static) -> impl Widget {
    MouseRegion::new()
        .on_hover_enter(move || point_at(updater, target))
        .on_hover_exit(move || updater.set_state(move |state| state.hint.leave(target)))
        .child(child)
}

/// The box of what the pointer rests on, to be stacked over the window.
pub fn hint(state: &InspectorState) -> AnyWidget {
    let Some(target) = state.hint.said() else {
        return SizedBox::new().width(0.0).height(0.0).boxed();
    };
    let lines = match target {
        Target::Button(tool) => vec![tool.says(tool.is_on(state)).to_owned()],
        Target::Count => count_said(state),
    };
    // Roomy for the text's size: the box is not measured before it is placed.
    let width = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0) as f32 * 6.4 + 24.0;
    let height = lines.len() as f32 * LINE_HEIGHT + AROUND;
    let mut text: Vec<AnyWidget> = vec![SizedBox::new().height(AROUND / 2.0).boxed()];
    text.extend(
        lines.into_iter().map(|line| Container::new().height(LINE_HEIGHT).child(label(line, TEXT)).boxed()),
    );
    let spoken = Container::new()
        .width(width)
        .height(height)
        .padding(LayoutSpacing::horizontal(10))
        .decoration(BoxDecoration::new().background_color(HINT).border_radius(5))
        .child(Column::new().children(text));
    let placed = Positioned::new();
    match target {
        Target::Button(tool) => placed.top(toolbar::HEIGHT - 4.0).right(tool.from_right()),
        Target::Count => placed.bottom(breadcrumb::HEIGHT + 2.0).right(8.0),
    }
    .child(spoken)
    .boxed()
}

/// `window` with `hint` over it.
pub fn under_hint(window: impl Widget + 'static, hint: AnyWidget) -> impl Widget {
    Stack::new().children(vec![window.boxed(), hint])
}
