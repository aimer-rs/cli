//! The bar along the bottom: the way to the selected element, and how many
//! elements there are.

use aimer::input::button::Button;
use aimer::style::*;
use aimer::*;
use aimer_prendre::Crumb;

use crate::hint::{Target, hinting};
use crate::theme::*;
use crate::view::{InspectorState, go_to};

pub const HEIGHT: f32 = 28.0;
/// Roughly the room a letter of the way takes, its share of the gaps included.
const LETTER: f32 = 7.0;
/// The room kept for the ends of the bar and the mark of what was left out.
const ENDS: f32 = 60.0;

/// The crumbs that fit in `budget` letters, nearest last, and whether any before
/// them were left out.
fn fitting(crumbs: &[Crumb], budget: usize) -> (bool, &[Crumb]) {
    let mut left = budget;
    let mut start = crumbs.len();
    for crumb in crumbs.iter().rev() {
        // Three for the separator and the space around it.
        let cost = crumb.name.chars().count() + 3;
        if cost > left && start < crumbs.len() {
            break;
        }
        left = left.saturating_sub(cost);
        start -= 1;
    }
    (start > 0, &crumbs[start..])
}

/// How many elements are listed out of how many there are, or that they are
/// being read. Nothing before there is a tree.
fn count(state: &InspectorState) -> Option<String> {
    let (shown, total) = state.browser.counts();
    if state.loading {
        Some("Reading…".to_owned())
    } else {
        (total > 0).then(|| format!("{shown}/{total}"))
    }
}

/// The count in full, and what else there is to know right now.
pub fn count_said(state: &InspectorState) -> Vec<String> {
    let (shown, total) = state.browser.counts();
    let mut said = vec![if state.loading {
        "Reading the tree…".to_owned()
    } else {
        format!("{shown} of {total} elements")
    }];
    if state.picking {
        said.push("Clicks in the app select elements; press Esc there to use it".to_owned());
    }
    said
}

/// The bar, in a window `window` wide.
pub fn breadcrumb(
    crumbs: &[Crumb],
    state: &InspectorState,
    window: f32,
    updater: StateUpdater<InspectorState>,
) -> impl Widget + use<> {
    let count = count(state);
    let count_width = count
        .as_ref()
        .map_or(0.0, |count| count.chars().count() as f32 * LETTER + 20.0);
    let (cut, shown) = fitting(
        crumbs,
        ((window - count_width - ENDS) / LETTER).max(0.0) as usize,
    );
    let mut children: Vec<AnyWidget> = vec![SizedBox::new().width(10.0).boxed()];
    if cut {
        children.push(label("…  ›", MUTED).boxed());
    }
    for (index, crumb) in shown.iter().enumerate() {
        if index > 0 {
            children.push(label("›", MUTED).boxed());
        }
        let color = if index + 1 == shown.len() {
            TEXT
        } else {
            MUTED
        };
        let name = Container::new()
            .height(HEIGHT - 1.0)
            .child(label(crumb.name.clone(), color));
        children.push(match crumb.id {
            Some(id) => Button::new()
                .no_decor()
                .on_press(move || go_to(updater, id))
                .child(name)
                .boxed(),
            None => name.boxed(),
        });
    }
    let way = Row::new()
        .gaps(LayoutSpacing::all(6))
        .vertical_alignment(BoxAlignment::Center)
        .children(children);
    let mut ends = vec![Expanded::new().child(way).boxed()];
    if let Some(count) = count {
        let count = Container::new()
            .width(count_width)
            .height(HEIGHT - 1.0)
            .child(label(count, MUTED));
        ends.push(hinting(Target::Count, updater, count).boxed());
    }
    Container::new().height(HEIGHT).color(BAR).child(
        Column::new()
            .vertical_alignment(BoxAlignment::Center)
            .children(list![
                separator(),
                Row::new().children(ends),
            ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crumbs(names: &[&str]) -> Vec<Crumb> {
        names
            .iter()
            .map(|name| Crumb {
                id: None,
                name: (*name).into(),
            })
            .collect()
    }

    #[test]
    fn a_way_too_long_for_the_bar_keeps_its_near_end() {
        let short = crumbs(&["App", "Row"]);
        assert_eq!(fitting(&short, 140), (false, &short[..]));

        let long = crumbs(&["ContainerOfRotations"; 12]);
        let (cut, shown) = fitting(&long, 140);
        assert!(cut);
        assert_eq!(
            shown.len(),
            6,
            "twenty letters and a separator each, out of 140"
        );

        let endless = "x".repeat(400);
        let one = crumbs(&["App", &endless]);
        assert_eq!(
            fitting(&one, 140),
            (true, &one[1..]),
            "the selected one is always there"
        );
    }
}
