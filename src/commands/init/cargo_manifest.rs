//! Reading and adapting the `Cargo.toml` of an existing project for Aimer.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value, value};

/// Crate types an Aimer app is built as: `cdylib` for Android, `staticlib` for
/// the Apple projects and `rlib` so the package stays linkable from Rust.
const CRATE_TYPES: [&str; 3] = ["cdylib", "staticlib", "rlib"];

/// The `Cargo.toml` that `aimer create` writes; the source of the `aimer`
/// dependency and the debug profile that `init` adds, so both commands agree.
const CARGO_TEMPLATE: &str = include_str!("../../../templates/Cargo.toml.template");

/// What `init` reads from the existing package to pre-fill its questions.
pub(super) struct CargoPackage {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
}

/// Parse `<dir>/Cargo.toml`, requiring a `[package]` to initialize.
pub(super) fn read(dir: &Path) -> anyhow::Result<(DocumentMut, CargoPackage)> {
    let path = dir.join("Cargo.toml");
    if !path.is_file() {
        bail!(
            "no Cargo.toml found in {} — run `aimer init` from a Cargo project root, or use `aimer create` for a new project",
            dir.display()
        );
    }
    let contents =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let document: DocumentMut = contents
        .parse()
        .with_context(|| format!("parsing {}", path.display()))?;

    let Some(package) = document.get("package").and_then(Item::as_table_like) else {
        bail!(
            "{} has no [package] table (virtual workspace?) — run `aimer init` inside a member package",
            path.display()
        );
    };
    let text = |key: &str| {
        package
            .get(key)
            .and_then(Item::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let Some(name) = text("name") else {
        bail!("{} has no [package].name", path.display());
    };
    let author = package
        .get("authors")
        .and_then(Item::as_array)
        .and_then(|authors| authors.iter().find_map(|author| author.as_str()))
        .map(str::to_string);

    let package = CargoPackage {
        name,
        version: text("version"),
        description: text("description"),
        author,
    };
    Ok((document, package))
}

/// Make the package buildable as an Aimer app: an Aimer-capable `[lib]`, the
/// `aimer` dependency and, unless a workspace above holds the profiles, the debug
/// profile Aimer needs. Existing settings are kept and only gaps are filled.
///
/// Returns a line for every change made, empty when the manifest already fit.
pub(super) fn adapt(document: &mut DocumentMut, dir: &Path) -> anyhow::Result<Vec<String>> {
    let mut changes = Vec::new();
    adapt_lib(document, dir, &mut changes)?;
    adapt_dependency(document, &mut changes)?;
    adapt_profile(document, dir, &mut changes)?;
    Ok(changes)
}

fn adapt_lib(
    document: &mut DocumentMut,
    dir: &Path,
    changes: &mut Vec<String>,
) -> anyhow::Result<()> {
    let lib = document
        .entry("lib")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .context("[lib] in Cargo.toml is not a table")?;

    if lib.get("path").is_none() && !dir.join("src/lib.rs").is_file() {
        // Aimer builds the app as a library; an app that only has `main.rs`
        // exposes that file as the library too, exactly as `aimer create` does.
        if !dir.join("src/main.rs").is_file() {
            bail!("found neither src/lib.rs nor src/main.rs to build the Aimer library from");
        }
        lib.insert("path", value("src/main.rs"));
        changes.push("[lib] path = \"src/main.rs\"".to_string());
    }

    let mut missing = Vec::new();
    match lib.get_mut("crate-type").and_then(Item::as_array_mut) {
        Some(existing) => {
            for crate_type in CRATE_TYPES {
                if !existing
                    .iter()
                    .any(|item| item.as_str() == Some(crate_type))
                {
                    existing.push(crate_type);
                    missing.push(crate_type);
                }
            }
        }
        None => {
            lib.insert("crate-type", value(Array::from_iter(CRATE_TYPES)));
            missing.extend(CRATE_TYPES);
        }
    }
    if !missing.is_empty() {
        changes.push(format!("[lib] crate-type += {}", missing.join(", ")));
    }
    Ok(())
}

fn adapt_dependency(document: &mut DocumentMut, changes: &mut Vec<String>) -> anyhow::Result<()> {
    let dependencies = document
        .entry("dependencies")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .context("[dependencies] in Cargo.toml is not a table")?;
    if dependencies.contains_key("aimer") {
        return Ok(());
    }

    let template: DocumentMut = CARGO_TEMPLATE
        .parse()
        .context("parsing the bundled Cargo.toml template")?;
    let aimer = template["dependencies"]["aimer"].clone();
    dependencies.insert("aimer", aimer);
    changes.push("[dependencies] aimer".to_string());
    Ok(())
}

/// Build Aimer's SIMD kernels optimized in debug builds, as the template does.
fn adapt_profile(
    document: &mut DocumentMut,
    dir: &Path,
    changes: &mut Vec<String>,
) -> anyhow::Result<()> {
    // Cargo reads profiles from the workspace root alone and warns about others.
    if outer_workspace(document, dir).is_some() {
        return Ok(());
    }
    let mut packages: &mut dyn TableLike = document.as_table_mut();
    for key in ["profile", "dev", "package"] {
        packages = packages
            .entry(key)
            .or_insert_with(|| {
                // Only the innermost table gets a header of its own.
                let mut table = Table::new();
                table.set_implicit(true);
                Item::Table(table)
            })
            .as_table_like_mut()
            .with_context(|| format!("`{key}` of the profile in Cargo.toml is not a table"))?;
    }
    if packages.contains_key("aimer_simd") {
        return Ok(());
    }

    let template: DocumentMut = CARGO_TEMPLATE
        .parse()
        .context("parsing the bundled Cargo.toml template")?;
    let bundled = template["profile"]["dev"]["package"]["aimer_simd"]
        .as_table()
        .context("the bundled Cargo.toml template has no aimer_simd profile")?;
    // A new table rather than a clone, which would keep its place in the template.
    let mut table = Table::new();
    for (key, item) in bundled.iter() {
        table.insert(key, item.clone());
    }
    *table.decor_mut() = bundled.decor().clone();
    packages.insert("aimer_simd", Item::Table(table));
    changes.push("[profile.dev.package.aimer_simd] opt-level = 3".to_string());
    Ok(())
}

/// The manifest of the workspace the package in `dir` is a member of, or `None`
/// when the package is its own root.
pub(super) fn outer_workspace(document: &DocumentMut, dir: &Path) -> Option<PathBuf> {
    if document.contains_key("workspace") {
        return None;
    }
    if let Some(named) = document
        .get("package")
        .and_then(|package| package.get("workspace"))
        .and_then(Item::as_str)
    {
        return Some(dir.join(named).join("Cargo.toml"));
    }
    // As Cargo does: the nearest manifest above with a `[workspace]` decides.
    for above in dir.ancestors().skip(1) {
        let path = above.join("Cargo.toml");
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(manifest) = contents.parse::<DocumentMut>() else {
            continue;
        };
        let Some(workspace) = manifest.get("workspace") else {
            continue;
        };
        let excluded = workspace
            .get("exclude")
            .and_then(Item::as_array)
            .is_some_and(|paths| {
                paths
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|path| dir.starts_with(above.join(path)))
            });
        return (!excluded).then_some(path);
    }
    None
}

/// The manifest of an outer workspace that still lacks the profile `init` would
/// have added to a package of its own, for the user to add it there.
pub(super) fn workspace_lacking_profile(document: &DocumentMut, dir: &Path) -> Option<PathBuf> {
    outer_workspace(document, dir).filter(|root| {
        let manifest = std::fs::read_to_string(root)
            .ok()
            .and_then(|contents| contents.parse::<DocumentMut>().ok());
        let set = manifest.is_some_and(|manifest| {
            manifest
                .get("profile")
                .and_then(|profile| profile.get("dev"))
                .and_then(|dev| dev.get("package"))
                .and_then(|packages| packages.get("aimer_simd"))
                .is_some()
        });
        !set
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(cargo: &str, files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "fn main() {}\n").unwrap();
        }
        std::fs::write(dir.path().join("Cargo.toml"), cargo).unwrap();
        dir
    }

    #[test]
    fn reads_the_package_metadata() {
        let dir = project(
            "[package]\nname = \"demo\"\nversion = \"1.2.3\"\ndescription = \"d\"\nauthors = [\"a\", \"b\"]\n",
            &[],
        );
        let (_, package) = read(dir.path()).unwrap();
        assert_eq!(package.name, "demo");
        assert_eq!(package.version.as_deref(), Some("1.2.3"));
        assert_eq!(package.description.as_deref(), Some("d"));
        assert_eq!(package.author.as_deref(), Some("a"));
    }

    #[test]
    fn inherited_version_is_not_a_default() {
        let dir = project(
            "[package]\nname = \"demo\"\nversion.workspace = true\n",
            &[],
        );
        assert!(read(dir.path()).unwrap().1.version.is_none());
    }

    #[test]
    fn rejects_a_missing_or_virtual_manifest() {
        let empty = tempfile::tempdir().unwrap();
        assert!(read(empty.path()).is_err());
        let workspace = project("[workspace]\nmembers = []\n", &[]);
        assert!(
            read(workspace.path())
                .err()
                .unwrap()
                .to_string()
                .contains("no [package]")
        );
    }

    #[test]
    fn adapts_a_binary_package() {
        let dir = project(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            &["src/main.rs"],
        );
        let (mut document, _) = read(dir.path()).unwrap();
        let changes = adapt(&mut document, dir.path()).unwrap();
        assert_eq!(changes.len(), 4, "{changes:?}");

        let parsed: toml::Value = toml::from_str(&document.to_string()).unwrap();
        assert_eq!(parsed["lib"]["path"].as_str(), Some("src/main.rs"));
        let crate_types: Vec<_> = parsed["lib"]["crate-type"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item.as_str())
            .collect();
        assert_eq!(crate_types, CRATE_TYPES);
        assert!(parsed["dependencies"]["aimer"]["git"].is_str());
    }

    #[test]
    fn keeps_existing_settings_and_is_idempotent() {
        let dir = project(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[lib]\ncrate-type = [\"rlib\", \"dylib\"]\n\n[dependencies]\naimer = \"1\"\nserde = \"1\"\n",
            &["src/lib.rs"],
        );
        let (mut document, _) = read(dir.path()).unwrap();
        adapt(&mut document, dir.path()).unwrap();

        let parsed: toml::Value = toml::from_str(&document.to_string()).unwrap();
        assert!(
            parsed["lib"].get("path").is_none(),
            "src/lib.rs is implicit"
        );
        let crate_types: Vec<_> = parsed["lib"]["crate-type"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item.as_str())
            .collect();
        assert_eq!(crate_types, ["rlib", "dylib", "cdylib", "staticlib"]);
        assert_eq!(parsed["dependencies"]["aimer"].as_str(), Some("1"));
        assert_eq!(parsed["dependencies"]["serde"].as_str(), Some("1"));

        assert!(adapt(&mut document, dir.path()).unwrap().is_empty());
    }

    #[test]
    fn needs_a_source_entry() {
        let dir = project("[package]\nname = \"demo\"\nversion = \"0.1.0\"\n", &[]);
        let (mut document, _) = read(dir.path()).unwrap();
        assert!(adapt(&mut document, dir.path()).is_err());
    }

    const PACKAGE: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";

    fn simd_opt_level(manifest: &str) -> Option<i64> {
        let parsed: toml::Value = toml::from_str(manifest).unwrap();
        parsed
            .get("profile")?
            .get("dev")?
            .get("package")?
            .get("aimer_simd")?
            .get("opt-level")?
            .as_integer()
    }

    #[test]
    fn builds_the_simd_kernels_optimized_in_debug() {
        let dir = project(PACKAGE, &["src/lib.rs"]);
        let (mut document, _) = read(dir.path()).unwrap();
        adapt(&mut document, dir.path()).unwrap();

        let written = document.to_string();
        assert_eq!(simd_opt_level(&written), Some(3));
        assert!(written.contains("\n[profile.dev.package.aimer_simd]\n"), "{written}");
        assert!(!written.contains("[profile]") && !written.contains("[profile.dev]"), "{written}");
        assert!(written.contains("# "), "the lines say why they are there: {written}");
        assert!(adapt(&mut document, dir.path()).unwrap().is_empty());
    }

    #[test]
    fn keeps_the_profile_settings_already_there() {
        let manifest = format!("{PACKAGE}\n[profile.dev]\ndebug = false\n\n[profile.dev.package.aimer_simd]\nopt-level = 1\n");
        let dir = project(&manifest, &["src/lib.rs"]);
        let (mut document, _) = read(dir.path()).unwrap();
        let changes = adapt(&mut document, dir.path()).unwrap();

        assert!(changes.iter().all(|change| !change.contains("profile")), "{changes:?}");
        assert_eq!(simd_opt_level(&document.to_string()), Some(1));

        let manifest = format!("{PACKAGE}\n[profile.dev]\ndebug = false\n");
        let dir = project(&manifest, &["src/lib.rs"]);
        let (mut document, _) = read(dir.path()).unwrap();
        adapt(&mut document, dir.path()).unwrap();

        assert!(document.to_string().contains("debug = false"));
        assert_eq!(simd_opt_level(&document.to_string()), Some(3));
    }

    #[test]
    fn leaves_the_profile_to_the_workspace_a_member_belongs_to() {
        let root = project("[workspace]\nmembers = [\"apps/demo\"]\n", &["apps/demo/src/lib.rs"]);
        let member = root.path().join("apps/demo");
        std::fs::write(member.join("Cargo.toml"), PACKAGE).unwrap();

        let (mut document, _) = read(&member).unwrap();
        assert_eq!(outer_workspace(&document, &member), Some(root.path().join("Cargo.toml")));
        adapt(&mut document, &member).unwrap();
        assert_eq!(simd_opt_level(&document.to_string()), None);
        assert_eq!(workspace_lacking_profile(&document, &member), Some(root.path().join("Cargo.toml")));

        let with_profile = "[workspace]\n\n[profile.dev.package.aimer_simd]\nopt-level = 3\n";
        std::fs::write(root.path().join("Cargo.toml"), with_profile).unwrap();
        assert_eq!(workspace_lacking_profile(&document, &member), None);
    }

    #[test]
    fn a_package_that_is_its_own_root_has_no_outer_workspace() {
        // Excluded from the workspace above it.
        let root = project("[workspace]\nexclude = [\"apps\"]\n", &["apps/demo/src/lib.rs"]);
        let excluded = root.path().join("apps/demo");
        std::fs::write(excluded.join("Cargo.toml"), PACKAGE).unwrap();
        let (document, _) = read(&excluded).unwrap();
        assert_eq!(outer_workspace(&document, &excluded), None);

        // A workspace of its own.
        let own = format!("{PACKAGE}\n[workspace]\n");
        std::fs::write(excluded.join("Cargo.toml"), own).unwrap();
        let (document, _) = read(&excluded).unwrap();
        assert_eq!(outer_workspace(&document, &excluded), None);
    }

    #[test]
    fn a_package_may_name_its_workspace() {
        let dir = project(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nworkspace = \"../root\"\n",
            &["src/lib.rs"],
        );
        let (document, _) = read(dir.path()).unwrap();
        assert_eq!(
            outer_workspace(&document, dir.path()),
            Some(dir.path().join("../root").join("Cargo.toml"))
        );
    }

    #[test]
    fn new_projects_get_the_profile() {
        assert_eq!(simd_opt_level(CARGO_TEMPLATE), Some(3));
    }
}
