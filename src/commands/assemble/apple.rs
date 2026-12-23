//! Packaging for macOS and iOS: the compiled static library goes through the
//! app's Xcode project and comes out as a `.app`.

use std::path::Path;
use std::process::Command;

use super::bundle_stamp::BundleStamp;
use super::{
    IOS_PROJECT_DIR, IosPlan, MACOS_PROJECT_DIR, MACOS_RUST_TARGET, Reporter, Step, StepKind,
    app_name, artifact_path, clean_bundle, copy_lib, lib_name_of, link_flags, macos_app_path,
    xcode_configuration,
};
use crate::commands::run::helpers::host_arch;

/// What a run says when it opens the bundle of an earlier one.
const UNCHANGED: &str = "Nothing changed since the last build; opening the app as it is.";

/// An `xcodebuild` invocation for the project in `project_dir`.
pub(super) fn xcode_command(
    project_dir: &str,
    pkg_name: &str,
    app_name: &str,
    configuration: &str,
    sdk: Option<&str>,
    arch: &str,
) -> Command {
    let mut cmd = Command::new("xcodebuild");
    cmd.arg("-project")
        .arg(format!("{pkg_name}.xcodeproj"))
        .arg("-target")
        .arg(pkg_name)
        .arg("-configuration")
        .arg(configuration);
    if let Some(sdk) = sdk {
        cmd.arg("-sdk").arg(sdk);
    }
    // The scaffold names the product after its target, which is the Cargo
    // package; the override makes the bundle carry the application name.
    cmd.arg(format!("PRODUCT_NAME={app_name}"))
        .arg("SYMROOT=build")
        .arg("-arch")
        .arg(arch)
        .current_dir(project_dir);
    cmd
}

/// Turn the compiled macOS library into a launchable `.app` bundle and return
/// its path.
///
/// Shared by `aimer assemble macos` and the macOS leg of the `aimer run`
/// pipeline: the static archive is staged into the Xcode project, the bundle is
/// rebuilt from scratch and the registered assets land in `Contents/Resources`.
/// A run keeps the bundle it has when nothing in it would change.
pub(crate) fn package_macos(
    pkg_name: &str,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<String> {
    crate::commands::permissions::sync_macos(pkg_name, release, reporter)?;
    crate::commands::icons::sync_macos(Path::new("."), pkg_name, reporter)?;

    // The archive alone does not tell Xcode which frameworks to link, so the
    // list the compiler last wrote is turned into the project's xcconfig.
    link_flags::refresh(
        Path::new(MACOS_PROJECT_DIR),
        &link_flags::raw_path(MACOS_RUST_TARGET, release),
    )?;

    let lib_name = lib_name_of(pkg_name);
    let src_lib = artifact_path(MACOS_RUST_TARGET, &lib_name, release, ".a");
    let app_name = app_name();
    let artifact = macos_app_path(&app_name, release);
    let arch = host_arch();
    let xcode = xcode_command(
        MACOS_PROJECT_DIR,
        pkg_name,
        &app_name,
        xcode_configuration(release),
        None,
        arch,
    );
    let stamp = BundleStamp::new(Path::new("."), &artifact, &src_lib, pkg_name, &xcode);
    if reporter.reuses_bundles() && stamp.is_current() {
        reporter.note(UNCHANGED.to_string());
        return Ok(artifact);
    }

    clean_bundle(&artifact)?;
    copy_lib(
        &src_lib,
        "builds/macos/Libraries",
        &format!("lib{lib_name}.a"),
        reporter,
    )?;
    reporter.note(format!("Building Xcode project for {arch}..."));
    reporter.run(xcode, Step::new(StepKind::Xcode, "xcodebuild for macOS"))?;

    reporter.stage_assets(&format!("{artifact}/Contents/Resources"))?;
    stamp.save();
    Ok(artifact)
}

/// Turn the compiled iOS library into a launchable `.app` bundle and return its
/// path.
///
/// Shared by `aimer assemble ios` and the iOS leg of the `aimer run` pipeline.
pub(crate) fn package_ios(
    pkg_name: &str,
    plan: &IosPlan,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<String> {
    sync_ios_project(pkg_name, plan, release, reporter)?;

    let app_name = app_name();
    let artifact = plan.app_path(&app_name, release);
    let xcode = xcode_command(
        IOS_PROJECT_DIR,
        pkg_name,
        &app_name,
        xcode_configuration(release),
        Some(plan.sdk),
        plan.arch,
    );
    let src_lib = ios_library(pkg_name, plan, release);
    let stamp = BundleStamp::new(Path::new("."), &artifact, &src_lib, pkg_name, &xcode);
    if reporter.reuses_bundles() && stamp.is_current() {
        reporter.note(UNCHANGED.to_string());
        return Ok(artifact);
    }

    clean_bundle(&artifact)?;
    stage_ios_library(pkg_name, plan, release, reporter)?;
    reporter.note("Building Xcode project for iOS...".to_string());
    reporter.run(xcode, Step::new(StepKind::Xcode, "xcodebuild for iOS"))?;

    reporter.stage_assets(&artifact)?;
    stamp.save();
    Ok(artifact)
}

/// Hand the freshly compiled Rust library, and the frameworks it needs, to the
/// Xcode project. Every way of building the project (`xcodebuild build`, or
/// `archive` for `aimer package ios`) starts here.
pub(crate) fn stage_ios_inputs(
    pkg_name: &str,
    plan: &IosPlan,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    sync_ios_project(pkg_name, plan, release, reporter)?;
    stage_ios_library(pkg_name, plan, release, reporter)
}

/// Bring the Xcode project up to date with `Aimer.toml` and the frameworks the
/// library needs. Files that already say the same are left alone.
fn sync_ios_project(
    pkg_name: &str,
    plan: &IosPlan,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    crate::commands::live_activity::sync_ios(pkg_name, reporter)?;
    crate::commands::permissions::sync_ios(pkg_name, release, reporter)?;
    crate::commands::icons::sync_ios(Path::new("."), pkg_name, reporter)?;

    // The archive alone does not tell Xcode which frameworks to link, so the
    // list the compiler just wrote is turned into the project's xcconfig.
    link_flags::refresh(
        Path::new(IOS_PROJECT_DIR),
        &link_flags::raw_path(plan.rust_target, release),
    )
}

/// The static library the Rust build of `plan` leaves behind.
fn ios_library(pkg_name: &str, plan: &IosPlan, release: bool) -> String {
    artifact_path(plan.rust_target, &lib_name_of(pkg_name), release, ".a")
}

/// Copy the compiled library to where the Xcode project links it from.
fn stage_ios_library(
    pkg_name: &str,
    plan: &IosPlan,
    release: bool,
    reporter: &dyn Reporter,
) -> anyhow::Result<()> {
    copy_lib(
        &ios_library(pkg_name, plan, release),
        "builds/ios/Libraries",
        &format!("lib{}.a", lib_name_of(pkg_name)),
        reporter,
    )
}
