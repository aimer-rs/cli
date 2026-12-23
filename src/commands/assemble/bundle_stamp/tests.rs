use super::*;

const BUNDLE: &str = "builds/macos/build/Debug/App.app";
const LIBRARY: &str = "target/libapp.a";

/// A project with a library, an asset and a packaged app.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary project");
    for (path, text) in [
        (
            "Aimer.toml",
            "[package]\nname = \"App\"\n\n[assets]\nlogo = \"assets/logo.png\"\n",
        ),
        (LIBRARY, "library"),
        ("assets/logo.png", "logo"),
        (
            "builds/macos/app.xcodeproj/project.pbxproj",
            "path = main.swift;",
        ),
        ("builds/macos/app/main.swift", "swift"),
        ("builds/macos/app/Info.plist", "plist"),
        (
            "builds/macos/build/Debug/App.app/Contents/MacOS/App",
            "executable",
        ),
    ] {
        write(dir.path(), path, text);
    }
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("a file in a folder")).expect("its folder");
    fs::write(path, text).expect("the file");
}

fn stamp(root: &Path) -> BundleStamp {
    stamp_for(root, "Debug")
}

fn stamp_for(root: &Path, configuration: &str) -> BundleStamp {
    let mut xcode = Command::new("xcodebuild");
    xcode.arg(configuration).current_dir("builds/macos");
    BundleStamp::new(root, BUNDLE, LIBRARY, "app", &xcode)
}

/// Whether the bundle is still current after `change`.
fn survives(change: impl FnOnce(&Path)) -> bool {
    let dir = project();
    stamp(dir.path()).save();
    assert!(stamp(dir.path()).is_current(), "current before the change");
    change(dir.path());
    stamp(dir.path()).is_current()
}

#[test]
fn a_bundle_that_was_never_recorded_is_not_current() {
    assert!(!stamp(project().path()).is_current());
}

#[test]
fn a_bundle_is_current_until_something_it_is_made_from_changes() {
    assert!(survives(|_| {}));
    for path in [
        LIBRARY,
        "assets/logo.png",
        "builds/macos/app/main.swift",
        "builds/macos/app/Info.plist",
        "builds/macos/app/added.swift",
        "builds/macos/app.xcodeproj/project.pbxproj",
    ] {
        assert!(
            !survives(|root| write(root, path, "changed text")),
            "{path}"
        );
    }
}

#[test]
fn a_library_compiled_again_to_the_same_size_is_noticed() {
    assert!(!survives(|root| {
        std::thread::sleep(std::time::Duration::from_millis(5));
        write(root, LIBRARY, "LIBRARY");
    }));
}

#[test]
fn removed_files_and_another_asset_are_noticed() {
    assert!(!survives(|root| fs::remove_file(
        root.join("assets/logo.png")
    )
    .expect("removed")));
    assert!(!survives(|root| fs::remove_file(
        root.join("builds/macos/app/main.swift")
    )
    .expect("removed")));
    assert!(!survives(|root| write(
        root,
        "Aimer.toml",
        "[package]\nname = \"App\"\n"
    )));
}

#[test]
fn a_damaged_or_missing_bundle_is_packaged_again() {
    assert!(!survives(
        |root| fs::remove_dir_all(root.join(BUNDLE)).expect("removed")
    ));
    assert!(!survives(|root| write(
        root,
        &format!("{BUNDLE}/Contents/MacOS/App"),
        "x"
    )));
}

#[test]
fn another_way_of_building_is_noticed() {
    let dir = project();
    stamp(dir.path()).save();
    assert!(!stamp_for(dir.path(), "Release").is_current());
}

#[test]
fn what_a_build_or_an_open_xcode_window_writes_does_not_count() {
    assert!(survives(|root| {
        write(root, "builds/macos/Libraries/libapp.a", "copy");
        write(root, "builds/macos/build/log.txt", "log");
        write(root, "builds/macos/.DS_Store", "finder");
        // The first build of a new project leaves this folder behind, empty.
        fs::create_dir_all(root.join("builds/macos/app.xcodeproj/project.xcworkspace"))
            .expect("the folder");
        write(
            root,
            "builds/macos/app.xcodeproj/xcuserdata/me.plist",
            "window",
        );
    }));
}

#[test]
fn an_edit_made_while_the_bundle_was_packaged_is_not_lost() {
    let dir = project();
    let before = stamp(dir.path());
    write(
        dir.path(),
        "builds/macos/app/main.swift",
        "edited meanwhile",
    );
    before.save();
    assert!(!stamp(dir.path()).is_current());
}

#[test]
fn a_project_that_reads_files_from_elsewhere_is_always_packaged() {
    for mark in READS_ELSEWHERE {
        let dir = project();
        write(
            dir.path(),
            "builds/macos/app.xcodeproj/project.pbxproj",
            mark,
        );
        stamp(dir.path()).save();
        assert!(!stamp(dir.path()).is_current(), "{mark}");
    }
}

#[test]
fn a_forgotten_bundle_is_packaged_again() {
    assert!(!survives(|root| forget(
        &root.join(BUNDLE).to_string_lossy()
    )));
}
