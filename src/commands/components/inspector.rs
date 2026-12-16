//! What the installed inspector window was built from, so that one left behind
//! by `aimer update` can be told from one that is still good.

use std::path::Path;

/// Where the record is kept, under `~/.aimer`.
const RECORD: &str = "inspector-build";

/// The protocol of a window installed before builds were recorded.
pub(super) const FIRST_PROTOCOL: u32 = 1;

/// What an inspector window is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Build {
    /// The version of the framework, and its revision when it came from git.
    pub framework: String,
    /// The inspector protocol it speaks with an app.
    pub protocol: u32,
}

impl Build {
    /// What a window built by this `aimer` is built from.
    pub(super) fn current() -> Self {
        Self {
            framework: env!("AIMER_FRAMEWORK").to_owned(),
            protocol: aimer_prendre::PROTOCOL_VERSION,
        }
    }

    /// The record in the install `root`, if there is a readable one.
    pub(super) fn recorded(root: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(root.join(RECORD)).ok()?;
        let (framework, protocol) = text.trim_end().split_once('\n')?;
        Some(Self {
            framework: framework.to_owned(),
            protocol: protocol.parse().ok()?,
        })
    }

    /// Records in the install `root` that its window was built from this.
    pub(super) fn record(&self, root: &Path) -> std::io::Result<()> {
        std::fs::write(root.join(RECORD), format!("{}\n{}\n", self.framework, self.protocol))
    }

    /// Drops the record of the install `root`.
    pub(super) fn forget(root: &Path) {
        // There is none for a window installed before builds were recorded.
        let _ = std::fs::remove_file(root.join(RECORD));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_aimer_knows_the_framework_its_window_is_built_from() {
        let framework = Build::current().framework;
        assert!(framework.starts_with(|first: char| first.is_ascii_digit()), "`{framework}` is no version");
    }

    #[test]
    fn a_record_reads_back_as_written_and_a_broken_one_not_at_all() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(Build::recorded(root.path()), None);
        let build = Build { framework: "1.2.3+abc".into(), protocol: 4 };
        build.record(root.path()).unwrap();
        assert_eq!(Build::recorded(root.path()), Some(build));
        std::fs::write(root.path().join(RECORD), "1.2.3\nfour\n").unwrap();
        assert_eq!(Build::recorded(root.path()), None);
    }
}
