// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run ran on (08 §2.6, ADR-135): read from simhost when the run starts and recorded in its
//! `run.toml`, so its report says it wherever the run is assessed.
//!
//! - **`revision`:** the flake revision of simhost's system, `nixos-version --json`'s
//!   `configurationRevision`, which `hosts/simhost` sets from the flake (`self.rev`, else
//!   `self.dirtyRev`).
//! - **`nixos`:** its NixOS version, `nixosVersion`.
//! - **`kernel`:** the kernel's release (`/proc/sys/kernel/osrelease`).
//! - **`batman_adv`:** batman-adv's version (`/sys/module/batman_adv/version`).
//! - **`fast_repair`:** batman-adv's module parameter, one for every node of the run (08 §2.1);
//!   the module has none before S5.
//!
//! A fact that cannot be read is recorded as unknown, with why, and the run goes on.

use std::error::Error;
use std::future::Future;
use std::io;
use std::path::Path;
use std::process::ExitStatus;

use serde::Deserialize;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// The commands of the system that runs, NixOS's system profile: `nixos-version`, and `cat`, which
/// its script runs. A run's unit may have any `PATH`, and a transient one (`systemd-run`) has
/// systemd's own, without the profile.
const SYSTEM_BIN: &str = "/run/current-system/sw/bin";
/// `nixos-version`, in [`SYSTEM_BIN`].
const NIXOS_VERSION: &str = "/run/current-system/sw/bin/nixos-version";

/// What a run ran on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// The flake revision of simhost's system.
    pub revision: Fact,
    /// Its NixOS version.
    pub nixos: Fact,
    /// The kernel's release.
    pub kernel: Fact,
    /// batman-adv's version.
    pub batman_adv: Fact,
    /// batman-adv's `fast_repair`.
    pub fast_repair: Fact,
}

impl Provenance {
    /// Each fact with its name, in [`FactName::VARIANTS`]' order.
    #[must_use]
    pub const fn facts(&self) -> [(FactName, &Fact); 5] {
        [
            (FactName::Revision, &self.revision),
            (FactName::Nixos, &self.nixos),
            (FactName::Kernel, &self.kernel),
            (FactName::BatmanAdv, &self.batman_adv),
            (FactName::FastRepair, &self.fast_repair),
        ]
    }

    /// The provenance of each fact `fact` gives, asked in [`FactName::VARIANTS`]' order.
    ///
    /// # Errors
    /// The first error `fact` gives; it is not asked for the facts after it.
    pub fn from_facts<E>(mut fact: impl FnMut(FactName) -> Result<Fact, E>) -> Result<Self, E> {
        Ok(Self {
            revision: fact(FactName::Revision)?,
            nixos: fact(FactName::Nixos)?,
            kernel: fact(FactName::Kernel)?,
            batman_adv: fact(FactName::BatmanAdv)?,
            fast_repair: fact(FactName::FastRepair)?,
        })
    }
}

/// A fact of a run's provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// As it was read.
    Known(String),
    /// It could not be read: why.
    Unknown(String),
}

/// The name of a fact, as `run.toml` writes it.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum FactName {
    /// [`Provenance::revision`].
    #[strum(to_string = "revision")]
    Revision,
    /// [`Provenance::nixos`].
    #[strum(to_string = "nixos")]
    Nixos,
    /// [`Provenance::kernel`].
    #[strum(to_string = "kernel")]
    Kernel,
    /// [`Provenance::batman_adv`].
    #[strum(to_string = "batman_adv")]
    BatmanAdv,
    /// [`Provenance::fast_repair`].
    #[strum(to_string = "fast_repair")]
    FastRepair,
}

impl TextForm for FactName {
    const WHAT: &'static str = "provenance fact";
}

/// A file of simhost's that a fact is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, VariantArray)]
pub enum HostFile {
    /// The kernel's release.
    KernelRelease,
    /// batman-adv's version.
    BatmanAdvVersion,
    /// batman-adv's `fast_repair`.
    FastRepair,
}

impl HostFile {
    /// Where it is.
    #[must_use]
    pub fn path(self) -> &'static Path {
        Path::new(match self {
            Self::KernelRelease => "/proc/sys/kernel/osrelease",
            Self::BatmanAdvVersion => "/sys/module/batman_adv/version",
            Self::FastRepair => "/sys/module/batman_adv/parameters/fast_repair",
        })
    }
}

/// Where the facts are read: simhost's system ([`System`]); the tests' is a fake.
pub trait Host {
    /// What `nixos-version --json` writes to its standard output.
    fn nixos_version(&self) -> impl Future<Output = Result<Vec<u8>, HostError>> + Send;

    /// The text of `file`.
    fn read(&self, file: HostFile) -> impl Future<Output = Result<String, HostError>> + Send;
}

/// Why a fact's source cannot be read.
#[derive(Debug, Error)]
pub enum HostError {
    /// `nixos-version` does not run.
    #[error("cannot run {NIXOS_VERSION} --json")]
    Spawn(#[source] io::Error),
    /// It failed.
    #[error("nixos-version --json exited with {0}")]
    Exit(ExitStatus),
    /// A file cannot be read.
    #[error("cannot read {}", file.path().display())]
    Read {
        /// The file.
        file: HostFile,
        /// Why.
        #[source]
        source: io::Error,
    },
}

/// The system skein-sim runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Host for System {
    async fn nixos_version(&self) -> Result<Vec<u8>, HostError> {
        let output = tokio::process::Command::new(NIXOS_VERSION)
            .arg("--json")
            .env("PATH", SYSTEM_BIN)
            .output()
            .await
            .map_err(HostError::Spawn)?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(HostError::Exit(output.status))
        }
    }

    async fn read(&self, file: HostFile) -> Result<String, HostError> {
        tokio::fs::read_to_string(file.path())
            .await
            .map_err(|source| HostError::Read { file, source })
    }
}

/// What `nixos-version --json` says, of what the provenance takes.
#[derive(Debug, Deserialize)]
struct NixosVersion {
    #[serde(rename = "nixosVersion")]
    nixos_version: Option<String>,
    #[serde(rename = "configurationRevision")]
    configuration_revision: Option<String>,
}

/// The provenance of a run on `host`, as it is now.
pub async fn read(host: &impl Host) -> Provenance {
    let (revision, nixos) = match host.nixos_version().await {
        Ok(stdout) => match serde_json::from_slice::<NixosVersion>(&stdout) {
            Ok(version) => (
                version.configuration_revision.map_or_else(
                    || {
                        Fact::Unknown(
                            "nixos-version --json gives no configurationRevision: the system's \
                             configuration sets none"
                                .to_owned(),
                        )
                    },
                    Fact::Known,
                ),
                version.nixos_version.map_or_else(
                    || Fact::Unknown("nixos-version --json gives no nixosVersion".to_owned()),
                    Fact::Known,
                ),
            ),
            Err(error) => {
                let why = format!("nixos-version --json wrote no version: {}", chain(&error));
                (Fact::Unknown(why.clone()), Fact::Unknown(why))
            }
        },
        Err(error) => {
            let why = chain(&error);
            (Fact::Unknown(why.clone()), Fact::Unknown(why))
        }
    };
    let file = async |file| match host.read(file).await {
        Ok(text) => Fact::Known(text.trim_end().to_owned()),
        Err(error) => Fact::Unknown(chain(&error)),
    };
    Provenance {
        revision,
        nixos,
        kernel: file(HostFile::KernelRelease).await,
        batman_adv: file(HostFile::BatmanAdvVersion).await,
        fast_repair: file(HostFile::FastRepair).await,
    }
}

/// `error` and its causes, as `{:#}` prints an `anyhow` error: `a: b: c`.
fn chain(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests;
