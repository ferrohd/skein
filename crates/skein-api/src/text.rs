// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fields of the domain's enums with a text form (ADR-094), skein-common's, the validator's and the
//! cores', written as that text: those enums derive no `Serialize` (ADR-177, ADR-198), so a body's
//! field names these functions with `#[serde(with = "crate::text")]`, `crate::text::nullable` for
//! an optional one or `crate::text::list` for a list. Parsing goes through the enum's own
//! `FromStr`, the one list of its texts.

use std::fmt::Display;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use skein_common::name::UnknownName;

/// Writes `value` as its text form.
pub(crate) fn serialize<T, S>(value: &T, serializer: S) -> Result<S::Ok, S::Error>
where
    T: Display,
    S: Serializer,
{
    serializer.collect_str(value)
}

/// Reads a value from its text form.
pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: FromStr<Err = UnknownName>,
    D: Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(de::Error::custom)
}

/// A value that serializes as its text form, for [`nullable::serialize`].
struct Text<'a, T>(&'a T);

impl<T: Display> Serialize for Text<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self.0)
    }
}

/// A list written as its items' text forms, in its order.
pub(crate) mod list {
    use serde::ser::SerializeSeq;

    use super::{Deserialize, Deserializer, Display, FromStr, Serializer, Text, UnknownName, de};

    /// Writes each item as its text form.
    pub(crate) fn serialize<T, S>(items: &[T], serializer: S) -> Result<S::Ok, S::Error>
    where
        T: Display,
        S: Serializer,
    {
        let mut seq = serializer.serialize_seq(Some(items.len()))?;
        for item in items {
            seq.serialize_element(&Text(item))?;
        }
        seq.end()
    }

    /// Reads each item from its text form.
    pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<Vec<T>, D::Error>
    where
        T: FromStr<Err = UnknownName>,
        D: Deserializer<'de>,
    {
        Vec::<String>::deserialize(deserializer)?
            .into_iter()
            .map(|text| text.parse().map_err(de::Error::custom))
            .collect()
    }
}

/// An optional field written as its text form, or `null` when it has none; the key is required, as
/// for every optional field ([`crate::nullable`]).
pub(crate) mod nullable {
    use super::{Deserialize, Deserializer, Display, FromStr, Serializer, Text, UnknownName, de};

    /// Writes `value` as its text form, or `null`.
    #[expect(
        clippy::ref_option,
        reason = "serde's `with` passes the field by reference"
    )]
    pub(crate) fn serialize<T, S>(value: &Option<T>, serializer: S) -> Result<S::Ok, S::Error>
    where
        T: Display,
        S: Serializer,
    {
        match value {
            Some(value) => serializer.serialize_some(&Text(value)),
            None => serializer.serialize_none(),
        }
    }

    /// Reads a value from its text form, or `null`.
    pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        T: FromStr<Err = UnknownName>,
        D: Deserializer<'de>,
    {
        Option::<String>::deserialize(deserializer)?
            .map(|text| text.parse().map_err(de::Error::custom))
            .transpose()
    }
}
