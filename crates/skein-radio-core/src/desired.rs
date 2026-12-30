// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the configuration asks of each band (05 §5.2 steps 1, 3 and 4).

use skein_common::config::{Assessment, BandVerdict, Mesh5Plan, Mesh24Plan};

/// What the configuration asks of each band: run with the validator's plan, or stay down with its
/// reason (05 §5.4). It is owned, so it outlives the load it came from and can be compared with
/// the next one's. It holds the validator's own plans, cloned, so their proofs stay with them
/// (`Mesh5Plan` holds the [`Ground`](skein_common::config::Ground) proof); the clones share the
/// passphrase with the assessment through its `Arc` (ADR-115 item 3). It has no `Default`: only an
/// assessment makes one.
///
/// The DFS state (S3.06) and the gateway monitor (S6) join as inputs of their own.
///
/// A preview's assessment, whose plans hold no passphrase, is no desired state:
///
/// ```compile_fail,E0277
/// use skein_common::config::{self, PreviewInputs};
/// use skein_radio_core::Desired;
///
/// fn desired(inputs: &PreviewInputs<'_>) -> Desired {
///     Desired::from(&config::preview(inputs))
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Desired {
    mesh24: BandVerdict<Mesh24Plan>,
    mesh5: BandVerdict<Mesh5Plan>,
}

impl Desired {
    /// What the configuration asks of `mesh24`.
    #[must_use]
    pub const fn mesh24(&self) -> &BandVerdict<Mesh24Plan> {
        &self.mesh24
    }

    /// What the configuration asks of `mesh5`.
    #[must_use]
    pub const fn mesh5(&self) -> &BandVerdict<Mesh5Plan> {
        &self.mesh5
    }
}

impl From<&Assessment> for Desired {
    /// Each band's verdict, its plan cloned. A configuration that cannot be read keeps both bands
    /// down ([`DownReason::Unreadable`](skein_common::config::DownReason::Unreadable), 05 §5.4).
    fn from(assessment: &Assessment) -> Self {
        Self {
            mesh24: assessment.mesh24().map(Clone::clone),
            mesh5: assessment.mesh5().map(Clone::clone),
        }
    }
}
