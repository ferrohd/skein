// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Links between the nodes of a run (08 §2.2, ADR-101): what one node's radio receives from
//! another's on a band, and the SNR over 20 MHz that wmediumd takes for it (ADR-087).
//!
//! [`budget()`] computes one direction of a link from the band's [`Propagation`](crate::scenario::Propagation),
//! the two antennas, the transmitter's power and the link's shadowing draw ([`link_draw`]).
//! [`LinkTable::at`] applies it to every pair of nodes of a run at one time, where their tracks put
//! them.

mod budget;
mod shadowing;
mod table;

pub use budget::{
    Antenna, Budget, NOISE_LEVEL, NotFinite, Snr, Transmitter, budget, distance, path_loss,
};
pub use shadowing::{StandardNormal, link_draw};
pub use table::{CardMax, LinkPlan, LinkRow, LinkTable, Outcome, tx_power};

#[cfg(test)]
mod tests;
