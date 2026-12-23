//! The tree: one line an element, its icon, and the lines joining siblings.

use std::time::{Duration, Instant};

use aimer::animation::{AnimatedBuilder, AnimationController, RotationTransition, curves};
use aimer::canvas::{Canvas, Rect};
use aimer::input::button::Button;
use aimer::input::mouse_region::MouseRegion;
use aimer::macros::StatefulWidget;
use aimer::style::*;
use aimer::svg::StaticSvg;
use aimer::*;
use aimer_prendre::{Guide, RowItem};

use crate::theme::*;
use crate::view::{InspectorState, toggle_line};

pub const ROW_HEIGHT: f32 = 24.0;
/// How far a level is from the one above it.
const INDENT: f32 = 14.0;
/// The width of the place a chevron takes.
const SLOT: f32 = 16.0;
const PAD: f32 = 6.0;
/// How long a line takes to open or close.
pub const UNFOLD: Duration = Duration::from_millis(160);
/// The most lines an opening or closing moves: more than a pane shows.
const UNFOLDING: usize = 48;

/// A line being opened or closed.
pub struct Unfold {
    id: u64,
    /// The lines under it, as far as they can be seen.
    rows: Vec<RowItem>,
    /// From closed, `0`, to open, `1`.
    controller: AnimationController,
    started: Instant,
}

impl Unfold {
    /// Starts opening, or closing, the line at `at` of `items`, which is the
    /// list with that line open. `None` if there is nothing under it.
    pub fn start(items: &[RowItem], at: usize, opening: bool) -> Option<Self> {
        let line = items.get(at)?;
        let rows: Vec<RowItem> = items[at + 1..]
            .iter()
            .take_while(|item| item.level > line.level)
            .take(UNFOLDING)
            .cloned()
            .collect();
        let controller = AnimationController::new(UNFOLD, curves::EASE_IN_OUT);
        if opening {
            controller.forward_from_first_tick();
        } else {
            controller.set_value(1.0);
            controller.reverse();
        }
        Some(Self {
            id: line.id?,
            rows,
            controller,
            started: Instant::now(),
        })
        .filter(|unfold| !unfold.rows.is_empty())
    }

    /// Whether it has had the time it takes.
    pub fn is_over(&self) -> bool {
        self.started.elapsed() >= UNFOLD
    }
}

/// How far in the line of an element at `level` begins.
pub fn indent_of(level: usize) -> f32 {
    PAD + INDENT * level as f32
}

/// Roughly how wide `item`'s line is. Lines out of view are not laid out, so
/// this is counted from its letters.
fn line_width(item: &RowItem) -> f32 {
    let letters = |text: &str| {
        text.chars()
            .map(|letter| if letter.is_ascii() { 7.2 } else { 13.0 })
            .sum::<f32>()
    };
    let said = if item.text.is_empty() {
        0.0
    } else {
        letters(&item.text) + 20.0
    };
    indent_of(item.level) + SLOT + 27.0 + letters(&item.title) + said + 12.0
}

/// The tree, at least `pane` wide and as wide as its longest line.
pub fn tree_pane(
    mut items: Vec<RowItem>,
    unfold: Option<&Unfold>,
    pane: f32,
    scroll: ScrollController,
    sideways: ScrollController,
    updater: StateUpdater<InspectorState>,
) -> impl Widget + use<> {
    let width = items.iter().map(line_width).fold(pane, f32::max);
    let turning = unfold.map(|unfold| (unfold.id, unfold.controller.clone()));
    let list = move |items: Vec<RowItem>| {
        let turning = turning.clone();
        Column::new()
            .list(items)
            .item_extent(ROW_HEIGHT)
            .builder(move |item| {
                let turn = turning
                    .as_ref()
                    .filter(|(id, _)| item.id == Some(*id))
                    .map(|(_, turn)| turn.clone());
                line(item, turn, updater)
            })
    };
    let at = unfold.and_then(|unfold| items.iter().position(|item| item.id == Some(unfold.id)));
    let rows = match (unfold, at) {
        (Some(unfold), Some(at)) => {
            // While they move, the lines under it are a block of their own
            // between those above and those below.
            let level = items[at].level;
            let under = items[at + 1..]
                .iter()
                .take_while(|item| item.level > level)
                .count();
            let below = items.split_off(at + 1 + under);
            items.truncate(at + 1);
            let full = ROW_HEIGHT * unfold.rows.len() as f32;
            let block: Vec<AnyWidget> = unfold
                .rows
                .iter()
                .map(|item| line(item, None, updater).boxed())
                .collect();
            let block = AnimatedBuilder::with_child(
                unfold.controller.clone(),
                Column::new().children(block),
                move |open, block| Container::new().height(full * open).child(block),
            );
            Column::new()
                .children(vec![
                    list(items).boxed(),
                    block.boxed(),
                    list(below).boxed(),
                ])
                .boxed()
        }
        _ => list(items).boxed(),
    };
    Scrollable::new()
        .scroll_behavior(ScrollBehavior::no_bounce())
        .axis(ScrollAxis::Horizontal)
        .controller(sideways)
        .child(
            Container::new()
                .width(width)
                .height(Dimension::Percent(100.0))
                .child(
                    Scrollable::new()
                        .scroll_behavior(ScrollBehavior::no_bounce())
                        .controller(scroll)
                        .child(rows),
                ),
        )
}

/// The one-pixel strips that draw `guides`, as `(x, y, width, height)`.
///
/// A line without children has no chevron, so its arm reaches on to the icon.
fn guide_strips(guides: &[Guide], has_children: bool) -> Vec<(f32, f32, f32, f32)> {
    // Where the line's own chevron begins, and where an arm to it stops.
    let own = PAD + INDENT * guides.len() as f32;
    let arm_end = if has_children {
        own - 1.0
    } else {
        own + SLOT - 3.0
    };
    let middle = ROW_HEIGHT / 2.0;
    let mut strips = Vec::new();
    for (column, guide) in guides.iter().enumerate() {
        let x = PAD + INDENT * column as f32 + SLOT / 2.0;
        match guide {
            Guide::Blank => {}
            Guide::Pass => strips.push((x, 0.0, 1.0, ROW_HEIGHT)),
            Guide::Branch => {
                strips.extend([(x, 0.0, 1.0, ROW_HEIGHT), (x, middle, arm_end - x, 1.0)])
            }
            Guide::End => {
                strips.extend([(x, 0.0, 1.0, middle + 1.0), (x, middle, arm_end - x, 1.0)])
            }
        }
    }
    strips
}

struct Guides(Vec<(f32, f32, f32, f32)>);

impl CanvasPainter for Guides {
    fn paint(&self, canvas: &Canvas, _size: ResolvedSize) {
        let (r, g, b, a) = GUIDE.to_rgba();
        for &(x, y, width, height) in &self.0 {
            canvas.fill_rect(Rect::new(x, y, width, height), [r, g, b, a]);
        }
    }
}

/// The icon of a line, by what its innermost element is.
fn icon_of(item: &RowItem) -> (&'static StaticSvg, Color) {
    let name = item.name.as_str();
    if !item.text.is_empty() || name.contains("Text") {
        (Icons::CASE_SENSITIVE, TEXT)
    } else if name.contains("Image") || name.contains("Svg") || name.ends_with("Icon") {
        (Icons::IMAGE, TEXT)
    } else if name.contains("Column") {
        (Icons::ROWS_3, TEXT)
    } else if name.contains("Row") {
        (Icons::COLUMNS_3, TEXT)
    } else {
        (Icons::BOX, COMPONENT)
    }
}

/// A line of the tree, lit while the pointer is on it. It keeps that to itself,
/// so only the line is built again as the pointer moves.
#[derive(StatefulWidget)]
struct Line {
    item: RowItem,
    turn: Option<AnimationController>,
    updater: StateUpdater<InspectorState>,
}

struct LineState {
    line: Line,
    /// The element whose line the pointer is on. By element, so that a line
    /// which takes another's place is not lit for it.
    hovered: Option<u64>,
}

impl State<Line> for LineState {
    fn create(line: Line) -> Self {
        Self {
            line,
            hovered: None,
        }
    }

    fn adopt_config_from(&mut self, new: Self) {
        self.line = new.line;
    }

    fn build(this: StateView<Self>, _ctx: &BuildContext) -> impl Widget {
        let own = this.updater();
        let item = &this.line.item;
        let lit = item.id.is_some() && this.hovered == item.id;
        let (id, updater) = (item.id, this.line.updater);
        MouseRegion::new()
            .on_hover_enter(move || {
                own.set_state(move |state| state.hovered = id);
                if let Some(id) = id {
                    updater.read_state().point_at(id);
                }
            })
            .on_hover_exit(move || {
                // The element entered, should another have taken the line since.
                let entered = own.read_state().hovered;
                own.set_state(|state| state.hovered = None);
                if let Some(entered) = entered {
                    updater.read_state().point_away(entered);
                }
            })
            .child(tree_row(item, this.line.turn.clone(), updater, lit))
    }
}

fn line(item: &RowItem, turn: Option<AnimationController>, updater: StateUpdater<InspectorState>) -> Line {
    Line {
        item: item.clone(),
        turn,
        updater,
    }
}

/// What a line shows; `turn` turns its chevron while it opens or closes.
fn tree_row(
    item: &RowItem,
    turn: Option<AnimationController>,
    updater: StateUpdater<InspectorState>,
    lit: bool,
) -> impl Widget + use<> {
    let id = item.id;
    // A line without a chevron leaves its place to the painter.
    let lead = indent_of(item.level) + if item.has_children { 0.0 } else { SLOT };
    let toggle = if let Some(id) = id.filter(|_| item.has_children) {
        let chevron = match turn {
            Some(turn) => RotationTransition::new(turn, icon(Icons::CHEVRON_DOWN, MUTED, 14))
                .turn_range(-0.25, 0.0)
                .boxed(),
            None if item.collapsed => icon(Icons::CHEVRON_RIGHT, MUTED, 14).boxed(),
            None => icon(Icons::CHEVRON_DOWN, MUTED, 14).boxed(),
        };
        Button::new()
            .no_decor()
            .on_press(move || toggle_line(updater, id))
            .child(
                Container::new()
                    .width(SLOT)
                    .height(ROW_HEIGHT)
                    .child(Align::new().alignment(Alignment::MidCenter).child(chevron)),
            )
            .boxed()
    } else {
        SizedBox::new().width(0.0).boxed()
    };
    let (svg, color) = icon_of(item);
    let background = match (item.selected, lit) {
        (true, _) => ROW_SELECTED,
        (false, true) => ROW_HOVER,
        (false, false) => TREE,
    };
    let mut line = vec![
        Container::new()
            .width(22.0)
            .height(ROW_HEIGHT)
            .child(
                Align::new()
                    .alignment(Alignment::MidCenter)
                    .child(icon(svg, color, 15)),
            )
            .boxed(),
        label(item.title.clone(), TEXT).boxed(),
    ];
    if !item.text.is_empty() {
        line.push(label(format!("\"{}\"", item.text.replace('\n', " ")), MUTED).boxed());
    }
    let indent = CustomPaint::new()
        .width(lead)
        .height(ROW_HEIGHT)
        .painter(Guides(guide_strips(&item.guides, item.has_children)));
    // As wide as the room left, so that past the name chooses the line too.
    let name = Container::new()
        .width(Dimension::Percent(100.0))
        .height(ROW_HEIGHT)
        .child(
            Row::new()
                .gaps(LayoutSpacing::all(5))
                .vertical_alignment(BoxAlignment::Center)
                .children(line),
        );
    Container::new()
        .height(ROW_HEIGHT)
        .color(background)
        .child(
            Row::new()
                .vertical_alignment(BoxAlignment::Center)
                .children(list![
                    chooser(id, updater, indent),
                    toggle,
                    Expanded::new().child(chooser(id, updater, name))
                ]),
        )
}

/// `child`, part of the line of `id`, which a press chooses.
fn chooser(
    id: Option<u64>,
    updater: StateUpdater<InspectorState>,
    child: impl Widget + 'static,
) -> impl Widget {
    Button::new()
        .no_decor()
        .on_press(move || {
            if let Some(id) = id {
                updater.set_state(move |state| state.choose(id));
            }
        })
        .child(child)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::tests::{click, element, inspecting, send, shown, shown_until, wait};
    use aimer::quiver::HeadlessAimerApp;
    use aimer_platform::inspect;
    use std::time::{Duration, Instant};

    fn item(name: &str, text: &str) -> RowItem {
        RowItem {
            id: Some(1),
            level: 0,
            title: name.into(),
            name: name.into(),
            guides: Vec::new(),
            text: text.into(),
            has_children: false,
            collapsed: false,
            selected: false,
        }
    }

    #[test]
    fn a_line_passes_and_an_arm_reaches_the_chevron_or_on_to_the_icon() {
        use Guide::{Blank, Branch, End, Pass};
        // Columns are 14 apart, their lines 14 in from the left.
        let folder = guide_strips(&[Pass, Blank, Branch], true);
        assert_eq!(
            folder,
            [
                (14.0, 0.0, 1.0, 24.0),
                (42.0, 0.0, 1.0, 24.0),
                (42.0, 12.0, 5.0, 1.0)
            ]
        );

        let last_leaf = guide_strips(&[End], false);
        assert_eq!(last_leaf, [(14.0, 0.0, 1.0, 13.0), (14.0, 12.0, 19.0, 1.0)]);
    }

    #[test]
    fn the_icon_says_what_an_element_is() {
        let of = |name, text| icon_of(&item(name, text)).0;
        assert!(std::ptr::eq(
            of("RawTextWidget", "Save"),
            Icons::CASE_SENSITIVE
        ));
        assert!(std::ptr::eq(of("Column", ""), Icons::ROWS_3));
        assert!(std::ptr::eq(of("Row", ""), Icons::COLUMNS_3));
        assert!(std::ptr::eq(of("Image", ""), Icons::IMAGE));
        assert!(std::ptr::eq(of("ContentPane", ""), Icons::BOX));
        assert!(std::ptr::eq(of("RawScrollableContainer", ""), Icons::BOX));
    }

    /// The tops of the lines of the tree that are lit for the pointer.
    fn lit<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>) -> usize {
        use aimer_cupid::draw_cmd::{Color, DrawCommand, RenderOp};

        app.render_frame();
        let (r, g, b, a) = ROW_HOVER.to_rgba();
        let hover = Color::rgba8(r, g, b, a);
        app.render_ops()
            .iter()
            .filter_map(|operation| match operation {
                RenderOp::Draw(item) => Some(item.snapshot().commands.to_vec()),
                _ => None,
            })
            .flatten()
            .filter(|command| {
                matches!(command, &DrawCommand::FillRect { color, .. } if color == hover)
            })
            .count()
    }

    #[test]
    fn the_line_under_the_pointer_is_lit_and_still_works() {
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, "Panel")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Panel"));
        assert_eq!(lit(&mut app), 0);

        // On the second line's name, then on the first's chevron, then beside the tree.
        send(&mut app, "move 400 83".parse().expect("a command"));
        assert_eq!(lit(&mut app), 1);
        send(&mut app, "move 59 59".parse().expect("a command"));
        assert_eq!(lit(&mut app), 1, "one line at a time");
        send(&mut app, "move 900 400".parse().expect("a command"));
        assert_eq!(lit(&mut app), 0);

        // A lit line's chevron is still a button.
        send(&mut app, "move 59 59".parse().expect("a command"));
        click(&mut app, (59.0, 59.0));
        wait(&mut app, Duration::from_millis(500));
        assert!(!shown(&mut app).iter().any(|text| text == "Panel"), "closed");
    }

    /// Draws until the app is asked to box `element`, or nothing.
    fn boxes<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, element: Option<u64>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while inspect::highlight() != element {
            assert!(
                Instant::now() < deadline,
                "{:?} is boxed, not {element:?}",
                inspect::highlight()
            );
            std::thread::sleep(Duration::from_millis(10));
            app.render_frame();
        }
    }

    #[test]
    fn the_line_under_the_pointer_is_boxed_in_the_app_until_the_pointer_leaves_it() {
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, "Panel")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Panel"));
        let at = |app: &mut HeadlessAimerApp<_>, x: f32, y: f32| {
            send(app, format!("move {x} {y}").parse().expect("a command"));
        };

        at(&mut app, 400.0, 83.0);
        boxes(&mut app, Some(8));
        at(&mut app, 400.0, 59.0);
        boxes(&mut app, Some(9));
        at(&mut app, 900.0, 400.0);
        boxes(&mut app, None);

        // A chosen line keeps its box, and has it back after another's.
        click(&mut app, (400.0, 83.0));
        at(&mut app, 900.0, 400.0);
        boxes(&mut app, Some(8));
        at(&mut app, 400.0, 59.0);
        boxes(&mut app, Some(9));
        at(&mut app, 900.0, 400.0);
        boxes(&mut app, Some(8));

        // Choosing it again takes that away, once the pointer has left.
        click(&mut app, (400.0, 83.0));
        boxes(&mut app, Some(8));
        at(&mut app, 900.0, 400.0);
        boxes(&mut app, None);
    }

    #[test]
    fn a_line_is_chosen_wherever_on_it_it_lights() {
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, "Panel")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Panel"));
        let described =
            |app: &mut HeadlessAimerApp<_>, id: &str| shown(app).iter().any(|text| text == id);

        // Indented to, the empty chevron's place, past the name, and the line's
        // top and bottom edges.
        for at in [(48.0, 83.0), (73.0, 83.0), (700.0, 83.0), (400.0, 72.0), (400.0, 93.0)] {
            click(&mut app, (700.0, 59.0));
            send(&mut app, format!("move {} {}", at.0, at.1).parse().expect("a command"));
            assert_eq!(lit(&mut app), 1, "lit at {at:?}");
            click(&mut app, at);
            app.render_frame();
            assert!(described(&mut app, "8"), "chosen at {at:?}");
        }
        // Left of the first line's chevron, too.
        click(&mut app, (48.0, 59.0));
        app.render_frame();
        assert!(described(&mut app, "9"));
    }

    #[test]
    fn a_scrolled_tree_still_chooses_the_line_it_lights() {
        let long = "VeryLongElementName".repeat(8);
        let mut nodes = vec![element(0, 1000, "App")];
        nodes.extend((1..=200).map(|id| element(1, id, &long)));
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));

        for scroll in ["scroll 0 -250", "scroll -180 0", "scroll 0 -37"] {
            send(&mut app, "move 300 400".parse().expect("a command"));
            send(&mut app, scroll.parse().expect("a command"));
            wait(&mut app, Duration::from_millis(600));
            // Between pixels: where two lines meet is inside both.
            for y in [200.5, 411.5, 600.5] {
                send(&mut app, format!("move 300 {y}").parse().expect("a command"));
                let deadline = Instant::now() + Duration::from_secs(5);
                wait(&mut app, Duration::from_millis(150));
                let boxed = loop {
                    if let Some(boxed) = inspect::highlight() {
                        break boxed;
                    }
                    assert!(Instant::now() < deadline, "nothing boxed at {y}");
                    wait(&mut app, Duration::from_millis(20));
                };
                assert_eq!(lit(&mut app), 1, "after {scroll}, at {y}");
                click(&mut app, (300.0, y));
                app.render_frame();
                let texts = shown(&mut app);
                let id = boxed.to_string();
                assert!(
                    texts.contains(&id),
                    "after {scroll}, at {y}: {boxed} was boxed, chose {:?}",
                    texts.iter().skip_while(|text| *text != "id").nth(1)
                );
            }
        }
    }

    /// The two buttons for the shape of the tree, in a window 1100 wide.
    const COLLAPSE: (f32, f32) = (887.0, 23.0);
    const UNWRAP: (f32, f32) = (925.0, 23.0);

    fn listed(texts: &[String], wanted: &str) -> bool {
        texts.iter().any(|text| text == wanted)
    }

    #[test]
    fn the_toolbar_closes_the_whole_tree_and_opens_it_again() {
        let nodes = vec![element(0, 9, "App"), element(1, 4, "Panel"), element(2, 5, "Leaf")];
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| listed(texts, "Leaf"));

        click(&mut app, COLLAPSE);
        shown_until(&mut app, |texts| listed(texts, "Panel") && !listed(texts, "Leaf"));
        click(&mut app, COLLAPSE);
        shown_until(&mut app, |texts| listed(texts, "Leaf"));
    }

    #[test]
    fn the_toolbar_gives_each_wrapped_element_its_own_line_and_joins_them_again() {
        // The same rectangle as the row, so they share its line.
        let mut inner = element(2, 6, "Inner");
        inner.bounds = element(1, 4, "Outer").bounds;
        let nodes = vec![element(0, 9, "App"), element(1, 4, "Outer"), inner];
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| listed(texts, "Outer › Inner"));

        click(&mut app, UNWRAP);
        let texts = shown_until(&mut app, |texts| listed(texts, "Inner"));
        assert!(listed(&texts, "Outer") && !listed(&texts, "Outer › Inner"), "{texts:?}");
        click(&mut app, UNWRAP);
        shown_until(&mut app, |texts| listed(texts, "Outer › Inner"));
    }
}
