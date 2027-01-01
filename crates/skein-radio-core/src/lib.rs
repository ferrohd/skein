// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-radiod`'s decisions (07 §6.3, ADR-175): a level-triggered reconciler.
//!
//! - [`Desired`]: what the configuration asks of each band, built from an
//!   [`Assessment`](skein_config::Assessment) and holding the validator's own plans.
//! - [`Observed`]: what the shell read of each band, and radiod's record of what it applied,
//!   including a band the shell adopted ([`Adopted`], ADR-191).
//! - [`plan()`]: from the whole desired and observed state, what radiod does to each band, in
//!   order, each action with its reason; a band with nothing to do has its reason too.
//! - [`RadioCore`]: ADR-175 item 3's shape around them, woken by ADR-183's triggers, with the
//!   periodic full observe as its deadline.
//! - [`Ran`]: the shell's report of a run, which only [`Plan::ran`] makes, from the plan that
//!   ran.
//!
//! [`Plan`] is the core's plan of actions. The validator's plan of one band,
//! `skein_config::Plan`, appears here only as its aliases `Mesh24Plan` and `Mesh5Plan`.
//!
//! Pure and synchronous (ADR-175 item 2): no async runtime, sockets, files, threads or clock, and
//! only the dependencies listed in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`). Time comes as the `now`
//! argument. No hash map is used, so no iteration order reaches an output. skein-api converts the
//! core's plan into its wire types, by the kinds' text forms (ADR-198); the core knows nothing of
//! it.
//!
//! Other crates' tests build this crate's values with `testing` (feature `test-util`).

mod desired;
mod observed;
mod plan;
mod ran;
mod reconciler;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
mod wake;

pub use desired::Desired;
pub use observed::{
    Adopted, Adoption, Applied, Coverage, Ipv6, Ipv6Off, Joined, KnownLevel, LevelBound,
    LevelBoundReading, LevelUnknown, MayRun, MeshLink, MeshNolearn, Observation, Observed,
    ObservedBand, Reading, Readings, StartedLevel, UnitState,
};
pub use plan::{
    BandAction, BandActionKind, BandSteps, Bands, Changes, CoverageClassReason,
    CoverageClassReasonKind, CreateInterfaceReason, CreateInterfaceReasonKind, Ipv6OffReason,
    Ipv6OffReasonKind, MeshNolearnReason, MeshNolearnReasonKind, Plan, PlanChange, RegdomainReason,
    RegdomainReasonKind, Settled, SettledKind, StartReason, StartReasonKind, StopReason,
    StopReasonKind, TxLevelDrop, TxPowerReason, TxPowerReasonKind, plan,
};
pub use ran::{BandResult, Failure, NoSuchAction, Ran};
pub use reconciler::{BandStatus, Command, Input, Outcome, OutcomeKind, RadioCore, Status, Step};
pub use wake::{EventSource, Loss, PERIODIC_OBSERVE, Scope, Wake, WakeKind};

#[cfg(test)]
mod tests;
