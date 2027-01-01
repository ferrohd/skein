// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`), on the reference node's
//! `defaults.toml` and `profiles.json` (skein-config's `fixtures`): node 7 of the mesh `alpha`. A
//! value that is not one panics at the test's line (`#[track_caller]`).

use std::time::Instant;

use skein_common::radio::{CoverageClass, IfIndex, PerBand, Regdomain, TxLevel};
use skein_common::testing::if_index;
use skein_config::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_config::{self as config, Assessment, BandVerdict, Inputs, Mesh5Plan, Mesh24Plan};

use crate::{
    Applied, BandResult, BandSteps, Coverage, Desired, Ipv6, Joined, LevelBound, LevelBoundReading,
    MeshLink, MeshNolearn, Observed, Plan, Ran, Reading, Readings, UnitState, plan,
};

/// The index of a band's interface in the tests.
pub const INTERFACE: IfIndex = if_index(3);

/// The index of an interface that is not the band's ([`INTERFACE`]): the one a driver reload
/// replaced, which a reading or a kept TX power bound from before the reload names.
pub const REPLACED: IfIndex = if_index(4);

/// IPv6 read off on [`INTERFACE`].
pub const IPV6_OFF: Reading<Ipv6> = Reading::Known(Ipv6::Off(INTERFACE));

/// IPv6 read on on [`INTERFACE`].
pub const IPV6_ON: Reading<Ipv6> = Reading::Known(Ipv6::On(INTERFACE));

/// What the shell reads of a band on a fresh node: its link, with no interface, and nothing else.
/// Its unit unread, it may run (ADR-196 item 4).
pub const FRESH: Readings = link_and_unit(Reading::Known(MeshLink::NoInterface), Reading::Unknown);

/// [`INTERFACE`] joined, its TX power and `mesh_nolearn` unread.
pub const JOINED_LINK: MeshLink = joined(Reading::Unknown, Reading::Unknown);

/// What the shell reads of a band that joined: its link, [`JOINED_LINK`], and nothing else.
pub const JOINED: Readings = link_and_unit(Reading::Known(JOINED_LINK), Reading::Unknown);

/// What the shell reads of a band's new interface before the band starts: [`INTERFACE`], not
/// joined, with IPv6 read off on it, and nothing else; a start takes the proof it mints (ADR-180
/// item 9).
pub const READY_TO_START: Readings = Readings {
    link: Reading::Known(MeshLink::NotJoined(INTERFACE)),
    ipv6: IPV6_OFF,
    ..Readings::UNKNOWN
};

/// The test node's passphrase file.
pub const PASSPHRASE: &[u8] = b"correct horse battery\n";

/// Another passphrase file.
pub const OTHER_PASSPHRASE: &[u8] = b"zebra quartz plinth\n";

/// `node.toml` of node 7 of the mesh `alpha`, mounted `ground`: both bands run.
pub const GROUND: &str = "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"alpha\"\n";

/// `node.toml` of node 7 of the mesh `alpha`, mounted `uas`: `mesh5` is off (05 §3.2).
pub const UAS: &str = "[node]\nid = 7\nmounting = \"uas\"\n[mesh]\nname = \"alpha\"\n";

/// `node.toml` of node 7 of the mesh `alpha`, its mounting unset: `mesh5` is down (05 §5.4).
pub const UNSET: &str = "[node]\nid = 7\n[mesh]\nname = \"alpha\"\n";

/// What `config::assess` gives for this `node.toml` and passphrase file on the reference node.
pub fn assessment(node_toml: &str, passphrase: &[u8]) -> Assessment {
    config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml: Some(node_toml),
        passphrase: Some(passphrase),
        profiles_json: PROFILES_JSON,
    })
}

/// The desired state of this `node.toml` with [`PASSPHRASE`].
#[must_use]
pub fn desired(node_toml: &str) -> Desired {
    Desired::from(&assessment(node_toml, PASSPHRASE))
}

/// What the core knows once radiod has applied `desired` from its start, every action done: its
/// first plan, on each band read [`FRESH`], which gives each band that runs a new interface with
/// IPv6 off, and its second, which starts the band once IPv6 is read off (ADR-180 item 9). Then
/// the shell read each band as radiod left it, and nothing else: [`JOINED`] where it started it.
#[must_use]
pub fn applied(desired: &Desired) -> Observed {
    let mut observed = read_at_start(fresh());
    ran_all(plan(desired, &observed, start())).record(&mut observed);
    observed.read(PerBand::new(READY_TO_START, READY_TO_START));
    ran_all(plan(desired, &observed, start())).record(&mut observed);
    let read = PerBand::new(
        read_as_left(observed.mesh24().applied()),
        read_as_left(observed.mesh5().applied()),
    );
    observed.read(read);
    observed
}

/// What the shell reads of a band radiod left as `applied` says: [`JOINED`] if it started it,
/// [`READY_TO_START`] if it created its interface, [`FRESH`] if it stopped it.
const fn read_as_left<P>(applied: &Applied<P>) -> Readings {
    match applied {
        Applied::Started { .. } => JOINED,
        Applied::InterfaceCreated { .. } => READY_TO_START,
        Applied::Stopped => FRESH,
    }
}

/// What the core knows at radiod's start once the shell read `readings` of each band.
#[must_use]
pub fn read_at_start(readings: PerBand<Readings>) -> Observed {
    let mut observed = Observed::at_start();
    observed.read(readings);
    observed
}

/// The validator's plan of `mesh24` in `desired`.
///
/// # Panics
/// If `desired` keeps `mesh24` down, at the caller's line.
#[track_caller]
#[must_use]
pub fn mesh24_plan(desired: &Desired) -> &Mesh24Plan {
    match desired.mesh24() {
        BandVerdict::Run(plan) => plan,
        BandVerdict::Down(reason) => panic!("mesh24 is down: {}", reason.kind()),
    }
}

/// The validator's plan of `mesh5` in `desired`.
///
/// # Panics
/// If `desired` keeps `mesh5` down, at the caller's line.
#[track_caller]
#[must_use]
pub fn mesh5_plan(desired: &Desired) -> &Mesh5Plan {
    match desired.mesh5() {
        BandVerdict::Run(plan) => plan,
        BandVerdict::Down(reason) => panic!("mesh5 is down: {}", reason.kind()),
    }
}

/// What a band's steps say, a line each: its actions, or why it has none.
#[must_use]
pub fn lines<P>(steps: &BandSteps<P>) -> Vec<String> {
    match steps {
        BandSteps::Settled(settled) => vec![format!("nothing to do: {settled}")],
        BandSteps::Act(actions) => actions.iter().map(ToString::to_string).collect(),
    }
}

/// [`INTERFACE`] joined, with its TX power read `tx_power` and its `mesh_nolearn` `nolearn`.
#[must_use]
pub const fn joined(tx_power: Reading<TxLevel>, nolearn: Reading<MeshNolearn>) -> MeshLink {
    MeshLink::Joined(Joined {
        interface: INTERFACE,
        tx_power,
        nolearn,
    })
}

/// What the shell read of the TX power bound it kept for a band (ADR-226): at most `dbm` on the
/// interface with index `interface`.
#[must_use]
pub const fn level_bound(interface: IfIndex, dbm: u8) -> LevelBoundReading {
    LevelBoundReading::Read(Some(LevelBound::new(interface, TxLevel::from_dbm(dbm))))
}

/// Readings of a band's link and unit, nothing else read.
#[must_use]
pub const fn link_and_unit(link: Reading<MeshLink>, unit: Reading<UnitState>) -> Readings {
    Readings {
        link,
        unit,
        ..Readings::UNKNOWN
    }
}

/// Readings of a band that runs as `GROUND` applied it: joined, at `level` of a 23 dBm card, in
/// Italy, its unit running, IPv6 off, `mesh_nolearn` on, and its card at the node's coverage
/// class, 12 for its 5000 m `mesh24` distance (04 §4.2).
#[must_use]
pub fn joined_at(level: u8) -> Readings {
    Readings {
        link: Reading::Known(joined(
            Reading::Known(TxLevel::from_dbm(level)),
            Reading::Known(MeshNolearn::On),
        )),
        card_max: Reading::Known(TxLevel::from_dbm(23)),
        regdomain: Reading::Known(regdomain("IT")),
        unit: Reading::Known(UnitState::Running),
        ipv6: IPV6_OFF,
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(12))),
    }
}

/// The shell read nothing of either band.
#[must_use]
pub const fn unread() -> PerBand<Readings> {
    PerBand::new(Readings::UNKNOWN, Readings::UNKNOWN)
}

/// The shell read each band [`FRESH`]: no interface, and nothing else.
#[must_use]
pub const fn fresh() -> PerBand<Readings> {
    PerBand::new(FRESH, FRESH)
}

/// The report of `plan`'s run with each band's `mesh24` and `mesh5` result, after which the shell
/// read nothing.
///
/// # Panics
/// If a result names a failed action its band's steps do not have, at the caller's line.
#[track_caller]
#[must_use]
pub fn ran(plan: Plan, mesh24: BandResult, mesh5: BandResult) -> Ran {
    match plan.ran(mesh24, mesh5, unread()) {
        Ok(ran) => ran,
        Err(e) => panic!("{e}"),
    }
}

/// The report of `plan`'s run with every action done, after which the shell read nothing.
#[must_use]
pub fn ran_all(plan: Plan) -> Ran {
    ran(plan, BandResult::Done, BandResult::Done)
}

/// An instant for a test to start from. `Instant` has no constructor, so this is the tests' one
/// clock read; every other instant of a test is an offset from it. The core never reads one.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "a test constructor: `std::time::Instant` has no constructor but `now`, and tests only \
              add durations to it and compare, so its value never reaches a decision (ADR-175)"
)]
pub fn start() -> Instant {
    Instant::now()
}

/// The regdomain `code`.
///
/// # Panics
/// If `code` is not two uppercase letters, at the caller's line.
#[track_caller]
#[must_use]
pub fn regdomain(code: &str) -> Regdomain {
    match Regdomain::try_from(code.to_owned()) {
        Ok(regdomain) => regdomain,
        Err(e) => panic!("{e}"),
    }
}
