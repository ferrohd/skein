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
//!   and its last plan, each action with its reason. The observed state joins with S3.02, the first
//!   task that observes anything.
//! - [`Assessment`], `POST /apply`'s reply: the assessment after the write, each band's state or
//!   the error that keeps both bands down (ADR-182 item 5). A draft that does not parse is refused
//!   and not written, with a [`ConfigProblem`] as the body.
//!
//! `POST /apply` carries the whole draft `node.toml` as TOML text, which radiod reads with
//! skein-common's strict parser, and `PUT /passphrase` carries the passphrase's bytes (ADR-182
//! items 2 and 3): neither request has a body type, and no type here holds the passphrase.
//!
//! The reasons and errors are written as their `kind()` labels: [`DownKind`] and
//! [`ConfigErrorKind`] are closed sets whose texts are skein-common's labels, so a client can match
//! on them (the dashboard's banner for an unset mounting, 05 §5.4). A node that is not provisioned
//! also lists the [`MissingItems`] the dashboard asks for (05 §5.4).

use std::fmt;

use serde::{Deserialize, Serialize};
use skein_common::config::{self, BandVerdict, CheckId, ConfigError, NodeConfig, PlanMesh};
use skein_common::error::ErrorChain;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, Mounting, PerBand};
use skein_common::regulatory::ProfileName;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::Label;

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
    /// `node.toml`'s revision, which `POST /apply` sends in `If-Match`; `None` while there is no
    /// `node.toml` (a fresh node, or after a factory reset, ADR-079), and `POST /apply` sends
    /// `If-None-Match: *` instead (RFC 9110 §13.1.2).
    #[serde(deserialize_with = "crate::nullable::deserialize")]
    pub revision: Option<Revision>,
    /// The desired state: the configuration radiod plans from, and what it lets each band do.
    pub desired: Assessment,
    /// The last plan radiod made from the desired and the observed state.
    pub plan: LastPlan,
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
/// [`DownKind`] and its 05 §4 check ([`DownKind::check`], `null` for none), and for
/// `not-provisioned` alone `"missing": [...]`, the items the node lacks ([`MissingItems`]). Parsing
/// refuses a check that is not the reason's, a `not-provisioned` without its items and any other
/// reason with them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "raw::BandState", into = "raw::BandState")]
pub enum BandState {
    /// The band runs.
    Run,
    /// The band stays down.
    Down(DownReason),
}

/// The state of a band while the configuration cannot be read, for [`Assessment::band`].
static UNREADABLE: BandState = BandState::Down(DownReason::Unreadable);

impl<P> From<&BandVerdict<P>> for BandState {
    fn from(verdict: &BandVerdict<P>) -> Self {
        match verdict {
            BandVerdict::Run(_) => Self::Run,
            BandVerdict::Down(reason) => Self::Down(DownReason::from(reason)),
        }
    }
}

/// Why a band stays down: skein-common's [`config::DownReason`] with what a client needs of its
/// data, the missing items of [`NotProvisioned`](Self::NotProvisioned), for which the dashboard
/// asks (05 §5.4). The other reasons' data (the antenna fault, the term below 0 dBm) stays on the
/// node. Its kind, the [`DownKind`], is the reason's label.
#[derive(Debug, Clone, PartialEq, Eq, Hash, EnumDiscriminants)]
#[strum_discriminants(
    name(DownKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash, Serialize, Deserialize),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    serde(try_from = "String", into = "&'static str"),
    doc = "The kind of a [`DownReason`]: skein-common's [`config::DownReason`] as its \
           [`kind`](config::DownReason::kind) labels it, which is the text form."
)]
pub enum DownReason {
    /// A configuration file could not be read ([`config::DownReason::Unreadable`]).
    #[strum_discriminants(strum(to_string = "config-unreadable"))]
    Unreadable,
    /// The image disables the band ([`config::DownReason::DisabledInImage`]).
    #[strum_discriminants(strum(to_string = "disabled-in-image"))]
    DisabledInImage,
    /// Node ID, mesh name or passphrase missing ([`config::DownReason::NotProvisioned`]): which.
    #[strum_discriminants(strum(to_string = "not-provisioned"))]
    NotProvisioned(MissingItems),
    /// The profile requires a callsign and none is set (A14,
    /// [`config::DownReason::CallsignRequired`]).
    #[strum_discriminants(strum(to_string = "callsign-required"))]
    CallsignRequired,
    /// The mounting is not set (A1, [`config::DownReason::MountingUnset`]).
    #[strum_discriminants(strum(to_string = "mounting-unset"))]
    MountingUnset,
    /// The mounting does not allow the band (A4, [`config::DownReason::MountingForbids`]).
    #[strum_discriminants(strum(to_string = "mounting-forbids-band"))]
    MountingForbids,
    /// Antenna gain or feed loss below zero (A6, [`config::DownReason::Antenna`]).
    #[strum_discriminants(strum(to_string = "antenna-data-invalid"))]
    Antenna,
    /// The TX power formula gives less than 0 dBm (A16,
    /// [`config::DownReason::TxPowerBelowMinimum`]).
    #[strum_discriminants(strum(to_string = "tx-power-below-minimum"))]
    TxPowerBelowMinimum,
}

impl DownReason {
    /// Its kind, the reason's label.
    #[must_use]
    pub fn kind(&self) -> DownKind {
        self.into()
    }

    /// The check of 05 §4 behind the reason, if it is one: [`config::DownReason::check`].
    #[must_use]
    pub fn check(&self) -> Option<CheckId> {
        self.kind().check()
    }
}

impl From<&config::DownReason> for DownReason {
    fn from(reason: &config::DownReason) -> Self {
        match reason {
            config::DownReason::Unreadable => Self::Unreadable,
            config::DownReason::DisabledInImage => Self::DisabledInImage,
            config::DownReason::NotProvisioned(items) => {
                Self::NotProvisioned(MissingItems::from(items))
            }
            config::DownReason::CallsignRequired => Self::CallsignRequired,
            config::DownReason::MountingUnset => Self::MountingUnset,
            config::DownReason::MountingForbids(_) => Self::MountingForbids,
            config::DownReason::Antenna(_) => Self::Antenna,
            config::DownReason::TxPowerBelowMinimum(_) => Self::TxPowerBelowMinimum,
        }
    }
}

impl DownKind {
    /// The check of 05 §4 behind the reason, if it is one: [`config::DownReason::check`].
    #[must_use]
    pub const fn check(self) -> Option<CheckId> {
        match self {
            Self::Unreadable | Self::DisabledInImage | Self::NotProvisioned => None,
            Self::CallsignRequired => Some(CheckId::A14),
            Self::MountingUnset => Some(CheckId::A1),
            Self::MountingForbids => Some(CheckId::A4),
            Self::Antenna => Some(CheckId::A6),
            Self::TxPowerBelowMinimum => Some(CheckId::A16),
        }
    }
}

impl TextForm for DownKind {
    const WHAT: &'static str = "down reason";
}

impl TryFrom<String> for DownKind {
    type Error = UnknownName;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// What a node that is not provisioned lacks (ADR-076, ADR-079): skein-common's
/// [`config::MissingItem`]s, each once, in [`MissingItem::VARIANTS`] order, at least one. In JSON,
/// the list of their text forms, `["node-id", "mesh-name", "passphrase"]`; parsing refuses an
/// empty list, an item twice and one out of order, so each set of items has one form.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Vec<MissingItem>", into = "Vec<MissingItem>")]
pub struct MissingItems(NonEmpty<MissingItem>);

impl MissingItems {
    /// The items, in [`MissingItem::VARIANTS`] order.
    #[must_use]
    pub fn as_slice(&self) -> &[MissingItem] {
        self.0.as_slice()
    }
}

impl From<&NonEmpty<config::MissingItem>> for MissingItems {
    /// skein-common lists each item once in this order; sorting and removing repeats makes that
    /// a property of this type, whatever the list.
    fn from(items: &NonEmpty<config::MissingItem>) -> Self {
        let mut items = items.mapped_ref(MissingItem::from);
        items.sort_unstable();
        items.dedup();
        Self(items)
    }
}

impl TryFrom<Vec<MissingItem>> for MissingItems {
    type Error = BodyError;

    fn try_from(items: Vec<MissingItem>) -> Result<Self, Self::Error> {
        if !items.is_sorted_by(|a, b| a < b) {
            return Err(BodyError::MissingItemsUnordered(items));
        }
        NonEmpty::try_from_vec(items)
            .ok()
            .map(Self)
            .ok_or(BodyError::NoMissingItem)
    }
}

impl From<MissingItems> for Vec<MissingItem> {
    fn from(items: MissingItems) -> Self {
        items.0.into_vec()
    }
}

/// One item a node needs before it may transmit (ADR-076, ADR-079): skein-common's
/// [`config::MissingItem`] without its data. The text form is its name in [`MissingItems`].
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub enum MissingItem {
    /// No node ID in `node.toml` or the image ([`config::MissingItem::NodeId`]).
    #[strum(to_string = "node-id")]
    NodeId,
    /// No `[mesh] name` in `node.toml` ([`config::MissingItem::MeshName`]).
    #[strum(to_string = "mesh-name")]
    MeshName,
    /// No usable passphrase: no `mesh-passphrase` file, or one that is not a passphrase
    /// ([`config::MissingItem::Passphrase`]). Only that, never anything of its content.
    #[strum(to_string = "passphrase")]
    Passphrase,
}

impl From<&config::MissingItem> for MissingItem {
    fn from(item: &config::MissingItem) -> Self {
        match item {
            config::MissingItem::NodeId => Self::NodeId,
            config::MissingItem::MeshName => Self::MeshName,
            config::MissingItem::Passphrase(_) => Self::Passphrase,
        }
    }
}

impl TextForm for MissingItem {
    const WHAT: &'static str = "missing item";
}

impl TryFrom<String> for MissingItem {
    type Error = UnknownName;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// Why the configuration cannot be read (ADR-076), shown on the dashboard (05 §5.4). Also the body
/// with which radiod refuses a `POST /apply` draft that does not parse, which it does not write
/// (ADR-182 item 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigProblem {
    /// What failed.
    pub kind: ConfigErrorKind,
    /// The error with its sources, for people (`profile fcc is not shipped in this image`).
    pub message: String,
}

impl From<&ConfigError> for ConfigProblem {
    fn from(error: &ConfigError) -> Self {
        Self {
            kind: ConfigErrorKind::from(error),
            message: ErrorChain(error).to_string(),
        }
    }
}

/// What makes the configuration unreadable: a [`ConfigError`] as its
/// [`kind`](ConfigError::kind) labels it, which is the text form.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub enum ConfigErrorKind {
    /// [`ConfigError::Defaults`]: `defaults.toml` does not match the schema (an image bug).
    #[strum(to_string = "defaults-toml-invalid")]
    Defaults,
    /// [`ConfigError::Node`]: `node.toml` is not valid.
    #[strum(to_string = "node-toml-invalid")]
    Node,
    /// [`ConfigError::Profiles`]: `profiles.json` does not match the profile types (an image bug).
    #[strum(to_string = "profiles-json-invalid")]
    Profiles,
    /// [`ConfigError::Missing`]: a value the merged configuration must have is in neither file.
    #[strum(to_string = "config-value-missing")]
    Missing,
    /// [`ConfigError::ProfileNotShipped`]: the profile is not shipped in the image.
    #[strum(to_string = "profile-not-shipped")]
    ProfileNotShipped,
    /// [`ConfigError::Io`]: a file could not be read.
    #[strum(to_string = "config-io")]
    Io,
}

impl From<&ConfigError> for ConfigErrorKind {
    fn from(error: &ConfigError) -> Self {
        match error {
            ConfigError::Defaults(_) => Self::Defaults,
            ConfigError::Node(_) => Self::Node,
            ConfigError::Profiles(_) => Self::Profiles,
            ConfigError::Missing(_) => Self::Missing,
            ConfigError::ProfileNotShipped(_) => Self::ProfileNotShipped,
            ConfigError::Io { .. } => Self::Io,
        }
    }
}

impl TextForm for ConfigErrorKind {
    const WHAT: &'static str = "configuration error";
}

impl TryFrom<String> for ConfigErrorKind {
    type Error = UnknownName;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// `node.toml`'s revision (ADR-182 item 4): what radiod sends as the `ETag` of `GET /state` and a
/// client sends back in `If-Match`, so a draft made from a state another client has since changed
/// is refused (412, RFC 9110 §13.1.1). Opaque to clients; radiod chooses how it makes one.
///
/// It is the `opaque-tag` of a strong entity tag without its quotes (RFC 9110 §8.8.3): visible
/// ASCII other than `"` (`%x21 / %x23-7E`). `obs-text` is left out, as RFC 9110 §5.5 asks of new
/// fields. Strong, because `If-Match` compares strongly (RFC 9110 §13.1.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Revision(String);

impl Revision {
    /// The revision's text, without quotes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The strong entity tag for `ETag` and `If-Match`: the text in double quotes.
    #[must_use]
    pub const fn entity_tag(&self) -> EntityTag<'_> {
        EntityTag(self)
    }
}

impl TryFrom<String> for Revision {
    type Error = RevisionError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text
            .bytes()
            .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b))
        {
            Ok(Self(text))
        } else {
            Err(RevisionError(text))
        }
    }
}

impl From<Revision> for String {
    fn from(revision: Revision) -> Self {
        revision.0
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A [`Revision`] as a strong entity tag, `"…"` (RFC 9110 §8.8.3).
#[derive(Debug, Clone, Copy)]
pub struct EntityTag<'a>(&'a Revision);

impl fmt::Display for EntityTag<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0)
    }
}

/// A text that is not a [`Revision`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("revision {0:?} is not an entity tag's opaque-tag (RFC 9110 §8.8.3)")]
pub struct RevisionError(String);

impl RevisionError {
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        "revision-invalid"
    }
}

/// radiod's last plan (ADR-175 item 4): its outcome and its actions, each with the reason the core
/// gives. The labels are the core's `kind()`s, which this crate cannot name ([`Label`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastPlan {
    /// The plan's outcome, as its `kind()` labels it: with no action, why there is nothing to do.
    pub outcome: Label,
    /// The actions in the order the shell runs them; it stops at the first that fails.
    pub actions: Vec<Action>,
}

/// One action of a plan, with its reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// The band it acts on; `None` for the node as a whole (the regdomain, 05 §5.2 step 2).
    #[serde(with = "crate::text::nullable")]
    pub band: Option<Band>,
    /// What it does, as its `kind()` labels it.
    pub action: Label,
    /// Why, as its reason's `kind()` labels it.
    pub reason: Label,
}

/// A body that is JSON of the right shape but not one radiod sends: what the bodies' `TryFrom`
/// conversions refuse, so a client never holds one.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BodyError {
    /// A band down with a check that is not its reason's ([`DownKind::check`]).
    #[error(
        "a band down for {reason} has check {found}, not {expected}",
        found = Check(*.found),
        expected = Check(.reason.check())
    )]
    CheckMismatch {
        /// The reason.
        reason: DownKind,
        /// The check the body gives.
        found: Option<CheckId>,
    },
    /// A band down for `not-provisioned` without the items the node lacks.
    #[error("a band down for not-provisioned lists no missing items")]
    NotProvisionedWithoutItems,
    /// A band down for another reason with missing items, which only `not-provisioned` has.
    #[error("a band down for {0} lists missing items, which only not-provisioned has")]
    MissingItemsWithout(DownKind),
    /// An empty list of missing items: a node that is not provisioned lacks at least one.
    #[error("the missing items are an empty list")]
    NoMissingItem,
    /// Missing items not each once in [`MissingItem::VARIANTS`] order.
    #[error("missing items {0:?} are not each once, in the order node-id, mesh-name, passphrase")]
    MissingItemsUnordered(Vec<MissingItem>),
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
