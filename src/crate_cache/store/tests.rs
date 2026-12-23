use super::*;

const SOURCE: &str = "/h/.cargo/registry/src/i/demo-1/src/lib.rs";

struct Project {
    directory: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let directory = tempfile::Builder::new().prefix("my app ").tempdir().unwrap();
        fs::create_dir_all(directory.path().join("out")).unwrap();
        fs::create_dir_all(directory.path().join("build")).unwrap();
        Self { directory }
    }

    fn out(&self) -> PathBuf {
        self.directory.path().join("out")
    }

    fn build(&self) -> PathBuf {
        self.directory.path().join("build")
    }

    fn compile(&self, library: &str) {
        let escaped = |path: PathBuf| path.to_string_lossy().replace(' ', "\\ ");
        let library_path = self.out().join("libdemo-1.rlib");
        fs::write(&library_path, library).unwrap();
        fs::write(self.out().join("unrelated.o"), "x").unwrap();
        let generated = escaped(self.build().join("generated.rs"));
        let text = format!(
            "{}: {SOURCE} {generated}\n\n{SOURCE}:\n{generated}:\n\n# env-dep:MODE=fast\n# env-dep:OUT_DIR={}\n",
            escaped(library_path),
            self.build().display(),
        );
        fs::write(self.out().join("demo-1.d"), text).unwrap();
    }

    fn save(&self, store: &Store) -> bool {
        let (out, build) = (self.out(), self.build());
        let places = Places { out_dir: &out, build_out: Some(&build) };
        let message = format!("{{\"artifact\":\"{}/libdemo-1.rlib\"}}", out.display());
        let meta = Meta { messages: vec![message], ..Meta::default() };
        store
            .save(&key(), &call(), &places, meta, &sources(Path::new("/h/.cargo/x")), env("fast"))
            .unwrap()
    }

    fn restore(&self, store: &Store, mode: &'static str) -> Option<Vec<String>> {
        let (out, build) = (self.out(), self.build());
        let places = Places { out_dir: &out, build_out: Some(&build) };
        store.restore(&key(), &places, env(mode))
    }
}

fn call() -> Invocation {
    Invocation {
        crate_name: "demo".into(),
        out_dir: PathBuf::new(),
        extra_filename: "-1".into(),
        local: false,
        incremental: None,
        build_script: false,
        externs: Vec::new(),
        key_args: Vec::new(),
    }
}

fn key() -> Key {
    Key { id: "key".into(), slot: None }
}

fn sources(cwd: &Path) -> Sources<'_> {
    Sources {
        cwd,
        cargo_home: Path::new("/h/.cargo"),
        started: SystemTime::now(),
    }
}

fn env(mode: &'static str) -> impl Fn(&str) -> Option<OsString> {
    move |name| (name == "MODE").then(|| mode.into())
}

fn store() -> (tempfile::TempDir, Store) {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(directory.path().join("crates"));
    (directory, store)
}

#[test]
fn an_entry_moves_to_another_project_with_its_paths() {
    let (_directory, store) = store();
    let (first, second) = (Project::new(), Project::new());
    first.compile("library");
    assert!(first.save(&store));

    let messages = second.restore(&store, "fast").unwrap();

    let out = second.out();
    assert_eq!(messages, [format!("{{\"artifact\":\"{}/libdemo-1.rlib\"}}", out.display())]);
    assert_eq!(fs::read_to_string(out.join("libdemo-1.rlib")).unwrap(), "library");
    assert!(!out.join("unrelated.o").exists());
    let dep_info = fs::read_to_string(out.join("demo-1.d")).unwrap();
    assert!(!dep_info.contains("@AIMER"), "{dep_info}");
    let first_name = first.directory.path().file_name().unwrap().to_str().unwrap();
    assert!(!dep_info.contains(&first_name.replace(' ', "\\ ")), "{dep_info}");
    assert!(DepInfo::parse(&dep_info).sources.contains(&second.build().join("generated.rs")));
}

#[test]
fn another_value_of_a_variable_the_crate_read_is_a_miss() {
    let (_directory, store) = store();
    let project = Project::new();
    project.compile("library");
    assert!(project.save(&store));

    assert!(project.restore(&store, "slow").is_none());
    let meta = fs::read_to_string(store.root.join("key").join(META)).unwrap();
    assert!(meta.contains("MODE") && !meta.contains("fast"), "{meta}");
}

#[test]
fn a_damaged_entry_is_a_miss_and_is_replaced() {
    let (_directory, store) = store();
    let project = Project::new();
    project.compile("library");
    assert!(project.save(&store));
    fs::write(store.root.join("key").join("libdemo-1.rlib"), "lib").unwrap();

    assert!(project.restore(&store, "fast").is_none());
    assert!(project.save(&store));
    assert!(project.restore(&store, "fast").is_some());
}

#[test]
fn output_that_names_the_project_is_not_stored() {
    let (_directory, store) = store();
    let project = Project::new();
    project.compile(&format!("reads {}/data", project.build().display()));
    assert!(!project.save(&store));
    assert!(project.restore(&store, "fast").is_none());
}

#[test]
fn a_crate_that_reads_a_file_of_the_project_is_not_stored() {
    let (_directory, store) = store();
    let project = Project::new();
    project.compile("library");
    let dep_info = project.out().join("demo-1.d");
    let text = fs::read_to_string(&dep_info).unwrap();
    fs::write(&dep_info, format!("{text}/work/app/config.toml:\n")).unwrap();
    assert!(!project.save(&store));
}

#[test]
fn pruning_removes_the_least_recently_used_first() {
    let (_directory, store) = store();
    for (age, key) in [(300, "old"), (200, "middle"), (100, "new")] {
        let entry = store.root.join(key);
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join("lib"), [0; 100]).unwrap();
        fs::write(entry.join(META), "").unwrap();
        let used = SystemTime::now() - std::time::Duration::from_secs(age);
        File::options()
            .append(true)
            .open(entry.join(META))
            .unwrap()
            .set_times(FileTimes::new().set_modified(used))
            .unwrap();
    }
    store.prune(250);
    assert!(!store.root.join("old").exists());
    assert!(store.root.join("middle").exists() && store.root.join("new").exists());
    store.prune(0);
    assert!(!store.root.join("new").exists());
}

/// A path dependency with one source file, compiled for two projects.
struct Local {
    package: tempfile::TempDir,
    out: tempfile::TempDir,
}

impl Local {
    fn new() -> Self {
        let local = Self {
            package: tempfile::tempdir().unwrap(),
            out: tempfile::tempdir().unwrap(),
        };
        local.write("one");
        local
    }

    fn write(&self, text: &str) {
        fs::write(self.package.path().join("lib.rs"), text).unwrap();
    }

    fn key(&self) -> Key {
        Key { id: "id".into(), slot: Some("slot".into()) }
    }

    fn save(&self, store: &Store, library: &str, started: SystemTime) -> bool {
        let out = self.out.path();
        fs::write(out.join("libdemo-1.rlib"), library).unwrap();
        fs::write(out.join("demo-1.d"), "x: lib.rs\n\nlib.rs:\n").unwrap();
        let call = Invocation { local: true, ..call() };
        let places = Places { out_dir: out, build_out: None };
        let sources = Sources { started, ..sources(self.package.path()) };
        store.save(&self.key(), &call, &places, Meta::default(), &sources, |_| None).unwrap()
    }

    fn restore(&self, store: &Store) -> Option<String> {
        let out = tempfile::tempdir().unwrap();
        let places = Places { out_dir: out.path(), build_out: None };
        store.restore(&self.key(), &places, |_| None)?;
        Some(fs::read_to_string(out.path().join("libdemo-1.rlib")).unwrap())
    }
}

#[test]
fn a_local_crate_is_reused_only_for_the_same_content() {
    let (_directory, store) = store();
    let local = Local::new();
    assert!(local.save(&store, "from one", SystemTime::now()));
    assert_eq!(local.restore(&store).as_deref(), Some("from one"));

    local.write("two");
    assert_eq!(local.restore(&store), None);
    assert!(local.save(&store, "from two", SystemTime::now()));
    assert_eq!(local.restore(&store).as_deref(), Some("from two"));

    // Back to what it was, whatever the file times say.
    local.write("one");
    assert_eq!(local.restore(&store).as_deref(), Some("from one"));

    fs::remove_file(local.package.path().join("lib.rs")).unwrap();
    assert_eq!(local.restore(&store), None);
}

#[test]
fn a_local_crate_edited_while_it_compiled_is_not_stored() {
    let (_directory, store) = store();
    let local = Local::new();
    let started = SystemTime::now();
    local.write("edited");
    // An editor or a sync tool may put the old modification time back.
    #[cfg(unix)]
    File::options()
        .append(true)
        .open(local.package.path().join("lib.rs"))
        .unwrap()
        .set_times(FileTimes::new().set_modified(SystemTime::UNIX_EPOCH))
        .unwrap();
    assert!(!local.save(&store, "either", started));
    assert_eq!(local.restore(&store), None);
}

#[test]
fn only_the_latest_versions_of_a_local_crate_are_kept() {
    let (_directory, store) = store();
    let local = Local::new();
    for version in ["1", "2", "3", "4", "5"] {
        local.write(version);
        assert!(local.save(&store, version, SystemTime::now()));
    }
    assert_eq!(store.versions("slot").len(), LOCAL_VERSIONS);
    assert_eq!(local.restore(&store).as_deref(), Some("5"));
    local.write("1");
    assert_eq!(local.restore(&store), None);
}
