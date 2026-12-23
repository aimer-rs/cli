//! The resources tab, what the app costs its machine over time, and the app
//! tab, what it runs on.

use std::collections::VecDeque;
use std::time::Instant;

use aimer::canvas::{Canvas, Rect};
use aimer::input::mouse_region::MouseRegion;
use aimer::style::*;
use aimer::*;
use aimer_prendre::Vitals;

use crate::performance::action;
use crate::pipe;
use crate::theme::*;
use crate::view::InspectorState;

/// Five minutes at two readings a second.
const KEPT: usize = 600;
const SLOT: f32 = 5.0;
const GAP: f32 = 1.0;
const HEIGHT: f32 = 130.0;
const PAD: f32 = 16.0;
const MIB: f64 = 1_048_576.0;
const BARS: Color = Color::Rgb(51, 140, 237);

/// The measures, each with a chart of its own as they share no scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measure {
    Cpu,
    Memory,
    Heap,
}

impl Measure {
    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "CPU, percent of one core",
            Self::Memory => "Memory, resident",
            Self::Heap => "Widget tree heap, mapped",
        }
    }

    fn of(self, reading: &Reading) -> Option<f64> {
        match self {
            Self::Cpu => reading.cpu,
            Self::Memory => reading.memory,
            Self::Heap => reading.heap,
        }
    }

    /// The chart is never lower than this, so that next to nothing looks it.
    fn least_top(self) -> f64 {
        if self == Self::Cpu { 25.0 } else { 1.0 }
    }

    fn write(self, value: f64) -> String {
        match self {
            Self::Cpu => format!("{value:.0}%"),
            Self::Memory => format!("{value:.0} MiB"),
            Self::Heap => format!("{value:.1} MiB"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Reading {
    cpu: Option<f64>,
    memory: Option<f64>,
    heap: Option<f64>,
}

#[derive(Default)]
pub struct Resources {
    readings: VecDeque<Reading>,
    last: Option<(Instant, Vitals)>,
    /// The place in the charts the pointer is on.
    hovered: Option<usize>,
}

impl Resources {
    pub fn take(&mut self, vitals: Vitals) {
        self.take_at(vitals, Instant::now());
    }

    fn take_at(&mut self, vitals: Vitals, now: Instant) {
        let process = |vitals: &Vitals| vitals.facts.iter().find(|(name, _)| name == "Process").cloned();
        // Another run of the app has another history.
        if self.last.as_ref().is_some_and(|(_, last)| process(last) != process(&vitals)) {
            *self = Self::default();
        }
        let cpu = self.last.as_ref().and_then(|(then, last)| {
            let wall = now.duration_since(*then).as_secs_f64();
            let busy = vitals.cpu?.checked_sub(last.cpu?)?.as_secs_f64();
            (wall > 0.0).then(|| busy / wall * 100.0)
        });
        let mib = |bytes: u64| bytes as f64 / MIB;
        self.readings.push_back(Reading { cpu, memory: vitals.resident.map(mib), heap: vitals.heap.map(mib) });
        if self.readings.len() > KEPT {
            self.readings.pop_front();
        }
        self.last = Some((now, vitals));
    }

    /// Leaves a gap in what is measured, while the tab is closed.
    pub fn rest(&mut self) {
        if let Some((_, last)) = &mut self.last {
            last.cpu = None;
        }
        self.hovered = None;
    }
}

struct History {
    values: Vec<Option<f64>>,
    top: f64,
    hovered: Option<usize>,
}

impl CanvasPainter for History {
    fn paint(&self, canvas: &Canvas, size: ResolvedSize) {
        let paint = |x: f32, y: f32, width: f32, height: f32, color: Color| {
            let (r, g, b, a) = color.to_rgba();
            canvas.fill_rect(Rect::new(x, y, width, height), [r, g, b, a]);
        };
        for (index, value) in self.values.iter().enumerate() {
            let x = index as f32 * SLOT;
            if self.hovered == Some(index) {
                paint(x, 0.0, SLOT - GAP, HEIGHT, ROW_SELECTED);
            }
            if let Some(value) = value {
                let height = HEIGHT * (value / self.top) as f32;
                paint(x, HEIGHT - height, SLOT - GAP, height, BARS);
            }
        }
        paint(0.0, HEIGHT - 1.0, size.width, 1.0, LINE);
    }
}

fn hover_slot(index: usize, updater: StateUpdater<InspectorState>) -> impl Widget {
    MouseRegion::new()
        .on_hover_enter(move || updater.set_state(move |state| state.resources.hovered = Some(index)))
        .on_hover_exit(move || {
            updater.set_state(move |state| {
                if state.resources.hovered == Some(index) {
                    state.resources.hovered = None;
                }
            });
        })
        .child(SizedBox::new().width(SLOT).height(HEIGHT))
}

fn chart(measure: Measure, state: &Resources, width: f32, updater: StateUpdater<InspectorState>) -> AnyWidget {
    let fit = (width / SLOT).max(0.0) as usize;
    let values: Vec<Option<f64>> = state
        .readings
        .iter()
        .skip(state.readings.len().saturating_sub(fit))
        .map(|reading| measure.of(reading))
        .collect();
    let peak = values.iter().flatten().copied().fold(0.0, f64::max);
    let read = match state.hovered {
        Some(place) => values.get(place).copied().flatten(),
        None => values.last().copied().flatten(),
    };
    let when = if state.hovered.is_some() { "there" } else { "now" };
    let title = Row::new().children(vec![
        Container::new().width(220.0).height(24.0).child(label(measure.name(), MUTED)).boxed(),
        Container::new()
            .width(150.0)
            .height(24.0)
            .child(label(read.map_or("not measured".to_owned(), |value| format!("{} {when}", measure.write(value))), TEXT))
            .boxed(),
        Container::new().width(150.0).height(24.0).child(label(format!("peak {}", measure.write(peak)), MUTED)).boxed(),
    ]);
    let slots: Vec<AnyWidget> = (0..values.len()).map(|index| hover_slot(index, updater).boxed()).collect();
    // A little air above the peak; something, when all is zero.
    let painter = History { values, top: (peak * 1.1).max(measure.least_top()), hovered: state.hovered };
    Column::new()
        .children(vec![
            title.boxed(),
            Container::new()
                .width(width)
                .height(HEIGHT)
                .child(Stack::new().children(vec![
                    CustomPaint::new().width(width).height(HEIGHT).painter(painter).boxed(),
                    Row::new().children(slots).boxed(),
                ]))
                .boxed(),
            SizedBox::new().height(18.0).boxed(),
        ])
        .boxed()
}

fn waiting() -> AnyWidget {
    Container::new()
        .padding(LayoutSpacing::all(PAD))
        .child(paragraph("Nothing heard from the app yet. An app with an older `aimer` cannot say this.", MUTED))
        .boxed()
}

/// The resources tab, `width` wide.
pub fn resources(state: &Resources, width: f32, updater: StateUpdater<InspectorState>) -> AnyWidget {
    if state.readings.is_empty() {
        return waiting();
    }
    let charts: Vec<AnyWidget> = [Measure::Cpu, Measure::Memory, Measure::Heap]
        .into_iter()
        .map(|measure| chart(measure, state, (width - 2.0 * PAD).max(SLOT), updater))
        .collect();
    Container::new()
        .height(Dimension::Percent(100.0))
        .padding(LayoutSpacing::all(PAD))
        .child(Column::new().children(charts))
        .boxed()
}

/// The app tab.
pub fn about(state: &Resources) -> AnyWidget {
    let Some((_, vitals)) = &state.last else {
        return waiting();
    };
    let mut lines: Vec<AnyWidget> = vitals
        .facts
        .iter()
        .map(|(name, value)| {
            Row::new()
                .children(vec![
                    Container::new().width(120.0).height(26.0).child(label(name.clone(), MUTED)).boxed(),
                    Container::new().width(400.0).height(26.0).child(label(value.clone(), TEXT)).boxed(),
                ])
                .boxed()
        })
        .collect();
    lines.push(SizedBox::new().height(12.0).boxed());
    if pipe::is_linked() {
        lines.push(Row::new().children(vec![action("Restart", pipe::restart)]).boxed());
    } else {
        lines.push(paragraph("Open this window with `aimer devtools` to restart the app from here.", MUTED).boxed());
    }
    Container::new().padding(LayoutSpacing::all(PAD)).child(Column::new().children(lines)).boxed()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn vitals(process: &str, cpu_ms: u64) -> Vitals {
        Vitals {
            resident: Some(2 << 20),
            cpu: Some(Duration::from_millis(cpu_ms)),
            heap: None,
            facts: vec![("Process".into(), process.into())],
        }
    }

    #[test]
    fn cpu_use_is_the_time_taken_between_two_readings() {
        let start = Instant::now();
        let mut resources = Resources::default();
        resources.take_at(vitals("1", 100), start);
        resources.take_at(vitals("1", 850), start + Duration::from_millis(500));
        let cpu: Vec<_> = resources.readings.iter().map(|reading| reading.cpu).collect();
        assert_eq!(cpu, [None, Some(150.0)]);
        assert_eq!((resources.readings[1].memory, resources.readings[1].heap), (Some(2.0), None));
    }

    #[test]
    fn a_closed_tab_is_not_averaged_over_and_another_run_starts_over() {
        let start = Instant::now();
        let mut resources = Resources::default();
        resources.take_at(vitals("1", 100), start);
        resources.rest();
        resources.take_at(vitals("1", 9_000), start + Duration::from_secs(60));
        assert_eq!(resources.readings[1].cpu, None);

        resources.take_at(vitals("2", 5), start + Duration::from_secs(61));
        assert_eq!(resources.readings.len(), 1);
    }
}
