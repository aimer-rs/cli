//! The pane: what the keys do to it and how it is drawn.

use aimer_prendre::{Browser, InspectorEvent, InspectorRequest, InspectorWatch, Locate, RowItem, Tree};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};


/// The width from which the properties sit beside the tree instead of below it.
const SIDE_BY_SIDE: u16 = 90;
const DETAILS_WIDTH: u16 = 42;
const DETAILS_HEIGHT: u16 = 9;
const HINT: &str = "↑↓ move  ←→ fold  / search  p inspect  t all  u update";

/// An inspector in a terminal. It reads the app only while it is shown.
#[derive(Default)]
pub(crate) struct InspectorPane {
    browser: Browser,
    watch: Option<InspectorWatch>,
    /// Turned off by hand: stays off when shown.
    off: bool,
    /// The line the cursor is on, and the first one drawn.
    cursor: usize,
    scroll: usize,
    /// How many lines of the tree fit, as last drawn.
    page: usize,
    searching: bool,
    query: String,
    loaded: bool,
    error: Option<String>,
    /// The element the app was last asked to box.
    highlighted: Option<u64>,
    /// Whether the app's presses pick elements instead of acting on them.
    picking: bool,
    /// Picked in the app, but not in the tree yet.
    picked: Option<u64>,
}

impl InspectorPane {
    /// Starts reading the app, unless it already is or was turned off.
    pub(crate) fn show(&mut self, locate: impl FnOnce() -> Locate) {
        if self.watch.is_none() && !self.off {
            self.watch = Some(InspectorWatch::start(locate()));
        }
    }

    /// Lets go of the app, keeping what was browsed. The app takes away its
    /// box and its clicks back when the inspector leaves.
    pub(crate) fn hide(&mut self) {
        self.watch = None;
        self.highlighted = None;
        self.picking = false;
    }

    /// Turns the inspector off, or back on.
    pub(crate) fn toggle_off(&mut self) {
        self.off = !self.off;
        if self.off {
            self.hide();
        }
    }

    /// Takes in what has arrived since the last frame.
    pub(crate) fn poll(&mut self) {
        for seen in self.watch.as_ref().map(InspectorWatch::seen).unwrap_or_default() {
            self.take(seen);
        }
    }

    fn take(&mut self, seen: InspectorEvent) {
        match seen {
            // The terminal never asks for these.
            InspectorEvent::Frames(_) | InspectorEvent::NoFrames | InspectorEvent::Vitals(_) => {}
            InspectorEvent::Tree(result) => self.receive(result),
            InspectorEvent::Picking(picking) => self.picking = picking,
            InspectorEvent::Picked(element) => {
                // The app drew the box itself.
                self.highlighted = Some(element);
                if !self.reveal(element) {
                    self.picked = Some(element);
                    self.ask(InspectorRequest::Update);
                }
            }
        }
    }

    /// Puts the cursor on the line of `element`, if the tree has it.
    fn reveal(&mut self, element: u64) -> bool {
        let Some(line) = self.browser.reveal(element) else {
            return false;
        };
        self.cursor = line;
        self.searching = false;
        self.query = self.browser.query().to_owned();
        true
    }

    fn ask(&self, ask: InspectorRequest) {
        if let Some(watch) = &self.watch {
            watch.ask(ask);
        }
    }

    /// Has the app box `element`, unless it already does.
    fn highlight(&mut self, element: Option<u64>) {
        if element != self.highlighted {
            self.highlighted = element;
            self.ask(InspectorRequest::Highlight(element));
        }
    }

    fn pick(&mut self, picking: bool) {
        self.picking = picking;
        self.ask(InspectorRequest::Pick(picking));
    }

    fn receive(&mut self, result: Result<Tree, String>) {
        match result {
            Ok(tree) => {
                self.browser.set_tree(tree);
                self.loaded = true;
                self.error = None;
                if let Some(element) = self.picked.take() {
                    if self.reveal(element) {
                        return;
                    }
                }
                let items = self.browser.items();
                let selected = items.iter().position(|item| item.selected);
                self.move_to(selected.unwrap_or(self.cursor), &items);
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Acts on `key` and says whether it was the pane's to act on. While a search
    /// is being typed, letters are part of it.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) {
            return false;
        }
        if self.searching {
            match key.code {
                KeyCode::Char(typed) => {
                    self.query.push(typed);
                    self.search();
                    return true;
                }
                KeyCode::Backspace => {
                    self.query.pop();
                    self.search();
                    return true;
                }
                KeyCode::Enter => {
                    self.searching = false;
                    return true;
                }
                KeyCode::Tab => {
                    self.searching = false;
                    return false;
                }
                _ => {}
            }
        }
        let page = self.page.max(1) as isize;
        match key.code {
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::Home => self.move_by(isize::MIN / 2),
            KeyCode::End => self.move_by(isize::MAX / 2),
            KeyCode::Left => self.fold_or_climb(),
            KeyCode::Right => self.unfold_or_descend(),
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(id) = self.current().filter(|item| self.can_fold(item)).and_then(|item| item.id) {
                    self.browser.toggle(id);
                }
            }
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char('t') => {
                self.browser.set_show_offscreen(!self.browser.show_offscreen());
                self.move_by(0);
            }
            KeyCode::Char('p') => self.pick(!self.picking),
            KeyCode::Char('u') => self.ask(InspectorRequest::Update),
            KeyCode::Esc if self.searching || !self.query.is_empty() => {
                self.searching = false;
                self.query.clear();
                self.search();
            }
            KeyCode::Esc if self.highlighted.is_some() => self.highlight(None),
            _ => return false,
        }
        true
    }

    fn search(&mut self) {
        self.browser.set_query(&self.query);
        self.move_by(0);
    }

    fn current(&self) -> Option<RowItem> {
        self.browser.items().into_iter().nth(self.cursor)
    }

    /// Moves the cursor `by` lines, stopping at either end, and selects the line
    /// it lands on.
    pub(crate) fn move_by(&mut self, by: isize) {
        let items = self.browser.items();
        self.move_to(self.cursor.saturating_add_signed(by), &items);
        self.highlight(items.get(self.cursor).and_then(|item| item.id));
    }

    fn move_to(&mut self, line: usize, items: &[RowItem]) {
        self.cursor = line.min(items.len().saturating_sub(1));
        if let Some(id) = items.get(self.cursor).and_then(|item| item.id) {
            self.browser.select(id);
        }
    }

    /// Whether `item` can be opened and closed: a search shows every line that
    /// leads to a match, open.
    fn can_fold(&self, item: &RowItem) -> bool {
        item.has_children && self.query.is_empty()
    }

    fn fold_or_climb(&mut self) {
        let items = self.browser.items();
        let Some(item) = items.get(self.cursor) else {
            return;
        };
        if let Some(id) = item.id.filter(|_| self.can_fold(item) && !item.collapsed) {
            self.browser.toggle(id);
        } else if let Some(parent) = items[..self.cursor].iter().rposition(|above| above.level < item.level) {
            self.move_to(parent, &items);
            self.highlight(items[parent].id);
        }
    }

    fn unfold_or_descend(&mut self) {
        let Some(item) = self.current() else { return };
        match item.id {
            Some(id) if item.collapsed => self.browser.toggle(id),
            _ if item.has_children => self.move_by(1),
            _ => {}
        }
    }

    /// Draws the pane in `area`, inside a border of `style`.
    pub(crate) fn render(&mut self, frame: &mut Frame, area: Rect, style: Style) {
        let mut title = "Inspector".to_owned();
        if self.off {
            title.push_str(" [OFF]");
        } else if self.loaded {
            let (shown, total) = self.browser.counts();
            title.push_str(&format!(" · {shown} of {total} elements"));
        }
        if self.picking {
            title.push_str(" · clicks in the app select (p to use the app)");
        }
        if self.searching || !self.query.is_empty() {
            let caret = if self.searching { "▏" } else { "" };
            title.push_str(&format!(" · search: {}{caret}", self.query));
        }
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(style)
            .title(title)
            .title_bottom(HINT);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        let message = if self.off {
            Some("The inspector is off. Press F12 to turn it on.".to_owned())
        } else if !self.loaded {
            Some(self.error.clone().unwrap_or_else(|| "Reading the tree…".to_owned()))
        } else {
            None
        };
        if let Some(message) = message {
            frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: false }), inner);
            return;
        }

        // A tree that could not be read again is still shown, with why.
        let [problem, body] = split(
            inner,
            Direction::Vertical,
            [Constraint::Length(u16::from(self.error.is_some())), Constraint::Min(1)],
        );
        if let Some(error) = &self.error {
            frame.render_widget(Paragraph::new(error.as_str()).style(Style::default().fg(Color::Red)), problem);
        }
        let [tree, details] = if body.width >= SIDE_BY_SIDE {
            split(body, Direction::Horizontal, [Constraint::Min(1), Constraint::Length(DETAILS_WIDTH)])
        } else {
            split(body, Direction::Vertical, [Constraint::Min(1), Constraint::Length(DETAILS_HEIGHT)])
        };
        self.render_tree(frame, tree);
        self.render_details(frame, details, body.width >= SIDE_BY_SIDE);
    }

    fn render_tree(&mut self, frame: &mut Frame, area: Rect) {
        self.page = usize::from(area.height);
        let items = self.browser.items();
        self.cursor = self.cursor.min(items.len().saturating_sub(1));
        // As little scrolling as keeps the cursor in view.
        self.scroll = self
            .scroll
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(self.page));
        let lines: Vec<Line> = items
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(self.page)
            .map(|(index, item)| row(item, index == self.cursor))
            .collect();
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn render_details(&self, frame: &mut Frame, area: Rect, beside: bool) {
        let block = Block::default().borders(if beside { Borders::LEFT } else { Borders::TOP });
        let lines: Vec<Line> = self
            .browser
            .properties()
            .into_iter()
            .map(|(name, value)| {
                Line::from(vec![
                    Span::styled(format!("{name:<9}"), Style::default().fg(Color::DarkGray)),
                    Span::raw(value.replace('\n', " ")),
                ])
            })
            .collect();
        frame.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
    }
}

fn split(area: Rect, direction: Direction, constraints: [Constraint; 2]) -> [Rect; 2] {
    let areas = Layout::default().direction(direction).constraints(constraints).split(area);
    [areas[0], areas[1]]
}

fn row(item: &RowItem, selected: bool) -> Line<'static> {
    let marker = match (item.has_children, item.collapsed) {
        (false, _) => ' ',
        (true, true) => '▸',
        (true, false) => '▾',
    };
    let mut spans = vec![Span::raw(format!("{}{marker} {}", "  ".repeat(item.level), item.title))];
    if !item.text.is_empty() {
        spans.push(Span::styled(
            format!("  \"{}\"", item.text.replace('\n', " ")),
            Style::default().fg(Color::Green),
        ));
    }
    let line = Line::from(spans);
    if selected {
        line.style(Style::default().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use aimer_prendre::{Bounds, Node};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn node(depth: u32, id: u64, name: &str, width: f32) -> Node {
        Node {
            depth,
            id: Some(id),
            name: name.into(),
            bounds: Some(Bounds {
                x: 0.0,
                y: 0.0,
                width,
                height: 10.0,
            }),
            ..Node::default()
        }
    }

    /// App > [ Column > [ Save, Cancel ] ]
    fn tree() -> Tree {
        Tree {
            nodes: vec![
                node(0, 1, "App", 100.0),
                node(1, 2, "Column", 90.0),
                node(2, 3, "Save", 20.0),
                node(2, 4, "Cancel", 30.0),
            ],
        }
    }

    fn pane() -> InspectorPane {
        let mut pane = InspectorPane::default();
        pane.receive(Ok(tree()));
        pane
    }

    fn press(pane: &mut InspectorPane, code: KeyCode) -> bool {
        pane.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn drawn(pane: &mut InspectorPane) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 12)).unwrap();
        terminal
            .draw(|frame| pane.render(frame, frame.area(), Style::default()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn the_tree_and_the_properties_of_the_line_under_the_cursor_are_drawn() {
        let mut pane = pane();
        press(&mut pane, KeyCode::End);
        let screen = drawn(&mut pane);
        for text in ["4 of 4 elements", "▾ App", "Column", "Cancel", "Name     Cancel", "Path     App › Column"] {
            assert!(screen.contains(text), "{text:?} in {screen}");
        }
    }

    #[test]
    fn left_folds_and_then_climbs_and_right_unfolds() {
        let mut pane = pane();
        press(&mut pane, KeyCode::Down);
        press(&mut pane, KeyCode::Left);
        assert!(!drawn(&mut pane).contains("Cancel"), "folded");
        press(&mut pane, KeyCode::Right);
        assert!(drawn(&mut pane).contains("Cancel"));
        press(&mut pane, KeyCode::End);
        press(&mut pane, KeyCode::Left);
        assert_eq!(pane.current().unwrap().title, "Column", "a leaf's left goes to its parent");
    }

    #[test]
    fn letters_are_the_search_while_it_is_being_typed() {
        let mut pane = pane();
        assert!(!press(&mut pane, KeyCode::Char('q')), "not the pane's otherwise");
        press(&mut pane, KeyCode::Char('/'));
        for typed in "save".chars() {
            assert!(press(&mut pane, KeyCode::Char(typed)));
        }
        let screen = drawn(&mut pane);
        assert!(screen.contains("search: save") && !screen.contains("Cancel"), "{screen}");
        press(&mut pane, KeyCode::Esc);
        assert!(drawn(&mut pane).contains("Cancel"));
    }

    #[test]
    fn during_a_search_left_climbs_since_nothing_can_be_folded() {
        let mut pane = pane();
        press(&mut pane, KeyCode::Char('/'));
        press(&mut pane, KeyCode::Char('a'));
        press(&mut pane, KeyCode::Enter);
        press(&mut pane, KeyCode::Down);
        press(&mut pane, KeyCode::Left);
        assert_eq!(pane.cursor, 0, "to the parent, past a line that has children");
        press(&mut pane, KeyCode::Enter);
        press(&mut pane, KeyCode::Esc);
        assert!(drawn(&mut pane).contains("Cancel"), "nothing was folded out of sight");
    }

    #[test]
    fn a_reading_that_fails_keeps_the_tree_and_says_why() {
        let mut pane = pane();
        pane.receive(Err("the app went away".to_owned()));
        let screen = drawn(&mut pane);
        assert!(screen.contains("the app went away") && screen.contains("Column"), "{screen}");
    }

    #[test]
    fn the_app_boxes_the_line_the_cursor_is_moved_to() {
        let mut pane = pane();
        assert_eq!(pane.highlighted, None, "reading a tree draws nothing in the app");
        press(&mut pane, KeyCode::Down);
        assert_eq!(pane.highlighted, Some(2));
        press(&mut pane, KeyCode::End);
        assert_eq!(pane.highlighted, Some(4));
        assert!(press(&mut pane, KeyCode::Esc));
        assert_eq!(pane.highlighted, None);
        assert!(!press(&mut pane, KeyCode::Esc), "with nothing to drop it is not the pane's");
    }

    #[test]
    fn p_switches_the_apps_clicks_between_selecting_and_using_it() {
        let mut pane = pane();
        // What the app says once an inspector is connected.
        pane.take(InspectorEvent::Picking(true));
        assert!(drawn(&mut pane).contains("clicks in the app select"));
        assert!(!press(&mut pane, KeyCode::Esc), "escape leaves the switch alone");
        assert!(pane.picking);

        press(&mut pane, KeyCode::Char('p'));
        assert!(!pane.picking);
        assert!(!drawn(&mut pane).contains("clicks in the app select"));
        press(&mut pane, KeyCode::Char('p'));
        assert!(pane.picking);
    }

    #[test]
    fn what_is_picked_in_the_app_is_opened_up_to_and_the_cursor_goes_there() {
        let mut pane = pane();
        press(&mut pane, KeyCode::Down);
        press(&mut pane, KeyCode::Left);
        pane.take(InspectorEvent::Picking(true));

        pane.take(InspectorEvent::Picked(4));

        assert_eq!(pane.current().unwrap().title, "Cancel");
        assert!(pane.picking, "the next click selects too");
        assert_eq!(pane.highlighted, Some(4), "the app boxed it itself");
    }

    #[test]
    fn a_pick_newer_than_the_tree_is_shown_when_the_tree_is_read() {
        let mut pane = InspectorPane::default();
        pane.take(InspectorEvent::Picked(3));
        pane.receive(Ok(tree()));
        assert_eq!(pane.current().unwrap().title, "Save");
    }

    #[test]
    fn turned_off_it_says_how_to_turn_it_on_and_reads_nothing() {
        let mut pane = InspectorPane::default();
        pane.toggle_off();
        pane.show(|| panic!("nothing is read while it is off"));
        assert!(drawn(&mut pane).contains("Press F12"));
    }
}
