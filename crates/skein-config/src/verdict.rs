// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the configuration lets each band do (05 §5.4, ADR-076, ADR-077): run with a plan only the
//! validator can build, or stay down with one reason.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use skein_common::error::is_kind;
use skein_common::identity::{MacAddress, MacRole, MeshId, NodeId};
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, Khz, Mounting, Regdomain};
use skein_common::units::{Db, Dbi, Dbm};
use skein_passphrase::{Passphrase, PassphraseProblem};
use skein_profiles::{BandLimits, LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band};
use strum::{Display, EnumCount, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use super::checks::Provisioned;
use super::mounting::Ground;
use crate::chan_seq::{ChanSeqAlgorithm, PairSequence, pair_sequence};
use crate::tx_power::{self, Antenna, AntennaFault, BelowMinimum, TxCeiling};

/// The runtime checks of 05 §4 that the configuration applies (A11 and A12 follow in S3.05). The
/// text form is the check's name in 05 §4.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckId {
    /// The mounting is set.
    #[strum(to_string = "A1")]
    A1,
    /// The mounting allows the band (`uas` ⇒ no `mesh5`).
    #[strum(to_string = "A4")]
    A4,
    /// Antenna gain ≥ 0 and feed loss ≥ 0.
    #[strum(to_string = "A6")]
    A6,
    /// The profile requires a callsign ⇒ one is configured (L5).
    #[strum(to_string = "A14")]
    A14,
    /// The TX power formula without the card's maximum gives at least 0 dBm, the lowest power
    /// mac80211 sets (ADR-080).
    #[strum(to_string = "A16")]
    A16,
}

impl TextForm for CheckId {
    const WHAT: &'static str = "check";
}

/// One item a node needs before it may transmit (ADR-076, ADR-079). A node that is not provisioned
/// reports a non-empty list of them, in this order. Its kind, the [`MissingItemKind`], names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(MissingItemKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash, PartialOrd, Ord),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`MissingItem`], without what is wrong with the passphrase: the text form \
           is its name in an API body (ADR-198), and the order is the list's."
)]
pub enum MissingItem {
    /// No node ID in `node.toml` or the image (the dashboard suggests one, ADR-079).
    #[strum_discriminants(strum(to_string = "node-id"))]
    NodeId,
    /// `node.toml` has no `[mesh] name`.
    #[strum_discriminants(strum(to_string = "mesh-name"))]
    MeshName,
    /// No usable passphrase.
    #[strum_discriminants(strum(to_string = "passphrase"))]
    Passphrase(PassphraseProblem),
}

impl TextForm for MissingItemKind {
    const WHAT: &'static str = "missing item";
}

/// Why a band stays down. When several apply, the band reports the first in this order. Its kind,
/// the [`DownReasonKind`], is its label.
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(DownReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`DownReason`], without its data: its stable, low-cardinality label for \
           logs, status, metrics and API bodies (ADR-198) is the text form."
)]
pub enum DownReason {
    /// A configuration file could not be read (`Assessment::error` has the details).
    #[strum_discriminants(strum(to_string = "config-unreadable"))]
    Unreadable,
    /// The image disables the band (`skein.settings.radio.<band>.enabled`, ADR-077, ADR-085).
    #[strum_discriminants(strum(to_string = "disabled-in-image"))]
    DisabledInImage,
    /// Node ID, mesh name or passphrase missing (first boot, after a factory reset).
    #[strum_discriminants(strum(to_string = "not-provisioned"))]
    NotProvisioned(
        /// Every missing item, at least one.
        NonEmpty<MissingItem>,
    ),
    /// The profile requires a callsign and none is set (A14).
    #[strum_discriminants(strum(to_string = "callsign-required"))]
    CallsignRequired,
    /// The mounting is not set (A1); `mesh5` only.
    #[strum_discriminants(strum(to_string = "mounting-unset"))]
    MountingUnset,
    /// The mounting does not allow the band (A4: `uas` ⇒ no `mesh5`, or the profile's table).
    #[strum_discriminants(strum(to_string = "mounting-forbids-band"))]
    MountingForbids(Mounting),
    /// Antenna gain or feed loss below zero (A6).
    #[strum_discriminants(strum(to_string = "antenna-data-invalid"))]
    Antenna(AntennaFault),
    /// The TX power formula gives less than 0 dBm (A16): a negative request, or an antenna gain
    /// above the EIRP limit plus the counted feed loss.
    #[strum_discriminants(strum(to_string = "tx-power-below-minimum"))]
    TxPowerBelowMinimum(BelowMinimum),
}

impl DownReason {
    /// Its kind, whose text form is its label in logs, status and metrics (ADR-216): its
    /// discriminant.
    #[must_use]
    pub fn kind(&self) -> DownReasonKind {
        self.into()
    }

    /// The check of 05 §4 behind the reason, if it is one: its [kind's](DownReasonKind::check).
    #[must_use]
    pub fn check(&self) -> Option<CheckId> {
        self.kind().check()
    }
}

impl DownReasonKind {
    /// The check of 05 §4 behind the reason, if it is one.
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

impl TextForm for DownReasonKind {
    const WHAT: &'static str = "down reason";
}

// A reason is no error, so no `HasKind` names its kind: the contract is pinned here (ADR-216).
const _: () = is_kind::<DownReasonKind>();

/// What a band may do.
#[derive(Debug, Clone)]
pub enum BandVerdict<P> {
    /// Run with this plan.
    Run(P),
    /// Stay down.
    Down(DownReason),
}

impl<P> BandVerdict<P> {
    /// Its kind, whose text form is its label in logs, status and metrics (ADR-216): `run`, or why
    /// the band stays down ([`DownReason::kind`]).
    #[must_use]
    pub fn kind(&self) -> VerdictKind {
        match self {
            Self::Run(_) => VerdictKind::Run,
            Self::Down(reason) => VerdictKind::Down(reason.kind()),
        }
    }

    /// What the band does, as a report says it: `run`, or `down (<why>)` with its
    /// [`kind`](Self::kind).
    #[must_use]
    pub fn label(&self) -> Cow<'static, str> {
        let kind = self.kind();
        match kind {
            VerdictKind::Run => Cow::Borrowed(kind.into()),
            VerdictKind::Down(_) => Cow::Owned(format!("down ({kind})")),
        }
    }

    /// The same verdict borrowing the plan.
    pub fn as_ref(&self) -> BandVerdict<&P> {
        match self {
            Self::Run(plan) => BandVerdict::Run(plan),
            Self::Down(reason) => BandVerdict::Down(reason.clone()),
        }
    }

    /// The same verdict with the plan through `f`.
    pub fn map<Q>(self, f: impl FnOnce(P) -> Q) -> BandVerdict<Q> {
        match self {
            Self::Run(plan) => BandVerdict::Run(f(plan)),
            Self::Down(reason) => BandVerdict::Down(reason),
        }
    }
}

/// What a [`BandVerdict`] says, without its plan or its reason's data: its label in logs, status and
/// metrics (ADR-216), `run` or the [`DownReasonKind`]'s label, so the kinds and the labels go one to
/// one. strum derives no text form for a variant with data: [`VARIANTS`](Self::VARIANTS), built
/// from the down reasons' kinds, is the one list that printing, parsing and the round-trip test
/// take, as [`ConfigErrorKind`]'s.
///
/// [`ConfigErrorKind`]: crate::ConfigErrorKind
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumCount)]
pub enum VerdictKind {
    /// The band runs.
    Run,
    /// The band stays down, for a reason of this kind.
    Down(DownReasonKind),
}

impl VariantArray for VerdictKind {
    /// `run`, then `Down` with every down reason's kind in theirs. It is built from
    /// [`DownReasonKind::VARIANTS`], which strum derives, so no reason's kind can be left out.
    const VARIANTS: &'static [Self] = &{
        // A new kind fails the build here until the list below takes it.
        assert!(
            <VerdictKind as EnumCount>::COUNT == 2,
            "the kinds are `Run` and `Down`"
        );
        let reasons = DownReasonKind::VARIANTS;
        let mut kinds = [Self::Run; DownReasonKind::VARIANTS.len().saturating_add(1)];
        let mut i = 0;
        while i < reasons.len() {
            kinds[i.saturating_add(1)] = Self::Down(reasons[i]);
            i = i.saturating_add(1);
        }
        kinds
    };
}

// `cargo check` and clippy evaluate `VARIANTS`, and so its assertion, as a build does.
const _: &[VerdictKind] = VerdictKind::VARIANTS;

impl From<VerdictKind> for &'static str {
    fn from(kind: VerdictKind) -> Self {
        match kind {
            VerdictKind::Run => "run",
            VerdictKind::Down(reason) => reason.into(),
        }
    }
}

impl fmt::Display for VerdictKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).into())
    }
}

impl FromStr for VerdictKind {
    type Err = UnknownName;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|&kind| <&str>::from(kind) == text)
            .ok_or_else(|| UnknownName::of::<Self>(text))
    }
}

impl TextForm for VerdictKind {
    const WHAT: &'static str = "verdict";
}

// A verdict is no error, so no `HasKind` names its kind: the contract is pinned here (ADR-216).
const _: () = is_kind::<VerdictKind>();

// The links go to the aliases' pages: rustdoc (1.100) resolves `Mesh5Plan::band_plan` to the
// first `band_plan` of `Plan`, which is `mesh24`'s.
/// What every running band's plan has, for code that treats both bands alike: built by
/// [`Mesh24Plan::band_plan`](Mesh24Plan#method.band_plan) and
/// [`Mesh5Plan::band_plan`](Mesh5Plan#method.band_plan). `M` is what it has of the mesh
/// ([`PlanMesh`]).
#[derive(Debug, Clone)]
pub struct BandPlan<'a, M: PlanMesh = MeshCredentials> {
    band: Band,
    node_id: NodeId,
    mesh: &'a M,
    link: &'a LinkProfile,
    settings: BandSettings,
    tx_ceiling: &'a TxCeiling,
    frequency: Khz,
}

// By hand: a derive would ask for `M: Copy`, but the plan holds `M` by reference.
impl<M: PlanMesh> Copy for BandPlan<'_, M> {}

impl<'a, M: PlanMesh> BandPlan<'a, M> {
    /// The band.
    #[must_use]
    pub const fn band(&self) -> Band {
        self.band
    }

    /// The node's ID; its MACs are `node_id().mac(role)` (04 §9).
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// The MAC of the band's mesh interface: `02:73:00:NN:00:24` or `02:73:00:NN:00:05` (04 §9).
    #[must_use]
    pub const fn mac(&self) -> MacAddress {
        self.node_id.mac(MacRole::mesh(self.band))
    }

    /// The mesh to join.
    #[must_use]
    pub const fn mesh(&self) -> &'a M {
        self.mesh
    }

    /// What the profile sets for the link.
    #[must_use]
    pub const fn link(&self) -> &'a LinkProfile {
        self.link
    }

    /// Antenna data and power request.
    #[must_use]
    pub const fn settings(&self) -> BandSettings {
        self.settings
    }

    /// The TX power formula without the card's maximum (05 §2.3); at least 0 dBm (A16).
    #[must_use]
    pub const fn tx_ceiling(&self) -> &'a TxCeiling {
        self.tx_ceiling
    }

    /// Where the mesh starts: the centre of the band's primary channel.
    #[must_use]
    pub const fn frequency(&self) -> Khz {
        self.frequency
    }
}

/// The mesh a running band joins. Its passphrase is held once: both bands' plans and their clones
/// share it, and it is wiped once the last of them is dropped (ADR-115).
#[derive(Debug, Clone)]
pub struct MeshCredentials {
    pub(super) id: MeshId,
    pub(super) passphrase: Arc<Passphrase>,
}

impl MeshCredentials {
    /// The mesh ID `skein-<name>`.
    #[must_use]
    pub const fn id(&self) -> &MeshId {
        &self.id
    }

    /// The SAE passphrase.
    #[must_use]
    pub fn passphrase(&self) -> &Passphrase {
        &self.passphrase
    }
}

mod sealed {
    pub trait Sealed {}
}

/// What a running band's plan has of the mesh it joins: its [`MeshCredentials`] where
/// [`assess`](super::assess) read the passphrase, its [`MeshId`] alone where
/// [`preview`](super::preview) assumed one. So a preview holds no secret, real or made up, and its
/// plans are not the ones a radio is configured with. Implemented by these two only.
pub trait PlanMesh: sealed::Sealed + Clone + fmt::Debug {
    /// The mesh ID `skein-<name>`.
    fn id(&self) -> &MeshId;
}

impl sealed::Sealed for MeshCredentials {}
impl sealed::Sealed for MeshId {}

impl PlanMesh for MeshCredentials {
    fn id(&self) -> &MeshId {
        &self.id
    }
}

impl PlanMesh for MeshId {
    fn id(&self) -> &MeshId {
        self
    }
}

/// A band's profile data, the rules its [`Plan`] follows: [`Mesh24Band`] or [`Mesh5Band`], and
/// implemented by these two only. It ties the data to its band, to the band's limits and to what
/// the band's mounting check proves, so a plan of one band holds no other band's limits, TX
/// ceiling or proof.
///
/// It is sealed: no other type is a band's rules, so none pairs `mesh5`'s data with a mounting
/// check that proves nothing, as `mesh24`'s:
///
/// ```compile_fail,E0277
/// use skein_config::BandRules;
/// use skein_common::radio::Band;
/// use skein_profiles::{BandLimits, Mesh5Band};
///
/// #[derive(Debug, Clone, PartialEq)]
/// struct Mesh5Anywhere(Mesh5Band);
///
/// impl BandRules for Mesh5Anywhere {
///     const BAND: Band = Band::Mesh5;
///     type Mounting = ();
///
///     fn limits(&self) -> BandLimits {
///         self.0.limits()
///     }
/// }
/// ```
pub trait BandRules: sealed::Sealed + Clone + PartialEq + fmt::Debug {
    /// The band.
    const BAND: Band;

    /// What the band's mounting check proves, which its plan holds: nothing for `mesh24`, the
    /// [`Ground`] proof for `mesh5`.
    type Mounting: Copy + fmt::Debug;

    /// The band's power limits and DFS.
    fn limits(&self) -> BandLimits;
}

impl sealed::Sealed for Mesh24Band {}
impl sealed::Sealed for Mesh5Band {}

impl BandRules for Mesh24Band {
    const BAND: Band = Band::Mesh24;
    type Mounting = ();

    fn limits(&self) -> BandLimits {
        Mesh24Band::limits(self)
    }
}

impl BandRules for Mesh5Band {
    const BAND: Band = Band::Mesh5;
    type Mounting = Ground;

    fn limits(&self) -> BandLimits {
        Mesh5Band::limits(self)
    }
}

/// How the provisioning makes a plan's mesh from the mesh ID and what the evaluation has of the
/// passphrase (ADR-076, ADR-079). Private to `config`, so no code outside it makes
/// [`MeshCredentials`].
pub(super) trait FromProvisioning: PlanMesh {
    /// The [`Passphrase`] [`assess`](super::assess) read, or the [`Assumed`] one of a
    /// [`preview`](super::preview).
    type Secret;

    /// The mesh `id`, joined with `secret`.
    fn from_provisioning(id: MeshId, secret: Self::Secret) -> Self;
}

/// The passphrase a [`preview`](super::preview) takes as present: nothing, so there is no secret
/// to hold.
pub(super) struct Assumed;

impl FromProvisioning for MeshCredentials {
    type Secret = Passphrase;

    fn from_provisioning(id: MeshId, passphrase: Passphrase) -> Self {
        Self {
            id,
            passphrase: Arc::new(passphrase),
        }
    }
}

impl FromProvisioning for MeshId {
    type Secret = Assumed;

    fn from_provisioning(id: MeshId, Assumed: Assumed) -> Self {
        id
    }
}

/// What the profile sets for the link of every band (05 §2.1): the regdomain, the link security and
/// the 802.11s settings, which the `wpa_supplicant` configuration of each band carries (04 §4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkProfile {
    pub(super) regdomain: Regdomain,
    pub(super) security: LinkSecurity,
    pub(super) settings: LinkSettings,
}

impl LinkProfile {
    /// The regdomain to set in cfg80211.
    #[must_use]
    pub const fn regdomain(&self) -> Regdomain {
        self.regdomain
    }

    /// The link security.
    #[must_use]
    pub const fn security(&self) -> LinkSecurity {
        self.security
    }

    /// The 802.11s settings.
    #[must_use]
    pub const fn settings(&self) -> &LinkSettings {
        &self.settings
    }
}

/// The node's antenna data and power request for one band, after A6: it holds an [`Antenna`],
/// which only A6 builds. Feed loss above 3 dB is kept as configured; the TX power formula clamps
/// it (ADR-060, S1.07).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandSettings {
    pub(super) antenna: Antenna,
    pub(super) tx_request: Option<Dbm>,
}

impl BandSettings {
    /// The antenna data, which passed A6.
    #[must_use]
    pub const fn antenna(&self) -> Antenna {
        self.antenna
    }

    /// Antenna gain (≥ 0).
    #[must_use]
    pub const fn antenna_gain(&self) -> Dbi {
        self.antenna.gain()
    }

    /// Feed-line loss as declared (≥ 0); the formula counts at most 3 dB
    /// ([`crate::tx_power::FEED_LOSS_CAP`]).
    #[must_use]
    pub const fn feed_loss(&self) -> Db {
        self.antenna.feed_loss()
    }

    /// Requested TX power (total of all chains), if any.
    #[must_use]
    pub const fn tx_request(&self) -> Option<Dbm> {
        self.tx_request
    }
}

/// Everything `skein-radiod` needs to run a band: [`Mesh24Plan`] or [`Mesh5Plan`]. Only the
/// validator builds one, from what the band passed. `R` is the profile's rules for the band
/// ([`BandRules`]), which give its band, its limits and the proof its mounting check gives, `M`
/// what it has of the mesh ([`PlanMesh`]). Its TX ceiling is computed from its own rules' limits,
/// so it is never another band's.
///
/// Its fields are private, so code outside the crate cannot assemble a plan, not even from the
/// parts of another one:
///
/// ```compile_fail,E0451
/// use skein_config::Mesh5Plan;
///
/// fn assemble(plan: &Mesh5Plan) -> Mesh5Plan {
///     Mesh5Plan {
///         node_id: plan.node_id(),
///         mesh: plan.mesh().clone(),
///         link: plan.link().clone(),
///         rules: plan.rules().clone(),
///         mounting: plan.ground(),
///         settings: plan.settings(),
///         tx_ceiling: *plan.tx_ceiling(),
///     }
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Plan<R: BandRules, M: PlanMesh = MeshCredentials> {
    node_id: NodeId,
    mesh: M,
    link: LinkProfile,
    rules: R,
    mounting: R::Mounting,
    settings: BandSettings,
    tx_ceiling: TxCeiling,
}

/// Everything `skein-radiod` needs to run `mesh24`. Only the validator builds it. `M` is what it has
/// of the mesh ([`PlanMesh`]).
pub type Mesh24Plan<M = MeshCredentials> = Plan<Mesh24Band, M>;

/// Everything `skein-radiod` needs to run `mesh5`. Only the validator builds it, and only for a
/// node whose mounting is `ground` (05 §3.2): it holds the [`Ground`] that proves it. `M` is what
/// it has of the mesh ([`PlanMesh`]).
pub type Mesh5Plan<M = MeshCredentials> = Plan<Mesh5Band, M>;

impl<R: BandRules, M: PlanMesh> Plan<R, M> {
    /// The plan of a band that passed every check before A16, with what the profile sets for the
    /// link, its rules for the band and the proof of the band's mounting check: A16 last, the TX
    /// power formula over the rules' own limits (05 §2.3).
    ///
    /// # Errors
    /// A16's [`BelowMinimum`] when the formula gives less than 0 dBm.
    pub(super) fn new(
        provisioned: Provisioned<M>,
        link: LinkProfile,
        rules: R,
        mounting: R::Mounting,
        settings: BandSettings,
    ) -> Result<Self, BelowMinimum> {
        let tx_ceiling = tx_power::ceiling(rules.limits(), settings.antenna, settings.tx_request)?;
        let Provisioned { node_id, mesh } = provisioned;
        Ok(Self {
            node_id,
            mesh,
            link,
            rules,
            mounting,
            settings,
            tx_ceiling,
        })
    }

    /// The node's ID; its MACs are `node_id().mac(role)` (04 §9).
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.node_id
    }

    /// The mesh to join.
    #[must_use]
    pub const fn mesh(&self) -> &M {
        &self.mesh
    }

    /// What the profile sets for the link.
    #[must_use]
    pub const fn link(&self) -> &LinkProfile {
        &self.link
    }

    /// The profile's rules for the band.
    #[must_use]
    pub const fn rules(&self) -> &R {
        &self.rules
    }

    /// Antenna data and power request.
    #[must_use]
    pub const fn settings(&self) -> BandSettings {
        self.settings
    }

    /// The TX power formula without the card's maximum (05 §2.3), over the band's limits; at least
    /// 0 dBm (A16). `skein-radiod` completes it with [`TxCeiling::with_card_max`].
    #[must_use]
    pub const fn tx_ceiling(&self) -> &TxCeiling {
        &self.tx_ceiling
    }

    /// What this plan shares with every band's, starting at `frequency`.
    const fn band_plan_at(&self, frequency: Khz) -> BandPlan<'_, M> {
        BandPlan {
            band: R::BAND,
            node_id: self.node_id,
            mesh: &self.mesh,
            link: &self.link,
            settings: self.settings,
            tx_ceiling: &self.tx_ceiling,
            frequency,
        }
    }
}

impl<M: PlanMesh> Mesh24Plan<M> {
    /// The mesh's frequency: the centre of the profile's primary channel, with the HE40 secondary
    /// above it (05 §2.1).
    #[must_use]
    pub const fn frequency(&self) -> Khz {
        self.rules.channel().centre()
    }

    /// What this plan shares with every band's.
    #[must_use]
    pub const fn band_plan(&self) -> BandPlan<'_, M> {
        self.band_plan_at(self.frequency())
    }
}

impl<M: PlanMesh> Mesh5Plan<M> {
    /// The proof that the node is `ground`-mounted.
    #[must_use]
    pub const fn ground(&self) -> Ground {
        self.mounting
    }

    /// Where the mesh starts: the centre of the operating pair's primary channel (04 §4.4,
    /// 05 §3.4), which carries the mesh. A radar move changes it at run time (`skein-radiod`).
    #[must_use]
    pub fn frequency(&self) -> Khz {
        self.pair_sequence().operating().primary().centre()
    }

    /// What this plan shares with every band's.
    #[must_use]
    pub fn band_plan(&self) -> BandPlan<'_, M> {
        self.band_plan_at(self.frequency())
    }

    /// The order in which this mesh uses its pairs, by the algorithm of the profile's channel
    /// selection (`chan-seq-v1`, ADR-060, ADR-078): the operating pair first, then the radar move
    /// targets.
    #[must_use]
    pub fn pair_sequence(&self) -> PairSequence {
        let algorithm = ChanSeqAlgorithm::of(self.rules.selection());
        pair_sequence(algorithm, self.mesh.id(), self.rules.pairs())
    }
}
