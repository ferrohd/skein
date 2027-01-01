// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A daemon's logs: in the journal by its native protocol (`tracing-journald`, ADR-206),
//! which keeps each event's fields, its priority and its code location; on stderr without the
//! journal's socket, a daemon run by hand. INFO and above unless `RUST_LOG` says otherwise
//! (ADR-218), in the journal and on stderr alike.

use std::{env, io};

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;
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

/// The prefix tracing-journald puts before each event's own fields, made explicit: `kind` is
/// `F_KIND` in the journal, the name operators and the T27 tooling query
/// (`journalctl -u skein-radiod F_KIND=task-panicked`). It is tracing-journald 0.3's default.
const FIELD_PREFIX: &str = "F";

/// Sets the process's subscriber: the journal's, else stderr's, each line filtered by
/// `RUST_LOG`'s directives ([`filter`]).
pub(crate) fn init() -> Logging {
    // Read once; a value that is not UTF-8 is no directive, as `EnvFilter`'s own reading has it.
    let directives = env::var(EnvFilter::DEFAULT_ENV).unwrap_or_default();
    let registry = tracing_subscriber::registry().with(filter(&directives));
    let journald = tracing_journald::layer()
        .map(|layer| layer.with_field_prefix(Some(FIELD_PREFIX.to_owned())));
    let (set, logging) = match journald {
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

/// The filter of every line: INFO for every target, a floor `directives` (`RUST_LOG`'s) add to
/// (ADR-218, ADR-229). `skein_radiod=debug` raises radiod's lines and keeps the rest at INFO;
/// `warn` alone replaces the floor; `skein_radiod=off` silences that target only. A directive it
/// cannot read is skipped, with a line on stderr, so a mistyped drop-in never silences a daemon.
fn filter(directives: &str) -> EnvFilter {
    EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .parse_lossy(format!("info,{directives}"))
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
