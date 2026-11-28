use super::*;

fn digest(parts: &[&str]) -> String {
    parts
        .iter()
        .fold(Fingerprint::new(), |f, p| f.part(p))
        .finish()
}

#[test]
fn a_step_is_fresh_only_for_the_input_and_output_it_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let mut lock = Lock::load(dir.path());
    lock.record("icons:macos", "in".into(), "out".into());

    assert!(lock.is_fresh("icons:macos", "in", "out"));
    assert!(!lock.is_fresh("icons:macos", "changed", "out"), "input");
    assert!(!lock.is_fresh("icons:macos", "in", "changed"), "output");
    assert!(!lock.is_fresh("icons:ios", "in", "out"), "other step");
}

#[test]
fn the_lock_survives_a_save_and_a_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut lock = Lock::load(dir.path());
    lock.record(
        "permissions:builds/ios/App/Info.plist",
        "a".into(),
        "b".into(),
    );
    lock.save().unwrap();

    let reloaded = Lock::load(dir.path());

    assert!(reloaded.is_fresh("permissions:builds/ios/App/Info.plist", "a", "b"));
    let text = std::fs::read_to_string(dir.path().join(LOCK_FILE)).unwrap();
    assert!(text.starts_with("# Aimer.lock"), "{text}");
}

#[test]
fn saving_an_unchanged_lock_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut lock = Lock::load(dir.path());
    lock.record("k", "a".into(), "b".into());
    lock.save().unwrap();
    let path = dir.path().join(LOCK_FILE);
    let first = std::fs::metadata(&path).unwrap().modified().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(20));
    Lock::load(dir.path()).save().unwrap();

    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), first);
}

#[test]
fn an_empty_lock_is_not_created() {
    let dir = tempfile::tempdir().unwrap();

    Lock::load(dir.path()).save().unwrap();

    assert!(!dir.path().join(LOCK_FILE).exists());
}

#[test]
fn forgetting_the_last_step_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut lock = Lock::load(dir.path());
    lock.record("k", "a".into(), "b".into());
    lock.save().unwrap();

    let mut lock = Lock::load(dir.path());
    lock.forget("k");
    lock.save().unwrap();

    assert!(!dir.path().join(LOCK_FILE).exists());
}

#[test]
fn an_unreadable_or_foreign_lock_is_treated_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(LOCK_FILE);

    std::fs::write(&path, "this is not toml = = =").unwrap();
    assert!(!Lock::load(dir.path()).is_fresh("k", "a", "b"));

    std::fs::write(
        &path,
        "version = 99\n[steps.k]\ninput = \"a\"\noutput = \"b\"\n",
    )
    .unwrap();
    assert!(!Lock::load(dir.path()).is_fresh("k", "a", "b"));
}

#[test]
fn keys_use_forward_slashes_on_every_host() {
    assert_eq!(
        Lock::key("permissions", Path::new("builds\\ios\\App\\Info.plist")),
        "permissions:builds/ios/App/Info.plist"
    );
}

#[test]
fn a_fingerprint_depends_on_every_part_and_where_the_parts_split() {
    assert_eq!(digest(&["a", "b"]), digest(&["a", "b"]));
    assert_ne!(digest(&["a", "b"]), digest(&["a", "c"]));
    assert_ne!(digest(&["ab", "c"]), digest(&["a", "bc"]));
}
