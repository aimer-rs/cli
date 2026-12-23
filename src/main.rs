use std::env::{set_current_dir, var_os};
use std::ffi::OsStr;
use std::path::Path;

use anyhow::Context;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::engine::ArgValueCompleter;

use crate::commands::version::VersionCommand;
use crate::targets::{MigrateTarget, Targets};

pub mod commands;
pub mod console;
mod consts;
mod crate_cache;
pub mod errors;
mod global_args;
mod inspector;
mod nightly;
pub mod resource_monitor;
pub mod session;
pub mod targets;
pub mod tui;

pub use aimer_config as config;

#[derive(Parser)]
#[command(name = "aimer")]
#[command(about = "Aimer Framework CLI", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Show the version of the CLI
    #[arg(short = 'v', long = "version")]
    version: bool,

    #[command(flatten)]
    global: global_args::GlobalArgs,
}

/// Initialise the tracing subscriber. Honours `RUST_LOG` if set, otherwise
/// defaults to `warn` (or `debug` when `--verbose` is passed).
///
/// Logs go to stderr: stdout carries command output and, for `aimer mcp`, the
/// JSON-RPC stream, which any log line would corrupt.
fn init_logging(verbose: bool) {
    use tracing_subscriber::{EnvFilter, fmt};

    let default_level = if verbose { "debug" } else { "warn" };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));
    let _ = fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

#[cfg(debug_assertions)]
fn apply_project_dir_override(project_dir: Option<&OsStr>) -> anyhow::Result<()> {
    match project_dir {
        Some(dir) => set_current_dir(Path::new(dir))
            .with_context(|| format!("failed to set current dir to '{}'", dir.to_string_lossy())),
        None => {
            tracing::debug!("MY_PROJECT_DIR is not set");
            Ok(())
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new project
    Create {
        /// Name of the project
        project_name: String,
    },

    /// Turn an existing Cargo project into an Aimer project
    Init {
        /// Cargo project directory (defaults to the current directory)
        path: Option<std::path::PathBuf>,
    },

    /// Read or search crate documentation from docs.rs or installed Rust toolchain docs
    Docs {
        /// Cargo package name or toolchain crate, for example `serde` or `std`
        crate_name: String,
        /// Item path relative to the crate root, for example `de::Deserialize`
        #[arg(conflicts_with = "search")]
        item_path: Option<String>,
        /// Search public item names, paths, and documentation text
        #[arg(long, conflicts_with = "item_path")]
        search: Option<String>,
        /// Exact crate version (defaults to Cargo.lock), or Rust toolchain for std/core/alloc
        #[arg(long)]
        version: Option<String>,
        /// Maximum search results to return (1–100; defaults to 20)
        #[arg(long, requires = "search")]
        limit: Option<usize>,
        /// Refresh the cached docs.rs crate index
        #[arg(long)]
        refresh: bool,
    },

    /// Run the project (interactive picker, or scriptable with
    /// --target/--device)
    Run {
        /// Build/run for this target without showing the picker
        #[arg(short, long, value_enum)]
        target: Option<Targets>,
        /// Run on the device with this id without showing the picker
        #[arg(short, long)]
        device: Option<String>,
        /// Select an Aimer package in the Cargo workspace.
        #[arg(short, long)]
        package: Option<String>,
        /// Print plain logs to stdout/stderr instead of the interactive console.
        /// Useful when running from an IDE or CI where no terminal is
        /// available.
        #[arg(long)]
        no_tui: bool,
        /// Use the full-screen TUI console instead of the default inline one.
        #[arg(long, conflicts_with = "no_tui")]
        tui: bool,
        /// Build, package and launch with the release profile
        #[arg(short, long)]
        release: bool,
        /// Do not start or register the private MCP control session.
        #[arg(long)]
        no_mcp: bool,
        /// Enable an unstable feature; needs `aimer +nightly run`
        #[arg(short = 'Z', value_enum, value_name = "FEATURE")]
        unstable: Vec<nightly::Feature>,
    },

    /// Expose a running Aimer session as an MCP server over stdio.
    #[cfg(feature = "mcp")]
    #[command(group(
        clap::ArgGroup::new("config_target")
            .args(["install", "json", "toml"])
            .multiple(true)
    ))]
    Mcp {
        /// Install the Aimer MCP server globally for one or more supported
        /// agents. The entry is not bound to any project. Without an agent,
        /// lists the supported agents.
        #[arg(
            long,
            value_name = "AGENT",
            num_args = 0..,
            value_delimiter = ',',
            conflicts_with_all = ["attach", "json", "toml", "project"]
        )]
        install: Option<Vec<String>>,
        /// Print the global MCP server entry as JSON (Claude Code / Cursor
        /// format) without installing it.
        #[arg(long, conflicts_with_all = ["attach", "toml", "project"])]
        json: bool,
        /// Print the global MCP server entry as TOML (Codex format) without
        /// installing it.
        #[arg(long, conflicts_with_all = ["attach", "json", "project"])]
        toml: bool,
        /// Project path used for automatic session discovery.
        #[arg(long, conflicts_with = "attach")]
        project: Option<std::path::PathBuf>,
        /// Attach to this exact session ID.
        #[arg(long, conflicts_with = "project")]
        attach: Option<String>,
        /// Return full, unabridged tool output instead of the compact form
        /// (same as AIMER_MCP_FULL_OUTPUT=1).
        #[arg(long, conflicts_with_all = ["install", "json", "toml"])]
        full_output: bool,
        /// Serve this client in its own process instead of sharing the
        /// workspace host with other agents on the same workspace.
        #[arg(long, conflicts_with_all = ["install", "json", "toml", "host"])]
        standalone: bool,
        /// Run as the shared workspace host (started automatically).
        #[arg(long, hide = true, conflicts_with_all = ["install", "json", "toml", "attach"])]
        host: bool,
    },

    /// Install Aimer's app workflow skill for one or more coding agents.
    Skill {
        /// Install the user-level skill for one or more agents. Without an
        /// agent, lists the supported agents.
        #[arg(
            long,
            value_name = "AGENT",
            num_args = 0..,
            value_delimiter = ',',
            required = true
        )]
        install: Vec<String>,
    },

    /// Send a click, key or gesture to the app a run session launched.
    Input(commands::input::InputArgs),

    /// Take a picture of the window of the app a run session launched.
    Screenshot(commands::screenshot::ScreenshotArgs),

    /// Print the widget tree of the app a run session launched.
    Tree(commands::tree::TreeArgs),

    /// Open the devtools on a running app: its widget tree and frame timings in a
    /// window, or the tree alone in this terminal
    #[command(visible_alias = "devtools")]
    Inspect(commands::inspect::InspectArgs),

    /// List live Aimer run sessions.
    Sessions {
        /// Restrict discovery to a project path.
        #[arg(long)]
        project: Option<std::path::PathBuf>,
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },

    /// Build the project for a target without launching it
    Build {
        /// Target to build for (defaults to aimer.toml's default_target)
        #[arg(short, long, value_enum)]
        target: Option<Targets>,
        /// Select an Aimer package in the Cargo workspace.
        #[arg(short, long)]
        package: Option<String>,
        /// Build in release mode
        #[arg(short, long)]
        release: bool,
    },

    /// Run `cargo check`, also for another target (--target <triple>) with its
    /// C toolchain set up
    Check(commands::check::CheckArgs),

    /// Assemble the distributable platform bundle (.app, .apk, .ipa, ...)
    Assemble {
        /// Target platform to bundle for (macos, android, ios, web, ...)
        #[arg(value_enum)]
        platform: Targets,
        /// Select an Aimer package in the Cargo workspace.
        #[arg(short, long)]
        package: Option<String>,
        /// Assemble in release mode
        #[arg(short, long)]
        release: bool,
    },

    /// Package the app: .dmg/.pkg/.tar.gz/.zip (macOS), .ipa (iOS), .aab/.apk (Android),
    /// .AppImage/.tar.gz/.zip (Linux), .exe/.msi/.zip (Windows)
    Package {
        /// Target platform to package for (macos, ios, android, linux or windows)
        #[arg(value_enum)]
        platform: Targets,
        /// Package format (default: dmg on macOS, ipa on iOS, aab on Android, appimage on
        /// Linux, exe on Windows)
        #[arg(short, long, value_enum)]
        format: Option<commands::package::PackageFormat>,
        /// Select an Aimer package in the Cargo workspace.
        #[arg(short, long)]
        package: Option<String>,
        /// Package a release build (the default; kept for explicitness)
        #[arg(short, long, conflicts_with = "debug")]
        release: bool,
        /// Package a debug build instead of the default release build
        #[arg(long)]
        debug: bool,
        /// macOS: code-sign the app and the package (see [macos.signing] in Aimer.toml)
        #[arg(long)]
        sign: bool,
        /// macOS: sign, then have Apple notarize the package and staple the ticket
        #[arg(long)]
        notarize: bool,
        /// iOS: upload the build to App Store Connect (see [ios.signing] in Aimer.toml)
        #[arg(long)]
        upload: bool,
    },

    /// Check that the required toolchains are installed
    Doctor,

    /// Remove build artifacts (builds/ and target/)
    Clean {
        /// Remove the compiled crates shared by all projects instead of this
        /// project's build artifacts
        #[arg(long)]
        crate_cache: bool,
    },

    /// Generate a shell completion script
    Completions {
        /// Shell to generate completions for (bash, zsh, fish, ...)
        shell: clap_complete::Shell,
        /// Install the script into the shell's completion directory instead of
        /// printing it to stdout
        #[arg(long)]
        install: bool,
    },

    /// Migrate platform build scaffolds to the latest version
    Migrate {
        /// Target to migrate (macos, windows, linux, android, ios, web, all)
        #[arg(value_enum)]
        target: MigrateTarget,

        /// Also replace scaffold files you may have edited (Info.plist,
        /// project.pbxproj, AndroidManifest.xml, icons, ...). Without it
        /// they are kept as they are.
        #[arg(long)]
        force: bool,
    },

    /// Manage the tools Aimer installs into ~/.aimer/bin (lists them by default)
    Components {
        #[command(subcommand)]
        action: Option<ComponentsAction>,
    },

    /// Update aimer to the latest release from GitHub
    Update {
        /// Only check whether a newer release exists
        #[arg(long)]
        check: bool,

        /// Install this release (for example `0.9.1`) instead of the latest
        #[arg(long = "to", value_name = "VERSION")]
        version: Option<String>,

        /// Reinstall even when the version is already installed
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum ComponentsAction {
    /// List the available components and whether they are installed
    List,

    /// Install one or more components into ~/.aimer
    Add {
        /// Components to install, for example `trunk` or `ndk` (`ndk@27` picks a version)
        #[arg(
            required = true,
            num_args = 1..,
            add = ArgValueCompleter::new(commands::components::complete_available)
        )]
        names: Vec<String>,

        /// Accept the licences a component requires (such as the Android SDK
        /// licence for the NDK) without asking
        #[arg(long)]
        accept_licenses: bool,
    },

    /// Rebuild or reinstall installed components
    Update {
        /// Components to update; without any, every installed one but the NDK
        #[arg(add = ArgValueCompleter::new(commands::components::complete_installed))]
        names: Vec<String>,

        /// Redo components that are already up to date
        #[arg(long)]
        force: bool,

        /// Accept the licences a component requires without asking
        #[arg(long)]
        accept_licenses: bool,
    },

    /// Remove one or more installed components
    Remove {
        /// Components to remove, for example `trunk`
        #[arg(
            required = true,
            num_args = 1..,
            add = ArgValueCompleter::new(commands::components::complete_installed)
        )]
        names: Vec<String>,
    },
}

fn main() -> anyhow::Result<()> {
    // Cargo runs `aimer` in place of the compiler during a cached build.
    if let Some(code) = crate_cache::run_if_wrapper() {
        std::process::exit(code);
    }

    // Dynamic, self-updating shell completions. When the shell invokes the
    // binary with `COMPLETE=<shell>` set, this generates completions from the
    // *current* command tree (so newly added subcommands appear automatically)
    // and exits. Must run before anything writes to stdout.
    clap_complete::env::CompleteEnv::with_factory(Cli::command).complete();

    let (nightly, args) = nightly::take_selector(std::env::args_os());
    let cli = Cli::parse_from(args);
    let unstable = match &cli.command {
        Some(Commands::Run { unstable, .. }) => unstable.as_slice(),
        _ => &[],
    };
    nightly::validate(nightly, unstable)?;
    nightly::enable(unstable);
    // Before anything starts a thread or a child process: see `apply_env`.
    cli.global.apply_env();
    init_logging(cli.global.verbose);

    #[cfg(debug_assertions)]
    apply_project_dir_override(var_os("MY_PROJECT_DIR").as_deref())?;

    commands::components::expose_on_path();

    if cli.version {
        VersionCommand::execute();
        return Ok(());
    }

    match &cli.command {
        Some(Commands::Create { project_name }) => {
            commands::create::execute(project_name)?;
        }
        Some(Commands::Init { path }) => {
            commands::init::execute(path.as_deref())?;
        }
        Some(Commands::Docs {
            crate_name,
            item_path,
            search,
            version,
            limit,
            refresh,
        }) => {
            commands::docs::execute(
                crate_name.clone(),
                item_path.clone(),
                search.clone(),
                version.clone(),
                *limit,
                *refresh,
            )?;
        }
        Some(Commands::Run {
            target,
            device,
            package,
            no_tui,
            tui,
            release,
            no_mcp,
            unstable: _,
        }) => {
            commands::run::execute_with_package(
                target.map(|t| t.to_string()),
                device.clone(),
                package.clone(),
                *no_tui,
                *release,
                *tui,
                *no_mcp,
            )?;
        }
        #[cfg(feature = "mcp")]
        Some(Commands::Mcp {
            project,
            attach,
            install,
            json,
            toml,
            full_output,
            standalone,
            host,
        }) => {
            if *json || *toml {
                let format = if *json {
                    commands::mcp_install::ConfigFormat::Json
                } else {
                    commands::mcp_install::ConfigFormat::Toml
                };
                println!("{}", commands::mcp_install::render_config(format)?);
            } else if let Some(agents) = install {
                if agents.is_empty() {
                    print!("{}", commands::mcp_install::list_agents());
                    return Ok(());
                }
                let reports = commands::mcp_install::install(agents)?;
                for report in reports {
                    let state = if report.changed {
                        "installed"
                    } else {
                        "already installed"
                    };
                    println!(
                        "Aimer MCP {state} for {} in {}",
                        report.agent,
                        report.path.display()
                    );
                }
            } else {
                let mode = if *host {
                    commands::mcp::ServeMode::Host
                } else if *standalone {
                    commands::mcp::ServeMode::Standalone
                } else {
                    commands::mcp::ServeMode::Shared
                };
                commands::mcp::execute(project.clone(), attach.clone(), *full_output, mode)?;
            }
        }
        Some(Commands::Skill { install }) => {
            if install.is_empty() {
                print!("{}", commands::skill_install::list_agents());
                return Ok(());
            }
            let reports = commands::skill_install::install(install)?;
            for report in reports {
                let state = if report.changed {
                    "installed"
                } else {
                    "already installed"
                };
                println!(
                    "Skill {} {state} for {} in {}",
                    report.skill,
                    report.agent,
                    report.path.display()
                );
            }
        }
        Some(Commands::Input(args)) => commands::input::execute(args)?,
        Some(Commands::Screenshot(args)) => commands::screenshot::execute(args)?,
        Some(Commands::Tree(args)) => commands::tree::execute(args)?,
        Some(Commands::Inspect(args)) => commands::inspect::execute(args)?,
        Some(Commands::Sessions { project, json }) => {
            commands::sessions::list_sessions(project.clone(), *json)?;
        }
        Some(Commands::Build {
            target,
            package,
            release,
        }) => {
            commands::build::execute_with_package(
                target.map(|t| t.to_string()),
                *release,
                package.clone(),
            )?;
        }
        Some(Commands::Check(args)) => commands::check::execute(args.clone())?,
        Some(Commands::Assemble {
            platform,
            package,
            release,
        }) => {
            commands::assemble::execute_with_package(
                platform.to_string(),
                *release,
                package.clone(),
            )?;
        }
        Some(Commands::Package {
            platform,
            format,
            package,
            release: _,
            debug,
            sign,
            notarize,
            upload,
        }) => {
            commands::package::execute_with_package(commands::package::PackageOptions {
                platform: platform.to_string(),
                format: *format,
                // Packaging is for distribution, so it builds release unless
                // `--debug` asks otherwise; `--release` just states the default.
                release: !*debug,
                package: package.clone(),
                sign: *sign,
                notarize: *notarize,
                upload: *upload,
            })?;
        }
        Some(Commands::Doctor) => {
            commands::doctor::execute()?;
        }
        Some(Commands::Clean { crate_cache }) => {
            if *crate_cache {
                commands::clean::execute_crate_cache()?;
            } else {
                commands::clean::execute()?;
            }
        }
        Some(Commands::Update {
            check,
            version,
            force,
        }) => {
            commands::update::execute(&commands::update::Options {
                check: *check,
                version: version.clone(),
                force: *force,
            })?;
        }
        Some(Commands::Components { action }) => {
            use commands::components::Action;
            commands::components::execute(match action {
                None | Some(ComponentsAction::List) => Action::List,
                Some(ComponentsAction::Add {
                    names,
                    accept_licenses,
                }) => Action::Add {
                    names: names.clone(),
                    accept_licenses: *accept_licenses,
                },
                Some(ComponentsAction::Remove { names }) => Action::Remove(names.clone()),
                Some(ComponentsAction::Update {
                    names,
                    force,
                    accept_licenses,
                }) => Action::Update {
                    names: names.clone(),
                    force: *force,
                    accept_licenses: *accept_licenses,
                },
            })?;
        }
        Some(Commands::Completions { shell, install }) => {
            commands::completions::execute(*shell, *install)?;
        }
        Some(Commands::Migrate { target, force }) => {
            commands::migrate::execute(target.as_str().to_string(), *force)?;
        }
        None => {
            Cli::parse_from(["aimer", "--help"]);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
