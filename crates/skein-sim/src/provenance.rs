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

use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::ops::Index;
use std::path::Path;
use std::process::ExitStatus;

use serde::Deserialize;
use skein_common::error::ErrorChain;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// The commands of the system that runs, NixOS's system profile: `nixos-version`, and `cat`, which
/// its script runs. A run's unit may have any `PATH`, and a transient one (`systemd-run`) has
/// systemd's own, without the profile.
const SYSTEM_BIN: &str = "/run/current-system/sw/bin";
/// `nixos-version`, in [`SYSTEM_BIN`].
const NIXOS_VERSION: &str = "/run/current-system/sw/bin/nixos-version";

/// What a run ran on: each fact, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// Each fact at its name's place ([`FactName::index`]).
    facts: [Fact; FactName::VARIANTS.len()],
}

impl Provenance {
    /// Each fact with its name, in [`FactName::VARIANTS`]' order.
    pub fn facts(&self) -> impl Iterator<Item = (FactName, &Fact)> {
        FactName::VARIANTS.iter().map(|&name| (name, &self[name]))
    }

    /// The provenance of each fact `fact` gives, asked in [`FactName::VARIANTS`]' order.
    ///
    /// # Errors
    /// The first error `fact` gives; it is not asked for the facts after it.
    pub fn from_facts<E>(mut fact: impl FnMut(FactName) -> Result<Fact, E>) -> Result<Self, E> {
        // Each place is written over: each name has one of its own.
        let mut facts = [const { Fact::Unknown(String::new()) }; FactName::VARIANTS.len()];
        for &name in FactName::VARIANTS {
            facts[name.index()] = fact(name)?;
        }
        Ok(Self { facts })
    }

    /// The provenance of each fact `fact` gives, which never fails ([`Self::from_facts`]).
    pub fn from_fn(mut fact: impl FnMut(FactName) -> Fact) -> Self {
        let Ok(provenance) = Self::from_facts(|name| Ok::<_, Infallible>(fact(name)));
        provenance
    }
}

impl Index<FactName> for Provenance {
    type Output = Fact;

    fn index(&self, name: FactName) -> &Fact {
        &self.facts[name.index()]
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
    /// The flake revision of simhost's system.
    #[strum(to_string = "revision")]
    Revision,
    /// Its NixOS version.
    #[strum(to_string = "nixos")]
    Nixos,
    /// The kernel's release.
    #[strum(to_string = "kernel")]
    Kernel,
    /// batman-adv's version.
    #[strum(to_string = "batman_adv")]
    BatmanAdv,
    /// batman-adv's `fast_repair`.
    #[strum(to_string = "fast_repair")]
    FastRepair,
}

impl FactName {
    /// Its place among the variants, as [`FactName::VARIANTS`] lists them: its fact's in a
    /// [`Provenance`].
    #[expect(
        clippy::as_conversions,
        reason = "a fieldless enum's discriminant, its place among the variants from 0"
    )]
    const fn index(self) -> usize {
        self as usize
    }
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
                let why = format!(
                    "nixos-version --json wrote no version: {}",
                    ErrorChain(&error)
                );
                (Fact::Unknown(why.clone()), Fact::Unknown(why))
            }
        },
        Err(error) => {
            let why = ErrorChain(&error).to_string();
            (Fact::Unknown(why.clone()), Fact::Unknown(why))
        }
    };
    let file = async |file| match host.read(file).await {
        Ok(text) => Fact::Known(text.trim_end().to_owned()),
        Err(error) => Fact::Unknown(ErrorChain(&error).to_string()),
    };
    let kernel = file(HostFile::KernelRelease).await;
    let batman_adv = file(HostFile::BatmanAdvVersion).await;
    let fast_repair = file(HostFile::FastRepair).await;
    Provenance::from_fn(|name| {
        match name {
            FactName::Revision => &revision,
            FactName::Nixos => &nixos,
            FactName::Kernel => &kernel,
            FactName::BatmanAdv => &batman_adv,
            FactName::FastRepair => &fast_repair,
        }
        .clone()
    })
}

#[cfg(test)]
mod tests;
