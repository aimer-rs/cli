//! The `[icons]` table of `Aimer.toml`.

use serde::{Deserialize, Serialize};

/// Where the app icon comes from.
///
/// One square image is declared here and `aimer assemble` renders every size
/// each platform needs from it: the macOS and iOS `AppIcon` asset catalogs, the
/// Android launcher icons, the Linux and Windows application icons and the web
/// favicon.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconsMeta {
    /// Project-relative path of a square PNG, ideally 1024×1024 or larger.
    pub source: String,
}

#[cfg(test)]
mod tests {
    use crate::AimerManifest;

    #[test]
    fn the_icon_source_is_read_from_the_manifest() {
        let manifest: AimerManifest = toml::from_str(
            r#"
            [package]
            name = "App"

            [icons]
            source = "assets/icon.png"
            "#,
        )
        .unwrap();

        assert_eq!(manifest.icons.unwrap().source, "assets/icon.png");
    }

    #[test]
    fn a_manifest_without_icons_declares_none() {
        let manifest: AimerManifest = toml::from_str("[package]\nname = \"App\"\n").unwrap();

        assert!(manifest.icons.is_none());
    }

    #[test]
    fn an_icons_table_without_a_source_is_rejected() {
        let parsed = toml::from_str::<AimerManifest>("[package]\nname = \"App\"\n\n[icons]\n");

        assert!(parsed.is_err());
    }

    #[test]
    fn an_unset_icons_table_is_not_written_back() {
        let manifest = AimerManifest::new("App", "0.1.0", "", "", "");

        let text = toml::to_string_pretty(&manifest).unwrap();

        assert!(!text.contains("icons"), "{text}");
    }
}
