// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The notice errors of the crate's test notifiers (`FailingNotifier`).

use std::io;

use super::{Notice, NotifyError};

impl NotifyError {
    /// The error of `notice`, which failed with `source`.
    pub(crate) const fn new(notice: Notice, source: io::Error) -> Self {
        Self { notice, source }
    }
}
