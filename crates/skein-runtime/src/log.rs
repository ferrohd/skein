// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A daemon's logs: in the journal by its native protocol (`tracing-journald`, ADR-206),
//! which keeps each event's fields, its priority and its code location; on stderr without the
//! journal's socket, a daemon run by hand. INFO and above, as skein-sim's.

use std::io;

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Where the logs go.
#[derive(Debug)]
pub(crate) enum Logging {
    /// The journal.
    Journald,
    /// Stderr, as the journal could not take them.
    Stderr(NoJournal),
    /// Where the binary's own subscriber sends them: one was set before.
    Kept,
}

/// Sets the process's subscriber: the journal's, else stderr's.
pub(crate) fn init() -> Logging {
    let registry = tracing_subscriber::registry().with(LevelFilter::INFO);
    let (set, logging) = match tracing_journald::layer() {
        Ok(journald) => (registry.with(journald).try_init(), Logging::Journald),
        Err(journald) => {
            let stderr = tracing_subscriber::fmt::layer().with_writer(io::stderr);
            (
                registry.with(stderr).try_init(),
                Logging::Stderr(NoJournal(journald)),
            )
        }
    };
    match set {
        Ok(()) => logging,
        Err(_set_before) => Logging::Kept,
    }
}

/// Why the logs go to stderr: the journal's socket could not be opened, as for a daemon run by
/// hand.
#[derive(Debug, Error)]
#[error("opening the journal's socket")]
pub(crate) struct NoJournal(#[source] io::Error);

/// The kind of a [`NoJournal`]: its label in the log.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum LogErrorKind {
    /// [`NoJournal`].
    #[strum(to_string = "no-journal")]
    NoJournal,
}

impl TextForm for LogErrorKind {
    const WHAT: &'static str = "log error";
}

impl HasKind for NoJournal {
    type Kind = LogErrorKind;

    fn kind(&self) -> LogErrorKind {
        LogErrorKind::NoJournal
    }
}

#[cfg(test)]
mod tests;
