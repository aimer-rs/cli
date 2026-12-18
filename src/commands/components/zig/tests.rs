use serde_json::json;

use super::*;

fn index() -> Value {
    let download = |version: &str| {
        json!({
            "aarch64-macos": {
                "tarball": format!("https://ziglang.org/download/{version}/zig-aarch64-macos-{version}.tar.xz"),
                "shasum": format!("sha-{version}"),
                "size": "1048576",
            },
        })
    };
    json!({
        "master": {
            "version": "0.18.0-dev.1",
            "aarch64-macos": {
                "tarball": "https://ziglang.org/builds/zig-aarch64-macos-0.18.0-dev.1.tar.xz",
                "shasum": "dev",
                "size": "1",
            },
        },
        "0.9.1": download("0.9.1"),
        "0.15.2": download("0.15.2"),
        "0.15.10": download("0.15.10"),
        "0.16.0": download("0.16.0"),
        "0.17.0-rc.1": download("0.17.0-rc.1"),
    })
}

#[test]
fn the_newest_stable_release_is_picked_by_version_not_by_text() {
    let release = pick(&index(), None, "aarch64-macos").unwrap();
    assert_eq!(release.version, "0.16.0");
    assert_eq!(
        release.url,
        "https://ziglang.org/download/0.16.0/zig-aarch64-macos-0.16.0.tar.xz"
    );
    assert_eq!(release.sha256, "sha-0.16.0");
    assert_eq!(release.size, 1_048_576);
}

#[test]
fn development_builds_and_prereleases_are_never_picked() {
    let release = pick(&index(), None, "aarch64-macos").unwrap();
    assert!(!release.version.contains("dev") && !release.version.contains("rc"));
    assert!(pick(&index(), Some("master"), "aarch64-macos").is_err());
}

#[test]
fn a_prefix_picks_the_newest_release_it_names() {
    // 0.15.10 is newer than 0.15.2 even though "0.15.2" sorts after it as text.
    assert_eq!(
        pick(&index(), Some("0.15"), "aarch64-macos").unwrap().version,
        "0.15.10"
    );
    assert_eq!(
        pick(&index(), Some("v0.15.2"), "aarch64-macos").unwrap().version,
        "0.15.2"
    );
}

#[test]
fn a_prefix_must_end_at_a_dot() {
    assert!(matches("0.15.2", "0.15"));
    assert!(matches("0.15.2", "0.15.2"));
    assert!(!matches("0.15.2", "0.1"));
    assert!(!matches("0.15.2", "0.15.20"));
}

#[test]
fn an_unknown_version_or_host_is_an_error_that_names_it() {
    let error = pick(&index(), Some("0.3"), "aarch64-macos").unwrap_err().to_string();
    assert!(error.contains("no Zig release matches '0.3'"), "{error}");
    let error = pick(&index(), None, "arm-macos").unwrap_err().to_string();
    assert!(error.contains("no download for arm-macos"), "{error}");
}

#[test]
fn a_download_that_is_not_https_is_refused() {
    let index = json!({
        "0.16.0": {
            "aarch64-macos": {
                "tarball": "http://example.com/zig.tar.xz",
                "shasum": "x",
                "size": "1",
            },
        },
    });
    let error = pick(&index, None, "aarch64-macos").unwrap_err().to_string();
    assert!(error.contains("refusing to download"), "{error}");
}

#[test]
fn host_keys_follow_the_index_naming() {
    assert_eq!(host_key("macos", "aarch64").unwrap(), "aarch64-macos");
    assert_eq!(host_key("linux", "x86_64").unwrap(), "x86_64-linux");
    assert_eq!(host_key("windows", "x86").unwrap(), "x86-windows");
    assert!(host_key("freebsd", "x86_64").is_err());
    assert!(host_key("linux", "sparc64").is_err());
}

#[test]
fn the_archive_is_unpacked_with_tar_into_the_destination() {
    let command = extract_command(Path::new("/stage/zig.archive"), Path::new("/stage/unpacked"));
    assert_eq!(command.get_program(), "tar");
    let args: Vec<_> = command.get_args().map(|arg| arg.to_string_lossy()).collect();
    assert_eq!(args, ["-xf", "/stage/zig.archive", "-C", "/stage/unpacked"]);
}

#[test]
fn only_a_directory_holding_the_executable_counts_as_zig() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    assert_eq!(unpacked_zig(dir.path()), None);

    let release = dir.path().join("zig-aarch64-macos-0.16.0");
    std::fs::create_dir(&release).unwrap();
    std::fs::write(release.join(if cfg!(windows) { "zig.exe" } else { "zig" }), "").unwrap();
    assert_eq!(unpacked_zig(dir.path()), Some(release));
}

#[test]
fn removing_zig_deletes_its_directory_and_is_a_no_op_when_absent() {
    let root = tempfile::tempdir().unwrap();
    assert!(!remove(root.path()).unwrap());

    std::fs::create_dir_all(dir(root.path()).join("lib")).unwrap();
    assert!(remove(root.path()).unwrap());
    assert!(!dir(root.path()).exists());
}
