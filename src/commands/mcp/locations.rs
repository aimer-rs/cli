use serde_json::{Map, Value};

/// Format a text search result item (`file`, `line`, `column`, `text`) as
/// `file:line:column text`. Returns `None` for any other shape.
pub(super) fn location_line(item: &Value) -> Option<String> {
    let map = item.as_object()?;
    text_hit(map)
}

fn text_hit(map: &Map<String, Value>) -> Option<String> {
    if map.len() != 4 {
        return None;
    }
    let file = map.get("file")?.as_str()?;
    let line = map.get("line")?.as_u64()?;
    let column = map.get("column")?.as_u64()?;
    let text = map.get("text")?.as_str()?;
    Some(format!("{file}:{line}:{column} {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_hit_keeps_its_text() {
        let item = json!({ "file": "a.rs", "line": 3, "column": 4, "text": "x | y" });
        assert_eq!(location_line(&item).unwrap(), "a.rs:3:4 x | y");
    }

    #[test]
    fn unknown_shapes_are_not_locations() {
        assert!(
            location_line(&json!({ "file": "a.rs", "line": 3, "column": 4, "text": "x", "extra": 1 }))
                .is_none()
        );
        assert!(location_line(&json!({ "name": "x", "kind": "function" })).is_none());
        assert!(location_line(&json!("text")).is_none());
    }
}
