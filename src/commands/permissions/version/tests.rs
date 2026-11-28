use std::process::Command;
use std::sync::Mutex;

use super::*;
use crate::commands::assemble::Step;

struct SpyReporter(Mutex<Vec<String>>);

impl Reporter for SpyReporter {
    fn note(&self, message: String) {
        self.0.lock().unwrap().push(message);
    }

    fn run(&self, _cmd: Command, _step: Step) -> anyhow::Result<()> {
        Ok(())
    }
}

impl SpyReporter {
    fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    fn notes(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

const PLIST: &str = "<plist version=\"1.0\">\n<dict>\n    <key>CFBundleShortVersionString</key>\n    <string>1.0</string>\n    <key>CFBundleVersion</key>\n    <string>1</string>\n</dict>\n</plist>\n";

const GRADLE: &str = "android {\n    defaultConfig {\n        applicationId = \"com.example\"\n        versionCode = 1\n        versionName = \"1.0\"\n        versionNameSuffix = \"-x\"\n    }\n}\n";

#[test]
fn apple_versions_drop_the_prerelease_and_build_suffix() {
    assert_eq!(
        apple_entries("1.2.3-beta+4"),
        [("CFBundleShortVersionString".into(), "1.2.3".into())]
    );
    assert_eq!(apple_entries(" 0.1.0 ")[0].1, "0.1.0");
    assert!(apple_entries("").is_empty());
    assert!(apple_entries("-debug").is_empty());
}

#[test]
fn the_plist_gets_the_version_and_keeps_the_scaffold_entry_as_a_comment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Info.plist");
    std::fs::write(&path, PLIST).unwrap();
    let reporter = SpyReporter::new();

    sync_plist_file(&path, &apple_entries("2.5.0"), &reporter).unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("<string>2.5.0</string>"), "{written}");
    assert!(
        written.contains("aimer:overridden by [package] in Aimer.toml"),
        "{written}"
    );
    assert!(written.contains("<key>CFBundleVersion</key>\n    <string>1</string>"));
    let notes = reporter.notes();
    assert!(
        notes[0].contains("was \"1.0\", Aimer.toml sets \"2.5.0\""),
        "{notes:?}"
    );
    assert!(
        notes[1].contains("wrote CFBundleShortVersionString"),
        "{notes:?}"
    );
}

#[test]
fn syncing_again_or_with_a_new_version_rebuilds_the_block() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Info.plist");
    std::fs::write(&path, PLIST).unwrap();
    sync_plist_file(&path, &apple_entries("2.5.0"), &SpyReporter::new()).unwrap();
    let first = std::fs::read_to_string(&path).unwrap();

    sync_plist_file(&path, &apple_entries("2.5.0"), &SpyReporter::new()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first);

    sync_plist_file(&path, &apple_entries("3.0.0"), &SpyReporter::new()).unwrap();
    let second = std::fs::read_to_string(&path).unwrap();
    assert!(second.contains("<string>3.0.0</string>"), "{second}");
    assert!(!second.contains("<string>2.5.0</string>"), "{second}");
}

#[test]
fn a_plist_that_already_has_the_version_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Info.plist");
    std::fs::write(&path, PLIST).unwrap();
    let reporter = SpyReporter::new();

    sync_plist_file(&path, &apple_entries("1.0"), &reporter).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), PLIST);
    assert!(reporter.notes().is_empty(), "{:?}", reporter.notes());
}

#[test]
fn the_version_block_and_the_permissions_block_do_not_touch_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Info.plist");
    std::fs::write(&path, PLIST).unwrap();
    let permission = [("NSCameraUsageDescription".to_string(), "Scan".to_string())];
    super::super::sync_plist_file(&path, &permission, &SpyReporter::new()).unwrap();

    sync_plist_file(&path, &apple_entries("2.0.0"), &SpyReporter::new()).unwrap();
    sync_plist_file(&path, &[], &SpyReporter::new()).unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("NSCameraUsageDescription"), "{written}");
    assert!(!written.contains("aimer:version"), "{written}");
}

#[test]
fn gradle_lines_are_rewritten_in_place() {
    let out = gradle(GRADLE, Some("2.5.0"), Some(2_005_000));

    assert_eq!(
        out.text,
        "android {\n    defaultConfig {\n        applicationId = \"com.example\"\n        versionCode = 2005000\n        versionName = \"2.5.0\"\n        versionNameSuffix = \"-x\"\n    }\n}\n"
    );
    assert_eq!(out.wrote, ["versionCode 2005000", "versionName 2.5.0"]);
    assert!(out.missing.is_empty());
}

#[test]
fn gradle_keeps_a_setting_it_was_not_given_and_reports_one_it_cannot_find() {
    let only_name = gradle(GRADLE, Some("2.0.0"), None);
    assert!(only_name.text.contains("versionCode = 1\n"));

    let none = gradle("android {\n}\n", Some("2.0.0"), Some(1));
    assert_eq!(none.text, "android {\n}\n");
    assert_eq!(none.missing, ["versionName", "versionCode"]);
}

#[test]
fn gradle_handles_groovy_quoting_comments_and_line_endings() {
    let text = "    // versionName \"0\"\r\n    versionName \"1.0\"\r\n";

    let out = gradle(text, Some("a\"b$c"), None);

    assert_eq!(
        out.text,
        "    // versionName \"0\"\r\n    versionName = \"a\\\"b\\$c\"\r\n"
    );
}

#[test]
fn the_build_script_is_only_written_when_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("build.gradle.kts");
    std::fs::write(&path, GRADLE).unwrap();
    let reporter = SpyReporter::new();

    sync_gradle_file(&path, Some("1.0"), Some(1), &reporter).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), GRADLE);
    assert!(reporter.notes().is_empty(), "{:?}", reporter.notes());

    sync_gradle_file(&path, Some("1.1"), Some(1_001_000), &reporter).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("versionName = \"1.1\""), "{written}");
    assert!(
        reporter.notes()[0].contains("wrote versionCode 1001000, versionName 1.1"),
        "{:?}",
        reporter.notes()
    );
}
