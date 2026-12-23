//! The window: the tools down the left side, and the one that is open. The
//! inspector is a toolbar, the tree beside the selected element's properties,
//! and the way to that element along the bottom.

use std::cell::Cell;
use std::thread;
use std::time::Duration;

use aimer::input::TextEditingController;
use aimer::macros::StatefulWidget;
use aimer::screen::MediaQuery;
use aimer::style::*;
use aimer::venus::{spawn_blocking, spawn_local};
use aimer::*;
use aimer_prendre::{
    Browser, Endpoint, InspectorEvent, InspectorListener, InspectorRequest, InspectorWatch,
};

use crate::breadcrumb::breadcrumb;
use crate::details::{DetailsView, Part, details};
use crate::endpoint;
use crate::logs::{Logs, logs};
use crate::hint::{Hint, hint, under_hint};
use crate::performance::{Performance, performance};
use crate::pipe;
use crate::rail::{self, Tab, rail};
use crate::resources::{Resources, about, resources};
use crate::splitter::{self, splitter};
use crate::theme::*;
use crate::toolbar::toolbar;
use crate::tree_pane::{ROW_HEIGHT, UNFOLD, Unfold, indent_of, tree_pane};

/// How wide the properties start, and how narrow and wide they can be made.
const DETAILS_WIDTH: f32 = 340.0;
const DETAILS_NARROWEST: f32 = 220.0;
/// What the tree keeps however wide the properties are made.
const TREE_NARROWEST: f32 = 260.0;
/// How many lines are left above a picked one that is scrolled to.
const LINES_ABOVE: usize = 8;
/// How much further to the left a reshaped tree stays than a picked line, so the
/// lines above the selected one can still be read.
const KEPT_LEFT: f32 = 220.0;
/// Long enough for the rebuild that adds lines to the list to have happened.
const SETTLE: Duration = Duration::from_millis(60);

/// The inspector, connected to `endpoint` if there is one.
#[derive(StatefulWidget)]
pub struct Inspector {
    pub endpoint: Option<Endpoint>,
}

pub struct InspectorState {
    pub browser: Browser,
    pub endpoint: Option<Endpoint>,
    pub address: TextEditingController,
    pub search: TextEditingController,
    scroll: ScrollController,
    status: String,
    pub loading: bool,
    /// Follows the app, and holds the inspector's connection to it.
    watch: Option<InspectorWatch>,
    /// The element the app was last asked to box.
    highlighted: Option<u64>,
    /// The element whose line the pointer is on, boxed meanwhile. Kept where
    /// changing it builds nothing again.
    pointed: Cell<Option<u64>>,
    /// Whether the app's presses pick elements instead of acting on them.
    pub picking: bool,
    /// Picked in the app, but not in the tree yet.
    picked: Option<u64>,
    /// The line to bring into view once the list has it, and how far in it is.
    scroll_to: Cell<Option<(usize, f32)>>,
    /// The tree's scrolling to the side.
    sideways: ScrollController,
    /// The line being opened or closed.
    unfold: Option<Unfold>,
    details_width: f32,
    /// Whether the properties are shown at all.
    pub details_open: bool,
    /// What the pointer rests on.
    pub hint: Hint,
    /// Where the separator was taken hold of, and the width then.
    grabbed: Option<(f32, f32)>,
    /// What is open and chosen in the properties.
    details: DetailsView,
    /// The tool that is open.
    tab: Tab,
    /// Whether presses picked when the inspector was left.
    picking_before: bool,
    pub performance: Performance,
    pub resources: Resources,
    pub logs: Logs,
    /// Ends the wait for log lines with the window.
    listening: Option<pipe::Listening>,
}

impl InspectorState {
    /// Follows the app at `endpoint`, or wherever it was started again.
    fn follow(&mut self, endpoint: Endpoint) -> InspectorListener {
        self.loading = true;
        self.status.clear();
        self.endpoint = Some(endpoint.clone());
        let watch = InspectorWatch::start(Box::new(move || {
            Ok(endpoint::latest().unwrap_or_else(|| endpoint.clone()))
        }));
        let listener = watch.listener();
        self.watch = Some(watch);
        listener
    }

    fn take(&mut self, event: InspectorEvent) {
        match event {
            InspectorEvent::Tree(Ok(tree)) => {
                self.loading = false;
                self.status.clear();
                self.browser.set_tree(tree);
                if let Some(element) = self.picked.take() {
                    self.reveal(element);
                }
            }
            InspectorEvent::Tree(Err(error)) => {
                self.loading = false;
                self.status = error;
            }
            // The app starts picking whenever it is connected to, which would
            // keep it from being used while it is measured.
            InspectorEvent::Picking(true) if self.tab != Tab::Inspector => self.pick(false),
            InspectorEvent::Picking(picking) => self.picking = picking,
            InspectorEvent::Frames(frames) => self.performance.take(frames),
            InspectorEvent::Vitals(vitals) => self.resources.take(vitals),
            InspectorEvent::NoFrames => self.performance.cannot(),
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

    /// Selects `element` and has its line scrolled to, if the tree has it.
    fn reveal(&mut self, element: u64) -> bool {
        let Some(line) = self.browser.reveal(element) else {
            return false;
        };
        if self.browser.query().is_empty() {
            self.search.clear();
        }
        let level = self.browser.items().get(line).map_or(0, |item| item.level);
        self.scroll_to.set(Some((line, indent_of(level))));
        true
    }

    pub fn ask(&self, request: InspectorRequest) {
        if let Some(watch) = &self.watch {
            watch.ask(request);
        }
    }

    /// Selects `element` and has the app box it; choosing it again takes the
    /// box away.
    pub fn choose(&mut self, element: u64) {
        self.browser.select(element);
        self.highlighted = Some(element).filter(|_| self.highlighted != Some(element));
        self.ask(InspectorRequest::Highlight(
            self.pointed.get().or(self.highlighted),
        ));
    }

    /// Has the app box `element` while the pointer is on its line.
    pub fn point_at(&self, element: u64) {
        self.pointed.set(Some(element));
        self.ask(InspectorRequest::Highlight(Some(element)));
    }

    /// Gives the chosen element its box back, if the pointer has not gone on to
    /// another line.
    pub fn point_away(&self, element: u64) {
        if self.pointed.get() == Some(element) {
            self.pointed.set(None);
            self.ask(InspectorRequest::Highlight(self.highlighted));
        }
    }

    /// Opens a closed line of the tree, or closes an open one.
    fn toggle(&mut self, element: u64) {
        let before = self.browser.items();
        let Some(at) = before.iter().position(|item| item.id == Some(element)) else {
            return;
        };
        let opening = before[at].collapsed;
        self.browser.toggle(element);
        let open = if opening {
            self.browser.items()
        } else {
            before
        };
        self.unfold = Unfold::start(&open, at, opening);
    }

    fn finish_unfold(&mut self) {
        // A line toggled since has its own time to run.
        if self.unfold.as_ref().is_some_and(Unfold::is_over) {
            self.unfold = None;
        }
    }

    /// Has the selected line scrolled to, if it is listed.
    fn keep_selected_in_view(&self) {
        let items = self.browser.items();
        if let Some(line) = items.iter().position(|item| item.selected) {
            self.scroll_to.set(Some((line, indent_of(items[line].level) - KEPT_LEFT)));
        }
    }

    /// Takes hold of the separator at `x`, at the width shown.
    pub fn grab_splitter(&mut self, x: f32) {
        self.grabbed = Some((x, self.details_width));
    }

    /// Moves the separator taken hold of to `x`.
    pub fn drag_splitter(&mut self, x: f32) {
        if let Some((from, width)) = self.grabbed {
            self.details_width = (width + from - x).max(DETAILS_NARROWEST);
        }
    }

    /// Opens or closes a part of the properties.
    pub fn toggle_part(&mut self, part: Part) {
        self.details.toggle(part);
    }

    /// Chooses a line of the properties, and opens or closes one with parts.
    pub fn choose_property(&mut self, key: String, has_parts: bool) {
        self.details.chosen = Some(key);
        if has_parts {
            self.details.toggle(Part::Wraps);
        }
    }

    /// Opens `tab`. The app is asked only for what is looked at, and has its
    /// presses back away from the inspector.
    pub fn open(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        let left = std::mem::replace(&mut self.tab, tab);
        self.hint = Hint::default();
        if left == Tab::Inspector {
            self.picking_before = self.picking;
            self.highlighted = None;
            self.pointed.set(None);
            self.ask(InspectorRequest::Highlight(None));
        }
        if left == Tab::Inspector || tab == Tab::Inspector {
            self.pick(tab == Tab::Inspector && self.picking_before);
        }
        let costs = |tab| matches!(tab, Tab::Resources | Tab::App);
        for (was, is, request) in [
            (left == Tab::Performance, tab == Tab::Performance, InspectorRequest::Frames as fn(bool) -> _),
            (costs(left), costs(tab), InspectorRequest::Vitals),
        ] {
            if was != is {
                self.ask(request(is));
            }
        }
        if costs(left) && !costs(tab) {
            self.resources.rest();
        }
    }

    pub fn pick(&mut self, picking: bool) {
        self.picking = picking;
        self.ask(InspectorRequest::Pick(picking));
    }
}

/// Takes in what the watch behind `listener` sees, for as long as it lives.
fn listen(updater: StateUpdater<InspectorState>, listener: InspectorListener) {
    spawn_local(async move {
        loop {
            let waiting = listener.clone();
            let Some(work) = spawn_blocking(move || waiting.next()) else {
                return;
            };
            let events = work.await;
            if events.is_empty() {
                return;
            }
            let picked = events
                .iter()
                .any(|event| !matches!(event, InspectorEvent::Picking(_)));
            updater.set_state(move |state| events.into_iter().for_each(|event| state.take(event)));
            if picked {
                scroll_to_line(updater).await;
            }
        }
    });
}

/// Takes in the run session's log lines, for as long as the window is open.
fn listen_to_logs(updater: StateUpdater<InspectorState>) {
    spawn_local(async move {
        while let Some(work) = spawn_blocking(pipe::wait) {
            let entries = work.await;
            if entries.is_empty() {
                return;
            }
            updater.set_state(move |state| state.logs.take(entries));
        }
    });
}

/// Brings the line marked by [`InspectorState::reveal`] into view, once the list
/// holds it.
async fn scroll_to_line(updater: StateUpdater<InspectorState>) {
    let Some(settle) = spawn_blocking(|| thread::sleep(SETTLE)) else {
        return;
    };
    settle.await;
    let state = updater.read_state();
    if let Some((line, indent)) = state.scroll_to.take() {
        let top = line.saturating_sub(LINES_ABOVE) as f32 * ROW_HEIGHT;
        state.scroll.jump_to(Vec2d { x: 0.0, y: top });
        state.sideways.jump_to(Vec2d {
            x: (indent - 80.0).max(0.0),
            y: 0.0,
        });
    }
}

/// Opens or closes the line of `element`, over a moment.
pub fn toggle_line(updater: StateUpdater<InspectorState>, element: u64) {
    updater.set_state(move |state| state.toggle(element));
    spawn_local(async move {
        // A little longer than it takes, so the last step has been drawn.
        if let Some(moved) = spawn_blocking(|| thread::sleep(UNFOLD + SETTLE)) {
            moved.await;
            updater.set_state(InspectorState::finish_unfold);
        }
    });
}

/// Changes the shape of the whole tree with `change`, and keeps the selected
/// line in view.
pub fn reshape(updater: StateUpdater<InspectorState>, change: impl FnOnce(&mut Browser) + 'static) {
    updater.set_state(move |state| {
        // What was opening or closing may not be listed any more.
        state.unfold = None;
        change(&mut state.browser);
        state.keep_selected_in_view();
    });
    spawn_local(scroll_to_line(updater));
}

/// Selects `element`, has the app box it, and scrolls the tree to it.
pub fn go_to(updater: StateUpdater<InspectorState>, element: u64) {
    updater.set_state(move |state| {
        state.highlighted = Some(element);
        state.ask(InspectorRequest::Highlight(Some(element)));
        state.reveal(element);
    });
    spawn_local(scroll_to_line(updater));
}

pub fn connect(updater: StateUpdater<InspectorState>) {
    let text = updater.read_state().address.value().text().into_owned();
    match endpoint::parse(&text) {
        Some(endpoint) => updater.set_state(move |state| {
            let listener = state.follow(endpoint);
            listen(updater, listener);
        }),
        None => updater.set_state(|state| {
            state.status =
                "That is not an endpoint: paste the app's `listening, endpoint is` line."
                    .to_owned();
        }),
    }
}

impl State<Inspector> for InspectorState {
    fn create(widget: Inspector) -> Self {
        Self {
            browser: Browser::default(),
            loading: false,
            endpoint: widget.endpoint,
            address: TextEditingController::new(),
            search: TextEditingController::new(),
            scroll: ScrollController::new(),
            status: String::new(),
            watch: None,
            highlighted: None,
            pointed: Cell::new(None),
            picking: false,
            picked: None,
            scroll_to: Cell::new(None),
            sideways: ScrollController::new(),
            unfold: None,
            details_width: DETAILS_WIDTH,
            details_open: true,
            hint: Hint::default(),
            grabbed: None,
            details: DetailsView::default(),
            tab: Tab::default(),
            picking_before: false,
            performance: Performance::default(),
            resources: Resources::default(),
            logs: Logs::default(),
            listening: None,
        }
    }

    fn on_mount(&mut self, updater: StateUpdater<Self>) {
        if pipe::is_linked() {
            self.listening = Some(pipe::Listening::start());
            listen_to_logs(updater);
        }
        if let Some(endpoint) = self.endpoint.clone() {
            let listener = self.follow(endpoint);
            listen(updater, listener);
        }
    }

    fn build(this: StateView<Self>, ctx: &BuildContext) -> impl Widget {
        let updater = this.updater();
        let crumbs = this.browser.breadcrumb();
        let window_width = MediaQuery::of(ctx).size.width - rail::WIDTH;
        let details_width = this
            .details_width
            .min(window_width - TREE_NARROWEST)
            .max(DETAILS_NARROWEST);
        let body = if this.endpoint.is_none() {
            message("Paste the app's `aimer_prendre: listening, endpoint is ...` line above and press Connect.").boxed()
        } else {
            let beside = if this.details_open {
                details_width + splitter::WIDTH
            } else {
                0.0
            };
            let tree = tree_pane(
                this.browser.items(),
                this.unfold.as_ref(),
                window_width - beside,
                this.scroll.clone(),
                this.sideways.clone(),
                updater,
            );
            let mut panes = vec![Expanded::new().child(tree).boxed()];
            if this.details_open {
                panes.push(splitter(updater).boxed());
                panes.push(
                    details(
                        this.browser.selection(),
                        &this.details,
                        details_width,
                        updater,
                    )
                    .boxed(),
                );
            }
            Row::new().children(panes).boxed()
        };
        let tool = match this.tab {
            Tab::Performance if this.endpoint.is_some() => Column::new().children(vec![
                trouble(&this).boxed(),
                Expanded::new().child(performance(&this.performance, window_width, updater)).boxed(),
            ]),
            Tab::Resources if this.endpoint.is_some() => Column::new().children(vec![
                trouble(&this).boxed(),
                Expanded::new().child(resources(&this.resources, window_width, updater)).boxed(),
            ]),
            Tab::App if this.endpoint.is_some() => {
                Column::new().children(vec![trouble(&this).boxed(), Expanded::new().child(about(&this.resources)).boxed()])
            }
            Tab::Logs => Column::new().children(vec![Expanded::new().child(logs(&this.logs, updater)).boxed()]),
            _ => Column::new().children(vec![
                toolbar(&this, updater).boxed(),
                trouble(&this).boxed(),
                Expanded::new().child(body).boxed(),
                breadcrumb(&crumbs, &this, window_width, updater).boxed(),
            ]),
        };
        let window = Container::new()
            .color(TREE)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .child(Row::new().children(vec![rail(this.tab, updater).boxed(), Expanded::new().child(tool).boxed()]));
        under_hint(window, hint(&this))
    }
}

fn message(text: &str) -> impl Widget + use<> {
    Container::new()
        .padding(LayoutSpacing::all(16))
        .child(paragraph(text, MUTED))
}

/// What went wrong, on a line of its own; no room is taken while nothing has.
fn trouble(state: &InspectorState) -> impl Widget + use<> {
    let height = if state.status.is_empty() { 0.0 } else { 20.0 };
    Container::new()
        .height(height)
        .padding(LayoutSpacing::horizontal(10))
        .child(label(state.status.clone(), MUTED))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use aimer::quiver::winit::dpi::PhysicalSize;
    use aimer::quiver::{AimerApp, HeadlessAimerApp, HeadlessOptions};
    use aimer_platform::{AimerNativePlatformEvent, inspect};
    use aimer_prendre::{Command, Config, Node, Server, Tree};

    use super::*;

    pub(crate) fn send<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, command: Command) {
        app.send_user_event(command.into_platform_event().expect("an input event"));
        app.render_frame();
    }

    pub(crate) fn click<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, at: (f32, f32)) {
        for line in ["down", "up"] {
            send(
                app,
                format!("{line} {} {}", at.0, at.1)
                    .parse()
                    .expect("a command"),
            );
        }
    }

    /// The toolbar's buttons, in a window 1100 wide.
    const INSPECT: (f32, f32) = (963.0, 23.0);
    const PANEL: (f32, f32) = (1077.0, 23.0);
    /// The count, at the right end of the bar along the bottom.
    const COUNT: (f32, f32) = (1080.0, 746.0);

    /// The texts on the inspector's own screen, read the way it reads another's.
    pub(crate) fn shown<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>) -> Vec<String> {
        let reply = inspect::request();
        app.send_user_event(AimerNativePlatformEvent::InspectRequested);
        app.render_frame();
        let tree = reply
            .try_recv()
            .expect("answered by the frame")
            .expect("a tree");
        tree.nodes
            .iter()
            .filter_map(|node| node.label.clone())
            .collect()
    }

    #[test]
    fn pasting_an_endpoint_and_connecting_shows_that_apps_tree() {
        let other = Tree {
            nodes: vec![Node {
                id: Some(1),
                name: "OtherApp".into(),
                ..Node::default()
            }],
        };
        let server = Server::start_with_sources(
            Config::new(),
            |_| true,
            |_| {},
            || Err(aimer_capture::CaptureError::Unsupported),
            move || Ok(Arc::new(other.clone())),
        )
        .expect("a stand-in app");
        let mut app = AimerApp::start_headless_with(
            Inspector { endpoint: None },
            HeadlessOptions {
                size: PhysicalSize::new(1100, 760),
                scale_factor: 1.0,
            },
        );
        app.render_frame();

        click(&mut app, (400.0, 23.0));
        send(&mut app, Command::Text(server.endpoint().to_string()));
        click(&mut app, (1032.0, 23.0));

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut texts = shown(&mut app);
        while !texts.iter().any(|text| text == "OtherApp") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            app.render_frame();
            texts = shown(&mut app);
        }
        assert!(texts.iter().any(|text| text == "OtherApp"), "{texts:?}");
    }

    /// Draws until `done` likes what the inspector shows, and returns that.
    pub(crate) fn shown_until<W: Widget + 'static>(
        app: &mut HeadlessAimerApp<W>,
        done: impl Fn(&[String]) -> bool,
    ) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.render_frame();
            let texts = shown(app);
            if done(&texts) {
                return texts;
            }
            assert!(Instant::now() < deadline, "{texts:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn an_element_picked_in_the_app_is_selected_and_described() {
        let node = |depth, id, name: &str| Node {
            depth,
            id: Some(id),
            name: name.into(),
            bounds: Some(aimer_prendre::Bounds {
                x: 0.0,
                y: 0.0,
                width: 10.0 * id as f32,
                height: 10.0,
            }),
            ..Node::default()
        };
        let mut target = node(2, 5, "Target");
        target.label = Some("Save".into());
        let other = Tree {
            nodes: vec![node(0, 7, "OtherApp"), node(1, 6, "Panel"), target],
        };
        let server = Server::start_with_sources(
            Config::new(),
            |_| true,
            |_| {},
            || Err(aimer_capture::CaptureError::Unsupported),
            move || Ok(Arc::new(other.clone())),
        )
        .expect("a stand-in app");
        let mut app = AimerApp::start_headless_with(
            Inspector {
                endpoint: Some(server.endpoint().clone()),
            },
            HeadlessOptions {
                size: PhysicalSize::new(1100, 760),
                scale_factor: 1.0,
            },
        );
        // What the app does when an inspector connects.
        inspect::set_watched(true);
        app.render_frame();
        shown_until(&mut app, |texts| {
            texts.iter().any(|text| text == "OtherApp")
        });

        // What the app does when its person clicks an element.
        inspect::record_pick(5);
        let has = |texts: &[String], wanted: &str| texts.iter().any(|text| text == wanted);
        let texts = shown_until(&mut app, |texts| has(texts, "50px"));
        for wanted in [
            "width",
            "height",
            "Element",
            "type",
            "Text",
            "Save",
        ] {
            assert!(has(&texts, wanted), "no {wanted} in {texts:?}");
        }
        // The way to it, along the bottom: two steps below the root.
        assert_eq!(
            texts.iter().filter(|text| *text == "›").count(),
            2,
            "{texts:?}"
        );
        assert!(inspect::is_picking(), "the next click selects too");

        // What Esc in the app does.
        inspect::set_picking(false);
        let picking = |texts: &[String]| {
            texts
                .iter()
                .any(|text| text.starts_with("Clicks in the app select"))
        };
        send(
            &mut app,
            format!("move {} {}", COUNT.0, COUNT.1)
                .parse()
                .expect("a command"),
        );
        shown_until(&mut app, |texts| {
            has(texts, "3 of 3 elements") && !picking(texts)
        });

        // The first crumb, the root, at the left end of the bottom bar.
        click(&mut app, (75.0, 746.0));
        shown_until(&mut app, |texts| has(texts, "70px"));

        // The inspect switch, the first of the four buttons. This window and the
        // app share a process here, so it can be clicked only while it is off.
        click(&mut app, INSPECT);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !inspect::is_picking() {
            assert!(Instant::now() < deadline, "the app was not asked to pick");
            std::thread::sleep(Duration::from_millis(10));
        }
        inspect::set_watched(false);
    }

    /// A connected inspector over an app whose tree is `nodes`.
    pub(crate) fn inspecting(nodes: Vec<Node>) -> (Server, HeadlessAimerApp<impl Widget + 'static>) {
        let tree = Tree { nodes };
        let server = Server::start_with_sources(
            Config::new(),
            |_| true,
            |_| {},
            || Err(aimer_capture::CaptureError::Unsupported),
            move || Ok(Arc::new(tree.clone())),
        )
        .expect("a stand-in app");
        let mut app = AimerApp::start_headless_with(
            Inspector {
                endpoint: Some(server.endpoint().clone()),
            },
            HeadlessOptions {
                size: PhysicalSize::new(1100, 760),
                scale_factor: 1.0,
            },
        );
        app.render_frame();
        (server, app)
    }

    /// An element as wide as its identity, so that no two share a line.
    pub(crate) fn element(depth: u32, id: u64, name: &str) -> Node {
        Node {
            depth,
            id: Some(id),
            name: name.into(),
            bounds: Some(aimer_prendre::Bounds {
                x: 0.0,
                y: 0.0,
                width: id as f32,
                height: 10.0,
            }),
            ..Node::default()
        }
    }

    /// The left edge of the text `wanted` on the inspector's screen.
    fn left_of<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, wanted: &str) -> f32 {
        let reply = inspect::request();
        app.send_user_event(AimerNativePlatformEvent::InspectRequested);
        app.render_frame();
        let tree = reply
            .try_recv()
            .expect("answered by the frame")
            .expect("a tree");
        let node = tree
            .nodes
            .iter()
            .find(|node| node.label.as_deref() == Some(wanted));
        node.and_then(|node| node.bounds)
            .unwrap_or_else(|| panic!("{wanted} is not on screen"))
            .x
    }

    /// Lets `time` pass, drawing as a window would.
    pub(crate) fn wait<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            app.render_frame();
        }
    }

    fn drag<W: Widget + 'static>(app: &mut HeadlessAimerApp<W>, from: f32, to: f32) {
        for line in [
            format!("down {from} 400"),
            format!("move {} 400", from + (to - from) / 4.0),
            format!("move {to} 400"),
            format!("up {to} 400"),
        ] {
            send(app, line.parse().expect("a command"));
        }
    }

    #[test]
    fn dragging_the_separator_resizes_the_properties_between_limits() {
        const HINT: &str = "Select an element to see its properties.";
        let (_server, mut app) = inspecting(vec![element(0, 9, "App")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        // 340 of properties at the right, its text 28 in; the separator before it.
        assert_eq!(left_of(&mut app, HINT), 788.0);

        drag(&mut app, 756.0, 656.0);
        assert_eq!(left_of(&mut app, HINT), 688.0, "a hundred wider");

        drag(&mut app, 656.0, 1090.0);
        assert_eq!(
            left_of(&mut app, HINT),
            1100.0 - 220.0 + 28.0,
            "no narrower than it can be read"
        );
    }

    #[test]
    fn a_tree_wider_than_its_pane_scrolls_sideways() {
        let long = "VeryLongElementName".repeat(8);
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, &long)]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let before = left_of(&mut app, "App");

        send(&mut app, "move 300 400".parse().expect("a command"));
        send(&mut app, "scroll -100 0".parse().expect("a command"));
        wait(&mut app, Duration::from_millis(400));

        assert!(
            left_of(&mut app, "App") < before - 50.0,
            "{} from {before}",
            left_of(&mut app, "App")
        );
    }

    #[test]
    fn a_line_closes_and_opens_over_a_moment() {
        let (_server, mut app) = inspecting(vec![
            element(0, 9, "App"),
            element(1, 8, "Panel"),
            element(2, 7, "Target"),
        ]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "Target"));
        let has = |app: &mut HeadlessAimerApp<_>, wanted: &str| {
            shown(app).iter().any(|text| text == wanted)
        };
        // The chevron of the first line.
        let chevron = (59.0, 58.0);

        click(&mut app, chevron);
        app.render_frame();
        assert!(has(&mut app, "Panel"), "still there while it closes");
        wait(&mut app, Duration::from_millis(500));
        assert!(!has(&mut app, "Panel"));

        click(&mut app, chevron);
        wait(&mut app, Duration::from_millis(500));
        assert!(has(&mut app, "Panel") && has(&mut app, "Target"));
    }

    #[test]
    fn opening_a_line_over_hundreds_builds_only_what_can_be_seen() {
        let mut nodes = vec![element(0, 1000, "App")];
        nodes.extend((1..=500).map(|id| element(1, id, "Leaf")));
        let (_server, mut app) = inspecting(nodes);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let leaves = |app: &mut HeadlessAimerApp<_>| {
            shown(app).iter().filter(|text| *text == "Leaf").count()
        };

        for moment in [30, 500, 30] {
            if moment == 30 {
                click(&mut app, (59.0, 58.0));
            }
            wait(&mut app, Duration::from_millis(moment));
            assert!(leaves(&mut app) < 100, "{} built", leaves(&mut app));
        }
    }

    #[test]
    fn a_button_says_what_it_does_while_the_pointer_rests_on_it() {
        const HINT: &str = "Hide properties";
        let (_server, mut app) = inspecting(vec![element(0, 9, "App")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let says = |app: &mut HeadlessAimerApp<_>| shown(app).iter().any(|text| text == HINT);

        send(
            &mut app,
            format!("move {} {}", PANEL.0, PANEL.1)
                .parse()
                .expect("a command"),
        );
        assert!(!says(&mut app), "not the moment it arrives");
        wait(&mut app, Duration::from_millis(700));
        assert!(says(&mut app));
        assert!(
            left_of(&mut app, HINT) + 100.0 < 1100.0,
            "inside the window"
        );

        send(&mut app, "move 300 400".parse().expect("a command"));
        app.render_frame();
        assert!(!says(&mut app));
        wait(&mut app, Duration::from_millis(700));
        assert!(!says(&mut app), "nor later");
    }

    #[test]
    fn the_side_panel_button_hides_the_properties_and_brings_them_back() {
        const EMPTY: &str = "Select an element to see its properties.";
        let long = "VeryLongElementName".repeat(8);
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, &long)]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let has = |app: &mut HeadlessAimerApp<_>| shown(app).iter().any(|text| text == EMPTY);
        assert!(has(&mut app));

        click(&mut app, PANEL);
        app.render_frame();
        assert!(!has(&mut app), "hidden");
        // The tree has its room: a press where the panel was lands on a line.
        click(&mut app, (1000.0, 82.0));
        shown_until(&mut app, |texts| {
            texts.iter().any(|text| text.ends_with('›'))
        });

        click(&mut app, PANEL);
        app.render_frame();
        assert!(
            shown(&mut app)
                .iter()
                .any(|text| text == "Element" || text == EMPTY),
            "back"
        );
    }

    #[test]
    fn the_count_ends_the_bar_along_the_bottom_and_says_more_on_hover() {
        const SENTENCE: &str = "2 of 2 elements";
        let (_server, mut app) = inspecting(vec![element(0, 9, "App"), element(1, 8, "Panel")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "2/2"));
        let says = |app: &mut HeadlessAimerApp<_>| shown(app).iter().any(|text| text == SENTENCE);
        assert!(left_of(&mut app, "2/2") > 1000.0, "at the right");
        assert!(!says(&mut app));

        send(
            &mut app,
            format!("move {} {}", COUNT.0, COUNT.1)
                .parse()
                .expect("a command"),
        );
        wait(&mut app, Duration::from_millis(700));
        assert!(says(&mut app));
        assert!(
            left_of(&mut app, SENTENCE) + 100.0 < 1100.0,
            "inside the window"
        );

        send(&mut app, "move 300 400".parse().expect("a command"));
        app.render_frame();
        assert!(!says(&mut app));
    }

    #[test]
    fn what_went_wrong_is_written_out() {
        // Nothing listens there.
        let endpoint = endpoint::parse("127.0.0.1:1 abcd").expect("an endpoint");
        let mut app = AimerApp::start_headless_with(
            Inspector {
                endpoint: Some(endpoint),
            },
            HeadlessOptions {
                size: PhysicalSize::new(1100, 760),
                scale_factor: 1.0,
            },
        );
        app.render_frame();
        let known = [
            "Search names and text",
            "Select an element to see its properties.",
            "Reading…",
        ];
        shown_until(&mut app, |texts| {
            texts.iter().any(|text| !known.contains(&text.as_str()))
        });
    }

    #[test]
    fn the_performance_tab_times_the_app_and_gives_it_its_presses_back() {
        use aimer_platform::frames;
        let (_server, mut app) = inspecting(vec![element(0, 9, "App")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        inspect::set_picking(true);
        wait(&mut app, Duration::from_millis(600));
        assert!(!frames::is_recording());

        // The window and the app share a process, so its own presses pick here
        // unless it is told of the tab directly.
        inspect::set_picking(false);
        click(&mut app, (22.0, 60.0));
        // It times its own frames, being the app as well.
        let texts = shown_until(&mut app, |texts| texts.iter().any(|text| text == "Slowest frames"));
        for wanted in ["Rebuild", "Sync", "Draw", "Record", "16.7 ms (60 Hz)", "On screen", "GPU, average"] {
            assert!(texts.iter().any(|text| text == wanted), "no {wanted} in {texts:?}");
        }
        assert!(frames::is_recording() && !inspect::is_picking());

        click(&mut app, (22.0, 22.0));
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let deadline = Instant::now() + Duration::from_secs(10);
        while frames::is_recording() {
            assert!(Instant::now() < deadline, "the app still times its frames");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_resources_and_app_tabs_show_what_the_app_says_of_itself() {
        let (_server, mut app) = inspecting(vec![element(0, 9, "App")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        click(&mut app, (22.0, 98.0));
        shown_until(&mut app, |texts| {
            texts.iter().any(|text| text == "Memory, resident") && texts.iter().any(|text| text.ends_with("% now"))
        });

        click(&mut app, (22.0, 174.0));
        let process = std::process::id().to_string();
        shown_until(&mut app, |texts| texts.contains(&"System".to_owned()) && texts.contains(&process));
    }

    #[test]
    fn a_line_separates_the_header_from_the_panes() {
        let (_server, mut app) = inspecting(vec![element(0, 9, "App")]);
        shown_until(&mut app, |texts| texts.iter().any(|text| text == "App"));
        let reply = inspect::request();
        app.send_user_event(AimerNativePlatformEvent::InspectRequested);
        app.render_frame();
        let tree = reply.try_recv().expect("answered").expect("a tree");
        let line = |y: f32| {
            tree.nodes
                .iter()
                .filter_map(|node| node.bounds)
                .any(|at| (at.y, at.height, at.width) == (y, 1.0, 1055.0))
        };
        assert!(line(46.0), "under the toolbar");
    }
}
