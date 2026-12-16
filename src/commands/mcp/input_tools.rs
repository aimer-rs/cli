//! Tools that drive the running app, shaped like the computer-use tools agents
//! already know: `left_click` with a `coordinate`, `scroll` with a direction and
//! an amount, `key` with `ctrl+a`, `type` with text. Touch gestures and a raw
//! escape hatch cover what a phone and the rest of the protocol need.
//!
//! Each tool builds its sequence with [`aimer_prendre::actions`] and sends it to
//! the attached run session, which owns the connection to the app.

use aimer_prendre::actions::{self, ActionError, Direction};
use aimer_prendre::{Command, Modifiers, PointerButton};

use super::*;

/// Wheel steps a `scroll` takes when the caller does not say.
const DEFAULT_SCROLL_AMOUNT: f32 = 3.0;

/// The description every tool that can hold modifier keys gives its `modifiers` argument.
macro_rules! modifiers_doc {
    () => {
        "Modifier keys to hold through the whole gesture: any of ctrl, shift, alt, meta (cmd), several at once, for example [\"shift\"] or [\"ctrl\", \"shift\"] (a name may also join several with +, as \"ctrl+shift\"). A shift-click extends a text selection; a ctrl- or cmd-click, a scroll with ctrl held and an alt-drag are the other usual ones. Omit it to hold none."
    };
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct PointArguments {
    /// `[x, y]` in logical pixels, measured from the top-left corner of the
    /// app's window.
    coordinate: [f32; 2],
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct MoveArguments {
    /// `[x, y]` in logical pixels, measured from the top-left corner of the
    /// app's window.
    coordinate: [f32; 2],
    #[doc = modifiers_doc!()]
    #[serde(default)]
    modifiers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
struct ClickArguments {
    /// `[x, y]` to click at, in logical pixels from the window's top-left
    /// corner. The mouse glides there first. Omit it to click wherever the mouse
    /// already is: where the last click, move or scroll left it.
    #[serde(default)]
    coordinate: Option<[f32; 2]>,
    #[doc = modifiers_doc!()]
    #[serde(default)]
    modifiers: Option<Vec<String>>,
}

impl ClickArguments {
    fn at(&self) -> Option<(f32, f32)> {
        self.coordinate.map(|c| (c[0], c[1]))
    }

    /// The modifier keys the click holds, or the first name that is not one.
    fn held(&self) -> Result<Modifiers, ActionError> {
        held(self.modifiers.as_deref())
    }
}

/// The modifiers a tool's `modifiers` argument names: none when it is omitted.
fn held(names: Option<&[String]>) -> Result<Modifiers, ActionError> {
    actions::modifiers_of(names.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct DragArguments {
    /// `[x, y]` where the drag starts, in logical pixels from the window's top-left corner.
    start_coordinate: [f32; 2],
    /// `[x, y]` where the drag ends.
    coordinate: [f32; 2],
    #[doc = modifiers_doc!()]
    #[serde(default)]
    modifiers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct ScrollArguments {
    /// `[x, y]` to scroll at, in logical pixels from the window's top-left
    /// corner. The mouse glides there first. Omit it to scroll wherever the mouse
    /// already is.
    #[serde(default)]
    coordinate: Option<[f32; 2]>,
    /// Which way to scroll: up, down, left or right. Scrolling down shows what
    /// is below.
    scroll_direction: String,
    /// How many wheel steps to scroll. Defaults to 3.
    #[serde(default)]
    scroll_amount: Option<f32>,
    /// How many pixels one wheel step is. Defaults to 40.
    #[serde(default)]
    scroll_step: Option<f32>,
    /// How many milliseconds the whole scroll takes, 1 to 3000. Not with
    /// `scroll_speed`. By default the time follows the distance.
    #[serde(default)]
    scroll_duration: Option<u32>,
    /// How many pixels a second the scroll covers on average. Not with
    /// `scroll_duration`.
    #[serde(default)]
    scroll_speed: Option<f32>,
    /// How many milliseconds pass between two events of the scroll, 1 to 19.
    /// Defaults to 12.
    #[serde(default)]
    scroll_interval: Option<u32>,
    #[doc = modifiers_doc!()]
    #[serde(default)]
    modifiers: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct PinchArguments {
    /// `[x, y]` the pinch is anchored at, in logical pixels from the window's top-left corner.
    coordinate: [f32; 2],
    /// The factor to change the scale by: above 1 zooms in, below 1 zooms out.
    scale: f32,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct TextArguments {
    /// The text to type, or for `key` a key or combination such as `Return`,
    /// `Escape`, `ctrl+a` or `cmd+shift+z`.
    text: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
struct ScreenshotArguments {
    /// The widest the picture may be, in pixels. Omit it for the window's logical
    /// width, which makes a point in the picture a point the input tools can
    /// click; `0` keeps the window's real pixels, which is larger.
    #[serde(default)]
    max_width: Option<u32>,
    /// A JPEG quality from 1 to 100. Omit it for a lossless PNG; a JPEG is much
    /// smaller for a busy window.
    #[serde(default)]
    jpeg_quality: Option<u8>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
struct TreeArguments {
    /// Only the element with this id (the number after `#`) and what is in it.
    #[serde(default)]
    root: Option<u64>,
    /// Only elements whose name, text or value holds this, ignoring case, with
    /// their ancestors.
    #[serde(default)]
    find: Option<String>,
    /// The deepest line level to print; what is left out is counted.
    #[serde(default)]
    max_depth: Option<u32>,
    /// Include elements that are scrolled away or otherwise off screen.
    #[serde(default)]
    include_offscreen: bool,
    /// One element per line, instead of folding chains of wrappers into one.
    #[serde(default)]
    expand: bool,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
struct RawInputArguments {
    /// Wire lines of the `aimer_prendre` protocol, sent in order, for example
    /// `back invoke`, `link aimer://item/7` or `file-drop /tmp/a.png`.
    commands: Vec<String>,
}

#[tool_router(router = input_tool_router, vis = "pub(super)")]
impl AimerMcpServer {
    #[tool(
        name = "left_click",
        description = "Click the left mouse button in the running Aimer app's window, optionally holding modifier keys (`modifiers`, for example [\"shift\"] to extend a selection). With coordinate [x, y] the mouse glides there first; without it the click happens wherever the mouse already is (it must have been placed by an earlier click, mouse_move or scroll with a coordinate). Coordinates are logical pixels from the window's top-left corner. Needs an attached live session whose app accepts input."
    )]
    fn left_click(&self, Parameters(a): Parameters<ClickArguments>) -> CallToolResult {
        self.drive(
            "left_click",
            a.held().and_then(|held| actions::click_with(a.at(), PointerButton::Primary, 1, held)),
        )
    }

    #[tool(
        name = "right_click",
        description = "Click the right mouse button, at coordinate [x, y] or, without one, where the mouse already is."
    )]
    fn right_click(&self, Parameters(a): Parameters<ClickArguments>) -> CallToolResult {
        self.drive(
            "right_click",
            a.held().and_then(|held| actions::click_with(a.at(), PointerButton::Secondary, 1, held)),
        )
    }

    #[tool(
        name = "middle_click",
        description = "Click the middle mouse button, at coordinate [x, y] or, without one, where the mouse already is."
    )]
    fn middle_click(&self, Parameters(a): Parameters<ClickArguments>) -> CallToolResult {
        self.drive(
            "middle_click",
            a.held().and_then(|held| actions::click_with(a.at(), PointerButton::Middle, 1, held)),
        )
    }

    #[tool(
        name = "double_click",
        description = "Double-click the left mouse button, at coordinate [x, y] or, without one, where the mouse already is."
    )]
    fn double_click(&self, Parameters(a): Parameters<ClickArguments>) -> CallToolResult {
        self.drive(
            "double_click",
            a.held().and_then(|held| actions::click_with(a.at(), PointerButton::Primary, 2, held)),
        )
    }

    #[tool(
        name = "triple_click",
        description = "Triple-click the left mouse button, at coordinate [x, y] or, without one, where the mouse already is."
    )]
    fn triple_click(&self, Parameters(a): Parameters<ClickArguments>) -> CallToolResult {
        self.drive(
            "triple_click",
            a.held().and_then(|held| actions::click_with(a.at(), PointerButton::Primary, 3, held)),
        )
    }

    #[tool(
        name = "mouse_move",
        description = "Glide the mouse pointer to [x, y] in the app's window along a path, as a real mouse would, so what lies on the way sees it pass; use it to hover. The pointer starts from where the last injected mouse event left it."
    )]
    fn mouse_move(&self, Parameters(a): Parameters<MoveArguments>) -> CallToolResult {
        self.drive(
            "mouse_move",
            held(a.modifiers.as_deref())
                .and_then(|held| actions::mouse_move_with(a.coordinate[0], a.coordinate[1], held)),
        )
    }

    #[tool(
        name = "left_click_drag",
        description = "Glide the mouse to start_coordinate, press the left button, glide to coordinate, and release."
    )]
    fn left_click_drag(&self, Parameters(a): Parameters<DragArguments>) -> CallToolResult {
        let [sx, sy] = a.start_coordinate;
        let [x, y] = a.coordinate;
        self.drive(
            "left_click_drag",
            held(a.modifiers.as_deref()).and_then(|held| actions::drag_with((sx, sy), (x, y), held)),
        )
    }

    #[tool(
        name = "scroll",
        description = "Scroll smoothly, as a trackpad swipe does, by scroll_amount steps (default 3) of scroll_step pixels (default 40) in scroll_direction: up, down, left or right. scroll_duration (milliseconds, 1 to 3000) or scroll_speed (pixels a second), not both, sets how long it takes; scroll_interval (milliseconds, 1 to 19) sets the time between its events. With coordinate the mouse glides there first; without it the scroll happens wherever the mouse already is."
    )]
    fn scroll(&self, Parameters(a): Parameters<ScrollArguments>) -> CallToolResult {
        let commands = a
            .scroll_direction
            .parse::<Direction>()
            .and_then(|direction| {
                actions::scroll_by(
                    a.coordinate.map(|c| (c[0], c[1])),
                    direction,
                    a.scroll_amount.unwrap_or(DEFAULT_SCROLL_AMOUNT),
                    &actions::ScrollOptions {
                        modifiers: held(a.modifiers.as_deref())?,
                        duration_millis: a.scroll_duration,
                        speed: a.scroll_speed,
                        step_pixels: a.scroll_step,
                        interval_millis: a.scroll_interval,
                    },
                )
            });
        self.drive("scroll", commands)
    }

    #[tool(
        name = "key",
        description = "Press and release a key or combination in the app: Return, Escape, Tab, BackSpace, Delete, Up, Down, Left, Right, Page_Up, Page_Down, Home, End, F1-F12, or modifiers joined with +, such as ctrl+a, cmd+c or ctrl+shift+z. Modifiers: ctrl, shift, alt, meta (cmd). A bare character is typed."
    )]
    fn key(&self, Parameters(a): Parameters<TextArguments>) -> CallToolResult {
        self.drive("key", actions::key(&a.text))
    }

    #[tool(
        name = "type",
        description = "Type text into the focused field one keystroke at a time, at an uneven human pace (a long text is typed faster, within about three seconds). Use `key` for Return, Tab and shortcuts."
    )]
    fn type_text(&self, Parameters(a): Parameters<TextArguments>) -> CallToolResult {
        self.drive("type", Ok(vec![actions::typing(&a.text)]))
    }

    #[tool(
        name = "tap",
        description = "Touch the screen with a finger at [x, y] and lift it, for an app on a phone or tablet."
    )]
    fn tap(&self, Parameters(a): Parameters<PointArguments>) -> CallToolResult {
        self.drive("tap", actions::tap(a.coordinate[0], a.coordinate[1]))
    }

    #[tool(
        name = "swipe",
        description = "Touch the screen at start_coordinate, slide one finger to coordinate, and lift it. Swipe up to scroll down."
    )]
    fn swipe(&self, Parameters(a): Parameters<DragArguments>) -> CallToolResult {
        let [sx, sy] = a.start_coordinate;
        let [x, y] = a.coordinate;
        self.drive("swipe", actions::swipe((sx, sy), (x, y)))
    }

    #[tool(
        name = "pinch",
        description = "Pinch at [x, y], multiplying the scale by `scale`: 1.5 zooms in by half, 0.5 zooms out by half."
    )]
    fn pinch(&self, Parameters(a): Parameters<PinchArguments>) -> CallToolResult {
        self.drive(
            "pinch",
            actions::pinch(a.coordinate[0], a.coordinate[1], a.scale),
        )
    }

    #[tool(
        name = "screenshot",
        description = "Take a screenshot of the running app's window, as the app itself drew it: only the app, nothing else on the screen. Returns the picture and its size. By default a pixel in the picture is a logical pixel, so its coordinates can be passed straight to the click, scroll and drag tools; if max_width makes it smaller, the text says what to divide by. Use it to see the result of an action before the next one."
    )]
    fn screenshot(&self, Parameters(a): Parameters<ScreenshotArguments>) -> CallToolResult {
        let reply = self.request_app(
            "screenshot",
            json!({ "width": a.max_width, "jpeg": a.jpeg_quality }),
        );
        picture_result(reply)
    }

    #[tool(
        name = "tree",
        description = "Read the running app's widget tree as an indented outline: `Name #id [x,y widthxheight] \"text\" = \"value\"`, positions in the logical pixels the click tools take, so an element can be clicked at its middle without a screenshot. A chain of wrappers shares a line as `Outer › Inner`. By default only what is on screen is listed. Use find to look for one thing and root to open one element."
    )]
    fn tree(&self, Parameters(a): Parameters<TreeArguments>) -> CallToolResult {
        let reply = self.request_app(
            "tree",
            json!({
                "root": a.root,
                "find": a.find,
                "depth": a.max_depth,
                "all": a.include_offscreen,
                "expand": a.expand,
            }),
        );
        tree_result(reply)
    }

    #[tool(
        name = "send_input",
        description = "Send raw aimer_prendre protocol lines to the app, in order, for events the other input tools do not cover: `back start|progress P|invoke|cancel`, `link URL`, `menu undo|redo|cut|copy|paste|select-all`, `file-hover PATH`, `file-hover-cancel`, `file-drop PATH`, `preedit RANGE TEXT`, `soft-backspace`, `touch ...`, `pinch`, `rotate`, `pan`, `quit`. The whole request is checked before anything is sent."
    )]
    fn send_input(&self, Parameters(a): Parameters<RawInputArguments>) -> CallToolResult {
        encode(
            "send_input",
            self.request_app("input", json!({ "commands": a.commands })),
        )
    }
}

impl AimerMcpServer {
    /// Sends the sequence an action built to the attached session's app.
    fn drive(&self, tool: &str, built: Result<Vec<Command>, ActionError>) -> CallToolResult {
        let result = built
            .map_err(|error| anyhow!("{error}"))
            .and_then(|commands| {
                self.request_app("input", json!({ "commands": wire_lines(&commands) }))
            });
        encode(tool, result)
    }

    /// A request to the session that acts on its app, which is also the moment this
    /// agent becomes one that is remote-controlling it.
    ///
    /// The lease is taken once and kept until the server ends, so the app shows
    /// the agent is there between commands as well as during them. It is best
    /// effort: an agent that cannot say so still gets its request answered.
    fn request_app(&self, operation: &str, payload: Value) -> anyhow::Result<Value> {
        self.hold_remote();
        self.request_live(operation, payload)
    }

    fn hold_remote(&self) {
        let (client, epoch) = self.link.snapshot();
        let Some(client) = client else { return };
        let mut lease = self
            .remote
            .lease
            .lock()
            .expect("remote lease mutex poisoned");
        // A claim made on a session this connection no longer controls is let go.
        if lease.as_ref().is_some_and(|(held, _)| *held != epoch) {
            *lease = None;
        }
        if lease.is_none() {
            match client.open_lease(&format!("mcp:{}", self.client_id)) {
                Ok(held) => *lease = Some((epoch, held)),
                Err(error) => {
                    tracing::debug!(%error, "could not tell the session an agent is remote")
                }
            }
        }
    }
}

/// The most lines of a tree one reply carries, so it does not fill a context.
const TREE_LINE_LIMIT: usize = 1500;

/// The result of a `tree`: the outline as plain text under a line of counts.
fn tree_result(reply: anyhow::Result<Value>) -> CallToolResult {
    let value = match reply {
        Ok(value) => value,
        Err(error) => return encode("tree", Err(error)),
    };
    let Some(outline) = value["outline"].as_str() else {
        return encode("tree", Err(anyhow!("the session returned no tree")));
    };
    let (shown, elements) = (
        value["shown"].as_u64().unwrap_or(0),
        value["elements"].as_u64().unwrap_or(0),
    );
    let mut text = format!("{shown} of {elements} elements.\n");
    let lines = outline.lines().count();
    for line in outline.lines().take(TREE_LINE_LIMIT) {
        text.push_str(line);
        text.push('\n');
    }
    if lines > TREE_LINE_LIMIT {
        text.push_str(&format!(
            "… {} more lines: narrow it with find, root or max_depth.\n",
            lines - TREE_LINE_LIMIT
        ));
    }
    CallToolResult::success(vec![ContentBlock::text(text)])
}

/// The result of a `screenshot`: the picture, and a line saying how its pixels map
/// to the coordinates the input tools take.
fn picture_result(reply: anyhow::Result<Value>) -> CallToolResult {
    let value = match reply {
        Ok(value) => value,
        Err(error) => return encode("screenshot", Err(error)),
    };
    let (Some(data), Some(mime)) = (value["data"].as_str(), value["mime"].as_str()) else {
        return encode(
            "screenshot",
            Err(anyhow!("the session returned no picture")),
        );
    };
    let (width, height) = (
        value["width"].as_u64().unwrap_or(0),
        value["height"].as_u64().unwrap_or(0),
    );
    let scale = value["scale"].as_f64().unwrap_or(1.0);
    let mapping = if (scale - 1.0).abs() < 0.01 {
        "one pixel in the picture is one logical pixel, so its coordinates can be used with the input tools as they are".to_owned()
    } else {
        format!(
            "divide a coordinate in the picture by {scale:.3} to get the coordinate the input tools take"
        )
    };
    CallToolResult::success(vec![
        ContentBlock::text(format!(
            "Screenshot of the app window, {width} x {height} pixels: {mapping}."
        )),
        ContentBlock::image(data, mime),
    ])
}

/// The wire line of each command, which is what the session sends on.
fn wire_lines(commands: &[Command]) -> Vec<String> {
    commands.iter().map(ToString::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::mcp::access::Access;

    #[test]
    fn every_input_tool_controls_the_running_app() {
        let tools = AimerMcpServer::input_tool_router().list_all();
        assert!(
            tools.len() >= 14,
            "the computer-use set plus touch and raw input"
        );
        for tool in tools {
            assert_eq!(access_class(&tool.name), Access::Session, "{}", tool.name);
        }
    }

    #[test]
    fn the_names_match_the_computer_use_vocabulary() {
        let names: Vec<String> = AimerMcpServer::input_tool_router()
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        for expected in [
            "left_click",
            "right_click",
            "double_click",
            "mouse_move",
            "left_click_drag",
            "scroll",
            "key",
            "type",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
    }

    #[test]
    fn a_screenshot_is_an_image_block_and_a_line_on_how_to_read_it() {
        let reply = json!({ "mime": "image/png", "width": 1150, "height": 800, "scale": 1.0, "data": "iVBORw0KGgo=" });
        let result = picture_result(Ok(reply));
        assert_ne!(
            result.is_error,
            Some(true),
            "a success, not an error result"
        );
        assert_eq!(result.content.len(), 2);
        let image = result.content[1].as_image().expect("the picture");
        assert_eq!(
            (image.mime_type.as_str(), image.data.as_str()),
            ("image/png", "iVBORw0KGgo=")
        );
        let note = result.content[0].as_text().expect("a note").text.clone();
        assert!(
            note.contains("1150 x 800") && note.contains("as they are"),
            "{note}"
        );
    }

    #[test]
    fn a_smaller_picture_says_what_to_divide_by() {
        let reply = json!({ "mime": "image/jpeg", "width": 800, "height": 557, "scale": 0.6956, "data": "AA==" });
        let note = picture_result(Ok(reply)).content[0]
            .as_text()
            .expect("a note")
            .text
            .clone();
        assert!(note.contains("divide") && note.contains("0.696"), "{note}");
    }

    #[test]
    fn a_session_that_could_not_take_one_reports_why_and_returns_no_image() {
        let result = picture_result(Err(anyhow!("no live Aimer session is attached")));
        assert!(result.content.iter().all(|c| c.as_image().is_none()));
    }

    #[test]
    fn a_click_is_sent_as_the_wire_lines_of_its_commands() {
        let click = actions::click(Some((10.0, 20.0)), PointerButton::Primary, 1).expect("valid");
        assert_eq!(
            wire_lines(&click),
            ["glide 10 20", "down 10 20 primary", "up 10 20 primary"]
        );
    }

    #[test]
    fn a_click_without_a_coordinate_is_where_the_mouse_is() {
        let args: ClickArguments =
            serde_json::from_value(json!({})).expect("the coordinate is optional");
        assert_eq!(args.at(), None);
        let args: ClickArguments =
            serde_json::from_value(json!({ "coordinate": [3, 4] })).expect("given");
        assert_eq!(args.at(), Some((3.0, 4.0)));
        let click = actions::click(None, PointerButton::Primary, 2).expect("valid");
        assert_eq!(
            wire_lines(&click),
            ["down primary", "up primary", "down primary", "up primary"]
        );
    }

    #[test]
    fn modifiers_are_optional_and_name_one_key_or_several() {
        let none: ClickArguments = serde_json::from_value(json!({})).expect("optional");
        assert_eq!(none.held().expect("none held"), Modifiers::default());
        let one: ClickArguments =
            serde_json::from_value(json!({ "modifiers": ["shift"] })).expect("given");
        assert_eq!(wire_lines(&actions::click_with(None, PointerButton::Primary, 1, one.held().unwrap()).unwrap()), [
            "down primary mods=shift",
            "up primary mods=shift"
        ]);
        let several: ClickArguments =
            serde_json::from_value(json!({ "modifiers": ["ctrl", "shift+alt"] })).expect("given");
        let held = several.held().expect("all three");
        assert!(held.ctrl && held.shift && held.alt && !held.meta);
        let bad: ClickArguments =
            serde_json::from_value(json!({ "modifiers": ["hyper"] })).expect("given");
        assert!(bad.held().unwrap_err().to_string().contains("hyper"));
    }

    #[test]
    fn the_tools_that_hold_keys_say_so_in_their_schema() {
        for schema in [
            serde_json::to_value(schemars::schema_for!(ClickArguments)).unwrap(),
            serde_json::to_value(schemars::schema_for!(MoveArguments)).unwrap(),
            serde_json::to_value(schemars::schema_for!(DragArguments)).unwrap(),
            serde_json::to_value(schemars::schema_for!(ScrollArguments)).unwrap(),
        ] {
            let text = schema.to_string();
            assert!(text.contains("modifiers") && text.contains("shift"), "{text}");
        }
    }
}
