// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{TableError, TableProblem};

impl TableError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match &self.problem {
            TableProblem::Target(problem) => problem.kind(),
            TableProblem::Event(problem) => problem.kind(),
            TableProblem::Traffic(problem) => problem.kind(),
            TableProblem::Assert(problem) => problem.kind(),
        }
    }
}
