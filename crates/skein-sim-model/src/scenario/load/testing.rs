// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use std::io;
use std::path::Path;

use crate::scenario::report::LoadError;

use super::Scenario;

impl Scenario {
    /// Checks the scenario `text`, for tests (feature `test-util`): as [`Self::load`] checks a
    /// file's, as if the file were `scenario.toml`, with no route file to read; a route the text
    /// names cannot be read.
    ///
    /// # Errors
    /// [`LoadError::Invalid`] when the text is not a valid scenario, with each problem at its line.
    pub fn from_text(text: &str) -> Result<Self, LoadError> {
        Self::parse(text, Path::new(""), &mut |file| {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                file.display().to_string(),
            ))
        })
        .map_err(|error| LoadError::invalid(Path::new("scenario.toml"), text.to_owned(), error))
    }
}
