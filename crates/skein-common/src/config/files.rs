// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The two TOML files: `/etc/skein/defaults.toml` (written by Nix) and `/persist/skein/node.toml`
//! (the operator's overrides, 07 §9). Each is read on its own with every field optional and unknown
//! keys rejected, so an error names the file; then they are merged field by field, `node.toml`
//! winning. Required values are checked after the merge (`super::assess`).

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use toml::{Table, Value};

use super::values::Callsign;
use crate::identity::{MeshName, NodeId};
use crate::name::{TextForm, UnknownName};
use crate::regulatory::{Mounting, PerBand, ProfileName};
use crate::units::{Db, Dbi, Dbm};

/// `[node]` in either file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NodeSection {
    pub(super) id: Option<NodeId>,
    pub(super) callsign: Option<Callsign>,
    pub(super) profile: Option<ProfileName>,
    pub(super) mounting: Option<Mounting>,
}

/// `[mesh]`: only in `node.toml`. A mesh name in the image would be a build-time default mesh,
/// which ADR-076 rejects, so `defaults.toml` has no such section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MeshSection {
    pub(super) name: Option<MeshName>,
}

/// `[radio.<band>]` in `node.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BandSection {
    pub(super) antenna_gain_dbi: Option<Dbi>,
    pub(super) feed_loss_db: Option<Db>,
    pub(super) tx_power_dbm: Option<Dbm>,
}

/// `[radio.<band>]` in `defaults.toml`: also the image-only `enabled` (ADR-077), which
/// `node.toml` cannot set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DefaultsBandSection {
    pub(super) enabled: Option<bool>,
    pub(super) antenna_gain_dbi: Option<Dbi>,
    pub(super) feed_loss_db: Option<Db>,
    pub(super) tx_power_dbm: Option<Dbm>,
}

/// `[radio]`: one section per band, each optional in the file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Radios<T> {
    #[serde(default)]
    mesh24: T,
    #[serde(default)]
    mesh5: T,
}

impl<T> From<Radios<T>> for PerBand<T> {
    fn from(Radios { mesh24, mesh5 }: Radios<T>) -> Self {
        Self::new(mesh24, mesh5)
    }
}

/// The `node.toml` sections that belong to other services. They stay raw tables until the task
/// that implements each service types them (ADR-076). The text form is the section name in the TOML
/// files.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// `[cot]`, `skein-cotd`.
    #[strum(to_string = "cot")]
    Cot,
    /// `[ptt]`, `skein-pttd`.
    #[strum(to_string = "ptt")]
    Ptt,
    /// `[audio]`, `skein-pttd` (NATO 6-pin accessory power).
    #[strum(to_string = "audio")]
    Audio,
    /// `[video]`, `skein-videod`.
    #[strum(to_string = "video")]
    Video,
    /// `[qos]`, `skein-radiod` (tc caps).
    #[strum(to_string = "qos")]
    Qos,
    /// `[gateway]`, `skein-radiod` (gateway).
    #[strum(to_string = "gateway")]
    Gateway,
    /// `[eud]`, `skein-eudd` and `skein-cotd`.
    #[strum(to_string = "eud")]
    Eud,
}

impl TextForm for Section {
    const WHAT: &'static str = "section";
}

/// The raw service sections of one file or of the merge. Listed in each file struct rather than
/// `#[serde(flatten)]`ed, because serde ignores `deny_unknown_fields` next to `flatten`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct ServiceSections {
    cot: Option<Table>,
    ptt: Option<Table>,
    audio: Option<Table>,
    video: Option<Table>,
    qos: Option<Table>,
    gateway: Option<Table>,
    eud: Option<Table>,
}

impl ServiceSections {
    pub(super) const fn get(&self, section: Section) -> Option<&Table> {
        match section {
            Section::Cot => self.cot.as_ref(),
            Section::Ptt => self.ptt.as_ref(),
            Section::Audio => self.audio.as_ref(),
            Section::Video => self.video.as_ref(),
            Section::Qos => self.qos.as_ref(),
            Section::Gateway => self.gateway.as_ref(),
            Section::Eud => self.eud.as_ref(),
        }
    }

    fn merge(defaults: Self, overrides: Self) -> Self {
        Self {
            cot: merge_section(defaults.cot, overrides.cot),
            ptt: merge_section(defaults.ptt, overrides.ptt),
            audio: merge_section(defaults.audio, overrides.audio),
            video: merge_section(defaults.video, overrides.video),
            qos: merge_section(defaults.qos, overrides.qos),
            gateway: merge_section(defaults.gateway, overrides.gateway),
            eud: merge_section(defaults.eud, overrides.eud),
        }
    }
}

/// A service section of either file, or both merged.
fn merge_section(defaults: Option<Table>, overrides: Option<Table>) -> Option<Table> {
    match (defaults, overrides) {
        (Some(defaults), Some(overrides)) => Some(merge_tables(defaults, overrides)),
        (section, None) | (None, section) => section,
    }
}

/// `base` with `overrides` merged in, key by key, as `node.toml` overrides `defaults.toml`: where
/// both have a table, the two merge the same way; any other value of `overrides`, an array
/// included, replaces `base`'s as a whole.
#[must_use]
pub fn merge_tables(mut base: Table, overrides: Table) -> Table {
    for (key, value) in overrides {
        let value = match (base.remove(&key), value) {
            (Some(Value::Table(base)), Value::Table(over)) => {
                Value::Table(merge_tables(base, over))
            }
            (_, value) => value,
        };
        base.insert(key, value);
    }
    base
}

/// `/etc/skein/defaults.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DefaultsFile {
    #[serde(default)]
    node: NodeSection,
    #[serde(default)]
    radio: Radios<DefaultsBandSection>,
    cot: Option<Table>,
    ptt: Option<Table>,
    audio: Option<Table>,
    video: Option<Table>,
    qos: Option<Table>,
    gateway: Option<Table>,
    eud: Option<Table>,
}

/// `/persist/skein/node.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NodeFile {
    #[serde(default)]
    node: NodeSection,
    #[serde(default)]
    mesh: MeshSection,
    #[serde(default)]
    radio: Radios<BandSection>,
    cot: Option<Table>,
    ptt: Option<Table>,
    audio: Option<Table>,
    video: Option<Table>,
    qos: Option<Table>,
    gateway: Option<Table>,
    eud: Option<Table>,
}

impl DefaultsFile {
    pub(super) fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    const fn sections(&mut self) -> ServiceSections {
        ServiceSections {
            cot: self.cot.take(),
            ptt: self.ptt.take(),
            audio: self.audio.take(),
            video: self.video.take(),
            qos: self.qos.take(),
            gateway: self.gateway.take(),
            eud: self.eud.take(),
        }
    }
}

impl NodeFile {
    pub(super) fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub(super) const fn mounting(&self) -> Option<Mounting> {
        self.node.mounting
    }

    pub(super) const fn section(&self, section: Section) -> Option<&Table> {
        match section {
            Section::Cot => self.cot.as_ref(),
            Section::Ptt => self.ptt.as_ref(),
            Section::Audio => self.audio.as_ref(),
            Section::Video => self.video.as_ref(),
            Section::Qos => self.qos.as_ref(),
            Section::Gateway => self.gateway.as_ref(),
            Section::Eud => self.eud.as_ref(),
        }
    }

    const fn sections(&mut self) -> ServiceSections {
        ServiceSections {
            cot: self.cot.take(),
            ptt: self.ptt.take(),
            audio: self.audio.take(),
            video: self.video.take(),
            qos: self.qos.take(),
            gateway: self.gateway.take(),
            eud: self.eud.take(),
        }
    }
}

/// One band after the merge; every value may still be missing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct MergedBand {
    pub(super) enabled: Option<bool>,
    pub(super) antenna_gain_dbi: Option<Dbi>,
    pub(super) feed_loss_db: Option<Db>,
    pub(super) tx_power_dbm: Option<Dbm>,
}

/// Both files merged field by field.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Merged {
    pub(super) node: NodeSection,
    pub(super) mesh: MeshSection,
    pub(super) radio: PerBand<MergedBand>,
    pub(super) sections: ServiceSections,
}

impl Merged {
    pub(super) fn new(mut defaults: DefaultsFile, mut overrides: NodeFile) -> Self {
        let sections = ServiceSections::merge(defaults.sections(), overrides.sections());
        let (d_radio, o_radio) = (
            PerBand::from(defaults.radio),
            PerBand::from(overrides.radio),
        );
        let radio = PerBand::from_fn(|band| {
            let (d, o) = (d_radio[band], o_radio[band]);
            MergedBand {
                enabled: d.enabled,
                antenna_gain_dbi: o.antenna_gain_dbi.or(d.antenna_gain_dbi),
                feed_loss_db: o.feed_loss_db.or(d.feed_loss_db),
                tx_power_dbm: o.tx_power_dbm.or(d.tx_power_dbm),
            }
        });
        let (d, o) = (defaults.node, overrides.node);
        Self {
            node: NodeSection {
                id: o.id.or(d.id),
                callsign: o.callsign.or(d.callsign),
                profile: o.profile.or(d.profile),
                mounting: o.mounting.or(d.mounting),
            },
            mesh: overrides.mesh,
            radio,
            sections,
        }
    }
}
