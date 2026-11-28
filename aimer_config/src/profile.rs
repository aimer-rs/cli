use serde::{Deserialize, Serialize};

use crate::PackageMeta;

/// The `[profile]` table: settings that only apply to one build profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMeta {
    /// The `[profile.debug]` table, used by builds without `--release`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug: Option<DebugProfileMeta>,
}

/// The `[profile.debug]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugProfileMeta {
    /// The `[profile.debug.package]` table: `[package]` fields that debug
    /// builds use instead of the ones in `[package]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<PackageOverride>,
}

/// The fields of `[package]`, each optional: a field that is set replaces the
/// one in `[package]`, a field that is left out keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl PackageMeta {
    /// This package with the fields of `over` that are set.
    pub fn with_override(&self, over: &PackageOverride) -> PackageMeta {
        let pick = |own: &String, replacement: &Option<String>| {
            replacement.clone().unwrap_or_else(|| own.clone())
        };
        PackageMeta {
            name: pick(&self.name, &over.name),
            version: pick(&self.version, &over.version),
            description: pick(&self.description, &over.description),
            author: pick(&self.author, &over.author),
            group: pick(&self.group, &over.group),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::AimerManifest;

    fn parse(profile: &str) -> AimerManifest {
        toml::from_str(&format!(
            "[package]\nname = \"App\"\nversion = \"1.0.0\"\nauthor = \"Me\"\n{profile}"
        ))
        .unwrap()
    }

    #[test]
    fn the_table_is_optional() {
        let manifest = parse("");

        assert!(manifest.profile.is_none());
        assert_eq!(manifest.package_for(false).version, "1.0.0");
        assert_eq!(manifest.package_for(true).version, "1.0.0");
    }

    #[test]
    fn debug_builds_take_the_fields_that_are_set() {
        let manifest = parse("\n[profile.debug.package]\nversion = \"1.0.0-debug\"\n");

        let debug = manifest.package_for(false);
        assert_eq!(debug.version, "1.0.0-debug");
        assert_eq!(debug.name, "App");
        assert_eq!(debug.author, "Me");
    }

    #[test]
    fn release_builds_ignore_the_debug_table() {
        let manifest = parse("\n[profile.debug.package]\nversion = \"1.0.0-debug\"\n");

        assert_eq!(manifest.package_for(true).version, "1.0.0");
    }

    #[test]
    fn every_package_field_can_be_replaced() {
        let manifest = parse(
            "\n[profile.debug.package]\nname = \"App Dev\"\nversion = \"2.0.0\"\ndescription = \"d\"\nauthor = \"You\"\ngroup = \"com.example.dev\"\n",
        );

        let debug = manifest.package_for(false);
        assert_eq!(debug.name, "App Dev");
        assert_eq!(debug.version, "2.0.0");
        assert_eq!(debug.description, "d");
        assert_eq!(debug.author, "You");
        assert_eq!(debug.group, "com.example.dev");
    }

    #[test]
    fn an_empty_table_changes_nothing() {
        let manifest = parse("\n[profile.debug.package]\n");

        assert_eq!(manifest.package_for(false).version, "1.0.0");
    }

    #[test]
    fn the_table_survives_a_round_trip() {
        let manifest = parse("\n[profile.debug.package]\nversion = \"1.0.0-debug\"\n");

        let text = toml::to_string_pretty(&manifest).unwrap();
        let again: AimerManifest = toml::from_str(&text).unwrap();

        assert_eq!(again.profile, manifest.profile);
        assert!(!toml::to_string_pretty(&parse("")).unwrap().contains("profile"));
    }
}
