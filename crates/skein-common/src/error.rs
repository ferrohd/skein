// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An error with its sources on one line: [`ErrorChain`].

use std::error::Error;
use std::fmt;
use std::iter;

/// An error, displayed with each of its sources after it: `a: b: c`, as `anyhow` displays an error
/// with `{:#}`.
#[derive(Debug, Clone, Copy)]
pub struct ErrorChain<'a>(pub &'a (dyn Error + 'static));

impl fmt::Display for ErrorChain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        for source in iter::successors(self.0.source(), |&error| error.source()) {
            write!(f, ": {source}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use thiserror::Error;

    use super::*;

    #[derive(Debug, Error)]
    #[error("writing run.toml")]
    struct Write(#[source] Disk);

    #[derive(Debug, Error)]
    #[error("the disk")]
    struct Disk(#[source] Full);

    #[derive(Debug, Error)]
    #[error("no space left")]
    struct Full;

    #[rstest]
    #[case::an_error_with_two_sources(
        &Write(Disk(Full)),
        "writing run.toml: the disk: no space left"
    )]
    #[case::an_error_with_one_source(&Disk(Full), "the disk: no space left")]
    #[case::an_error_without_a_source(&Full, "no space left")]
    fn an_error_is_displayed_with_each_of_its_sources_after_a_colon(
        #[case] error: &(dyn Error + 'static),
        #[case] expected: &str,
    ) {
        assert_eq!(ErrorChain(error).to_string(), expected);
    }
}
