//! One `rustc` command line, and whether its output may be cached.

use std::path::{Path, PathBuf};

use super::is_downloaded;

/// Options whose value may be the following argument.
const WITH_VALUE: &[&str] = &[
    "-C", "--codegen", "-L", "-l", "--cfg", "--check-cfg", "--crate-name", "--crate-type",
    "--emit", "--extern", "--out-dir", "--target", "-W", "--warn", "-A", "--allow", "-D",
    "--deny", "-F", "--forbid", "--cap-lints", "-Z", "--error-format", "--json", "--color",
    "--edition", "--diagnostic-width", "--remap-path-prefix",
];

/// A crate passed with `--extern`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Extern {
    /// Everything before the `=`: the name and its options.
    pub(super) name: String,
    pub(super) path: PathBuf,
}

/// A compiler call the cache can serve.
#[derive(Debug)]
pub(super) struct Invocation {
    pub(super) crate_name: String,
    pub(super) out_dir: PathBuf,
    /// Cargo's `-C extra-filename`, which tells the units of a crate apart.
    pub(super) extra_filename: String,
    /// Whether the source is the user's own and can change, unlike that of a
    /// crate cargo downloaded.
    pub(super) local: bool,
    /// Where the compiler keeps its incremental data. Set for local crates only.
    pub(super) incremental: Option<PathBuf>,
    /// Whether this compiles a downloaded crate's build script. Its executable
    /// is not stored, see [`super::build_script`].
    pub(super) build_script: bool,
    pub(super) externs: Vec<Extern>,
    /// The arguments that shape the output, without the paths that only say
    /// where this project keeps things.
    pub(super) key_args: Vec<String>,
}

impl Invocation {
    /// Read `args`, or return `None` when the call has to run normally.
    ///
    /// `build_out` is the `OUT_DIR` of the crate's build script. `local` allows
    /// a package that was not downloaded.
    pub(super) fn parse(
        args: &[String],
        cwd: &Path,
        cargo_home: &Path,
        build_out: Option<&Path>,
        local: bool,
    ) -> Option<Self> {
        let mut crate_name = None;
        let mut out_dir = None;
        let mut extra_filename = None;
        let mut incremental = None;
        let mut source = None;
        let mut crate_types = Vec::new();
        let mut externs = Vec::new();
        let mut native_paths = false;
        let mut links = false;
        let mut key_args = Vec::new();

        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let Some((flag, value)) = split(arg, &mut rest)? else {
                // The source file; `-` is a build script probing the compiler.
                if arg.starts_with('@') || arg == "-" || source.replace(arg).is_some() {
                    return None;
                }
                key_args.push(arg.clone());
                continue;
            };
            match (flag, value) {
                ("--crate-name", Some(value)) => crate_name = Some(value.to_string()),
                ("--out-dir", Some(value)) => {
                    out_dir = Some(cwd.join(value));
                    continue;
                }
                ("--crate-type", Some(value)) => crate_types.extend(value.split(',')),
                ("--emit", Some(value)) => links = value.split(',').any(|kind| kind == "link"),
                ("--extern", Some(value)) => {
                    if let Some((name, path)) = value.split_once('=') {
                        externs.push(Extern {
                            name: name.to_string(),
                            path: cwd.join(path),
                        });
                        continue;
                    }
                }
                ("-L", Some(value)) => {
                    let (kind, path) = value.split_once('=').unwrap_or(("all", value));
                    // Dependencies found through here are covered by the
                    // digests of the direct ones, which name their hashes.
                    if kind == "dependency" {
                        continue;
                    }
                    native_paths = true;
                    // A library this crate's own build script made may end up
                    // inside the output.
                    if build_out.is_some_and(|out| Path::new(path).starts_with(out)) {
                        return None;
                    }
                    // Cargo repeats the paths of dependencies' build scripts.
                    // They matter when linking, which a library does not do.
                    if is_unit_out_dir(Path::new(path)) {
                        continue;
                    }
                }
                ("-l", Some(value)) if value.starts_with("static") => return None,
                ("--target", Some(value)) if value.ends_with(".json") => return None,
                ("-C" | "--codegen", Some(value)) => {
                    if value.starts_with("incremental") {
                        // Says how to compile, not what. Cargo passes it for
                        // local packages only.
                        if local {
                            let path = value.strip_prefix("incremental=");
                            incremental = path.map(|path| cwd.join(path));
                            continue;
                        }
                        return None;
                    }
                    if let Some(extra) = value.strip_prefix("extra-filename=") {
                        extra_filename = Some(extra.to_string());
                    }
                }
                // Options that send the output elsewhere or replace the standard
                // library. Cargo passes none of them to a dependency.
                ("-o" | "--print" | "--sysroot" | "--test", _) => return None,
                _ => {}
            }
            key_args.push(flag.to_string());
            key_args.extend(value.map(str::to_string));
        }

        let proc_macro = crate_types == ["proc-macro"];
        let library = !crate_types.is_empty()
            && crate_types.iter().all(|kind| matches!(*kind, "lib" | "rlib"));
        let source = cwd.join(source?);
        let known_source = if local {
            source.starts_with(cwd)
        } else {
            is_downloaded(&source, cargo_home) && is_downloaded(cwd, cargo_home)
        };
        let crate_name = crate_name?;
        let build_script =
            !local && crate_types == ["bin"] && crate_name.starts_with("build_script_");
        let kind = library || ((proc_macro || build_script) && !native_paths);
        let cacheable = links && kind && known_source;
        // Cargo gives the executable of a build script a plain name.
        if build_script {
            extra_filename.get_or_insert_default();
        }
        cacheable.then_some(Self {
            crate_name,
            out_dir: out_dir?,
            extra_filename: extra_filename?,
            local,
            incremental,
            build_script,
            externs,
            key_args,
        })
    }

    /// Whether `file` in the output directory was made by this call. Older
    /// cargo versions keep the output of all crates in one directory.
    pub(super) fn owns(&self, file: &str) -> bool {
        let stem = format!("{}{}", self.crate_name, self.extra_filename);
        let Some((name, extension)) = file.rsplit_once('.') else {
            return false;
        };
        match extension {
            "d" => name == stem,
            "rlib" | "rmeta" | "dylib" | "so" => name.strip_prefix("lib") == Some(&stem),
            "dll" => name == stem,
            _ => false,
        }
    }
}

/// The option in `arg` with its value, taken from `rest` when it is separate.
/// The inner `None` is an argument that is not an option; the outer one is an
/// option whose value is missing.
fn split<'a>(
    arg: &'a str,
    rest: &mut impl Iterator<Item = &'a String>,
) -> Option<Option<(&'a str, Option<&'a str>)>> {
    if !arg.starts_with('-') || arg == "-" {
        return Some(None);
    }
    if WITH_VALUE.contains(&arg) {
        return Some(Some((arg, Some(rest.next()?))));
    }
    if arg.starts_with("--") {
        return Some(Some(match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        }));
    }
    // `-Copt-level=3`; arguments such as `-é` have no option letter to split at.
    match arg.split_at_checked(2) {
        Some((flag, value)) if WITH_VALUE.contains(&flag) && !value.is_empty() => {
            Some(Some((flag, Some(value))))
        }
        _ => Some(Some((arg, None))),
    }
}

/// Whether `path` is the `OUT_DIR` of some build script in a target directory.
fn is_unit_out_dir(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "build")
        && path.components().any(|part| part.as_os_str() == "out")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/h/.cargo";
    const CWD: &str = "/h/.cargo/registry/src/index/demo-1.0.0";

    fn args(extra: &[&str]) -> Vec<String> {
        let source = format!("{CWD}/src/lib.rs");
        let mut args = vec![
            "--crate-name", "demo", "--edition=2021", &source, "--error-format=json",
            "--crate-type", "lib", "--emit=dep-info,metadata,link", "-C", "metadata=1",
            "-C", "extra-filename=-abc", "--out-dir", "/p/target/debug/build/demo/abc/out",
            "-L", "dependency=/p/target/debug/build/dep/1/out",
            "--extern", "dep=/p/target/debug/build/dep/1/out/libdep-1.rmeta",
        ];
        args.extend(extra);
        args.into_iter().map(str::to_string).collect()
    }

    fn parse(args: &[String]) -> Option<Invocation> {
        Invocation::parse(args, Path::new(CWD), Path::new(HOME), Some(Path::new("/p/bs/out")), false)
    }

    fn replaced(from: &str, to: &str) -> Vec<String> {
        args(&[]).into_iter().map(|arg| arg.replace(from, to)).collect()
    }

    #[test]
    fn a_downloaded_library_is_cacheable() {
        let call = parse(&args(&[])).unwrap();
        assert_eq!(call.crate_name, "demo");
        assert_eq!(call.extra_filename, "-abc");
        assert_eq!(call.externs.len(), 1);
        assert_eq!(call.externs[0].name, "dep");
    }

    #[test]
    fn the_key_does_not_name_the_project() {
        let call = parse(&args(&["-L", "native=/p/target/debug/build/sys/2/out"])).unwrap();
        assert!(call.key_args.iter().all(|arg| !arg.contains("/p/")), "{:?}", call.key_args);
    }

    #[test]
    fn options_that_shape_the_output_are_in_the_key() {
        let plain = parse(&args(&[])).unwrap().key_args;
        for extra in [
            &["--cfg", "feature=\"x\""][..],
            &["-Copt-level=3"],
            &["--target", "aarch64-apple-darwin"],
            &["-L", "native=/opt/homebrew/lib"],
        ] {
            assert_ne!(parse(&args(extra)).unwrap().key_args, plain, "{extra:?}");
        }
    }

    #[test]
    fn local_sources_binaries_and_unusual_calls_are_not_cacheable() {
        assert!(parse(&replaced("/h/.cargo/registry", "/h/work")).is_none());
        assert!(parse(&replaced("lib.rs", "../../../../../../../x.rs").iter().map(|a| if a == "lib" { "bin".into() } else { a.clone() }).collect::<Vec<_>>()).is_none());
        assert!(parse(&replaced("dep-info,metadata,link", "metadata")).is_none());
        for extra in [
            &["-C", "incremental=/p/target/inc"][..],
            &["-l", "static=ssl"],
            &["-L", "native=/p/bs/out/lib"],
            &["--target", "custom.json"],
            &["--sysroot", "/s"],
            &["@args"],
            &["-"],
            &["-C"],
        ] {
            assert!(parse(&args(extra)).is_none(), "{extra:?}");
        }
    }

    #[test]
    fn a_local_package_is_cacheable_when_allowed_and_ignores_incremental() {
        let local = |args: &[String]| {
            Invocation::parse(args, Path::new("/w/demo"), Path::new(HOME), None, true)
        };
        let at = |extra: &[&str]| -> Vec<String> {
            args(extra).into_iter().map(|arg| arg.replace(CWD, "/w/demo")).collect()
        };
        let plain = local(&at(&[])).unwrap();
        let incremental = local(&at(&["-C", "incremental=/p/target/incremental"])).unwrap();
        assert!(plain.local);
        assert_eq!(plain.key_args, incremental.key_args);
        assert_eq!(incremental.incremental.as_deref(), Some(Path::new("/p/target/incremental")));
        assert!(local(&args(&[])).is_none(), "the source is outside the package");
    }

    #[test]
    fn a_downloaded_build_script_is_recognized() {
        let script = |name: &str| {
            let mut call = args(&[]);
            for (old, new) in [("demo", name), ("lib", "bin")] {
                let at = call.iter().position(|arg| arg == old).unwrap();
                call[at] = new.to_string();
            }
            parse(&call)
        };
        assert!(script("build_script_build").unwrap().build_script);
        assert!(script("demo").is_none(), "an ordinary program");
        assert!(!parse(&args(&[])).unwrap().build_script);
    }

    #[test]
    fn a_proc_macro_with_native_libraries_is_not_cacheable() {
        let mut call = args(&[]);
        let kind = call.iter().position(|arg| arg == "lib").unwrap();
        call[kind] = "proc-macro".to_string();
        assert!(parse(&call).is_some());
        call.extend(["-L".to_string(), "native=/p/target/debug/build/sys/2/out".to_string()]);
        assert!(parse(&call).is_none());
    }

    #[test]
    fn only_the_files_of_the_unit_are_its_own() {
        let call = parse(&args(&[])).unwrap();
        for own in ["libdemo-abc.rlib", "libdemo-abc.rmeta", "demo-abc.d", "libdemo-abc.dylib"] {
            assert!(call.owns(own), "{own}");
        }
        for other in ["libdemo-abd.rlib", "demo-abc.x.rcgu.o", "libother-abc.rlib", "demo"] {
            assert!(!call.owns(other), "{other}");
        }
    }
}
