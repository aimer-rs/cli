//! The right panel: the selected element, headed by its name, then its
//! rectangle, itself, what it says and what it is set to, each but the first
//! under a heading that folds.

use std::borrow::Cow;
use std::time::Duration;

use aimer::animation::{AnimationController, RotationTransition, curves};
use aimer::collapsible::AnimatedCollapse;
use aimer::input::button::Button;
use aimer::style::*;
use aimer::*;
use aimer_prendre::Node;

use crate::theme::*;
use crate::view::InspectorState;

/// Wide enough for `horizontal_alignment`.
const NAME_WIDTH: f32 = 150.0;
const ROW_HEIGHT: f32 = 24.0;
/// The room above and under the lines of a group.
const AROUND: f32 = 4.0;
/// The place a chevron takes, or the margin where there is none. Every text of
/// the panel that is not in the value column begins after it.
const SLOT: f32 = 28.0;
/// How long a part takes to open or close.
const FOLDING: Duration = Duration::from_millis(160);

/// Something of the panel that opens and closes.
#[derive(Clone, Copy)]
pub enum Part {
    Element,
    Text,
    Properties,
    /// The elements wrapped on the selected element's line.
    Wraps,
}

/// Whether a part is to be open, and how far open it is.
struct Fold {
    open: bool,
    /// From closed, `0`, to open, `1`.
    turn: AnimationController,
}

impl Fold {
    fn new(open: bool) -> Self {
        let turn = AnimationController::new(FOLDING, curves::EASE_IN_OUT);
        if open {
            turn.set_value(1.0);
        }
        Self { open, turn }
    }

    fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.turn.forward_from_first_tick();
        } else {
            self.turn.reverse();
        }
    }
}

/// What is opened, closed and chosen in the panel.
pub struct DetailsView {
    /// The line chosen: its name, after the place of its element for one the
    /// element said of itself.
    pub chosen: Option<String>,
    element: Fold,
    text: Fold,
    properties: Fold,
    wraps: Fold,
}

impl Default for DetailsView {
    fn default() -> Self {
        Self {
            chosen: None,
            element: Fold::new(true),
            text: Fold::new(true),
            properties: Fold::new(true),
            wraps: Fold::new(false),
        }
    }
}

impl DetailsView {
    /// Opens a closed part, or closes an open one.
    pub fn toggle(&mut self, part: Part) {
        match part {
            Part::Element => self.element.toggle(),
            Part::Text => self.text.toggle(),
            Part::Properties => self.properties.toggle(),
            Part::Wraps => self.wraps.toggle(),
        }
    }
}

/// A line of the table.
#[derive(Debug, PartialEq)]
struct Property {
    name: Cow<'static, str>,
    value: String,
    /// What it opens up into.
    parts: Vec<(String, String)>,
}

/// The words of an element.
#[derive(Debug, PartialEq)]
struct Said {
    /// What it says: the text of a `Text`, the hint of a text field.
    text: Option<String>,
    /// What is typed in it.
    value: Option<String>,
}

/// What the panel says of an element.
#[derive(Debug, PartialEq)]
struct Table {
    name: String,
    id: Option<u64>,
    /// Its rectangle.
    place: Vec<Property>,
    element: Vec<Property>,
    /// `None` for an element with no words.
    said: Option<Said>,
    /// What the element and those it wraps say of themselves, those that say
    /// anything.
    told: Vec<Told>,
}

/// What one element says it is set to.
#[derive(Debug, PartialEq)]
struct Told {
    /// Its name, for a wrapped element; `None` for the selected one.
    wrapped: Option<String>,
    properties: Vec<Property>,
}

/// The table of an element, given with what it wraps on its line.
fn table(selection: &[Node]) -> Option<Table> {
    let (head, tail) = (selection.first()?, selection.last()?);
    let property = |name: &'static str, value: String| Property { name: name.into(), value, parts: Vec::new() };
    let pixels = |name, value: f32| property(name, format!("{value:.0}px"));
    let place = head.bounds.map_or_else(Vec::new, |bounds| {
        vec![pixels("x", bounds.x), pixels("y", bounds.y), pixels("width", bounds.width), pixels("height", bounds.height)]
    });

    let mut element = vec![property("type", head.type_name.clone())];
    if let wrapped @ [_, ..] = &selection[1..] {
        let parts: Vec<(String, String)> = wrapped
            .iter()
            .map(|node| (node.name.clone(), node.id.map_or_else(String::new, |id| format!("#{id}"))))
            .collect();
        let count = format!("{} element{}", parts.len(), if parts.len() == 1 { "" } else { "s" });
        element.push(Property { name: "wraps".into(), value: count, parts });
    }

    let words = |said: &Option<String>| said.clone().filter(|words| !words.is_empty());
    let (text, value) = (words(&tail.label), words(&tail.value));
    let said = (text.is_some() || value.is_some()).then_some(Said { text, value });

    let told = selection
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.properties.is_empty())
        .map(|(at, node)| Told {
            wrapped: (at > 0).then(|| node.name.clone()),
            properties: node
                .properties
                .iter()
                .map(|(name, value)| Property { name: name.clone().into(), value: value.clone(), parts: Vec::new() })
                .collect(),
        })
        .collect();

    Some(Table { name: head.name.clone(), id: head.id, place, element, said, told })
}

fn rule() -> impl Widget + use<> {
    SizedBox::new()
        .width(Dimension::Percent(100.0))
        .height(1.0)
        .color(SEPARATOR)
}

/// The top of the panel: the element's name, and its identity after it.
fn header(name: String, id: Option<u64>) -> impl Widget + use<> {
    let name = label(name, TEXT).text_style(style(TEXT).font_weight(FontWeight::Bold));
    // Nudged down, to stand on the name's baseline.
    let id = id.map(|id| {
        Container::new()
            .height(16.0)
            .padding(LayoutSpacing::new().top(2))
            .child(label(id.to_string(), MUTED).text_style(style(MUTED).font_size(11)))
    });
    Column::new().children(list![
        Container::new()
            .width(Dimension::Percent(100.0))
            .height(34.0)
            .padding(LayoutSpacing::new().left(SLOT))
            .child(
                Row::new()
                    .gaps(LayoutSpacing::all(3))
                    .vertical_alignment(BoxAlignment::Center)
                    .children(list![name, id]),
            ),
        rule(),
    ])
}

/// A chevron that points right when `fold` is closed and down when it is open.
fn chevron(fold: &Fold) -> impl Widget + use<> {
    Container::new()
        .width(SLOT)
        .height(ROW_HEIGHT)
        .child(Align::new().alignment(Alignment::MidCenter).child(
            RotationTransition::new(fold.turn.clone(), icon(Icons::CHEVRON_DOWN, MUTED, 14)).turn_range(-0.25, 0.0),
        ))
}

/// `rows` with room above and under them.
fn group(rows: Vec<AnyWidget>) -> impl Widget + use<> {
    Column::new().children(list![
        SizedBox::new().height(AROUND),
        Column::new().children(rows),
        SizedBox::new().height(AROUND),
    ])
}

/// A dividing line, a heading, and under it `rows`, as far as `fold` is open.
fn section(
    title: &'static str,
    part: Part,
    fold: &Fold,
    rows: Vec<AnyWidget>,
    updater: StateUpdater<InspectorState>,
) -> impl Widget + use<> {
    let heading = Button::new()
        .no_decor()
        .on_press(move || updater.set_state(move |state| state.toggle_part(part)))
        .child(
            Container::new().height(30.0).color(PROPERTIES).child(
                Row::new().vertical_alignment(BoxAlignment::Center).children(list![
                    chevron(fold),
                    label(title, TEXT).text_style(style(TEXT).font_weight(FontWeight::Bold)),
                ]),
            ),
        );
    Column::new().children(list![rule(), heading, AnimatedCollapse::new(fold.turn.clone(), group(rows))])
}

/// One line: name and value. A chosen line says all of its value.
fn line(
    lead: AnyWidget,
    name: String,
    value: String,
    chosen: bool,
    on_press: impl Fn() + 'static,
) -> impl Widget {
    let value = if chosen {
        paragraph(value, TEXT).boxed()
    } else {
        label(value, TEXT).text_style(style(TEXT).text_overflow(TextOverflow::Ellipsis)).boxed()
    };
    let content = Row::new().vertical_alignment(BoxAlignment::Center).children(list![
        lead,
        Container::new().width(NAME_WIDTH).height(ROW_HEIGHT).child(label(name, TEXT)),
        Expanded::new().child(value),
    ]);
    let row = Container::new()
        .width(Dimension::Percent(100.0))
        .color(if chosen { PROPERTY_SELECTED } else { PROPERTIES });
    let row = if chosen { row } else { row.height(ROW_HEIGHT) };
    Button::new().no_decor().on_press(on_press).child(row.child(content))
}

/// A wrapped element under its line: the name in full where there is room, and
/// the identity at the right.
fn part_line(name: String, id: String) -> impl Widget {
    Container::new()
        .width(Dimension::Percent(100.0))
        .height(ROW_HEIGHT)
        .padding(LayoutSpacing::new().left(SLOT + 14.0).right(10))
        .child(Row::new().vertical_alignment(BoxAlignment::Center).children(list![
            Expanded::new().child(label(name, TEXT).text_style(style(TEXT).text_overflow(TextOverflow::Ellipsis))),
            label(id, MUTED),
        ]))
}

/// The line of `property`, which a press chooses as `key`.
fn property_line(
    property: Property,
    key: String,
    view: &DetailsView,
    updater: StateUpdater<InspectorState>,
) -> AnyWidget {
    let Property { name, value, parts } = property;
    let has_parts = !parts.is_empty();
    let lead = if has_parts {
        chevron(&view.wraps).boxed()
    } else {
        SizedBox::new().width(SLOT).boxed()
    };
    let chosen = view.chosen.as_deref() == Some(key.as_str());
    let own = line(lead, name.into_owned(), value, chosen, move || {
        let key = key.clone();
        updater.set_state(move |state| state.choose_property(key, has_parts))
    });
    if !has_parts {
        return own.boxed();
    }
    let under: Vec<AnyWidget> = parts
        .into_iter()
        .map(|(name, id)| part_line(name, id).boxed())
        .collect();
    Column::new()
        .children(list![
            own,
            AnimatedCollapse::new(view.wraps.turn.clone(), Column::new().children(under)),
        ])
        .boxed()
}

/// The rows under the "Text" heading: all of the text, then what is typed.
fn words(said: Said, view: &DetailsView, updater: StateUpdater<InspectorState>) -> Vec<AnyWidget> {
    let text = said.text.map(|text| {
        Container::new()
            .width(Dimension::Percent(100.0))
            .padding(LayoutSpacing::new().left(SLOT).right(10).top(4).bottom(4))
            .child(paragraph(text, TEXT))
    });
    let value = said.value.map(|value| {
        let property = Property { name: "value".into(), value, parts: Vec::new() };
        property_line(property, "value".to_owned(), view, updater)
    });
    vec![text.boxed(), value.boxed()]
}

/// The rows under the "Properties" heading: the selected element's own, then
/// those of each element it wraps, under that element's name.
fn told_rows(told: Vec<Told>, view: &DetailsView, updater: StateUpdater<InspectorState>) -> Vec<AnyWidget> {
    let mut rows = Vec::new();
    for (at, Told { wrapped, properties }) in told.into_iter().enumerate() {
        rows.extend(wrapped.map(|name| {
            Container::new()
                .width(Dimension::Percent(100.0))
                .height(ROW_HEIGHT)
                .padding(LayoutSpacing::new().left(SLOT))
                .child(Row::new().vertical_alignment(BoxAlignment::Center).children(list![label(name, MUTED)]))
                .boxed()
        }));
        for property in properties {
            let key = format!("{at}.{}", property.name);
            rows.push(property_line(property, key, view, updater));
        }
    }
    rows
}

pub fn details(
    selection: &[Node],
    view: &DetailsView,
    width: f32,
    updater: StateUpdater<InspectorState>,
) -> impl Widget + use<> {
    let (top, rows) = match table(selection) {
        Some(table) => {
            let lines = |properties: Vec<Property>| -> Vec<AnyWidget> {
                properties
                    .into_iter()
                    .map(|property| {
                        let key = property.name.to_string();
                        property_line(property, key, view, updater)
                    })
                    .collect()
            };
            let mut rows = vec![group(lines(table.place)).boxed()];
            rows.push(section("Element", Part::Element, &view.element, lines(table.element), updater).boxed());
            rows.push(
                table
                    .said
                    .map(|said| section("Text", Part::Text, &view.text, words(said, view, updater), updater))
                    .boxed(),
            );
            let told = Some(table.told).filter(|told| !told.is_empty());
            rows.push(
                told.map(|told| {
                    let rows = told_rows(told, view, updater);
                    section("Properties", Part::Properties, &view.properties, rows, updater)
                })
                .boxed(),
            );
            (Some(header(table.name, table.id)), rows)
        }
        None => {
            let hint = Container::new()
                .padding(LayoutSpacing::new().left(SLOT).right(12).top(12))
                .child(paragraph("Select an element to see its properties.", MUTED));
            (None, vec![hint.boxed()])
        }
    };
    Container::new()
        .width(width)
        .height(Dimension::Percent(100.0))
        .color(PROPERTIES)
        .child(Column::new().children(list![
            top,
            Expanded::new().child(Scrollable::new().child(Column::new().children(rows))),
        ]))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use aimer::quiver::HeadlessAimerApp;
    use aimer_platform::inspect;
    use aimer_prendre::Bounds;

    use super::*;
    use crate::view::tests::{click, element, inspecting, shown_until, wait};

    fn property(name: &'static str, value: &str) -> Property {
        Property { name: name.into(), value: value.into(), parts: Vec::new() }
    }

    #[test]
    fn the_table_gives_the_rectangle_then_the_element_then_what_it_says() {
        let head = Node {
            id: Some(3),
            name: "Button".into(),
            type_name: "RawButton".into(),
            bounds: Some(Bounds { x: 12.4, y: 0.0, width: 96.0, height: 22.0 }),
            ..Node::default()
        };
        let tail = Node { id: Some(5), name: "Text".into(), label: Some("Save".into()), ..Node::default() };

        let table = table(&[head, tail]).expect("a table");

        assert_eq!((table.name.as_str(), table.id), ("Button", Some(3)));
        assert_eq!(table.place, [property("x", "12px"), property("y", "0px"), property("width", "96px"), property("height", "22px")]);
        assert_eq!(table.element[0], property("type", "RawButton"));
        let wraps = &table.element[1];
        assert_eq!((&*wraps.name, wraps.value.as_str()), ("wraps", "1 element"));
        assert_eq!(wraps.parts, [("Text".to_owned(), "#5".to_owned())]);
        assert_eq!(table.said, Some(Said { text: Some("Save".into()), value: None }));
    }

    #[test]
    fn an_element_with_no_words_has_no_text_part_and_nothing_has_no_table() {
        assert_eq!(table(&[]), None);
        let mut bare = Node { name: "Column".into(), type_name: "RawColumn".into(), ..Node::default() };
        assert_eq!(table(&[bare.clone()]).expect("a table").said, None);
        bare.label = Some(String::new());
        assert_eq!(table(&[bare]).expect("a table").said, None);
    }

    /// The panel begins here, in a window 1100 wide.
    const PANEL_AT: f32 = 760.0;

    /// A line of text on screen, and how it is written.
    #[derive(Debug)]
    struct Written {
        text: String,
        x: f32,
        y: f32,
        size: f32,
    }

    /// The texts of the panel.
    fn written<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>) -> Vec<Written> {
        use aimer_cupid::draw_cmd::{DrawCommand, RenderOp};

        app.render_frame();
        app.render_ops()
            .iter()
            .filter_map(|operation| match operation {
                RenderOp::Draw(item) => Some(item),
                _ => None,
            })
            .filter(|item| item.bounds.x >= PANEL_AT)
            .flat_map(|item| {
                let commands = item.snapshot().commands.to_vec();
                commands.into_iter().filter_map(|command| match command {
                    DrawCommand::DrawText { text, font_size, .. } => Some(Written {
                        text: text.to_string(),
                        x: item.bounds.x,
                        y: item.bounds.y,
                        size: font_size,
                    }),
                    _ => None,
                })
            })
            .collect()
    }

    fn find<'a>(texts: &'a [Written], wanted: &str) -> Option<&'a Written> {
        texts.iter().find(|written| written.text == wanted)
    }

    fn top_of<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, wanted: &str) -> f32 {
        let texts = written(app);
        find(&texts, wanted).unwrap_or_else(|| panic!("no {wanted} in {texts:?}")).y
    }

    /// `Row`, which says nothing, on the second line of the tree, and `Label`,
    /// which says `Save`, on the fifth.
    fn a_row_and_a_label() -> Vec<Node> {
        let mut label = element(1, 6, "Label");
        label.label = Some("Save".into());
        vec![element(0, 9, "App"), element(1, 4, "Row"), element(2, 5, "Gap"), element(2, 7, "Gap"), label]
    }

    const ROW_LINE: (f32, f32) = (400.0, 83.0);
    const LABEL_LINE: (f32, f32) = (400.0, 155.0);

    #[test]
    fn the_panel_is_headed_by_the_element_and_says_its_text_only_if_it_has_one() {
        let (_server, mut app) = inspecting(a_row_and_a_label());
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Label"));
        assert!(written(&mut app).iter().all(|written| written.text != "Text"));

        click(&mut app, ROW_LINE);
        let texts = written(&mut app);
        // The heading: the name, and after it the identity, smaller.
        let (name, id) = (&texts[0], &texts[1]);
        assert_eq!((name.text.as_str(), id.text.as_str()), ("Row", "4"), "{texts:?}");
        assert!(id.x > name.x && (0.0..6.0).contains(&(id.y - name.y)) && id.size < name.size, "{texts:?}");
        assert!(name.y < 80.0, "{texts:?}");
        assert!(find(&texts, "Element").is_some() && find(&texts, "Text").is_none(), "{texts:?}");

        click(&mut app, LABEL_LINE);
        let texts = written(&mut app);
        assert_eq!(texts[0].text, "Label", "{texts:?}");
        let said = find(&texts, "Save").expect("its text");
        assert!(said.y > top_of(&mut app, "Text"), "under its heading: {texts:?}");
    }

    #[test]
    fn lines_divide_the_groups_and_nothing_else() {
        let (_server, mut app) = inspecting(a_row_and_a_label());
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Label"));
        click(&mut app, LABEL_LINE);
        app.render_frame();

        let reply = inspect::request();
        app.send_user_event(aimer_platform::AimerNativePlatformEvent::InspectRequested);
        app.render_frame();
        let tree = reply.try_recv().expect("answered").expect("a tree");
        let panel: Vec<_> = tree
            .nodes
            .iter()
            .filter_map(|node| node.bounds)
            .filter(|bounds| bounds.x >= PANEL_AT)
            .collect();
        assert!(!panel.iter().any(|bounds| bounds.width == 1.0), "a line down the table");
        let mut rules: Vec<i32> = panel
            .iter()
            .filter(|bounds| bounds.height == 1.0 && bounds.width > 300.0)
            .map(|bounds| bounds.y as i32)
            .collect();
        rules.sort_unstable();
        rules.dedup();
        // Under the heading of the panel, and above each of the two sections.
        assert_eq!(rules.len(), 3, "{rules:?}");
    }

    #[test]
    fn everything_in_the_panel_begins_on_one_line() {
        let (_server, mut app) = inspecting(a_row_and_a_label());
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Label"));
        click(&mut app, LABEL_LINE);
        let texts = written(&mut app);
        let left = find(&texts, "x").expect("the rectangle").x;
        assert_eq!(texts[0].x, left, "the heading: {texts:?}");
        for wanted in ["width", "Element", "type", "Text", "Save"] {
            assert_eq!(find(&texts, wanted).expect("a line").x, left, "{wanted}: {texts:?}");
        }
        // The header says both already.
        assert!(find(&texts, "name").is_none() && find(&texts, "id").is_none(), "{texts:?}");
    }

    #[test]
    fn a_section_closes_and_opens_over_a_moment() {
        let (_server, mut app) = inspecting(a_row_and_a_label());
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Label"));
        click(&mut app, LABEL_LINE);
        let open = top_of(&mut app, "Text");
        let heading = (900.0, top_of(&mut app, "Element") + 6.0);

        click(&mut app, heading);
        wait(&mut app, Duration::from_millis(60));
        let closing = top_of(&mut app, "Text");
        wait(&mut app, Duration::from_millis(400));
        let closed = top_of(&mut app, "Text");
        assert!(closed < open - 20.0, "{open} then {closed}");
        assert!(closing < open - 1.0 && closing > closed + 1.0, "{open}, {closing}, {closed}");

        click(&mut app, heading);
        wait(&mut app, Duration::from_millis(60));
        let opening = top_of(&mut app, "Text");
        assert!(opening > closed + 1.0 && opening < open - 1.0, "{closed}, {opening}, {open}");
        wait(&mut app, Duration::from_millis(400));
        assert_eq!(top_of(&mut app, "Text"), open);
    }

    #[test]
    fn a_long_name_among_the_wrapped_elements_keeps_clear_of_its_identity() {
        // The same rectangle as the row, so they share its line.
        let mut wrapped = element(2, 6, "RotationTransitionElement");
        wrapped.bounds = element(1, 4, "Row").bounds;
        let nodes = vec![element(0, 9, "App"), element(1, 4, "Row"), wrapped];
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        // `Row` and what it wraps, on the second line.
        click(&mut app, ROW_LINE);
        let wraps = (900.0, top_of(&mut app, "wraps") + 6.0);
        click(&mut app, wraps);
        wait(&mut app, Duration::from_millis(400));

        let texts = written(&mut app);
        let name = find(&texts, "RotationTransitionElement").expect("the whole name");
        let id = find(&texts, "#6").expect("its identity");
        // A 13px name of this length is over 150 wide.
        assert!((id.y - name.y).abs() < 6.0 && id.x - name.x > 180.0, "{name:?} {id:?}");
    }

    fn told(mut node: Node, properties: &[(&str, &str)]) -> Node {
        node.properties = properties.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        node
    }

    #[test]
    fn what_elements_say_of_themselves_is_listed_under_the_wrapper_that_said_it() {
        let mut wrapped = element(2, 6, "Inner");
        wrapped.bounds = element(1, 4, "Outer").bounds;
        let nodes = vec![
            element(0, 9, "App"),
            told(element(1, 4, "Outer"), &[("horizontal_alignment", "Center")]),
            told(wrapped, &[("padding", "4px")]),
        ];
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        assert!(find(&written(&mut app), "Properties").is_none());

        click(&mut app, ROW_LINE);
        let texts = written(&mut app);
        let at = |wanted| find(&texts, wanted).unwrap_or_else(|| panic!("no {wanted} in {texts:?}"));
        // The outer element's own first, then each wrapped one under its name.
        assert!(at("Properties").y < at("horizontal_alignment").y, "{texts:?}");
        assert!(at("horizontal_alignment").y < at("Inner").y && at("Inner").y < at("padding").y, "{texts:?}");
        assert!(at("Center").x >= at("horizontal_alignment").x + 150.0, "clear of its name: {texts:?}");
        assert_eq!(at("padding").x, at("horizontal_alignment").x);

        // A press chooses the line, which then says all of its value.
        click(&mut app, (900.0, at("padding").y + 6.0));
        let lit = written(&mut app);
        assert!(find(&lit, "4px").is_some(), "{lit:?}");

        // The heading folds it like the others.
        click(&mut app, (900.0, at("Properties").y + 6.0));
        wait(&mut app, Duration::from_millis(400));
        let folded = written(&mut app);
        assert!(find(&folded, "Properties").is_some(), "{folded:?}");
    }

    #[test]
    fn an_element_that_says_nothing_of_itself_has_no_properties_part() {
        let (_server, mut app) = inspecting(a_row_and_a_label());
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Label"));
        click(&mut app, LABEL_LINE);
        assert!(find(&written(&mut app), "Properties").is_none());
    }
}
