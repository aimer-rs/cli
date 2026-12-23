use super::*;

fn variables(extra: &[(&str, &str)]) -> impl Iterator<Item = (OsString, OsString)> {
    let mut all = vec![("TARGET", "aarch64-apple-darwin"), ("PATH", "/usr/bin"), ("TERM", "x")];
    all.extend(extra);
    all.into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect::<Vec<_>>()
        .into_iter()
}

fn key(extra: &[(&str, &str)]) -> Option<String> {
    key_of_run("code", variables(extra), &Some(b"clang 1".to_vec()))
}

#[test]
fn the_compiler_and_relevant_variables_are_in_the_key() {
    let plain = key(&[]).unwrap();
    assert_eq!(key(&[("OUT_DIR", "/p/out"), ("NUM_JOBS", "8")]).unwrap(), plain);
    assert_ne!(key(&[("CARGO_FEATURE_FIPS", "1")]).unwrap(), plain);
    assert_ne!(key(&[("SDKROOT", "/sdk")]).unwrap(), plain);
    let newer = key_of_run("code", variables(&[]), &Some(b"clang 2".to_vec()));
    assert_ne!(newer.unwrap(), plain);
    assert_eq!(key_of_run("code", variables(&[]), &None), None);
}

#[test]
fn custom_c_settings_run_the_script() {
    for name in [
        "CC", "HOST_CC", "CC_aarch64_apple_darwin", "TARGET_CFLAGS", "CPATH",
        "AWS_LC_SYS_CMAKE_BUILDER", "CMAKE", "OPENSSL_DIR", "PKG_CONFIG_PATH",
    ] {
        assert_eq!(key(&[(name, "x")]), None, "{name}");
        assert!(key(&[(name, "")]).is_some(), "{name}");
    }
    for name in ["CCACHE_DIR", "ARCH", "CARGO_CFG_TARGET_ARCH"] {
        assert!(key(&[(name, "x")]).is_some(), "{name}");
    }
}

struct Fixture {
    directory: tempfile::TempDir,
    store: Store,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().join("store"));
        Self { directory, store }
    }

    fn out(&self, project: &str) -> PathBuf {
        self.directory.path().join(project).join("out")
    }

    fn save(&self, search: Option<&str>) -> bool {
        let out = self.out("one");
        fs::create_dir_all(out.join("include")).unwrap();
        fs::write(out.join("include/a.h"), "header").unwrap();
        fs::write(out.join("liba.a"), "library").unwrap();
        let search = search.map_or(out.display().to_string(), str::to_string);
        let stdout = format!("cargo:rustc-link-search=native={search}\ncargo:rerun-if-env-changed=MODE\n");
        let places = Places { out_dir: &out, build_out: None };
        save(&self.store, "entry", &places, &stdout, "", |_| None).unwrap()
    }

    fn restore(&self, mode: Option<&str>) -> Option<String> {
        let out = self.out("two");
        let places = Places { out_dir: &out, build_out: None };
        let env = |name: &str| (name == "MODE").then(|| mode.map(OsString::from)).flatten();
        restore(&self.store.root().join("entry"), &places, env).map(|(stdout, _)| stdout)
    }
}

#[test]
fn the_output_moves_to_another_project() {
    let fixture = Fixture::new();
    assert!(fixture.save(None));
    let out = fixture.out("two");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("stale"), "").unwrap();

    let stdout = fixture.restore(None).unwrap();

    assert!(stdout.contains(&format!("native={}\n", out.display())), "{stdout}");
    assert_eq!(fs::read_to_string(out.join("include/a.h")).unwrap(), "header");
    assert!(out.join("liba.a").exists() && !out.join("stale").exists());
    assert_eq!(fixture.restore(Some("other")), None, "a watched variable changed");
}

#[test]
fn a_library_installed_on_the_machine_is_not_stored() {
    let fixture = Fixture::new();
    assert!(!fixture.save(Some("/opt/homebrew/lib")));
    assert_eq!(fixture.restore(None), None);
}

#[test]
fn output_that_names_the_project_is_not_stored() {
    let fixture = Fixture::new();
    let out = fixture.out("one");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("config"), out.display().to_string()).unwrap();
    assert!(!fixture.save(None));
}

#[cfg(unix)]
#[test]
fn the_launcher_runs_the_original_outside_a_cached_build() {
    let directory = tempfile::Builder::new().prefix("it's ").tempdir().unwrap();
    let path = |name: &str| directory.path().join(name);
    write_launcher(&path("original"), "unused", Path::new("/x"), "k").unwrap();
    fs::write(path("original"), "#!/bin/sh\necho original\n").unwrap();
    fs::write(path("aimer"), "#!/bin/sh\necho aimer $1 $3\n").unwrap();
    fs::set_permissions(path("aimer"), fs::metadata(path("original")).unwrap().permissions()).unwrap();
    write_launcher(&path("script"), "original", &path("aimer"), "k").unwrap();

    let run = |cached: bool| {
        let mut command = Command::new(path("script"));
        command.env_remove(super::super::STORE_ENV);
        if cached {
            command.env(super::super::STORE_ENV, "/store");
        }
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    assert_eq!(run(false), "original\n");
    assert_eq!(run(true), format!("aimer {ARGUMENT} k\n"));
    fs::remove_file(path("aimer")).unwrap();
    assert_eq!(run(true), "original\n", "aimer was uninstalled");
}
