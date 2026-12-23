//! The logs tab: what the app, and the tools that ran it, wrote.

use std::collections::VecDeque;

use aimer::input::TextEditingController;
use aimer::style::*;
use aimer::*;

use crate::performance::action;
use crate::pipe::{self, Entry, Level};
use crate::theme::*;
use crate::toolbar::field;
use crate::view::InspectorState;

const KEPT: usize = 5_000;
const ROW: f32 = 20.0;

/// The lines that arrived, and which of them are shown.
pub struct Logs {
    entries: VecDeque<Entry>,
    least: Level,
    query: String,
    search: TextEditingController,
}

impl Default for Logs {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            least: Level::Debug,
            query: String::new(),
            search: TextEditingController::new(),
        }
    }
}

impl Logs {
    pub fn take(&mut self, entries: Vec<Entry>) {
        self.entries.extend(entries);
        let over = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..over);
    }

    fn shown(&self) -> Vec<Entry> {
        let query = self.query.to_lowercase();
        self.entries
            .iter()
            .filter(|entry| entry.level >= self.least)
            .filter(|entry| query.is_empty() || entry.message.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }
}

/// The level after `level` as the button goes round.
fn next(level: Level) -> Level {
    match level {
        Level::Debug => Level::Info,
        Level::Info => Level::Warn,
        Level::Warn => Level::Error,
        Level::Error => Level::Debug,
    }
}

fn says(least: Level) -> &'static str {
    match least {
        Level::Debug => "All",
        Level::Info => "Info +",
        Level::Warn => "Warn +",
        Level::Error => "Errors",
    }
}

fn color_of(entry: &Entry) -> Color {
    match entry.level {
        Level::Error => ERROR,
        Level::Warn => WARNING,
        Level::Info if entry.from_app => TEXT,
        _ => MUTED,
    }
}

pub fn logs(state: &Logs, updater: StateUpdater<InspectorState>) -> AnyWidget {
    if !pipe::is_linked() {
        return Container::new()
            .padding(LayoutSpacing::all(16))
            .child(paragraph("Logs come from the run session: open this window with `aimer devtools`.", MUTED))
            .boxed();
    }
    let least = state.least;
    let shown = state.shown();
    let count = format!("{}/{}", shown.len(), state.entries.len());
    let bar = Row::new().gaps(LayoutSpacing::all(4)).children(vec![
        Expanded::new()
            .child(
                field(state.search.clone(), "Search the logs")
                    .on_changed(move |text: String| updater.set_state(move |state| state.logs.query = text)),
            )
            .boxed(),
        Container::new().width(90.0).height(30.0).child(label(count, MUTED)).boxed(),
        action(says(least), move || updater.set_state(move |state| state.logs.least = next(least))),
        action("Clear", move || updater.set_state(|state| state.logs.entries.clear())),
    ]);
    let lines = Column::new().list(shown).item_extent(ROW).builder(|entry: &Entry| {
        Container::new()
            .width(Dimension::Percent(100.0))
            .height(ROW)
            .padding(LayoutSpacing::horizontal(12))
            .child(label(entry.message.replace(['\n', '\t'], " "), color_of(entry)))
    });
    Column::new()
        .children(vec![
            Container::new().height(46.0).color(BAR).padding(LayoutSpacing::all(8)).child(bar).boxed(),
            separator().boxed(),
            // From its end, so new lines come into view unless one scrolled up.
            Expanded::new()
                .child(Scrollable::new().scroll_behavior(ScrollBehavior::no_bounce()).reverse(true).child(lines))
                .boxed(),
        ])
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(level: Level, message: &str) -> Entry {
        Entry { level, from_app: true, message: message.into() }
    }

    #[test]
    fn the_level_and_the_search_both_narrow_what_is_shown() {
        let mut logs = Logs::default();
        logs.take(vec![entry(Level::Debug, "Load"), entry(Level::Warn, "slow load"), entry(Level::Error, "lost")]);
        let shown = |logs: &Logs| logs.shown().into_iter().map(|entry| entry.message).collect::<Vec<_>>();
        assert_eq!(shown(&logs).len(), 3);
        logs.query = "LOAD".into();
        assert_eq!(shown(&logs), ["Load", "slow load"]);
        logs.least = Level::Warn;
        assert_eq!(shown(&logs), ["slow load"]);
    }

    #[test]
    fn the_oldest_lines_make_room() {
        let mut logs = Logs::default();
        logs.take((0..KEPT + 2).map(|n| entry(Level::Info, &n.to_string())).collect());
        assert_eq!((logs.entries.len(), logs.entries[0].message.as_str()), (KEPT, "2"));
    }
}
