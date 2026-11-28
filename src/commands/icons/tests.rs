use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use super::*;
use crate::commands::assemble::Step;
use crate::commands::lock::LOCK_FILE;

struct SpyReporter(Mutex<Vec<String>>);

impl SpyReporter {
    fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    fn notes(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Reporter for SpyReporter {
    fn note(&self, message: String) {
        self.0.lock().unwrap().push(message);
    }

    fn run(&self, _cmd: Command, _step: Step) -> anyhow::Result<()> {
        Ok(())
    }
}

/// A PNG of `side`×`side` pixels, `shade` in every channel.
fn png(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let image =
        image::RgbaImage::from_pixel(width, height, image::Rgba([shade, shade, shade, 255]));
    render_png(&image)
}

fn render_png(image: &image::RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut out),
        image.as_raw(),
        image.width(),
        image.height(),
        image::ExtendedColorType::Rgba8,
    )
    .unwrap();
    out
}

/// A project that declares `source` and has the macOS app icon directory.
fn project(declares_icons: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut manifest = String::from("[package]\nname = \"demo\"\n");
    if declares_icons {
        manifest.push_str("\n[icons]\nsource = \"assets/icon.png\"\n");
    }
    std::fs::write(dir.path().join("Aimer.toml"), manifest).unwrap();
    std::fs::create_dir_all(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/icon.png"), png(1024, 1024, 10)).unwrap();
    std::fs::create_dir_all(dir.path().join(layout::macos("demo").anchor)).unwrap();
    dir
}

fn icon_16(root: &Path) -> PathBuf {
    root.join("builds/macos/demo/Assets.xcassets/AppIcon.appiconset/icon_16.png")
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

fn side(path: &Path) -> u32 {
    image::open(path).unwrap().width()
}

#[test]
fn every_size_of_the_platform_is_rendered_from_the_source() {
    let dir = project(true);
    let reporter = SpyReporter::new();

    sync_macos(dir.path(), "demo", &reporter).unwrap();

    let set = dir.path().join(layout::macos("demo").anchor);
    for (name, side_px) in [
        ("icon_16.png", 16),
        ("icon_128.png", 128),
        ("icon_1024.png", 1024),
    ] {
        assert_eq!(side(&set.join(name)), side_px, "{name}");
    }
    let notes = reporter.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("rendered 7 for macos"), "{notes:?}");
}

#[test]
fn an_unchanged_icon_is_neither_rendered_reported_nor_rewritten() {
    let dir = project(true);
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();
    let rendered = modified(&icon_16(dir.path()));
    let lock = std::fs::read_to_string(dir.path().join(LOCK_FILE)).unwrap();
    std::thread::sleep(Duration::from_millis(20));

    let reporter = SpyReporter::new();
    sync_macos(dir.path(), "demo", &reporter).unwrap();

    assert!(reporter.notes().is_empty(), "{:?}", reporter.notes());
    assert_eq!(modified(&icon_16(dir.path())), rendered);
    assert_eq!(
        std::fs::read_to_string(dir.path().join(LOCK_FILE)).unwrap(),
        lock
    );
}

#[test]
fn a_new_source_image_renders_the_icons_again() {
    let dir = project(true);
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();
    let before = std::fs::read(icon_16(dir.path())).unwrap();

    std::fs::write(dir.path().join("assets/icon.png"), png(1024, 1024, 200)).unwrap();
    let reporter = SpyReporter::new();
    sync_macos(dir.path(), "demo", &reporter).unwrap();

    assert_ne!(std::fs::read(icon_16(dir.path())).unwrap(), before);
    assert_eq!(reporter.notes().len(), 1, "{:?}", reporter.notes());
}

#[test]
fn a_deleted_or_edited_icon_is_rendered_again_but_only_that_file_is_written() {
    let dir = project(true);
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();
    let rendered = std::fs::read(icon_16(dir.path())).unwrap();
    let other = dir
        .path()
        .join(layout::macos("demo").anchor)
        .join("icon_32.png");
    let other_time = modified(&other);
    std::thread::sleep(Duration::from_millis(20));

    std::fs::write(icon_16(dir.path()), b"hand edited").unwrap();
    let reporter = SpyReporter::new();
    sync_macos(dir.path(), "demo", &reporter).unwrap();

    assert_eq!(std::fs::read(icon_16(dir.path())).unwrap(), rendered);
    assert_eq!(
        modified(&other),
        other_time,
        "an identical icon is left alone"
    );
    assert!(
        reporter.notes()[0].contains("(1 written)"),
        "{:?}",
        reporter.notes()
    );

    std::fs::remove_file(icon_16(dir.path())).unwrap();
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();
    assert_eq!(std::fs::read(icon_16(dir.path())).unwrap(), rendered);
}

#[test]
fn a_project_without_icons_is_left_alone() {
    let dir = project(false);
    let existing = icon_16(dir.path());
    std::fs::write(&existing, b"mine").unwrap();
    let reporter = SpyReporter::new();

    sync_macos(dir.path(), "demo", &reporter).unwrap();

    assert_eq!(std::fs::read(&existing).unwrap(), b"mine");
    assert!(reporter.notes().is_empty());
    assert!(!dir.path().join(LOCK_FILE).exists());
}

#[test]
fn removing_icons_forgets_them_but_keeps_the_files() {
    let dir = project(true);
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();
    assert!(dir.path().join(LOCK_FILE).exists());

    std::fs::write(
        dir.path().join("Aimer.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();

    assert!(!dir.path().join(LOCK_FILE).exists());
    assert!(icon_16(dir.path()).exists());
}

#[test]
fn a_source_that_is_not_square_is_an_error() {
    let dir = project(true);
    std::fs::write(dir.path().join("assets/icon.png"), png(1024, 512, 10)).unwrap();

    let error = sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap_err();

    assert!(format!("{error:#}").contains("1024×512"), "{error:#}");
    assert!(!icon_16(dir.path()).exists());
}

#[test]
fn a_source_that_is_not_a_png_is_an_error() {
    let dir = project(true);
    std::fs::write(dir.path().join("assets/icon.png"), b"not an image").unwrap();

    let error = sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap_err();

    assert!(
        format!("{error:#}").contains("not a readable PNG"),
        "{error:#}"
    );
}

#[test]
fn a_missing_source_names_the_manifest() {
    let dir = project(true);
    std::fs::remove_file(dir.path().join("assets/icon.png")).unwrap();

    let error = sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap_err();

    assert!(format!("{error:#}").contains("[icons] source"), "{error:#}");
}

#[test]
fn a_platform_that_was_never_scaffolded_is_skipped_with_a_warning() {
    let dir = project(true);
    let reporter = SpyReporter::new();

    sync_ios(dir.path(), "demo", &reporter).unwrap();

    let notes = reporter.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("warning:") && notes[0].contains("skipping"),
        "{notes:?}"
    );
    assert!(!dir.path().join("builds/ios").exists());
}

#[test]
fn a_source_smaller_than_the_largest_size_is_scaled_up_with_a_warning() {
    let dir = project(true);
    std::fs::write(dir.path().join("assets/icon.png"), png(512, 512, 10)).unwrap();
    let reporter = SpyReporter::new();

    sync_macos(dir.path(), "demo", &reporter).unwrap();

    let set = dir.path().join(layout::macos("demo").anchor);
    assert_eq!(side(&set.join("icon_1024.png")), 1024);
    assert!(
        reporter.notes()[0].contains("512px"),
        "{:?}",
        reporter.notes()
    );
}

#[test]
fn the_windows_icon_holds_one_frame_per_size() {
    let dir = project(true);
    std::fs::create_dir_all(dir.path().join("builds/windows")).unwrap();

    sync_desktop(dir.path(), Targets::Windows, &SpyReporter::new()).unwrap();

    let ico = std::fs::read(dir.path().join("builds/windows/app.ico")).unwrap();
    // ICONDIR: reserved = 0, type = 1 (icon), then the number of images.
    assert_eq!(&ico[..4], &[0, 0, 1, 0]);
    assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 4);
}

#[test]
fn the_web_icons_and_the_android_launcher_icons_land_where_the_scaffold_puts_them() {
    let dir = project(true);
    std::fs::create_dir_all(dir.path().join("builds/web")).unwrap();
    std::fs::create_dir_all(dir.path().join("builds/android/app/src/main/res")).unwrap();

    sync_web(dir.path(), &SpyReporter::new()).unwrap();
    sync_android(dir.path(), &SpyReporter::new()).unwrap();
    sync_desktop(dir.path(), Targets::Macos, &SpyReporter::new()).unwrap();

    assert_eq!(
        side(&dir.path().join("builds/web/apple-touch-icon.png")),
        180
    );
    assert!(dir.path().join("builds/web/favicon.ico").is_file());
    let xxxhdpi = dir
        .path()
        .join("builds/android/app/src/main/res/mipmap-xxxhdpi/ic_launcher.png");
    assert_eq!(side(&xxxhdpi), 192);
    let lock = std::fs::read_to_string(dir.path().join(LOCK_FILE)).unwrap();
    assert!(
        lock.contains("icons:web") && lock.contains("icons:android"),
        "{lock}"
    );
}

#[test]
fn each_platform_is_tracked_on_its_own() {
    let dir = project(true);
    std::fs::create_dir_all(dir.path().join("builds/linux")).unwrap();
    sync_macos(dir.path(), "demo", &SpyReporter::new()).unwrap();

    let reporter = SpyReporter::new();
    sync_desktop(dir.path(), Targets::Linux, &reporter).unwrap();
    sync_macos(dir.path(), "demo", &reporter).unwrap();

    let notes = reporter.notes();
    assert_eq!(
        notes.len(),
        1,
        "linux renders, macos stays quiet: {notes:?}"
    );
    assert!(notes[0].contains("for linux"), "{notes:?}");
}

/// A source whose top-left pixel is fully transparent.
fn write_transparent_source(root: &Path) {
    let mut image = image::RgbaImage::from_pixel(1024, 1024, image::Rgba([10, 10, 10, 255]));
    image.put_pixel(0, 0, image::Rgba([10, 10, 10, 0]));
    std::fs::write(root.join("assets/icon.png"), render_png(&image)).unwrap();
}

fn with_ios_scaffold(dir: &tempfile::TempDir) {
    std::fs::create_dir_all(dir.path().join(layout::ios("demo").anchor)).unwrap();
}

#[test]
fn an_ios_icon_with_transparency_is_warned_about_but_still_rendered() {
    let dir = project(true);
    with_ios_scaffold(&dir);
    write_transparent_source(dir.path());
    let reporter = SpyReporter::new();

    sync_ios(dir.path(), "demo", &reporter).unwrap();

    let notes = reporter.notes();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].starts_with("warning:") && notes[0].contains("transparent pixels"),
        "{notes:?}"
    );
    assert!(notes[0].contains("assets/icon.png"), "{notes:?}");
    let icon = dir
        .path()
        .join(layout::ios("demo").anchor)
        .join("icon_1024.png");
    assert_eq!(side(&icon), 1024);
}

#[test]
fn an_opaque_ios_icon_is_not_warned_about() {
    let dir = project(true);
    with_ios_scaffold(&dir);
    let reporter = SpyReporter::new();

    sync_ios(dir.path(), "demo", &reporter).unwrap();

    let notes = reporter.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("Icons:"), "{notes:?}");
}

#[test]
fn transparency_is_fine_where_the_platform_allows_it() {
    let dir = project(true);
    write_transparent_source(dir.path());
    let reporter = SpyReporter::new();

    sync_macos(dir.path(), "demo", &reporter).unwrap();

    let notes = reporter.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(!notes[0].contains("transparen"), "{notes:?}");
}
