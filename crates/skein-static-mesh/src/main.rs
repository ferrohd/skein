// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-static-mesh`: a simulator node's temporary static mesh (ADR-100), until `skein-radiod`
//! configures the node (S3.04, S3.07, S3.08). It reads the node's configuration with the node's own
//! checks (05 §4) and writes, into its output directory, each running band's `wpa_supplicant`
//! configuration and `static-mesh.env`, which the sim platform's setup script applies with `iw`,
//! `ip` and `wpa_supplicant`.

mod radios;
mod render;

use std::fmt::{self, Write as _};
use std::fs::{self, Permissions};
use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;

use clap::Parser;
use skein_common::error::{ErrorChain, HasKind};
use skein_common::identity::{MacAddress, WIPHYS_DIR};
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::Band;
use skein_config::{self as config, BandVerdict, ConfigError, ConfigErrorKind, Paths};
use strum::{EnumCount, VariantArray};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::radios::{LeftOut, ListError, Listing};
use crate::render::{PlinkTimeoutRange, RunningBand, SetupEnv};

/// The file the setup script reads.
const ENV_FILE: &str = "static-mesh.env";
/// A configuration holding the passphrase: root's alone.
const SECRET_MODE: u32 = 0o600;
/// The setup values: anyone may read them.
const READABLE_MODE: u32 = 0o644;

#[derive(Debug, Parser)]
#[command(version, about = "A simulator node's temporary static mesh (ADR-100)")]
struct Cli {
    /// Where to write the configurations and `static-mesh.env`.
    out: PathBuf,
    /// Where the kernel lists the radios.
    #[arg(long, default_value = WIPHYS_DIR)]
    radios: PathBuf,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&Paths::standard(), &cli.radios, &cli.out) {
        Ok(report) => {
            eprint!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            let kind = error.kind();
            eprintln!("skein-static-mesh: {} [{kind}]", ErrorChain(&error));
            ExitCode::FAILURE
        }
    }
}

/// Writes the static mesh of the node whose files are at `paths`, with the radios listed in
/// `radios`, into `out`; returns what each band does, one line each.
fn run(paths: &Paths, radios: &Path, out: &Path) -> Result<String, Error> {
    let config = config::load(paths)
        .into_assessment()
        .into_config()
        .map_err(Error::Config)?;
    let verdicts: Vec<BandVerdict<RunningBand<'_>>> = Band::VARIANTS
        .iter()
        .map(|&band| config.band(band).map(RunningBand::new))
        .collect();
    // No radio is needed when no band runs.
    let listing = if verdicts.iter().any(|v| matches!(v, BandVerdict::Run(_))) {
        radios::list(radios).map_err(|ListError { path, source }| Error::Io {
            what: "reading",
            path,
            source,
        })?
    } else {
        Listing::default()
    };
    let mut report = String::new();
    let mut placed = Vec::new();
    for (&band, verdict) in Band::VARIANTS.iter().zip(verdicts) {
        match verdict {
            BandVerdict::Run(running) => {
                let address = running.address();
                let radio = listing
                    .radios
                    .iter()
                    .find(|r| r.address == address)
                    .ok_or_else(|| Error::NoRadio {
                        band,
                        address,
                        left_out: LeftOutNote(listing.left_out.clone()),
                    })?;
                writeln!(
                    report,
                    "{band}: runs on {} at {} MHz",
                    radio.name,
                    running.frequency()
                )?;
                placed.push((running, radio.name.clone()));
            }
            down @ BandVerdict::Down(_) => writeln!(report, "{band}: {}", down.label())?,
        }
    }
    for &band in Band::VARIANTS {
        let path = out.join(format!("wpa_supplicant-{band}.conf"));
        match placed.iter().find(|(running, _)| running.band() == band) {
            Some((running, _)) => {
                write(&path, &running.wpa_config()?.render()?, SECRET_MODE)?;
            }
            None => remove(&path)?,
        }
    }
    let env = SetupEnv { bands: &placed }.to_string();
    write(&out.join(ENV_FILE), &env, READABLE_MODE)?;
    Ok(report)
}

/// Replaces `path` with a file holding `text`, readable with `mode` whatever the umask. The text
/// goes to a new file in the same directory, synced, then renamed over `path`: a reader sees the
/// old file or the new one, never a part, and a symlink at `path` is replaced, not followed.
fn write(path: &Path, text: &str, mode: u32) -> Result<(), Error> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let write = || -> io::Result<()> {
        // Created 0600 (tempfile), so the text is never readable by others on the way.
        let mut file = NamedTempFile::new_in(dir)?;
        file.as_file()
            .set_permissions(Permissions::from_mode(mode))?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    };
    write().map_err(|source| Error::io("writing", path, source))
}

/// Removes the configuration of a band that does not run, if an earlier start wrote one.
fn remove(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(Error::io("removing", path, source)),
    }
}

/// Why the static mesh could not be written.
#[derive(Debug, Error)]
enum Error {
    /// The node's configuration cannot be read: neither band runs (ADR-076).
    #[error("the node cannot read its configuration")]
    Config(#[source] ConfigError),
    /// No radio has the address of a band that runs.
    #[error("no radio has the address of {band}, {address}{left_out}")]
    NoRadio {
        /// The band.
        band: Band,
        /// Its address.
        address: MacAddress,
        /// The wiphys left out, which may be the one.
        left_out: LeftOutNote,
    },
    /// The profile's peer-link timeouts do not fit `wpa_supplicant`.
    #[error(transparent)]
    PlinkTimeout(#[from] PlinkTimeoutRange),
    /// The report or a configuration could not be formatted (never: both go to a `String`).
    #[error("formatting the report or a configuration")]
    Report(#[from] fmt::Error),
    /// A file could not be used.
    #[error("{what} {}", path.display())]
    Io {
        /// What was being done.
        what: &'static str,
        /// The file.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
}

impl HasKind for Error {
    type Kind = ErrorKind;

    /// What failed, as a closed set whose text form is its label in the log (ADR-216).
    fn kind(&self) -> ErrorKind {
        match self {
            Self::Config(e) => ErrorKind::Config(e.kind()),
            Self::NoRadio { .. } => ErrorKind::NoRadio,
            Self::PlinkTimeout(_) => ErrorKind::PlinkTimeout,
            Self::Report(_) => ErrorKind::Report,
            Self::Io { .. } => ErrorKind::Io,
        }
    }
}

impl Error {
    fn io(what: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            what,
            path: path.to_owned(),
            source,
        }
    }
}

/// What makes the static mesh fail: an [`Error`](enum@Error)'s kind, whose text form is its label
/// in the log (the configuration's kinds by their own text), so the kinds and the labels go one to
/// one. strum derives no text form for a variant with data: [`VARIANTS`](Self::VARIANTS), built
/// from the configuration's kinds, is the one list that printing, parsing and the round-trip test
/// take, as [`ConfigErrorKind`]'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumCount)]
enum ErrorKind {
    /// The node's configuration cannot be read, for this reason.
    Config(ConfigErrorKind),
    /// No radio has the address of a band that runs.
    NoRadio,
    /// The profile's peer-link timeouts do not fit `wpa_supplicant`.
    PlinkTimeout,
    /// The report or a configuration could not be formatted.
    Report,
    /// A file could not be used.
    Io,
}

impl ErrorKind {
    /// The kinds that nest none, in their order after the configuration's in
    /// [`VARIANTS`](Self::VARIANTS).
    const OWN: [Self; 4] = [Self::NoRadio, Self::PlinkTimeout, Self::Report, Self::Io];
}

impl VariantArray for ErrorKind {
    /// The kinds in the order of the variants, `Config` as every configuration kind in theirs. It
    /// is built from [`ConfigErrorKind::VARIANTS`], so no configuration kind can be left out.
    const VARIANTS: &'static [Self] = &{
        // A new kind that nests none fails the build here until it joins `OWN`.
        assert!(
            ErrorKind::OWN.len().saturating_add(1) == <ErrorKind as EnumCount>::COUNT,
            "every kind but `Config` is in `OWN`"
        );
        let config = ConfigErrorKind::VARIANTS;
        let mut kinds = [Self::Io;
            ConfigErrorKind::VARIANTS
                .len()
                .saturating_add(ErrorKind::OWN.len())];
        let mut i = 0;
        while i < config.len() {
            kinds[i] = Self::Config(config[i]);
            i = i.saturating_add(1);
        }
        let mut j = 0;
        while j < Self::OWN.len() {
            kinds[config.len().saturating_add(j)] = Self::OWN[j];
            j = j.saturating_add(1);
        }
        kinds
    };
}

// `cargo check` and clippy evaluate `VARIANTS`, and so its assertion, as a build does.
const _: &[ErrorKind] = ErrorKind::VARIANTS;

impl From<ErrorKind> for &'static str {
    fn from(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Config(kind) => kind.into(),
            ErrorKind::NoRadio => "no-radio",
            ErrorKind::PlinkTimeout => "plink-timeout-range",
            ErrorKind::Report => "report",
            ErrorKind::Io => "io",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).into())
    }
}

impl FromStr for ErrorKind {
    type Err = UnknownName;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|&kind| <&str>::from(kind) == text)
            .ok_or_else(|| UnknownName::of::<Self>(text))
    }
}

impl TextForm for ErrorKind {
    const WHAT: &'static str = "static-mesh error";
}

/// The wiphys `radios::list` left out, as a note to an error: nothing when there are none.
#[derive(Debug)]
struct LeftOutNote(Vec<LeftOut>);

impl fmt::Display for LeftOutNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, left_out) in self.0.iter().enumerate() {
            let separator = if i == 0 { "; left out: " } else { ", " };
            write!(f, "{separator}{}", ErrorChain(left_out))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
