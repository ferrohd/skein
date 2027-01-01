// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's shared values for tests (feature `test-util`): every crate's tests
//! build node IDs, MACs and durations with these, rather than each with a copy of its own. A value
//! that is not one panics at the test's line (`#[track_caller]`), or fails the build in a `const`.
//! The configuration side keeps its own in its crates: skein-config's and skein-profiles' `testing`
//! and the fixtures Nix writes. [`assert_text_forms`] is the round-trip test of every enum with a
//! text form (ADR-094).

use std::time::Duration;

use crate::identity::{MacAddress, NodeId};
use crate::name::UnknownName;
use crate::radio::groups::Talkgroup;
use crate::radio::{FreqRange, Khz};

/// Node ID `n`.
///
/// # Panics
/// If `n` is not in [`NodeId::RANGE`] (04 §9): at the caller's line, or as the build evaluates a
/// `const`.
#[track_caller]
#[must_use]
pub const fn node_id(n: u8) -> NodeId {
    match NodeId::new(n) {
        Some(id) => id,
        None => panic!("NodeId must be in NodeId::RANGE"),
    }
}

/// Talkgroup `n`.
///
/// # Panics
/// If `n` is not a talkgroup, 1–16 (04 §9): at the caller's line, or as the build evaluates a
/// `const`.
#[track_caller]
#[must_use]
pub const fn talkgroup(n: u8) -> Talkgroup {
    match Talkgroup::new(n) {
        Some(talkgroup) => talkgroup,
        None => panic!("Talkgroup must be in Talkgroup::RANGE"),
    }
}

/// The frequency range `lo_mhz`–`hi_mhz` MHz, as the plan writes a block (05 §3.2).
///
/// # Panics
/// If `lo_mhz` is above `hi_mhz`, or either is above what `u32` kHz holds (4.29 THz): at the
/// caller's line, or as the build evaluates a `const`.
#[track_caller]
#[must_use]
pub const fn freq_range(lo_mhz: u32, hi_mhz: u32) -> FreqRange {
    match (Khz::checked_from_mhz(lo_mhz), Khz::checked_from_mhz(hi_mhz)) {
        (Some(lo), Some(hi)) if lo_mhz <= hi_mhz => FreqRange::new(lo, hi),
        _ => panic!("a range's bounds must be in order, in MHz below 4.29 THz"),
    }
}

/// The MAC address `text`, in the kernel's text form (`xx:xx:xx:xx:xx:xx`).
///
/// # Panics
/// If `text` is not a MAC address, at the caller's line.
#[track_caller]
#[must_use]
pub fn mac(text: &str) -> MacAddress {
    match text.parse() {
        Ok(mac) => mac,
        Err(e) => panic!("{e}"),
    }
}

/// The network interface at index `n`.
///
/// # Panics
/// If `n` is 0, which names no interface: at the caller's line, or as the build evaluates a
/// `const`.
#[must_use]
#[track_caller]
pub const fn if_index(n: u32) -> crate::radio::IfIndex {
    match std::num::NonZeroU32::new(n) {
        Some(n) => crate::radio::IfIndex::new(n),
        None => panic!("an interface index is never 0"),
    }
}

/// `s` seconds.
///
/// # Panics
/// If `s` is negative, not finite, or too large for a [`Duration`], at the caller's line.
#[track_caller]
#[must_use]
pub fn secs(s: f64) -> Duration {
    match Duration::try_from_secs_f64(s) {
        Ok(d) => d,
        Err(e) => panic!("{s} s: {e}"),
    }
}

/// `t` milliseconds.
#[must_use]
pub const fn ms(t: u64) -> Duration {
    Duration::from_millis(t)
}

/// The check every enum with a text form runs in its round-trip test: its variants print as
/// `texts`, in `VARIANTS` order, and each text parses back.
///
/// # Panics
/// If they do not: it is a test's assertion.
pub fn assert_text_forms<T>(texts: &[&str])
where
    T: strum::VariantArray
        + Copy
        + std::fmt::Debug
        + std::fmt::Display
        + PartialEq
        + std::str::FromStr<Err = UnknownName>
        + Into<&'static str>,
{
    let printed: Vec<String> = T::VARIANTS.iter().map(ToString::to_string).collect();
    assert_eq!(printed, texts, "{}", std::any::type_name::<T>());
    for &variant in T::VARIANTS {
        let text: &'static str = variant.into();
        assert_eq!(text, variant.to_string(), "{variant:?}");
        assert_eq!(text.parse::<T>(), Ok(variant), "{variant:?}");
    }
}
