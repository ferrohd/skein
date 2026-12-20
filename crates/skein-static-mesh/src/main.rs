// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-static-mesh`: a simulator node's temporary static mesh (ADR-100), until `skein-radiod`
//! configures the node (S3.04, S3.07, S3.08). It reads the node's configuration with the node's own
//! checks (05 §4) and writes, into its output directory, each running band's `wpa_supplicant`
//! configuration and `static-mesh.env`, which the sim platform's setup script applies with `iw`,
//! `ip` and `wpa_supplicant`.

mod radios;
mod render;

use std::error::Error as StdError;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use skein_common::config::{self, BandVerdict, ConfigError, DownReason, Paths};
use skein_common::identity::MacAddress;
use skein_common::regulatory::Band;
use strum::VariantArray as _;
use thiserror::Error;

use crate::radios::RADIOS_DIR;
use crate::render::{RunningBand, SetupEnv};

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
    #[arg(long, default_value = RADIOS_DIR)]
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
            eprintln!("skein-static-mesh: {} [{}]", chain(&error), error.kind());
            ExitCode::FAILURE
        }
    }
}

/// Writes the static mesh of the node whose files are at `paths`, with the radios listed in
/// `radios`, into `out`; returns what each band does, one line each.
fn run(paths: &Paths, radios: &Path, out: &Path) -> Result<String, Error> {
    let config = config::load(paths).into_config().map_err(Error::Config)?;
    let verdicts: Vec<(Band, Result<RunningBand<'_>, &DownReason>)> = Band::VARIANTS
        .iter()
        .map(|&band| {
            let verdict = match band {
                Band::Mesh24 => match config.mesh24() {
                    BandVerdict::Run(plan) => Ok(RunningBand::mesh24(plan)),
                    BandVerdict::Down(reason) => Err(reason),
                },
                Band::Mesh5 => match config.mesh5() {
                    BandVerdict::Run(plan) => Ok(RunningBand::mesh5(plan)),
                    BandVerdict::Down(reason) => Err(reason),
                },
            };
            (band, verdict)
        })
        .collect();
    // No radio is needed when no band runs.
    let listed = if verdicts.iter().any(|(_, verdict)| verdict.is_ok()) {
        radios::list(radios).map_err(|(path, source)| Error::io("reading", &path, source))?
    } else {
        Vec::new()
    };
    let mut report = String::new();
    let mut placed = Vec::new();
    for (band, verdict) in verdicts {
        match verdict {
            Ok(running) => {
                let address = running.address();
                let radio = listed
                    .iter()
                    .find(|r| r.address == address)
                    .ok_or(Error::NoRadio { band, address })?;
                let _ = writeln!(
                    report,
                    "{band}: runs on {} at {} MHz",
                    radio.name,
                    running.frequency()
                );
                placed.push((running, radio.name.clone()));
            }
            Err(reason) => {
                let _ = writeln!(report, "{band}: down ({})", reason.kind());
            }
        }
    }
    for &band in Band::VARIANTS {
        let path = out.join(format!("wpa_supplicant-{band}.conf"));
        match placed.iter().find(|(running, _)| running.band() == band) {
            Some((running, _)) => {
                write(&path, &running.wpa_config().to_string(), SECRET_MODE)?;
            }
            None => remove(&path)?,
        }
    }
    let env = SetupEnv { bands: &placed }.to_string();
    write(&out.join(ENV_FILE), &env, READABLE_MODE)?;
    Ok(report)
}

/// Writes `text` to `path`, replacing what was there, with `mode` whatever the umask.
fn write(path: &Path, text: &str, mode: u32) -> Result<(), Error> {
    let write = || -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(path)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.write_all(text.as_bytes())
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
    #[error("no radio has the address of {band}, {address}")]
    NoRadio {
        /// The band.
        band: Band,
        /// Its address.
        address: MacAddress,
    },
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

impl Error {
    /// Stable, low-cardinality label for logs.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Config(e) => e.kind(),
            Self::NoRadio { .. } => "no-radio",
            Self::Io { .. } => "io",
        }
    }

    fn io(what: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            what,
            path: path.to_owned(),
            source,
        }
    }
}

/// An error and its causes: "error: cause: cause".
fn chain(error: &(dyn StdError + 'static)) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(c) = cause {
        text.push_str(": ");
        text.push_str(&c.to_string());
        cause = c.source();
    }
    text
}

#[cfg(test)]
mod tests;
