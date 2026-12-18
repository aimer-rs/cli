use super::toolchain::{Helper, Host, Route, missing_rust_target, route};
use std::ffi::{OsStr, OsString};

use super::*;
use crate::commands::aimer_ndk::NdkTarget;

const MAC: Host = Host {
    os: "macos",
    arch: "aarch64",
};
const LINUX: Host = Host {
    os: "linux",
    arch: "x86_64",
};
const WINDOWS: Host = Host {
    os: "windows",
    arch: "x86_64",
};

fn none(_: Helper) -> bool {
    false
}

fn all(_: Helper) -> bool {
    true
}

fn args_of(command: &Command) -> Vec<String> {
    command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn parse(args: &[&str]) -> CheckArgs {
    use clap::Parser;

    #[derive(Parser)]
    struct Wrapper {
        #[command(flatten)]
        check: CheckArgs,
    }
    Wrapper::try_parse_from(std::iter::once("check").chain(args.iter().copied()))
        .expect("valid check arguments")
        .check
}

#[test]
fn without_a_target_the_host_toolchain_is_used() {
    assert_eq!(route(None, MAC, none), Route::Cargo);
}

#[test]
fn android_triples_use_the_ndk_whatever_the_host() {
    for host in [MAC, LINUX, WINDOWS] {
        assert_eq!(
            route(Some("aarch64-linux-android"), host, none),
            Route::Android(NdkTarget::Arm64V8a)
        );
    }
    assert_eq!(
        route(Some("armv7-linux-androideabi"), MAC, none),
        Route::Android(NdkTarget::ArmeabiV7a)
    );
}

#[test]
fn an_abi_name_is_not_mistaken_for_a_triple() {
    assert_eq!(route(Some("arm64-v8a"), MAC, none), Route::Cargo);
}

#[test]
fn linux_from_another_host_needs_zigbuild() {
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-musl"] {
        assert_eq!(
            route(Some(triple), MAC, none),
            Route::Unequipped(Helper::Zigbuild)
        );
        assert_eq!(
            route(Some(triple), WINDOWS, all),
            Route::Helper(Helper::Zigbuild)
        );
    }
}

#[test]
fn linux_on_a_matching_linux_host_needs_nothing() {
    assert_eq!(
        route(Some("x86_64-unknown-linux-gnu"), LINUX, none),
        Route::Cargo
    );
}

#[test]
fn linux_of_another_architecture_needs_zigbuild_even_on_linux() {
    assert_eq!(
        route(Some("aarch64-unknown-linux-gnu"), LINUX, all),
        Route::Helper(Helper::Zigbuild)
    );
}

#[test]
fn windows_msvc_from_another_host_needs_xwin() {
    assert_eq!(
        route(Some("x86_64-pc-windows-msvc"), MAC, none),
        Route::Unequipped(Helper::Xwin)
    );
    assert_eq!(
        route(Some("aarch64-pc-windows-msvc"), LINUX, all),
        Route::Helper(Helper::Xwin)
    );
}

#[test]
fn windows_msvc_on_windows_needs_nothing_even_across_architectures() {
    for triple in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
        assert_eq!(route(Some(triple), WINDOWS, none), Route::Cargo);
    }
}

#[test]
fn windows_gnu_from_another_host_needs_zigbuild() {
    assert_eq!(
        route(Some("x86_64-pc-windows-gnu"), MAC, all),
        Route::Helper(Helper::Zigbuild)
    );
}

#[test]
fn targets_without_a_helper_use_cargo() {
    for triple in ["wasm32-unknown-unknown", "aarch64-apple-ios", "aarch64-apple-darwin"] {
        assert_eq!(route(Some(triple), MAC, none), Route::Cargo, "{triple}");
        assert_eq!(route(Some(triple), LINUX, none), Route::Cargo, "{triple}");
    }
}

#[test]
fn only_the_needed_helper_is_probed() {
    let asked = std::cell::RefCell::new(Vec::new());
    route(Some("x86_64-pc-windows-msvc"), MAC, |helper| {
        asked.borrow_mut().push(helper);
        false
    });
    assert_eq!(*asked.borrow(), [Helper::Xwin]);

    asked.borrow_mut().clear();
    route(Some("wasm32-unknown-unknown"), MAC, |helper| {
        asked.borrow_mut().push(helper);
        false
    });
    assert!(asked.borrow().is_empty());
}

#[test]
fn a_target_missing_from_rustup_is_named_with_its_fix() {
    let installed = "aarch64-apple-darwin\nwasm32-unknown-unknown\n";
    assert_eq!(
        missing_rust_target(Some(installed), "x86_64-pc-windows-msvc").as_deref(),
        Some("rustup target add x86_64-pc-windows-msvc")
    );
    assert_eq!(missing_rust_target(Some(installed), "wasm32-unknown-unknown"), None);
}

#[test]
fn without_rustup_the_target_is_left_to_cargo() {
    assert_eq!(missing_rust_target(None, "x86_64-pc-windows-msvc"), None);
}

#[test]
fn plain_check_has_no_extra_arguments() {
    assert_eq!(args_of(&cargo_check(&parse(&[]), None)), ["check"]);
}

#[test]
fn a_helper_wraps_check_and_keeps_every_option() {
    let args = parse(&[
        "--target",
        "x86_64-pc-windows-msvc",
        "--workspace",
        "--all-features",
        "--locked",
    ]);
    assert_eq!(
        args_of(&cargo_check(&args, Some(Helper::Xwin))),
        [
            "xwin",
            "check",
            "--workspace",
            "--target",
            "x86_64-pc-windows-msvc",
            "--all-features",
            "--locked"
        ]
    );
}

#[test]
fn package_features_and_trailing_arguments_reach_cargo() {
    let args = parse(&[
        "-p",
        "aimer_text",
        "--tests",
        "-F",
        "a,b",
        "--no-default-features",
        "--release",
        "--",
        "--message-format",
        "short",
    ]);
    assert_eq!(
        args_of(&cargo_check(&args, None)),
        [
            "check",
            "--package",
            "aimer_text",
            "--tests",
            "--features",
            "a,b",
            "--no-default-features",
            "--release",
            "--message-format",
            "short"
        ]
    );
}

#[test]
fn package_and_workspace_conflict() {
    use clap::Parser;

    #[derive(Parser)]
    struct Wrapper {
        #[command(flatten)]
        _check: CheckArgs,
    }
    assert!(Wrapper::try_parse_from(["check", "-p", "x", "--workspace"]).is_err());
}

#[test]
fn helpers_are_probed_with_help_because_zigbuild_rejects_version() {
    let cargo = OsStr::new("cargo");
    assert_eq!(
        Helper::Zigbuild.probe(cargo),
        (OsString::from("cargo-zigbuild"), &["--help"][..])
    );
    assert_eq!(
        Helper::Xwin.probe(cargo),
        (OsString::from("cargo"), &["xwin", "--help"][..])
    );
}

/// `cargo zigbuild check` is refused by cargo-zigbuild (cargo hands it
/// `zigbuild check`, and `zigbuild` is its build subcommand), so it is run as
/// the binary itself.
#[test]
fn zigbuild_is_run_directly_and_xwin_through_cargo() {
    let args = parse(&["--target", "x86_64-unknown-linux-gnu"]);

    let zigbuild = cargo_check(&args, Some(Helper::Zigbuild));
    assert_eq!(zigbuild.get_program(), "cargo-zigbuild");
    assert_eq!(
        args_of(&zigbuild),
        ["check", "--target", "x86_64-unknown-linux-gnu"]
    );

    let xwin = cargo_check(&args, Some(Helper::Xwin));
    assert_eq!(xwin.get_program(), "cargo");
    assert_eq!(
        args_of(&xwin),
        ["xwin", "check", "--target", "x86_64-unknown-linux-gnu"]
    );
}
