// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The two TOML files: `/etc/skein/defaults.toml` (written by Nix) and `/persist/skein/node.toml`
//! (the operator's overrides, 07 §9). Each is read on its own with every field optional and unknown
//! keys rejected, so an error names the file; then they are merged field by field, `node.toml`
//! winning. Required values are checked after the merge (`super::assess`).

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use toml::{Table, Value};

use super::values::{Callsign, MeshName};
use crate::identity::NodeId;
use crate::name::{UnknownName, parse_name};
use crate::regulatory::{Band, Mounting, ProfileName};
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

/// `[radio]`: one section per band.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Radios<T> {
    #[serde(default)]
    pub(super) mesh24: T,
    #[serde(default)]
    pub(super) mesh5: T,
}

impl<T> Radios<T> {
    pub(super) const fn get(&self, band: Band) -> &T {
        match band {
            Band::Mesh24 => &self.mesh24,
            Band::Mesh5 => &self.mesh5,
        }
    }
}

/// The `node.toml` sections that belong to other services. They stay raw tables until the task
/// that implements each service types them (ADR-076).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// `[cot]`, `skein-cotd`.
    Cot,
    /// `[ptt]`, `skein-pttd`.
    Ptt,
    /// `[audio]`, `skein-pttd` (NATO 6-pin accessory power).
    Audio,
    /// `[video]`, `skein-videod`.
    Video,
    /// `[qos]`, `skein-radiod` (tc caps).
    Qos,
    /// `[gateway]`, `skein-radiod` (gateway).
    Gateway,
    /// `[eud]`, `skein-eudd` and `skein-cotd`.
    Eud,
}

impl Section {
    /// Every section; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 7] = [
        Self::Cot,
        Self::Ptt,
        Self::Audio,
        Self::Video,
        Self::Qos,
        Self::Gateway,
        Self::Eud,
    ];

    /// The section name in the TOML files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cot => "cot",
            Self::Ptt => "ptt",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Qos => "qos",
            Self::Gateway => "gateway",
            Self::Eud => "eud",
        }
    }
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Section {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("section", &Self::ALL, Self::as_str, s)
    }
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
            cot: merge_tables(defaults.cot, overrides.cot),
            ptt: merge_tables(defaults.ptt, overrides.ptt),
            audio: merge_tables(defaults.audio, overrides.audio),
            video: merge_tables(defaults.video, overrides.video),
            qos: merge_tables(defaults.qos, overrides.qos),
            gateway: merge_tables(defaults.gateway, overrides.gateway),
            eud: merge_tables(defaults.eud, overrides.eud),
        }
    }
}

/// Deep merge: keys of `overrides` win, nested tables merge, arrays are replaced as a whole.
fn merge_tables(defaults: Option<Table>, overrides: Option<Table>) -> Option<Table> {
    match (defaults, overrides) {
        (None, overrides) => overrides,
        (defaults, None) => defaults,
        (Some(mut merged), Some(overrides)) => {
            for (key, value) in overrides {
                let value = match (merged.remove(&key), value) {
                    (Some(Value::Table(base)), Value::Table(over)) => {
                        Value::Table(merge_tables(Some(base), Some(over)).unwrap_or_default())
                    }
                    (_, value) => value,
                };
                merged.insert(key, value);
            }
            Some(merged)
        }
    }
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
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Merged {
    pub(super) node: NodeSection,
    pub(super) mesh: MeshSection,
    pub(super) radio: Radios<MergedBand>,
    pub(super) sections: ServiceSections,
}

impl Merged {
    pub(super) fn new(mut defaults: DefaultsFile, mut overrides: NodeFile) -> Self {
        let sections = ServiceSections::merge(defaults.sections(), overrides.sections());
        let band = |d: DefaultsBandSection, o: BandSection| MergedBand {
            enabled: d.enabled,
            antenna_gain_dbi: o.antenna_gain_dbi.or(d.antenna_gain_dbi),
            feed_loss_db: o.feed_loss_db.or(d.feed_loss_db),
            tx_power_dbm: o.tx_power_dbm.or(d.tx_power_dbm),
        };
        let (d, o) = (defaults.node, overrides.node);
        Self {
            node: NodeSection {
                id: o.id.or(d.id),
                callsign: o.callsign.or(d.callsign),
                profile: o.profile.or(d.profile),
                mounting: o.mounting.or(d.mounting),
            },
            mesh: overrides.mesh,
            radio: Radios {
                mesh24: band(defaults.radio.mesh24, overrides.radio.mesh24),
                mesh5: band(defaults.radio.mesh5, overrides.radio.mesh5),
            },
            sections,
        }
    }
}
