// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's bodies (07 §7, ADR-177, ADR-182):
//!
//! - [`Status`], `GET /status` (every daemon's, 07 §7): what the node does, for people and for the
//!   other services. Today the profile, the mounting and each band's state as the configuration
//!   decides it, with its reason and its 05 §4 check (05 §5.4, B16). What radiod observes joins
//!   with the tasks that observe it (05 §5.2 step 7): the channels, the width and the TX power from
//!   S3.02, the CAC and radar state with the pair's position from S3.06.
//! - [`State`], `GET /state` (radiod's): the reconciler's view (ADR-175 item 4), for the clients
//!   that change the configuration and for debugging: `node.toml`'s [`Revision`], which
//!   `POST /apply` sends back in `If-Match` (ADR-182 item 4); the desired state radiod plans from;
//!   and its [`LastPlan`]: the core's outcome and each band's actions with their reasons, or why
//!   it has none. The observed state joins with S3.02, the first task that observes anything.
//! - [`Assessment`], `POST /apply`'s reply: the assessment after the write, each band's state or
//!   the error that keeps both bands down (ADR-182 item 5). A draft that does not parse is refused
//!   and not written, with a [`ConfigProblem`] as the body.
//!
//! `POST /apply` carries the whole draft `node.toml` as TOML text, which radiod reads with
//! skein-common's strict parser, and `PUT /passphrase` carries the passphrase's bytes (ADR-182
//! items 2 and 3): neither request has a body type, and no type here holds the passphrase.
//!
//! The closed sets the bodies carry are the domain's own enums, written as their text forms
//! (ADR-198). The validator's: a band's [`DownReasonKind`] and its [`CheckId`], the
//! [`MissingItemKind`]s of [`MissingItems`], and the [`ConfigErrorKind`] of a [`ConfigProblem`].
//! skein-radio-core's, in the [`LastPlan`]: its [`OutcomeKind`], a settled band's [`SettledKind`],
//! and each [`Action`]'s [`BandActionKind`] with the kind of its reason. A client matches on them
//! (the dashboard's banner for an unset mounting and its list of what a node lacks, 05 §5.4).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use skein_common::error::{ErrorChain, HasKind};
use skein_common::name::UnknownName;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, Mounting, PerBand, ProfileName};
pub use skein_config::RevisionError;
use skein_config::{
    self as config, BandVerdict, CheckId, ConfigError, ConfigErrorKind, DownReasonKind,
    MissingItemKind, NodeConfig, PlanMesh,
};
use skein_http::{Precondition, StrongETag};
use skein_radio_core::{
    BandAction, BandActionKind, Bands, CoverageClassReasonKind, CreateInterfaceReasonKind,
    Ipv6OffReasonKind, MeshNolearnReasonKind, Outcome, OutcomeKind, RegdomainReasonKind,
    SettledKind, StartReasonKind, StopReasonKind, TxPowerReasonKind,
};
use strum::VariantArray;
use thiserror::Error;

mod raw;

/// `GET /status`: what the node does (07 §7). Today what the configuration lets each band do;
/// the observed channels, TX power and DFS state join with S3.02 and S3.06 (05 §5.2 step 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Status {
    /// The configuration radiod runs, and what it lets each band do.
    pub assessment: Assessment,
}

/// `GET /state`: the reconciler's view (ADR-175 item 4). The server sends [`State::revision`] as
/// the reply's `ETag` too (ADR-182 item 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// `node.toml`'s revision, which `POST /apply` sends in `If-Match`: the SHA-256 of the bytes
    /// radiod read, whatever they hold. `None` while there is no `node.toml` (a fresh node, or after
    /// a factory reset, ADR-079), when `POST /apply` sends `If-None-Match: *` instead (RFC 9110
    /// §13.1.2), or while it cannot be read, as `desired` then says; S3.01w decides what `/apply`
    /// accepts then, telling the two apart by skein-config's `NodeFile` (#950).
    #[serde(deserialize_with = "crate::nullable::deserialize")]
    pub revision: Option<Revision>,
    /// The desired state: the configuration radiod plans from, and what it lets each band do.
    pub desired: Assessment,
    /// The last plan radiod made from the desired and the observed state.
    pub plan: LastPlan,
}

impl State {
    /// The precondition `POST /apply` sends with a draft made from this state (ADR-182 item 4).
    pub fn precondition(&self) -> Precondition {
        Precondition::of(self.revision.as_ref().map(StrongETag::from))
    }
}

/// What the configuration lets radiod do (05 §5.4, ADR-076): the configuration it read, or the
/// error that keeps both bands down. `POST /apply`'s reply, after the write (ADR-182 item 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "config", deny_unknown_fields)]
pub enum Assessment {
    /// The configuration was read.
    #[serde(rename = "read")]
    Read(Configuration),
    /// It cannot be read: both bands stay down (05 §5.4).
    #[serde(rename = "unreadable")]
    Unreadable {
        /// Why.
        error: ConfigProblem,
    },
}

impl Assessment {
    /// What `band` does: its state in the configuration, or down while the configuration cannot
    /// be read.
    #[must_use]
    pub const fn band(&self, band: Band) -> &BandState {
        match self {
            Self::Read(configuration) => configuration.bands.get(band),
            Self::Unreadable { .. } => &UNREADABLE,
        }
    }
}

impl<M: PlanMesh> From<&config::Assessment<M>> for Assessment {
    fn from(assessment: &config::Assessment<M>) -> Self {
        match assessment.config() {
            Ok(config) => Self::Read(Configuration::from(config)),
            Err(error) => Self::Unreadable {
                error: ConfigProblem::from(error),
            },
        }
    }
}

/// A configuration radiod read (05 §5.2 step 1): its profile, its mounting, and each band's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    /// The selected regulatory profile.
    #[serde(with = "crate::text")]
    pub profile: ProfileName,
    /// The mounting; `None` until the operator sets it (05 §2.2).
    #[serde(with = "crate::text::nullable")]
    pub mounting: Option<Mounting>,
    /// What each band does.
    #[serde(serialize_with = "crate::per_band::serialize")]
    pub bands: PerBand<BandState>,
}

impl<M: PlanMesh> From<&NodeConfig<M>> for Configuration {
    fn from(config: &NodeConfig<M>) -> Self {
        Self {
            profile: config.profile(),
            mounting: config.mounting(),
            bands: PerBand::new(
                BandState::from(config.mesh24()),
                BandState::from(config.mesh5()),
            ),
        }
    }
}

/// What a band does as the configuration decides it (05 §5.4): run, or stay down with one reason.
///
/// In JSON, `{"state": "run"}`, or `{"state": "down", "reason": …, "check": …}` with the reason's
/// [`DownReasonKind`] and its 05 §4 check ([`DownReasonKind::check`], `null` for none), and for
/// `not-provisioned` alone `"missing": [...]`, the items the node lacks ([`MissingItems`]). Parsing
/// refuses a check that is not the reason's, a `not-provisioned` without its items and any other
/// reason with them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "raw::BandState", into = "raw::BandState")]
pub enum BandState {
    /// The band runs.
    Run,
    /// The band stays down.
    Down(Down),
}

/// The state of a band while the configuration cannot be read, for [`Assessment::band`].
static UNREADABLE: BandState = BandState::Down(Down {
    reason: DownReasonKind::Unreadable,
    missing: None,
});

impl<P> From<&BandVerdict<P>> for BandState {
    fn from(verdict: &BandVerdict<P>) -> Self {
        match verdict {
            BandVerdict::Run(_) => Self::Run,
            BandVerdict::Down(reason) => Self::Down(Down::from(reason)),
        }
    }
}

/// Why a band stays down: the validator's [`config::DownReason`] with what a client needs of its
/// data, its kind and, for `not-provisioned` alone, the missing items the dashboard asks for (05
/// §5.4). The other reasons' data (the antenna fault, the term below 0 dBm) stays on the node.
///
/// The fields are private, so a `not-provisioned` without its items, or another reason with them,
/// is never made: [`Down::new`] refuses `not-provisioned`, which only [`Down::not_provisioned`]
/// and the validator's reason make.
///
/// ```compile_fail,E0451
/// use skein_api::radiod::Down;
/// use skein_config::DownReasonKind;
///
/// let down = Down { reason: DownReasonKind::NotProvisioned, missing: None };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Down {
    reason: DownReasonKind,
    missing: Option<MissingItems>,
}

impl Down {
    /// A band down for `reason`, any but `not-provisioned`, which lists its items
    /// ([`Down::not_provisioned`]).
    ///
    /// # Errors
    /// [`BodyError::NotProvisionedWithoutItems`] for `not-provisioned`.
    pub const fn new(reason: DownReasonKind) -> Result<Self, BodyError> {
        match reason {
            DownReasonKind::NotProvisioned => Err(BodyError::NotProvisionedWithoutItems),
            DownReasonKind::Unreadable
            | DownReasonKind::DisabledInImage
            | DownReasonKind::CallsignRequired
            | DownReasonKind::MountingUnset
            | DownReasonKind::MountingForbids
            | DownReasonKind::Antenna
            | DownReasonKind::TxPowerBelowMinimum => Ok(Self {
                reason,
                missing: None,
            }),
        }
    }

    /// A band down because the node lacks `items`.
    #[must_use]
    pub const fn not_provisioned(items: MissingItems) -> Self {
        Self {
            reason: DownReasonKind::NotProvisioned,
            missing: Some(items),
        }
    }

    /// The reason's kind, its label.
    #[must_use]
    pub const fn reason(&self) -> DownReasonKind {
        self.reason
    }

    /// The check of 05 §4 behind the reason, if it is one.
    #[must_use]
    pub const fn check(&self) -> Option<CheckId> {
        self.reason.check()
    }

    /// What the node lacks, for `not-provisioned` alone.
    #[must_use]
    pub const fn missing(&self) -> Option<&MissingItems> {
        self.missing.as_ref()
    }
}

impl From<&config::DownReason> for Down {
    fn from(reason: &config::DownReason) -> Self {
        match reason {
            config::DownReason::NotProvisioned(items) => {
                Self::not_provisioned(MissingItems::from(items))
            }
            config::DownReason::Unreadable
            | config::DownReason::DisabledInImage
            | config::DownReason::CallsignRequired
            | config::DownReason::MountingUnset
            | config::DownReason::MountingForbids(_)
            | config::DownReason::Antenna(_)
            | config::DownReason::TxPowerBelowMinimum(_) => Self {
                reason: DownReasonKind::from(reason),
                missing: None,
            },
        }
    }
}

/// What a node that is not provisioned lacks (ADR-076, ADR-079): the validator's
/// [`MissingItemKind`]s, each once, in the order of its variants, at least one. In JSON, the list
/// of their text forms, `["node-id", "mesh-name", "passphrase"]`; parsing refuses an empty list,
/// an item twice and one out of order, so each set of items has one form.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "raw::MissingItems", into = "raw::MissingItems")]
pub struct MissingItems(NonEmpty<MissingItemKind>);

impl MissingItems {
    /// The items, in the order of [`MissingItemKind`]'s variants.
    #[must_use]
    pub fn as_slice(&self) -> &[MissingItemKind] {
        self.0.as_slice()
    }
}

impl From<&NonEmpty<config::MissingItem>> for MissingItems {
    /// The validator lists each item once in this order; sorting and removing repeats makes that
    /// a property of this type, whatever the list.
    fn from(items: &NonEmpty<config::MissingItem>) -> Self {
        let mut items = items.mapped_ref(MissingItemKind::from);
        items.sort_unstable();
        items.dedup();
        Self(items)
    }
}

impl TryFrom<Vec<MissingItemKind>> for MissingItems {
    type Error = BodyError;

    fn try_from(items: Vec<MissingItemKind>) -> Result<Self, Self::Error> {
        if !items.is_sorted_by(|a, b| a < b) {
            return Err(BodyError::MissingItemsUnordered(items));
        }
        NonEmpty::try_from_vec(items)
            .ok()
            .map(Self)
            .ok_or(BodyError::NoMissingItem)
    }
}

impl From<MissingItems> for Vec<MissingItemKind> {
    fn from(items: MissingItems) -> Self {
        items.0.into_vec()
    }
}

/// Why the configuration cannot be read (ADR-076), shown on the dashboard (05 §5.4). Also the body
/// with which radiod refuses a `POST /apply` draft that does not parse, which it does not write
/// (ADR-182 item 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigProblem {
    /// What failed.
    #[serde(with = "crate::text")]
    pub kind: ConfigErrorKind,
    /// The error with its sources, for people (`profile fcc is not shipped in this image`).
    pub message: String,
}

impl From<&ConfigError> for ConfigProblem {
    fn from(error: &ConfigError) -> Self {
        Self {
            kind: error.kind(),
            message: ErrorChain(error).to_string(),
        }
    }
}

/// `node.toml`'s revision (ADR-182 item 4): what radiod sends as the `ETag` of `GET /state` and a
/// client sends back in `If-Match`, so a draft made from a state another client has since changed
/// is refused (412, RFC 9110 §13.1.1). It is skein-config's, the SHA-256 of the file's bytes, and
/// on the wire its 64 lowercase hex digits and nothing else (#844, 07 §7.6). Every revision is a
/// strong entity tag's opaque-tag, converted here alone (ADR-222): `From<&Revision> for
/// StrongETag` and `TryFrom<&StrongETag>`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Revision(skein_config::Revision);

impl fmt::Debug for Revision {
    /// skein-config's, `Revision(<hex>)`: the body's revision is the validator's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for Revision {
    type Err = RevisionError;

    /// The revision whose text is `text`: a digest's lowercase hex digits.
    ///
    /// # Errors
    /// skein-config's [`RevisionError`] for any other text.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

impl TryFrom<String> for Revision {
    type Error = RevisionError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Revision> for String {
    fn from(revision: Revision) -> Self {
        revision.to_string()
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<skein_config::Revision> for Revision {
    /// The validator's revision of `node.toml`, as the body carries it.
    fn from(revision: skein_config::Revision) -> Self {
        Self(revision)
    }
}

impl From<&Revision> for StrongETag {
    /// The strong entity tag radiod sends as `/state`'s `ETag` and compares `If-Match` with
    /// (ADR-182 item 4, ADR-222).
    #[expect(
        clippy::expect_used,
        reason = "hex digits are visible ASCII other than `\"`, an opaque-tag's (RFC 9110 §8.8.3); \
                  the property test over every revision checks it"
    )]
    fn from(revision: &Revision) -> Self {
        Self::from_opaque(revision.to_string()).expect("hex digits are an opaque-tag")
    }
}

impl TryFrom<&StrongETag> for Revision {
    type Error = RevisionError;

    /// The revision a strong entity tag names, as a reply's `ETag` or a request's `If-Match` has it.
    ///
    /// # Errors
    /// [`RevisionError`] for an opaque-tag that is no revision's.
    fn try_from(tag: &StrongETag) -> Result<Self, Self::Error> {
        tag.as_str().parse()
    }
}

/// radiod's last plan (ADR-175 item 4), or its verification after a run: the core's outcome, and
/// what it leaves each band to do, as skein-radio-core's own kinds (ADR-198). Each band is planned
/// alone (B16).
///
/// radiod's shell makes it from the core with `TryFrom<(&Outcome, &skein_radio_core::Status)>`,
/// after each step that plans or verifies. In JSON,
/// `{"outcome": …, "bands": {"mesh24": …, "mesh5": …}}`, each band's [`BandSteps`]. The fields are
/// private, so an outcome that is no plan's (`observe`, `not-due`), or one its bands contradict,
/// is never made: [`LastPlan::new`] refuses it, and so does parsing.
///
/// ```compile_fail,E0451
/// use skein_api::radiod::{BandSteps, LastPlan};
/// use skein_common::radio::PerBand;
/// use skein_radio_core::{OutcomeKind, SettledKind};
///
/// let settled = BandSteps::Settled(SettledKind::Runs);
/// let plan = LastPlan { outcome: OutcomeKind::NotDue, bands: PerBand::new(settled.clone(), settled) };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "raw::LastPlan", into = "raw::LastPlan")]
pub struct LastPlan {
    outcome: OutcomeKind,
    bands: PerBand<BandSteps>,
}

impl LastPlan {
    /// The plan of a step whose outcome is `outcome`, with each band's steps: a plan's
    /// (`planned`, `nothing-to-do`) or a run's verification (`unconverged`, `converged`).
    /// `planned` and `unconverged` leave a band something to do, `nothing-to-do` and `converged`
    /// none.
    ///
    /// # Errors
    /// - [`BodyError::NotAPlan`] for `observe` and `not-due`, which no plan has;
    /// - [`BodyError::NoBandActs`] for `planned` or `unconverged` with every band settled;
    /// - [`BodyError::BandActs`] for `nothing-to-do` or `converged` with a band that acts.
    pub fn new(outcome: OutcomeKind, bands: PerBand<BandSteps>) -> Result<Self, BodyError> {
        match (outcome, acting(&bands).is_some()) {
            (OutcomeKind::Planned | OutcomeKind::Unconverged, true)
            | (OutcomeKind::NothingToDo | OutcomeKind::Converged, false) => {
                Ok(Self { outcome, bands })
            }
            (OutcomeKind::Planned | OutcomeKind::Unconverged, false) => {
                Err(BodyError::NoBandActs(outcome))
            }
            (OutcomeKind::NothingToDo | OutcomeKind::Converged, true) => {
                Err(BodyError::BandActs(outcome))
            }
            (OutcomeKind::Observe | OutcomeKind::NotDue, _) => Err(BodyError::NotAPlan(outcome)),
        }
    }

    /// The core's outcome.
    #[must_use]
    pub const fn outcome(&self) -> OutcomeKind {
        self.outcome
    }

    /// What it leaves each band to do.
    #[must_use]
    pub const fn bands(&self) -> &PerBand<BandSteps> {
        &self.bands
    }
}

impl TryFrom<(&Outcome, &skein_radio_core::Status)> for LastPlan {
    type Error = BodyError;

    /// The plan of the core's step whose outcome is `outcome`, each band's steps as the core's
    /// `status` keeps them: what radiod's shell writes after a step that plans or verifies.
    ///
    /// # Errors
    /// - [`BodyError::NoPlan`] before the core's first plan, when its status has no steps;
    /// - those of [`LastPlan::new`];
    /// - [`BodyError::ActingBandsDiffer`] for `planned` or `unconverged` naming other bands than
    ///   those with actions.
    fn try_from(
        (outcome, status): (&Outcome, &skein_radio_core::Status),
    ) -> Result<Self, Self::Error> {
        let steps = |band: Band| {
            status.bands[band]
                .steps
                .as_ref()
                .map(BandSteps::from)
                .ok_or(BodyError::NoPlan)
        };
        let plan = Self::new(
            outcome.kind(),
            PerBand::new(steps(Band::Mesh24)?, steps(Band::Mesh5)?),
        )?;
        let named = match outcome {
            Outcome::Planned(bands) | Outcome::Unconverged(bands) => Some(*bands),
            Outcome::NothingToDo(_)
            | Outcome::Converged(_)
            | Outcome::Observe(_)
            | Outcome::NotDue => None,
        };
        if named.is_some_and(|named| acting(&plan.bands) != Some(named)) {
            return Err(BodyError::ActingBandsDiffer(outcome.kind()));
        }
        Ok(plan)
    }
}

/// The bands with actions, if any.
fn acting(bands: &PerBand<BandSteps>) -> Option<Bands> {
    match (bands[Band::Mesh24].acts(), bands[Band::Mesh5].acts()) {
        (true, true) => Some(Bands::Both),
        (true, false) => Some(Bands::Mesh24),
        (false, true) => Some(Bands::Mesh5),
        (false, false) => None,
    }
}

/// What radiod's last plan leaves a band to do (skein-radio-core's `BandSteps`): nothing, and
/// why, or its actions in the order the shell runs them, stopping at the first that fails (ADR-175
/// item 4).
///
/// In JSON, an object with one key: `{"settled": …}` with the core's [`SettledKind`], or
/// `{"actions": [...]}`, its [`Actions`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BandSteps {
    /// Nothing to do, for this reason.
    #[serde(rename = "settled", with = "crate::text")]
    Settled(SettledKind),
    /// These actions, in order.
    #[serde(rename = "actions")]
    Act(Actions),
}

impl BandSteps {
    /// Whether the band has something to do.
    const fn acts(&self) -> bool {
        match self {
            Self::Settled(_) => false,
            Self::Act(_) => true,
        }
    }
}

impl<P> From<&skein_radio_core::BandSteps<P>> for BandSteps {
    fn from(steps: &skein_radio_core::BandSteps<P>) -> Self {
        match steps {
            skein_radio_core::BandSteps::Settled(settled) => Self::Settled(settled.kind()),
            // The core lists each kind once, in the order of its variants (its `in_order`).
            skein_radio_core::BandSteps::Act(actions) => {
                Self::Act(Actions(actions.mapped_ref(Action::from)))
            }
        }
    }
}

/// A band's actions as the core plans them: at least one, each kind once, in the order the shell
/// runs them, which is [`BandActionKind::VARIANTS`]'s (the core's `in_order`); a run's report names
/// a failed action by its kind alone. In JSON, the list of [`Action`]s; parsing refuses an empty
/// list, a kind twice and a kind before one that runs earlier.
///
/// The rules between actions, such as a `create-interface` for `after-stop` following a stop, are
/// the core's and not checked here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Action>", into = "Vec<Action>")]
pub struct Actions(NonEmpty<Action>);

impl Actions {
    /// The actions, in the order the shell runs them.
    #[must_use]
    pub fn as_slice(&self) -> &[Action] {
        self.0.as_slice()
    }
}

impl TryFrom<Vec<Action>> for Actions {
    type Error = BodyError;

    fn try_from(actions: Vec<Action>) -> Result<Self, Self::Error> {
        for (first, then) in actions.iter().zip(actions.iter().skip(1)) {
            let (first, then) = (first.kind(), then.kind());
            if first == then {
                return Err(BodyError::ActionRepeated(first));
            }
            if !runs_after(first, then) {
                return Err(BodyError::ActionsUnordered { first, then });
            }
        }
        NonEmpty::try_from_vec(actions)
            .ok()
            .map(Self)
            .ok_or(BodyError::NoAction)
    }
}

impl From<Actions> for Vec<Action> {
    fn from(actions: Actions) -> Self {
        actions.0.into_vec()
    }
}

/// Whether the shell runs `then` after `first`: whether it comes later in
/// [`BandActionKind::VARIANTS`].
fn runs_after(first: BandActionKind, then: BandActionKind) -> bool {
    BandActionKind::VARIANTS
        .iter()
        .skip_while(|&&kind| kind != first)
        .skip(1)
        .any(|&kind| kind == then)
}

/// One action of a band's plan, as skein-radio-core's kinds (ADR-198): its [`BandActionKind`], and
/// the kind of its reason from that action's own reason enum, so a reason is always one of its
/// action's. What the action sets and the data of its reason (a level, a regdomain, a coverage
/// class, the changed parts) are not carried. The variants are in the order the shell runs them,
/// as the core's.
///
/// In JSON, `{"action": …, "reason": …}`, their text forms; parsing refuses a reason that is not
/// one of its action's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "raw::Action", into = "raw::Action")]
pub enum Action {
    /// `stop` (05 §5.3, §5.4; ADR-196 items 4 and 5).
    Stop(StopReasonKind),
    /// `set-regdomain` (05 §5.2 step 2).
    SetRegdomain(RegdomainReasonKind),
    /// `set-coverage-class` (04 §4.2, ADR-210).
    SetCoverageClass(CoverageClassReasonKind),
    /// `create-interface` (ADR-196).
    CreateInterface(CreateInterfaceReasonKind),
    /// `ipv6-off` (ADR-180 item 3, ADR-210).
    Ipv6Off(Ipv6OffReasonKind),
    /// `set-tx-power` (05 §5.2 step 4, ADR-193).
    SetTxPower(TxPowerReasonKind),
    /// `start` (05 §5.2 step 5; ADR-196 item 5).
    Start(StartReasonKind),
    /// `set-mesh-nolearn` (04 §4.2, ADR-210), after the join.
    SetMeshNolearn(MeshNolearnReasonKind),
}

impl Action {
    /// Its kind, the core's.
    #[must_use]
    pub const fn kind(self) -> BandActionKind {
        match self {
            Self::Stop(_) => BandActionKind::Stop,
            Self::SetRegdomain(_) => BandActionKind::SetRegdomain,
            Self::SetCoverageClass(_) => BandActionKind::SetCoverageClass,
            Self::CreateInterface(_) => BandActionKind::CreateInterface,
            Self::Ipv6Off(_) => BandActionKind::Ipv6Off,
            Self::SetTxPower(_) => BandActionKind::SetTxPower,
            Self::Start(_) => BandActionKind::Start,
            Self::SetMeshNolearn(_) => BandActionKind::SetMeshNolearn,
        }
    }

    /// Its reason's text form.
    fn reason(self) -> &'static str {
        match self {
            Self::Stop(reason) => reason.into(),
            Self::SetRegdomain(reason) => reason.into(),
            Self::SetCoverageClass(reason) => reason.into(),
            Self::CreateInterface(reason) => reason.into(),
            Self::Ipv6Off(reason) => reason.into(),
            Self::SetTxPower(reason) => reason.into(),
            Self::Start(reason) => reason.into(),
            Self::SetMeshNolearn(reason) => reason.into(),
        }
    }
}

impl<P> From<&BandAction<P>> for Action {
    fn from(action: &BandAction<P>) -> Self {
        match action {
            BandAction::Stop { reason, .. } => Self::Stop(reason.kind()),
            BandAction::SetRegdomain { reason, .. } => Self::SetRegdomain(reason.kind()),
            BandAction::SetCoverageClass { reason, .. } => Self::SetCoverageClass(reason.kind()),
            BandAction::CreateInterface { reason, .. } => Self::CreateInterface(reason.kind()),
            BandAction::Ipv6Off { reason, .. } => Self::Ipv6Off(reason.kind()),
            BandAction::SetTxPower { reason, .. } => Self::SetTxPower(reason.kind()),
            BandAction::Start { reason, .. } => Self::Start(reason.kind()),
            BandAction::SetMeshNolearn { reason, .. } => Self::SetMeshNolearn(reason.kind()),
        }
    }
}

/// A body that is JSON of the right shape but not one radiod sends: what the bodies' `TryFrom`
/// conversions refuse, so a client never holds one.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BodyError {
    /// A band down with a check that is not its reason's ([`DownReasonKind::check`]).
    #[error(
        "a band down for {reason} has check {found}, not {expected}",
        found = Check(*.found),
        expected = Check(.reason.check())
    )]
    CheckMismatch {
        /// The reason.
        reason: DownReasonKind,
        /// The check the body gives.
        found: Option<CheckId>,
    },
    /// A band down for `not-provisioned` without the items the node lacks: [`Down::new`] refuses
    /// it, and so does parsing.
    #[error("a band down for not-provisioned lists no missing items")]
    NotProvisionedWithoutItems,
    /// A band down for another reason with missing items, which only `not-provisioned` has.
    #[error("a band down for {0} lists missing items, which only not-provisioned has")]
    MissingItemsWithout(DownReasonKind),
    /// An empty list of missing items: a node that is not provisioned lacks at least one.
    #[error("the missing items are an empty list")]
    NoMissingItem,
    /// Missing items not each once in the order of [`MissingItemKind`]'s variants.
    #[error("missing items {0:?} are not each once, in the order node-id, mesh-name, passphrase")]
    MissingItemsUnordered(Vec<MissingItemKind>),
    /// An action's reason that is none of its action's reasons.
    #[error(transparent)]
    UnknownReason(UnknownName),
    /// A band's actions an empty list: a band with nothing to do is settled, with its reason.
    #[error("a band's actions are an empty list")]
    NoAction,
    /// A band's actions with a kind twice: the core plans each kind once at most.
    #[error("a band's actions list {0} twice")]
    ActionRepeated(BandActionKind),
    /// A band's actions with `then` right after `first`, which the shell runs before it.
    #[error("a band's actions list {then} after {first}, not in the order the shell runs them")]
    ActionsUnordered {
        /// The action listed first.
        first: BandActionKind,
        /// The action after it, which runs before it.
        then: BandActionKind,
    },
    /// The core has not planned yet: its status has no steps.
    #[error("the core has made no plan yet")]
    NoPlan,
    /// A plan's outcome that is neither a plan's nor a run's verification (`observe`, `not-due`).
    #[error("outcome {0} is not a plan's")]
    NotAPlan(OutcomeKind),
    /// `planned` or `unconverged` with every band settled.
    #[error("a plan with outcome {0} has no band with actions")]
    NoBandActs(OutcomeKind),
    /// `nothing-to-do` or `converged` with a band that has actions.
    #[error("a plan with outcome {0} has a band with actions")]
    BandActs(OutcomeKind),
    /// `planned` or `unconverged` naming other bands than those with actions.
    #[error("outcome {0} names other bands than those with actions")]
    ActingBandsDiffer(OutcomeKind),
}

impl BodyError {
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CheckMismatch { .. } => "check-mismatch",
            Self::NotProvisionedWithoutItems => "not-provisioned-without-items",
            Self::MissingItemsWithout(_) => "missing-items-without-not-provisioned",
            Self::NoMissingItem => "missing-items-empty",
            Self::MissingItemsUnordered(_) => "missing-items-unordered",
            Self::UnknownReason(_) => "action-reason-unknown",
            Self::NoAction => "actions-empty",
            Self::ActionRepeated(_) => "action-repeated",
            Self::ActionsUnordered { .. } => "actions-unordered",
            Self::NoPlan => "plan-missing",
            Self::NotAPlan(_) => "outcome-not-a-plan",
            Self::NoBandActs(_) => "outcome-without-actions",
            Self::BandActs(_) => "outcome-with-actions",
            Self::ActingBandsDiffer(_) => "outcome-bands-differ",
        }
    }
}

/// A check as JSON writes it, `null` for none, for [`BodyError`]'s message.
struct Check(Option<CheckId>);

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(check) => write!(f, "{check}"),
            None => f.write_str("null"),
        }
    }
}

#[cfg(test)]
mod tests;
