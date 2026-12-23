//! `aimer` standing in for `rustc` during a cached build.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;
use std::{env, fs};

use super::build_script::{self, Outcome};
use super::invocation::Invocation;
use super::work_dir::WorkDir;
use super::store::{Key, Meta, Places, Sources, Store};
use super::{LOG_ENV, STORE_ENV, TOOLCHAIN_ENV, cargo_home, is_downloaded, key};

pub(super) const REUSED: &str = "reused";
pub(super) const STORED: &str = "stored";
pub(super) const SKIPPED: &str = "skipped";

/// Handle this process as a compiler call when cargo started it as one, and
/// return its exit code. Returns `None` for an ordinary `aimer` command.
pub(crate) fn run_if_wrapper() -> Option<i32> {
    let store = env::var_os(STORE_ENV)?;
    let mut args = env::args_os().skip(1);
    let rustc = PathBuf::from(args.next()?);
    if rustc == Path::new(build_script::ARGUMENT) {
        return Some(run_build_script(
            &Store::new(store.into()),
            Path::new(&args.next()?),
            args.next()?.to_str()?,
        ));
    }
    if rustc.file_stem()? != "rustc" {
        return None;
    }
    let args: Vec<OsString> = args.collect();
    Some(match run(&Store::new(store.into()), &rustc, &args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("aimer: failed to run {}: {error}", rustc.display());
            1
        }
    })
}

fn run_build_script(store: &Store, original: &Path, code: &str) -> i32 {
    let outcome = match build_script::run(store, original, code) {
        Ok(Outcome::Failed(code)) => return code,
        Ok(Outcome::Reused) => REUSED,
        Ok(Outcome::Stored) => STORED,
        Ok(Outcome::NotCacheable) => SKIPPED,
        Err(error) => {
            eprintln!("aimer: failed to run {}: {error}", original.display());
            return 1;
        }
    };
    note(outcome);
    0
}

/// A cacheable call together with its key.
struct Lookup {
    call: Invocation,
    key: Key,
    cwd: PathBuf,
    cargo_home: PathBuf,
}

fn look_up(rustc: &Path, args: &[OsString], build_out: Option<&Path>) -> Option<Lookup> {
    let args: Option<Vec<String>> = args.iter().map(|arg| arg.to_str().map(String::from)).collect();
    let cwd = env::current_dir().ok()?;
    let cargo_home = cargo_home()?;
    let call = Invocation::parse(&args?, &cwd, &cargo_home, build_out, is_path_dependency(&cwd, &cargo_home))?;
    let toolchain = env::var(TOOLCHAIN_ENV).ok()?;
    let read = |name: &str| env::var_os(name);
    let key = Key {
        id: key::compute(&call, rustc, &toolchain, &cwd, build_out, read).ok()?,
        slot: call.local.then(|| key::slot(&call, &toolchain, &cwd)),
    };
    Some(Lookup { call, key, cwd, cargo_home })
}

/// Whether cargo is compiling a path dependency from outside the workspace,
/// which other projects may use too.
///
/// Cargo compiles those in their own directory and workspace members in that
/// of the workspace. The package being run is never one, and neither is
/// anything with an `Aimer.toml`: the asset macro reads that file and checks
/// for assets without the compiler knowing.
fn is_path_dependency(cwd: &Path, cargo_home: &Path) -> bool {
    env::var_os("CARGO_PRIMARY_PACKAGE").is_none()
        && env::var_os("CARGO_MANIFEST_DIR").is_some_and(|package| Path::new(&package) == cwd)
        && !is_downloaded(cwd, cargo_home)
        && !cwd.join("Aimer.toml").exists()
}

fn run(store: &Store, rustc: &Path, args: &[OsString]) -> io::Result<i32> {
    let build_out = env::var_os("OUT_DIR").map(PathBuf::from);
    let build_out = build_out.as_deref();
    let Some(Lookup { call, key, cwd, cargo_home }) = look_up(rustc, args, build_out) else {
        return run_plain(rustc, args);
    };
    if call.build_script {
        if !build_script::is_cached(&env::var("CARGO_PKG_NAME").unwrap_or_default()) {
            return run_plain(rustc, args);
        }
        let status = Command::new(rustc).args(args).status()?;
        if status.success() {
            // On an error the script stays as compiled and just runs every time.
            let _ = build_script::install(&call, &key.id);
        }
        return Ok(status.code().unwrap_or(1));
    }
    let places = Places {
        out_dir: &call.out_dir,
        build_out,
    };
    let read = |name: &str| env::var_os(name);

    if let Some(messages) = store.restore(&key, &places, read) {
        let mut stderr = io::stderr().lock();
        for message in messages {
            writeln!(stderr, "{message}")?;
        }
        note(REUSED);
        return Ok(0);
    }

    store.provide_incremental(&key, &call);
    let mut work_dir = key
        .slot
        .as_deref()
        .and_then(|slot| WorkDir::claim(store.root(), slot, &call.out_dir));
    let mut compiler = Command::new(rustc);
    match &work_dir {
        Some(work_dir) => compiler.args(work_dir.redirect(args)),
        None => compiler.args(args),
    };
    if let Some(build_out) = build_out {
        // Otherwise the names of generated files would tie the output, and
        // everything compiled against it, to this project.
        let mut remap = OsString::from("--remap-path-prefix=");
        remap.push(build_out);
        remap.push("=/aimer/build-script-output");
        compiler.arg(remap);
    }
    let started = SystemTime::now();
    let mut compiler = compiler.stderr(Stdio::piped()).spawn()?;
    let mut messages = Vec::new();
    if let Some(stderr) = compiler.stderr.take() {
        for line in BufReader::new(stderr).lines() {
            let mut line = line?;
            if let Some(work_dir) = &mut work_dir {
                line = work_dir.forward(line)?;
            }
            // Passed on at once: cargo starts dependents as soon as it reads
            // that the metadata is ready.
            writeln!(io::stderr(), "{line}")?;
            messages.push(line);
        }
    }
    let status = compiler.wait()?;
    if status.success() {
        if let Some(work_dir) = work_dir {
            work_dir.finish(&call)?;
        }
        let sources = Sources {
            cwd: &cwd,
            cargo_home: &cargo_home,
            started,
        };
        // The crate is built either way; a full disk only costs the entry.
        let saved = store.save(&key, &call, &places, describe(&call, messages), &sources, read);
        note(if saved.unwrap_or(false) { STORED } else { SKIPPED });
    }
    Ok(status.code().unwrap_or(1))
}

/// Run the compiler as if this process were not there.
fn run_plain(rustc: &Path, args: &[OsString]) -> io::Result<i32> {
    let mut compiler = Command::new(rustc);
    compiler.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(compiler.exec())
    }
    #[cfg(not(unix))]
    {
        Ok(compiler.status()?.code().unwrap_or(1))
    }
}

/// The readable part of an entry.
fn describe(call: &Invocation, messages: Vec<String>) -> Meta {
    let package = |name: &str| env::var(name).unwrap_or_default();
    let values = |flag: &str| {
        call.key_args
            .windows(2)
            .filter(|pair| pair[0] == flag)
            .map(|pair| pair[1].clone())
            .collect::<Vec<_>>()
    };
    let feature = |cfg: String| {
        Some(cfg.strip_prefix("feature=\"")?.strip_suffix('"')?.to_string())
    };
    Meta {
        name: package("CARGO_PKG_NAME"),
        version: package("CARGO_PKG_VERSION"),
        features: values("--cfg").into_iter().filter_map(feature).collect(),
        target: values("--target").pop(),
        codegen: values("-C"),
        messages,
        ..Meta::default()
    }
}

/// Add a line to the log of the build. One short write in append mode, so the
/// lines of parallel calls don't mix.
fn note(outcome: &str) {
    let Some(log) = env::var_os(LOG_ENV) else { return };
    let line = format!(
        "{outcome}\t{} {}\n",
        env::var("CARGO_PKG_NAME").unwrap_or_default(),
        env::var("CARGO_PKG_VERSION").unwrap_or_default()
    );
    if let Ok(mut log) = fs::File::options().append(true).open(log) {
        let _ = log.write_all(line.as_bytes());
    }
}
