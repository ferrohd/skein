// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run draws for its flows (ADR-121), each node of a flow from a stream of its own
//! (`sim-rng-v1`, purpose `traffic`: the flow's index among the scenario's `[[traffic]]` tables and
//! the node's ID), so a draw depends only on the run's seed, the flow and the node:
//! - **a `cot`, `geochat` or `broadcast` sender's phase:** its first datagram goes this long after the flow's
//!   start, within its period, so the EUDs of a run do not send in step:
//!   (word₀ · 2³² + word₁) mod the period's nanoseconds;
//! - **a `ptt` talker's RTP:** its SSRC (word₀), its first sequence number (word₁'s low 16
//!   bits) and its first timestamp (word₂), random as RFC 3550 §5.1 asks.
//!
//! `tools/link-budget-reference` draws the same independently; its vectors are the golden ones.

use std::time::Duration;

use skein_common::identity::NodeId;

use crate::ids::{FlowIndex, Seed};
use crate::random::{Purpose, Stream};
use crate::units::PositiveSeconds;

/// Where a talker's RTP starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpStart {
    /// Its synchronization source.
    pub ssrc: u32,
    /// Its first sequence number.
    pub sequence: u16,
    /// Its first timestamp.
    pub timestamp: u32,
}

/// The stream of node `node` of flow `flow` in the run of `seed`.
fn stream(seed: Seed, flow: FlowIndex, node: NodeId) -> Stream {
    Stream::new(seed, Purpose::Traffic { flow, node })
}

/// When sender `node` of flow `flow` first sends, after the flow's start, in a run of `seed`: a
/// time within `every`, its period, to the nanosecond.
#[must_use]
pub fn report_phase(seed: Seed, flow: FlowIndex, node: NodeId, every: PositiveSeconds) -> Duration {
    let mut stream = stream(seed, flow, node);
    let high = u64::from(stream.next_word());
    let low = u64::from(stream.next_word());
    let draw = (high << 32) | low;
    // At least 1 ns: a `PositiveSeconds` is never 0.
    let period = u64::try_from(every.get().as_nanos()).unwrap_or(u64::MAX);
    Duration::from_nanos(draw.checked_rem(period).unwrap_or(0))
}

/// Where talker `node` of flow `flow` starts its RTP, in a run of `seed`.
#[must_use]
pub fn rtp_start(seed: Seed, flow: FlowIndex, node: NodeId) -> RtpStart {
    let mut stream = stream(seed, flow, node);
    let ssrc = stream.next_word();
    let [low, high, ..] = stream.next_word().to_le_bytes();
    RtpStart {
        ssrc,
        sequence: u16::from_le_bytes([low, high]),
        timestamp: stream.next_word(),
    }
}

#[cfg(test)]
mod tests;
