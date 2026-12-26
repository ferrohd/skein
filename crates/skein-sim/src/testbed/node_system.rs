// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The system the node containers boot (ADR-090, ADR-098): the one `sim-node` NixOS system, which
//! simhost links at [`NODE_SYSTEM`]. A run resolves the link once, so every node of the run boots
//! the same system even if simhost switches to another one meanwhile.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Where simhost links the node system (`nixosModules.simhost`, `skein.simhost.nodeSystem`).
pub(crate) const NODE_SYSTEM: &str = "/etc/skein-sim/node-system";

/// The bytes of a store path besides letters and digits (Nix's `checkName`), and the separator.
const PATH_PUNCTUATION: &[u8] = b"+-._?=/";

/// A node system's path: absolute, and made of the bytes of a Nix store path, so it is one word in
/// the container's configuration (`SYSTEM_PATH`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSystem(PathBuf);

impl NodeSystem {
    /// The system `link` points to.
    ///
    /// # Errors
    /// [`NodeSystemError::Unresolved`] if the link cannot be resolved, as on a simhost without a node
    /// system; [`NodeSystemError::Unusable`] if it resolves to a path [`Self::new`] refuses.
    pub(crate) fn resolve(link: &Path) -> Result<Self, NodeSystemError> {
        let path = fs::canonicalize(link).map_err(|source| NodeSystemError::Unresolved {
            link: link.to_owned(),
            source,
        })?;
        Self::new(path)
    }

    /// The system at `path`.
    ///
    /// # Errors
    /// [`NodeSystemError::Unusable`] if `path` is relative or has a byte a store path does not have.
    pub(crate) fn new(path: PathBuf) -> Result<Self, NodeSystemError> {
        let usable = path.is_absolute()
            && path
                .as_os_str()
                .as_bytes()
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || PATH_PUNCTUATION.contains(b));
        if usable {
            Ok(Self(path))
        } else {
            Err(NodeSystemError::Unusable(path))
        }
    }

    /// The path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Its `/etc/skein`, with the files the node checks read (ADR-076).
    #[must_use]
    pub(crate) fn config_dir(&self) -> PathBuf {
        self.0.join("etc/skein")
    }
}

impl fmt::Display for NodeSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every byte is ASCII (`new`), so the display is the path itself.
        write!(f, "{}", self.0.display())
    }
}

/// The node system cannot be used.
#[derive(Debug, Error)]
pub enum NodeSystemError {
    /// The link cannot be resolved.
    #[error("cannot resolve {}: is skein.simhost.nodeSystem set?", link.display())]
    Unresolved {
        /// The link.
        link: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The path is not one the container's configuration can hold.
    #[error("{} is not a store path", .0.display())]
    Unusable(PathBuf),
}

impl NodeSystemError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Unresolved { .. } => "node-system-missing",
            Self::Unusable(_) => "node-system-unusable",
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::a_system_in_the_store(
        "/nix/store/0gp1izk7wc1lfb1ys6dnc5gj443mr8bm-nixos-system-skein-sim-26.11",
        true
    )]
    #[case::the_other_bytes_of_a_store_path("/nix/store/abc-name+with?odd=bytes_.x", true)]
    #[case::a_relative_path("nix/store/abc-relative", false)]
    #[case::a_space("/nix/store/abc with space", false)]
    #[case::a_new_line("/nix/store/abc\nNETWORK_NAMESPACE_PATH=/", false)]
    #[case::quotes("/nix/store/abc\"quoted\"", false)]
    #[case::a_dollar_sign("/nix/store/$HOME", false)]
    #[case::a_letter_past_ascii("/nix/store/àccent", false)]
    fn only_an_absolute_path_of_store_path_bytes_is_a_node_system(
        #[case] path: &str,
        #[case] usable: bool,
    ) {
        assert_eq!(NodeSystem::new(PathBuf::from(path)).is_ok(), usable);
    }

    #[test]
    fn a_link_resolves_to_its_target_and_a_missing_one_says_what_to_set() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let target = dir.path().join("nixos-system");
        std::fs::create_dir(&target).expect("target");
        let link = dir.path().join("node-system");
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let system = NodeSystem::resolve(&link).expect("resolves");
        assert_eq!(
            system.path(),
            target.canonicalize().expect("canonical target")
        );
        assert_eq!(system.config_dir(), system.path().join("etc/skein"));

        let missing = NodeSystem::resolve(&dir.path().join("none")).expect_err("no link");
        assert_eq!(missing.kind(), "node-system-missing");
        assert!(
            missing
                .to_string()
                .ends_with("is skein.simhost.nodeSystem set?"),
            "{missing}"
        );
    }
}
