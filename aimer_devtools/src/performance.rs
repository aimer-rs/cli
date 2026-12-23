//! The performance tab: how long the app's frames took, step by step on the UI
//! thread, then on the raster thread and the GPU, and when they were on screen.

use std::collections::VecDeque;
use std::time::Duration;

use aimer::canvas::{Canvas, Rect};
use aimer::input::button::Button;
use aimer::input::mouse_region::MouseRegion;
use aimer::style::*;
use aimer::text::Text;
use aimer::*;
use aimer_prendre::{Frame, Frames};

use crate::theme::*;
use crate::view::InspectorState;

/// How many frames are looked back on.
const KEPT: usize = 600;
/// A frame's place in the chart, its bar and the gap after it.
const SLOT: f32 = 5.0;
const GAP: f32 = 1.0;
/// The UI thread's bars, and below them a lane for each of [`LANES`].
const BARS_HEIGHT: f32 = 160.0;
const LANE_HEIGHT: f32 = 44.0;
const LANE_TITLE: f32 = 26.0;
const CHART_HEIGHT: f32 = BARS_HEIGHT + LANES.len() as f32 * (LANE_TITLE + LANE_HEIGHT);
const PAD: f32 = 16.0;
/// How many of the slowest frames are listed.
const LISTED: usize = 6;
const ROW: f32 = 24.0;
const COLUMN: f32 = 78.0;

/// The time a frame has on a 60 Hz display, and on a 120 Hz one.
const BUDGET_60: Duration = Duration::from_micros(16_667);
const BUDGET_120: Duration = Duration::from_micros(8_333);
/// The chart is never lower than this, so small frames look small.
const LEAST_SCALE: Duration = Duration::from_millis(20);
/// Nor higher: one very long frame would flatten all the others.
const MOST_SCALE: Duration = Duration::from_millis(50);
/// The same for a lane, which is lower and usually has less to show.
const LEAST_LANE: Duration = Duration::from_millis(10);
const MOST_LANE: Duration = Duration::from_millis(100);

/// The steps of a frame from the bottom of its bar up, in fixed colours.
const STEPS: [(&str, Color, fn(&Frame) -> Duration); 4] = [
    ("Rebuild", Color::Rgb(51, 140, 237), |frame| frame.rebuild),
    ("Sync", Color::Rgb(231, 102, 36), |frame| frame.sync),
    ("Draw", Color::Rgb(0, 168, 136), |frame| frame.draw),
    ("Record", Color::Rgb(210, 142, 5), |frame| frame.record),
];

/// What a frame does after the UI thread. That runs beside the next frame's
/// steps, so it has lanes of its own and is not stacked on them.
const LANES: [(&str, fn(&Frame) -> Option<Duration>); 3] = [
    ("Encode, on the raster thread", |frame| frame.encode),
    ("GPU", |frame| frame.gpu),
    ("On screen, after the frame began", |frame| frame.shown),
];
const LANE: Color = Color::Rgb(137, 147, 165);

/// The frames the app told of.
#[derive(Default)]
pub struct Performance {
    frames: VecDeque<Frame>,
    paused: bool,
    /// The app is too old to say how long its frames take.
    unsupported: bool,
    /// The place in the chart the pointer is on. Not the frame: that moves on
    /// from under the pointer as others come.
    hovered: Option<usize>,
}

/// The headline numbers of some frames.
#[derive(Debug, Default, PartialEq)]
struct Summary {
    /// Frames in the second up to the last one.
    last_second: usize,
    average: Duration,
    worst: Duration,
    /// The averages of the frames that have them.
    gpu: Option<Duration>,
    shown: Option<Duration>,
    /// How many the GPU drew that were never on the screen: a later one took
    /// their place before the display came to them.
    unseen: usize,
    /// How many took longer than a 60 Hz display waits, on either thread or on
    /// the GPU.
    slow: usize,
}

impl Performance {
    pub fn take(&mut self, frames: Frames) {
        self.unsupported = false;
        if self.paused {
            return;
        }
        // Numbers that start over are another run of the app.
        if let (Some(last), Some(first)) = (self.frames.back(), frames.frames.first())
            && first.index <= last.index
        {
            self.frames.clear();
        }
        self.frames.extend(frames.frames);
        let over = self.frames.len().saturating_sub(KEPT);
        self.frames.drain(..over);
    }

    pub fn cannot(&mut self) {
        self.unsupported = true;
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.hovered = None;
    }

    fn summary(&self) -> Summary {
        let Some(last) = self.frames.back() else {
            return Summary::default();
        };
        let recent = |frame: &&Frame| last.start.saturating_sub(frame.start) < Duration::from_secs(1);
        let total: Duration = self.frames.iter().map(Frame::total).sum();
        let average = |of: fn(&Frame) -> Option<Duration>| {
            let count = self.frames.iter().filter_map(of).count() as u32;
            (count > 0).then(|| self.frames.iter().filter_map(of).sum::<Duration>() / count)
        };
        Summary {
            last_second: self.frames.iter().rev().take_while(recent).count(),
            average: total / self.frames.len() as u32,
            worst: self.frames.iter().map(Frame::total).max().unwrap_or_default(),
            gpu: average(|frame| frame.gpu),
            shown: average(|frame| frame.shown),
            unseen: self.frames.iter().filter(|frame| frame.gpu.is_some() && frame.shown.is_none()).count(),
            slow: self.frames.iter().filter(|frame| frame.longest() > BUDGET_60).count(),
        }
    }

    /// The last frames, as many as a chart `width` wide has places for.
    fn charted(&self, width: f32) -> impl Iterator<Item = &Frame> {
        let fit = (width / SLOT).max(0.0) as usize;
        self.frames.iter().skip(self.frames.len().saturating_sub(fit))
    }

    /// The slowest frames, the worst first, by whichever of the threads and the
    /// GPU took longest.
    fn slowest(&self) -> Vec<Frame> {
        let mut frames: Vec<Frame> = self.frames.iter().copied().collect();
        frames.sort_by_key(|frame| std::cmp::Reverse(frame.longest()));
        frames.truncate(LISTED);
        frames
    }
}

fn ms(time: Duration) -> String {
    format!("{:.1} ms", time.as_secs_f64() * 1_000.0)
}

fn ms_or_dash(time: Option<Duration>) -> String {
    time.map_or("–".to_owned(), ms)
}

/// The time the top of a lane stands for.
fn lane_scale(frames: &[Frame], of: fn(&Frame) -> Option<Duration>) -> Duration {
    let worst = frames.iter().filter_map(of).max().unwrap_or_default();
    worst.clamp(LEAST_LANE, MOST_LANE)
}

/// Why a lane has nothing to show for `frames`.
fn missing(frames: &[Frame]) -> &'static str {
    // A renderer that tells of the GPU would tell of the screen too.
    if frames.iter().any(|frame| frame.gpu.is_some()) {
        "none was, so the display is off or the window is covered"
    } else {
        "not measured by this app's renderer"
    }
}

/// Where the lane at `place` has its title.
fn lane_top(place: usize) -> f32 {
    BARS_HEIGHT + place as f32 * (LANE_TITLE + LANE_HEIGHT)
}

/// The time the top of the UI thread's bars stands for.
fn scale_of(frames: &[Frame]) -> Duration {
    let worst = frames.iter().map(Frame::total).max().unwrap_or_default();
    worst.clamp(LEAST_SCALE, MOST_SCALE)
}

struct Chart {
    frames: Vec<Frame>,
    hovered: Option<usize>,
}

impl CanvasPainter for Chart {
    fn paint(&self, canvas: &Canvas, size: ResolvedSize) {
        let paint = |x: f32, y: f32, width: f32, height: f32, color: Color| {
            let (r, g, b, a) = color.to_rgba();
            canvas.fill_rect(Rect::new(x, y, width, height), [r, g, b, a]);
        };
        let scale = scale_of(&self.frames);
        let height_of = |time: Duration| BARS_HEIGHT * time.as_secs_f32() / scale.as_secs_f32();
        for (index, frame) in self.frames.iter().enumerate() {
            let x = index as f32 * SLOT;
            if self.hovered == Some(index) {
                paint(x, 0.0, SLOT - GAP, CHART_HEIGHT, ROW_SELECTED);
            }
            let mut top = BARS_HEIGHT;
            for (_, color, step) in STEPS {
                // What does not fit above the scale is cut off.
                let height = height_of(step(frame)).min(top);
                top -= height;
                paint(x, top, SLOT - GAP, height, color);
            }
        }
        for budget in [BUDGET_60, BUDGET_120] {
            paint(0.0, BARS_HEIGHT - height_of(budget), size.width, 1.0, GUIDE);
        }
        paint(0.0, BARS_HEIGHT - 1.0, size.width, 1.0, LINE);
        for (place, (_, of)) in LANES.into_iter().enumerate() {
            let bottom = lane_top(place) + LANE_TITLE + LANE_HEIGHT;
            let scale = lane_scale(&self.frames, of).as_secs_f32();
            for (index, time) in self.frames.iter().enumerate().filter_map(|(index, frame)| Some((index, of(frame)?))) {
                let height = LANE_HEIGHT * (time.as_secs_f32() / scale).min(1.0);
                paint(index as f32 * SLOT, bottom - height, SLOT - GAP, height, LANE);
            }
            paint(0.0, bottom - 1.0, size.width, 1.0, LINE);
        }
    }
}

fn hover_slot(index: usize, updater: StateUpdater<InspectorState>) -> impl Widget {
    MouseRegion::new()
        .on_hover_enter(move || updater.set_state(move |state| state.performance.hovered = Some(index)))
        .on_hover_exit(move || {
            updater.set_state(move |state| {
                // The next one's arrival may have been heard first.
                if state.performance.hovered == Some(index) {
                    state.performance.hovered = None;
                }
            });
        })
        .child(SizedBox::new().width(SLOT).height(CHART_HEIGHT))
}

fn chart(state: &Performance, width: f32, updater: StateUpdater<InspectorState>) -> impl Widget + use<> {
    let frames: Vec<Frame> = state.charted(width).copied().collect();
    let scale = scale_of(&frames).as_secs_f32();
    let slots: Vec<AnyWidget> = (0..frames.len()).map(|index| hover_slot(index, updater).boxed()).collect();
    let budget = |time: Duration, text: &str| {
        Positioned::new()
            .top(BARS_HEIGHT * (1.0 - time.as_secs_f32() / scale) - 17.0)
            .right(0.0)
            .child(Container::new().height(16.0).child(label(text, MUTED)))
            .boxed()
    };
    let pointed = state.hovered.and_then(|place| frames.get(place)).copied();
    let missing = missing(&frames);
    let titles = LANES.into_iter().enumerate().map(|(place, (name, of))| {
        let says = match pointed {
            Some(frame) => ms_or_dash(of(&frame)),
            None => frames
                .iter()
                .filter_map(of)
                .max()
                .map_or(missing.to_owned(), |worst| format!("up to {}", ms(worst))),
        };
        Positioned::new()
            .top(lane_top(place) + 6.0)
            .left(0.0)
            .child(Container::new().height(18.0).child(label(format!("{name}: {says}"), MUTED)))
            .boxed()
    });
    let mut layers: Vec<AnyWidget> = titles.collect();
    let plot = CustomPaint::new().width(width).height(CHART_HEIGHT).painter(Chart { frames, hovered: state.hovered });
    layers.insert(0, plot.boxed());
    layers.extend([
        budget(BUDGET_60, "16.7 ms (60 Hz)"),
        budget(BUDGET_120, "8.3 ms (120 Hz)"),
        // In front, so that the texts do not hide a frame from the pointer.
        Row::new().children(slots).boxed(),
    ]);
    Container::new().width(width).height(CHART_HEIGHT).child(Stack::new().children(layers))
}

fn tile(name: &str, value: String) -> AnyWidget {
    Container::new()
        .width(130.0)
        .height(48.0)
        .child(Column::new().children(vec![
            Container::new().height(18.0).child(label(name, MUTED)).boxed(),
            Container::new()
                .height(28.0)
                .child(Text::new(value).text_align(TextAlign::MidLeft).text_style(style(TEXT).font_size(20)))
                .boxed(),
        ]))
        .boxed()
}

fn legend() -> impl Widget {
    let title = Container::new().width(84.0).height(ROW).child(label("UI thread:", MUTED)).boxed();
    let entries = STEPS
        .into_iter()
        .map(|(name, color, _)| {
            Container::new()
                .width(84.0)
                .height(ROW)
                .child(Row::new().vertical_alignment(BoxAlignment::Center).children(vec![
                    SizedBox::new().width(10.0).height(10.0).color(color).boxed(),
                    SizedBox::new().width(6.0).boxed(),
                    label(name, TEXT).boxed(),
                ]))
                .boxed()
        });
    Row::new().children(std::iter::once(title).chain(entries).collect::<Vec<_>>())
}

/// A line of the table: what each cell says.
fn cells(texts: Vec<String>, color: Color) -> AnyWidget {
    let cells: Vec<AnyWidget> = texts
        .into_iter()
        .map(|text| Container::new().width(COLUMN).height(ROW).child(label(text, color)).boxed())
        .collect();
    Row::new().children(cells).boxed()
}

fn frame_cells(frame: &Frame) -> Vec<String> {
    let mut texts = vec![format!("#{}", frame.index), ms(frame.total())];
    texts.extend(STEPS.iter().map(|(_, _, step)| ms(step(frame))));
    texts.extend(LANES.iter().map(|(_, of)| ms_or_dash(of(frame))));
    texts.push(frame.builds.to_string());
    texts
}

pub fn action(text: &'static str, act: impl Fn() + 'static) -> AnyWidget {
    Button::new()
        .decoration(BoxDecoration::new().background_color(LINE).border_radius(6))
        .on_press(act)
        .child(
            Container::new()
                .width(80.0)
                .height(30.0)
                .child(Text::new(text).text_align(TextAlign::MidCenter).text_style(style(TEXT))),
        )
        .boxed()
}

/// The tab, `width` wide.
pub fn performance(state: &Performance, width: f32, updater: StateUpdater<InspectorState>) -> AnyWidget {
    let saying = |text: &str| Container::new().padding(LayoutSpacing::all(PAD)).child(paragraph(text, MUTED)).boxed();
    if state.unsupported {
        return saying("This app cannot time its frames: update its `aimer`.");
    }
    let summary = state.summary();
    let paused = state.paused;
    let chart_width = (width - 2.0 * PAD).max(SLOT);
    let bar = Row::new().gaps(LayoutSpacing::all(4)).children(vec![
        action(if paused { "Resume" } else { "Pause" }, move || {
            updater.set_state(move |state| state.performance.paused = !paused);
        }),
        action("Clear", move || updater.set_state(|state| state.performance.clear())),
    ]);
    let mut lines: Vec<AnyWidget> = vec![Container::new().height(54.0).padding(LayoutSpacing::vertical(12)).child(bar).boxed()];
    if state.frames.is_empty() {
        lines.push(saying("No frames yet: the app draws only when something changes. Use it, and they appear here."));
    } else {
        lines.push(
            Row::new()
                .children(vec![
                    tile("Frames, last second", summary.last_second.to_string()),
                    tile("UI thread, average", ms(summary.average)),
                    tile("UI thread, slowest", ms(summary.worst)),
                    tile("GPU, average", ms_or_dash(summary.gpu)),
                    tile("To screen, average", ms_or_dash(summary.shown)),
                    tile("Never on screen", format!("{} of {}", summary.unseen, state.frames.len())),
                    tile("Over 16.7 ms", format!("{} of {}", summary.slow, state.frames.len())),
                ])
                .boxed(),
        );
        lines.push(SizedBox::new().height(12.0).boxed());
        lines.push(legend().boxed());
        lines.push(chart(state, chart_width, updater).boxed());
        let heading =
            ["Frame", "UI total", "Rebuild", "Sync", "Draw", "Record", "Encode", "GPU", "On screen", "Built"];
        lines.push(cells(heading.map(str::to_owned).to_vec(), MUTED));
        // The one pointed at has the first line, which is always there, so
        // nothing below it moves.
        let pointed = state.hovered.and_then(|place| state.charted(chart_width).nth(place));
        lines.push(match pointed {
            Some(frame) => cells(frame_cells(frame), TEXT),
            None => Container::new().height(ROW).child(label("Point at a frame to read it", MUTED)).boxed(),
        });
        lines.push(separator().boxed());
        lines.push(Container::new().height(ROW).child(label("Slowest frames", MUTED)).boxed());
        lines.extend(state.slowest().iter().map(|frame| cells(frame_cells(frame), TEXT)));
    }
    Container::new()
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .padding(LayoutSpacing::horizontal(PAD))
        .child(Column::new().children(lines))
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: u64, start_ms: u64, rebuild_ms: u64) -> Frame {
        Frame {
            index,
            start: Duration::from_millis(start_ms),
            rebuild: Duration::from_millis(rebuild_ms),
            ..Frame::default()
        }
    }

    fn having(frames: Vec<Frame>) -> Performance {
        let mut performance = Performance::default();
        performance.take(Frames { frames });
        performance
    }

    #[test]
    fn the_numbers_cover_what_is_kept_and_the_rate_only_the_last_second() {
        let performance = having(vec![frame(1, 0, 30), frame(2, 1_500, 2), frame(3, 2_000, 4)]);
        assert_eq!(
            performance.summary(),
            Summary {
                last_second: 2,
                average: Duration::from_millis(12),
                worst: Duration::from_millis(30),
                gpu: None,
                shown: None,
                unseen: 0,
                slow: 1,
            }
        );
        assert_eq!(Performance::default().summary(), Summary::default());
        assert_eq!(performance.slowest().iter().map(|frame| frame.index).collect::<Vec<_>>(), [1, 3, 2]);
    }

    #[test]
    fn a_frame_slow_only_on_the_gpu_counts_as_slow() {
        let of_gpu = |index, gpu_ms| Frame { gpu: Some(Duration::from_millis(gpu_ms)), ..frame(index, index * 8, 2) };
        let performance = having(vec![frame(1, 0, 5), of_gpu(2, 20), of_gpu(3, 4)]);
        let summary = performance.summary();
        assert_eq!((summary.slow, summary.gpu), (1, Some(Duration::from_millis(12))), "an unmeasured one is not zero");
        assert_eq!(performance.slowest()[0].index, 2);
    }

    #[test]
    fn a_frame_drawn_but_not_shown_is_counted_and_an_unmeasured_one_is_not() {
        let ms = |ms| Some(Duration::from_millis(ms));
        let performance = having(vec![
            frame(1, 0, 1),
            Frame { gpu: ms(1), ..frame(2, 8, 1) },
            Frame { gpu: ms(1), shown: ms(20), ..frame(3, 9, 1) },
        ]);
        assert_eq!((performance.summary().unseen, performance.summary().shown), (1, ms(20)));
        assert!(missing(&[frame(1, 0, 1)]).starts_with("not measured"));
        assert!(missing(&[Frame { gpu: ms(1), ..frame(1, 0, 1) }]).starts_with("none was"));
    }

    #[test]
    fn old_frames_make_room_and_another_run_starts_over() {
        let mut performance = having((1..=700).map(|index| frame(index, index, 1)).collect());
        assert_eq!((performance.frames.len(), performance.frames[0].index), (KEPT, 101));
        performance.take(Frames { frames: vec![frame(1, 0, 1)] });
        assert_eq!(performance.frames.len(), 1);
    }

    #[test]
    fn a_place_in_the_chart_stays_put_while_the_frames_move_through_it() {
        let mut performance = having((1..=10).map(|index| frame(index, index, 1)).collect());
        let at_second = |performance: &Performance| performance.charted(4.0 * SLOT).nth(1).map(|frame| frame.index);
        assert_eq!(at_second(&performance), Some(8));
        performance.take(Frames { frames: vec![frame(11, 11, 1)] });
        assert_eq!(at_second(&performance), Some(9));
    }

    #[test]
    fn nothing_is_taken_while_paused() {
        let mut performance = having(vec![frame(1, 0, 1)]);
        performance.paused = true;
        performance.take(Frames { frames: vec![frame(2, 8, 1)] });
        assert_eq!(performance.frames.len(), 1);
    }

    #[test]
    fn one_very_long_frame_does_not_flatten_the_chart() {
        assert_eq!(scale_of(&[frame(1, 0, 2)]), LEAST_SCALE);
        assert_eq!(scale_of(&[frame(1, 0, 30)]), Duration::from_millis(30));
        assert_eq!(scale_of(&[frame(1, 0, 900)]), MOST_SCALE);
    }
}
