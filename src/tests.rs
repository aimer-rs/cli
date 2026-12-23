use clap::Parser;
#[cfg(debug_assertions)]
use std::env::{current_dir, set_current_dir};

use super::{Cli, Commands, ComponentsAction};

#[cfg(debug_assertions)]
#[test]
fn runtime_project_dir_override_uses_the_launch_environment() {
    let original = current_dir().unwrap();
    let project = tempfile::tempdir().unwrap();

    super::apply_project_dir_override(Some(project.path().as_os_str())).unwrap();
    // Canonicalize both sides: on Windows `current_dir()` omits the `\\?\`
    // verbatim prefix that `Path::canonicalize()` adds, so comparing the raw
    // and canonical forms directly would mismatch there.
    assert_eq!(
        current_dir().unwrap().canonicalize().unwrap(),
        project.path().canonicalize().unwrap()
    );

    set_current_dir(original).unwrap();
}

#[test]
fn ordinary_run_remains_accepted() {
    assert!(Cli::try_parse_from(["aimer", "run"]).is_ok());
}

#[test]
fn removed_unstable_flags_are_no_longer_accepted() {
    assert!(Cli::try_parse_from(["aimer", "run", "-Z", "hot-reload"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "run", "--verbose-widget-ir"]).is_err());
}

#[test]
fn run_accepts_the_crate_cache_feature() {
    let cli = Cli::try_parse_from(["aimer", "run", "-Z", "crate-cache"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Run { unstable, .. }) if unstable == [super::nightly::Feature::CrateCache]
    ));
}

#[test]
fn run_accepts_the_release_flag() {
    let cli = Cli::try_parse_from(["aimer", "run", "--release"]).unwrap();

    assert!(matches!(
        cli.command,
        Some(Commands::Run { release: true, .. })
    ));
}

#[test]
fn run_build_and_assemble_accept_a_package_selector() {
    let run = Cli::try_parse_from(["aimer", "run", "-p", "moewmoew"]).unwrap();
    assert!(matches!(
        run.command,
        Some(Commands::Run {
            package: Some(package),
            ..
        }) if package == "moewmoew"
    ));

    let build =
        Cli::try_parse_from(["aimer", "build", "--package", "moewmoew", "--target", "web"])
            .unwrap();
    assert!(matches!(
        build.command,
        Some(Commands::Build {
            package: Some(package),
            ..
        }) if package == "moewmoew"
    ));

    let assemble =
        Cli::try_parse_from(["aimer", "assemble", "android", "-p", "moewmoew"]).unwrap();
    assert!(matches!(
        assemble.command,
        Some(Commands::Assemble {
            package: Some(package),
            ..
        }) if package == "moewmoew"
    ));
}

#[test]
fn package_defaults_to_no_explicit_format_and_accepts_short_flags() {
    use crate::commands::package::PackageFormat;

    let default = Cli::try_parse_from(["aimer", "package", "macos"]).unwrap();
    assert!(matches!(
        default.command,
        Some(Commands::Package {
            format: None,
            release: false,
            debug: false,
            ..
        })
    ));

    let debug = Cli::try_parse_from(["aimer", "package", "macos", "--debug"]).unwrap();
    assert!(matches!(
        debug.command,
        Some(Commands::Package { debug: true, .. })
    ));
    assert!(Cli::try_parse_from(["aimer", "package", "macos", "--debug", "-r"]).is_err());

    let pkg =
        Cli::try_parse_from(["aimer", "package", "macos", "-f", "pkg", "-r", "-p", "app"])
            .unwrap();
    assert!(matches!(
        pkg.command,
        Some(Commands::Package {
            format: Some(PackageFormat::Pkg),
            release: true,
            package: Some(package),
            ..
        }) if package == "app"
    ));

    let dmg = Cli::try_parse_from(["aimer", "package", "macos", "--format", "dmg"]).unwrap();
    assert!(matches!(
        dmg.command,
        Some(Commands::Package {
            format: Some(PackageFormat::Dmg),
            ..
        })
    ));

    // Every format is a valid value; whether it suits the platform is
    // decided later, so only a name that is not a format fails to parse.
    assert!(Cli::try_parse_from(["aimer", "package", "macos", "-f", "rar"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "package", "macos", "-f", "zip"]).is_ok());

    let ios = Cli::try_parse_from(["aimer", "package", "ios", "--upload"]).unwrap();
    assert!(matches!(
        ios.command,
        Some(Commands::Package {
            format: None,
            upload: true,
            ..
        })
    ));
    let aab = Cli::try_parse_from(["aimer", "package", "android", "-f", "apk"]).unwrap();
    assert!(matches!(
        aab.command,
        Some(Commands::Package {
            format: Some(PackageFormat::Apk),
            ..
        })
    ));
    for (value, expected) in [
        ("appimage", PackageFormat::Appimage),
        ("tar.gz", PackageFormat::TarGz),
        ("tar-gz", PackageFormat::TarGz),
        ("zip", PackageFormat::Zip),
    ] {
        let linux = Cli::try_parse_from(["aimer", "package", "linux", "-f", value]).unwrap();
        assert!(
            matches!(linux.command, Some(Commands::Package { format: Some(f), .. }) if f == expected),
            "{value}"
        );
    }
    for (value, expected) in [
        ("exe", PackageFormat::Exe),
        ("msi", PackageFormat::Msi),
        ("zip", PackageFormat::Zip),
    ] {
        let windows =
            Cli::try_parse_from(["aimer", "package", "windows", "-f", value]).unwrap();
        assert!(
            matches!(windows.command, Some(Commands::Package { format: Some(f), .. }) if f == expected),
            "{value}"
        );
    }
    let ipa = Cli::try_parse_from(["aimer", "package", "ios", "-f", "ipa"]).unwrap();
    assert!(matches!(
        ipa.command,
        Some(Commands::Package {
            format: Some(PackageFormat::Ipa),
            ..
        })
    ));

    let signed =
        Cli::try_parse_from(["aimer", "package", "macos", "--sign", "--notarize"]).unwrap();
    assert!(matches!(
        signed.command,
        Some(Commands::Package {
            sign: true,
            notarize: true,
            ..
        })
    ));
    assert!(matches!(
        default.command,
        Some(Commands::Package {
            sign: false,
            notarize: false,
            ..
        })
    ));
}

#[test]
fn run_can_disable_automatic_mcp_registration() {
    let cli = Cli::try_parse_from(["aimer", "run", "--no-mcp"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Run { no_mcp: true, .. })
    ));
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_project_and_exact_attach_are_mutually_exclusive() {
    assert!(
        Cli::try_parse_from(["aimer", "mcp", "--project", ".", "--attach", "abc"]).is_err()
    );
    assert!(Cli::try_parse_from(["aimer", "mcp", "--attach", "abc"]).is_ok());
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_install_accepts_multiple_agents() {
    let cli = Cli::try_parse_from(["aimer", "mcp", "--install", "codex", "claude"]).unwrap();

    assert!(matches!(
        cli.command,
        Some(Commands::Mcp {
            install: Some(agents),
            ..
        }) if agents == vec!["codex", "claude"]
    ));
}

#[cfg(feature = "mcp")]
#[test]
fn bare_install_flags_parse_with_no_agents() {
    assert!(matches!(
        Cli::try_parse_from(["aimer", "mcp", "--install"]).unwrap().command,
        Some(Commands::Mcp { install: Some(agents), .. }) if agents.is_empty()
    ));
    assert!(matches!(
        Cli::try_parse_from(["aimer", "skill", "--install"]).unwrap().command,
        Some(Commands::Skill { install }) if install.is_empty()
    ));
    assert!(Cli::try_parse_from(["aimer", "skill"]).is_err());
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_standalone_and_host_flags_parse_and_conflict() {
    assert!(matches!(
        Cli::try_parse_from(["aimer", "mcp", "--standalone"])
            .unwrap()
            .command,
        Some(Commands::Mcp {
            standalone: true,
            host: false,
            ..
        })
    ));
    assert!(matches!(
        Cli::try_parse_from(["aimer", "mcp", "--host", "--project", "."])
            .unwrap()
            .command,
        Some(Commands::Mcp {
            host: true,
            standalone: false,
            ..
        })
    ));
    assert!(Cli::try_parse_from(["aimer", "mcp", "--host", "--standalone"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--host", "--attach", "abc"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--standalone", "--json"]).is_err());
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_global_flag_is_removed() {
    assert!(Cli::try_parse_from(["aimer", "mcp", "--global"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--install", "codex", "--global"]).is_err());
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_json_and_toml_print_without_installing() {
    let cli = Cli::try_parse_from(["aimer", "mcp", "--json"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Mcp {
            json: true,
            toml: false,
            install: None,
            ..
        })
    ));
    assert!(Cli::try_parse_from(["aimer", "mcp", "--toml"]).is_ok());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--json", "--toml"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--json", "--install", "codex"]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--toml", "--attach", "abc"]).is_err());
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_install_rejects_project_and_exact_attach_combinations() {
    assert!(
        Cli::try_parse_from(["aimer", "mcp", "--install", "codex", "--project", "."]).is_err()
    );
    assert!(Cli::try_parse_from(["aimer", "mcp", "--json", "--project", "."]).is_err());
    assert!(Cli::try_parse_from(["aimer", "mcp", "--toml", "--project", "."]).is_err());
    assert!(
        Cli::try_parse_from(["aimer", "mcp", "--install", "codex", "--attach", "abc"]).is_err()
    );
}

#[test]
fn run_defaults_to_the_inline_console() {
    let cli = Cli::try_parse_from(["aimer", "run"]).unwrap();

    assert!(matches!(
        cli.command,
        Some(Commands::Run {
            tui: false,
            no_tui: false,
            ..
        })
    ));
}

#[test]
fn tui_flag_selects_the_full_screen_console() {
    let cli = Cli::try_parse_from(["aimer", "run", "--tui"]).unwrap();

    assert!(matches!(cli.command, Some(Commands::Run { tui: true, .. })));
}

#[test]
fn update_takes_check_target_version_and_force() {
    let cli = Cli::try_parse_from(["aimer", "update"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Update {
            check: false,
            version: None,
            force: false
        })
    ));
    let cli = Cli::try_parse_from(["aimer", "update", "--check", "--to", "0.9.1", "--force"])
        .unwrap();
    let Some(Commands::Update {
        check,
        version,
        force,
    }) = cli.command
    else {
        panic!("expected update");
    };
    assert!(check && force);
    assert_eq!(version.as_deref(), Some("0.9.1"));
}

#[test]
fn components_update_takes_names_or_none() {
    for (line, expected, forced) in [
        (&["aimer", "components", "update"][..], &[][..], false),
        (&["aimer", "components", "update", "inspector", "--force"][..], &["inspector"][..], true),
    ] {
        let cli = Cli::try_parse_from(line).unwrap();
        let Some(Commands::Components {
            action: Some(ComponentsAction::Update { names, force, .. }),
        }) = cli.command
        else {
            panic!("{line:?} is not an update");
        };
        assert_eq!(names, expected);
        assert_eq!(force, forced);
    }
}

#[test]
fn components_defaults_to_listing() {
    let cli = Cli::try_parse_from(["aimer", "components"]).unwrap();

    assert!(matches!(
        cli.command,
        Some(Commands::Components { action: None })
    ));
}

#[test]
fn components_add_and_remove_take_names() {
    let cli =
        Cli::try_parse_from(["aimer", "components", "add", "trunk", "wasm-pack"]).unwrap();
    let Some(Commands::Components {
        action:
            Some(ComponentsAction::Add {
                names,
                accept_licenses,
            }),
    }) = cli.command
    else {
        panic!("expected components add");
    };
    assert_eq!(names, ["trunk", "wasm-pack"]);
    assert!(!accept_licenses);

    let cli = Cli::try_parse_from(["aimer", "components", "add", "ndk", "--accept-licenses"])
        .unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Components {
            action: Some(ComponentsAction::Add {
                accept_licenses: true,
                ..
            })
        })
    ));

    let cli = Cli::try_parse_from(["aimer", "components", "remove", "trunk"]).unwrap();
    assert!(matches!(
        cli.command,
        Some(Commands::Components {
            action: Some(ComponentsAction::Remove { .. })
        })
    ));
}

#[test]
fn components_add_requires_a_name() {
    assert!(Cli::try_parse_from(["aimer", "components", "add"]).is_err());
}

#[test]
fn tui_and_no_tui_are_mutually_exclusive() {
    assert!(Cli::try_parse_from(["aimer", "run", "--tui", "--no-tui"]).is_err());
}
