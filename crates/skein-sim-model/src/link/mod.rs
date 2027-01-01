// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Links between the nodes of a run (08 §2.2, ADR-101): what one node's radio receives from
//! another's on a band, and the SNR over 20 MHz that wmediumd takes for it (ADR-087).
//!
//! `budget()` computes one direction of a link from the band's propagation, the two antennas, the
//! transmitter's power and the link's shadowing draw (`link_draw`). [`LinkTable::at`] applies it to
//! every pair of nodes of a run at one time, where their tracks put them, with what the scenario's
//! events do to the links then (`Impairments`, ADR-107).

mod budget;
mod impairments;
mod shadowing;
mod table;

pub(crate) use budget::LinkImpairment;
pub use budget::{Budget, Snr, UnicastData};
pub use impairments::CUT_SNR;
pub use table::{
    CardMaxMissing, CardedLinkPlan, CardedOutcome, LinkPlan, LinkRow, LinkTable, Outcome,
};

#[cfg(test)]
mod tests;
