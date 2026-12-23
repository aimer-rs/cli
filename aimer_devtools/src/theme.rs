//! The colours of the window, and the text and icons drawn with them.

use aimer::style::*;
use aimer::svg::{StaticSvg, Svg, SvgStyle};
use aimer::text::Text;
use aimer::*;

// Three layers, lightening away from the bars: the bars along the top and
// bottom, the tree, the properties.
pub const BAR: Color = Color::Rgb(21, 22, 24);
pub const TREE: Color = Color::Rgb(27, 28, 31);
pub const PROPERTIES: Color = Color::Rgb(33, 35, 38);
/// Between two layers.
pub const SEPARATOR: Color = Color::Rgb(54, 57, 63);
/// A field to type in, on a bar.
pub const FIELD: Color = Color::Rgb(35, 37, 41);
/// The box of a hint, over whatever is there.
pub const HINT: Color = Color::Rgb(50, 53, 59);
/// Lines and buttons within a layer.
pub const LINE: Color = Color::Rgb(58, 62, 69);
pub const GUIDE: Color = Color::Rgb(100, 103, 110);
/// The line of the tree the pointer is on.
pub const ROW_HOVER: Color = Color::Rgb(38, 40, 46);
pub const ROW_SELECTED: Color = Color::Rgb(50, 54, 62);
pub const PROPERTY_SELECTED: Color = Color::Rgb(53, 66, 104);
pub const TEXT: Color = Color::Rgb(223, 225, 229);
pub const MUTED: Color = Color::Rgb(134, 138, 145);
/// The cube of an element that is a component of its own.
pub const COMPONENT: Color = Color::Rgb(84, 138, 247);

/// A line of the log that warns, or tells of something that failed.
pub const WARNING: Color = Color::Rgb(250, 178, 25);
pub const ERROR: Color = Color::Rgb(240, 110, 105);

/// The line between a layer and the one below it.
pub fn separator() -> impl Widget {
    SizedBox::new().width(Dimension::Percent(100.0)).height(1.0).color(SEPARATOR)
}

pub fn style(color: Color) -> TextStyle {
    TextStyle::new().font_size(13).color(color)
}

pub fn label(text: impl Into<String>, color: Color) -> Text {
    Text::new(text.into()).text_align(TextAlign::MidLeft).text_style(style(color))
}

/// Text that runs onto as many lines as it needs.
pub fn paragraph(text: impl Into<String>, color: Color) -> Text {
    Text::new(text.into()).text_style(style(color).text_overflow(TextOverflow::Wrap))
}

/// One of the Lucide icons, drawn in `color`.
pub fn icon(svg: &'static StaticSvg, color: Color, size: u32) -> impl Widget + use<> {
    let stroke = || SvgStyle::new().stroke(color);
    Svg::new(svg)
        .style("path", stroke())
        .style("rect", stroke())
        .style("circle", stroke())
        .width(size)
        .height(size)
}
