//! Where each platform keeps its app icon, and at which sizes.
//!
//! The file names are the ones the project scaffolds already ship, so the
//! `Contents.json` of an asset catalog and the references in the Android and
//! Linux files keep pointing at the files that get rendered.

use std::path::PathBuf;

/// One generated file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    /// A square PNG of this many pixels per side.
    Png(u32),
    /// An ICO holding one PNG frame per size. Frames are at most 256px.
    Ico(&'static [u32]),
}

impl Format {
    /// The largest side this file shows.
    fn largest(self) -> u32 {
        match self {
            Format::Png(size) => size,
            Format::Ico(sizes) => sizes.iter().copied().max().unwrap_or(0),
        }
    }
}

/// The files one platform needs, below a directory the scaffold owns.
#[derive(Debug)]
pub(super) struct Layout {
    /// The directory the files live in, relative to the project root. When it
    /// does not exist the platform was never scaffolded and nothing is written.
    pub anchor: PathBuf,
    /// File names relative to `anchor`, with the format of each.
    pub outputs: Vec<(&'static str, Format)>,
    /// Whether the platform's store rejects an icon with transparency (the iOS
    /// App Store does; macOS icons use it for their shape).
    pub opaque: bool,
}

impl Layout {
    /// The largest side any file shows: a source smaller than this is upscaled.
    pub fn largest(&self) -> u32 {
        self.outputs
            .iter()
            .map(|(_, format)| format.largest())
            .max()
            .unwrap_or(0)
    }

    /// A stable description of what is generated, for the lock fingerprint.
    pub fn describe(&self) -> String {
        format!("{:?}", self.outputs)
    }
}

fn app_icon_set(
    platform: &str,
    pkg_name: &str,
    outputs: Vec<(&'static str, Format)>,
    opaque: bool,
) -> Layout {
    Layout {
        anchor: PathBuf::from(format!(
            "builds/{platform}/{pkg_name}/Assets.xcassets/AppIcon.appiconset"
        )),
        outputs,
        opaque,
    }
}

pub(super) fn macos(pkg_name: &str) -> Layout {
    app_icon_set(
        "macos",
        pkg_name,
        vec![
            ("icon_16.png", Format::Png(16)),
            ("icon_32.png", Format::Png(32)),
            ("icon_64.png", Format::Png(64)),
            ("icon_128.png", Format::Png(128)),
            ("icon_256.png", Format::Png(256)),
            ("icon_512.png", Format::Png(512)),
            ("icon_1024.png", Format::Png(1024)),
        ],
        false,
    )
}

pub(super) fn ios(pkg_name: &str) -> Layout {
    app_icon_set(
        "ios",
        pkg_name,
        vec![("icon_1024.png", Format::Png(1024))],
        true,
    )
}

pub(super) fn android() -> Layout {
    Layout {
        anchor: PathBuf::from("builds/android/app/src/main/res"),
        outputs: vec![
            ("mipmap-mdpi/ic_launcher.png", Format::Png(48)),
            ("mipmap-hdpi/ic_launcher.png", Format::Png(72)),
            ("mipmap-xhdpi/ic_launcher.png", Format::Png(96)),
            ("mipmap-xxhdpi/ic_launcher.png", Format::Png(144)),
            ("mipmap-xxxhdpi/ic_launcher.png", Format::Png(192)),
        ],
        opaque: false,
    }
}

pub(super) fn linux() -> Layout {
    Layout {
        anchor: PathBuf::from("builds/linux"),
        outputs: vec![("app.png", Format::Png(512))],
        opaque: false,
    }
}

pub(super) fn windows() -> Layout {
    Layout {
        anchor: PathBuf::from("builds/windows"),
        outputs: vec![("app.ico", Format::Ico(&[16, 32, 48, 256]))],
        opaque: false,
    }
}

pub(super) fn web() -> Layout {
    Layout {
        anchor: PathBuf::from("builds/web"),
        outputs: vec![
            ("favicon.ico", Format::Ico(&[16, 32, 48])),
            ("apple-touch-icon.png", Format::Png(180)),
        ],
        opaque: false,
    }
}
