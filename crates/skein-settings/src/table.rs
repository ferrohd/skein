// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The sections of the TOML files, read as tables only (07 §9): a `[section]` header, dotted keys
//! or an inline table.
//!
//! toml hands every datetime (offset or local; date, time or both) to a map visitor as a map of one
//! key, `$__toml_private_datetime` (toml 1.2.3 `src/de/deserializer/value.rs:116`; `toml_datetime`
//! 1.1.3 `src/datetime.rs:98`, `src/de.rs:29-61`). Both kinds of section refuse it at the value,
//! naming the section (#549).
//!
//! - A section that is a struct refuses an array (#500). `serde_derive` gives every struct without
//!   `flatten` a `visit_seq` (1.0.230 `src/de/struct_.rs:70-92`), and toml hands it an array (1.2.3
//!   `src/de/deserializer/array.rs:21-26`), which would set the section's keys by their position.
//!   A datetime's key is refused before the derived visitor, which would call it an unknown field
//!   named after toml's private key. Every other value and key reaches the derived visitor, so its
//!   errors keep their text and span.
//! - A service section is a raw [`Table`], whose visitor would keep a datetime's map as the
//!   section. It is read as toml's [`Value`], which tells a datetime by that key (toml 1.2.3
//!   `src/value.rs:488-514`), as toml does for every table below the root, and only a table is
//!   kept. Every other value meets `Table`'s refusal (`src/table.rs:74-123`), with its text.
//!
//! One function per section, for `#[serde(deserialize_with)]`, which hands it the value alone.

use std::fmt;

use serde::de::value::MapAccessDeserializer;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess,
    Unexpected, Visitor,
};
use toml::{Table, Value};

use super::files::Section;

/// `[node]`.
pub(super) fn node<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    table(deserializer, "[node]")
}

/// `[mesh]`; `defaults.toml`'s, `()`, reaches toml's `deserialize_unit` unchanged.
pub(super) fn mesh<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    table(deserializer, "[mesh]")
}

/// `[radio]`.
pub(super) fn radio<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    table(deserializer, "[radio]")
}

/// `[radio.mesh24]`.
pub(super) fn mesh24<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    table(deserializer, "[radio.mesh24]")
}

/// `[radio.mesh5]`.
pub(super) fn mesh5<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    table(deserializer, "[radio.mesh5]")
}

/// `[cot]`.
pub(super) fn cot<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Cot)
}

/// `[ptt]`.
pub(super) fn ptt<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Ptt)
}

/// `[audio]`.
pub(super) fn audio<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Audio)
}

/// `[video]`.
pub(super) fn video<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Video)
}

/// `[qos]`.
pub(super) fn qos<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Qos)
}

/// `[gateway]`.
pub(super) fn gateway<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Gateway)
}

/// `[eud]`.
pub(super) fn eud<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Table>, D::Error> {
    service(deserializer, Section::Eud)
}

/// `section`'s table, from its value: serde calls `deserialize_with` only for a key the file has,
/// and the field's `default`, `None`, stands for a missing one.
fn service<'de, D: Deserializer<'de>>(
    deserializer: D,
    section: Section,
) -> Result<Option<Table>, D::Error> {
    deserializer
        .deserialize_map(ServiceVisitor(section))
        .map(Some)
}

/// `Table`'s visitor (toml 1.2.3 `src/table.rs:80-119`), but a datetime is refused, naming the
/// section. Its `visit_unit` is left out: toml calls none for a value
/// (`src/de/deserializer/value.rs:87-119`).
struct ServiceVisitor(Section);

impl<'de> Visitor<'de> for ServiceVisitor {
    type Value = Table;

    /// `Table`'s own (`src/table.rs:85-87`), so a value of any other type keeps its error.
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Table, A::Error> {
        let value = Value::deserialize(MapAccessDeserializer::new(map))?;
        let unexpected = Unexpected::Other(value.type_str());
        let Value::Table(table) = value else {
            return Err(not_a_table(unexpected, format_args!("[{}]", self.0)));
        };
        Ok(table)
    }
}

/// `T` from `section`'s value, which may not be an array.
fn table<'de, D, T>(deserializer: D, section: &'static str) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(SectionDeserializer {
        deserializer,
        section,
    })
}

/// `deserializer`, unchanged but for a struct's visitor, which it hands a [`SectionVisitor`].
struct SectionDeserializer<D> {
    deserializer: D,
    /// The section as 07 §9 writes it, e.g. `[radio.mesh24]`.
    section: &'static str,
}

/// Methods of [`SectionDeserializer`] that hand the visitor on as it is, each to the inner
/// method of the same name, so a section that is not a struct (`defaults.toml`'s `()` for
/// `[mesh]`) reads as toml reads it. serde's `forward_to_deserialize_any!` would send them all to
/// `deserialize_any`, which toml answers differently for an `Option`, a newtype or an enum. A
/// struct inside one of those reaches toml's own deserializer, so only a section that is a struct
/// itself refuses an array.
macro_rules! forward {
    ($($method:ident($($arg:ident: $ty:ty),*);)*) => {$(
        fn $method<V: Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, D::Error> {
            self.deserializer.$method($($arg,)* visitor)
        }
    )*};
}

impl<'de, D: Deserializer<'de>> Deserializer<'de> for SectionDeserializer<D> {
    type Error = D::Error;

    forward! {
        deserialize_any(); deserialize_bool(); deserialize_char();
        deserialize_str(); deserialize_string(); deserialize_bytes(); deserialize_byte_buf();
        deserialize_i8(); deserialize_i16(); deserialize_i32(); deserialize_i64();
        deserialize_i128(); deserialize_u8(); deserialize_u16(); deserialize_u32();
        deserialize_u64(); deserialize_u128(); deserialize_f32(); deserialize_f64();
        deserialize_option(); deserialize_unit(); deserialize_seq(); deserialize_map();
        deserialize_identifier(); deserialize_ignored_any();
        deserialize_unit_struct(name: &'static str);
        deserialize_newtype_struct(name: &'static str);
        deserialize_tuple(len: usize);
        deserialize_tuple_struct(name: &'static str, len: usize);
        deserialize_enum(name: &'static str, variants: &'static [&'static str]);
    }

    fn is_human_readable(&self) -> bool {
        self.deserializer.is_human_readable()
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, D::Error> {
        let visitor = SectionVisitor {
            visitor,
            section: self.section,
        };
        self.deserializer.deserialize_struct(name, fields, visitor)
    }
}

/// The derived visitor of a section, whose `visit_seq` refuses the array and whose map is a
/// [`SectionMap`]. Every other `visit_` method keeps serde's default, an `invalid_type` error
/// with `expecting`, the derived visitor's own: the derived visitor has only `expecting`,
/// `visit_seq` and `visit_map` (`serde_derive` 1.0.230 `src/de/struct_.rs:172-189`).
struct SectionVisitor<V> {
    visitor: V,
    /// As in [`SectionDeserializer`].
    section: &'static str,
}

impl<'de, V: Visitor<'de>> Visitor<'de> for SectionVisitor<V> {
    type Value = V::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.visitor.expecting(formatter)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<V::Value, A::Error> {
        self.visitor.visit_map(SectionMap {
            map,
            section: self.section,
        })
    }

    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<V::Value, A::Error> {
        Err(not_a_table(Unexpected::Seq, self.section))
    }
}

/// A section's map, whose keys are read through [`SectionKey`]; the values as they are.
struct SectionMap<A> {
    map: A,
    /// As in [`SectionDeserializer`].
    section: &'static str,
}

impl<'de, A: MapAccess<'de>> MapAccess<'de> for SectionMap<A> {
    type Error = A::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        let seed = SectionKey {
            seed,
            section: self.section,
        };
        self.map.next_key_seed(seed)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, A::Error> {
        self.map.next_value_seed(seed)
    }

    fn size_hint(&self) -> Option<usize> {
        self.map.size_hint()
    }
}

/// A key of a section, refused if it is the key of a datetime ([`DATETIME_KEY`]), otherwise handed
/// to the derived visitor's own seed as text, which is what toml hands it too (toml 1.2.3
/// `src/de/deserializer/key.rs:28-33`, `:185-189`). Both happen inside toml's `next_key_seed`, so
/// an error about any other key, an unknown field's included, keeps the key's span
/// (`src/de/deserializer/table.rs:134-145`). A datetime's map gives no span, so its error gets the
/// value's (`src/de/deserializer/value.rs:120-125`).
struct SectionKey<K> {
    seed: K,
    /// As in [`SectionDeserializer`].
    section: &'static str,
}

impl<'de, K: DeserializeSeed<'de>> DeserializeSeed<'de> for SectionKey<K> {
    type Value = K::Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<K::Value, D::Error> {
        let key = String::deserialize(deserializer)?;
        if key == DATETIME_KEY {
            return Err(not_a_table(Unexpected::Other("datetime"), self.section));
        }
        self.seed.deserialize(key.into_deserializer())
    }
}

/// The one key of the map toml hands a map visitor for a datetime: `toml_datetime` 1.1.3's
/// private `FIELD` (`src/datetime.rs:98`), which neither crate exports. A table may hold it too, as
/// a quoted key; toml reads such a table as a datetime as well (toml 1.2.3 `src/value.rs:488-514`).
const DATETIME_KEY: &str = "$__toml_private_datetime";

/// The refusal of a value that is not a table: `unexpected`, where the section's table belongs.
fn not_a_table<E: de::Error>(unexpected: Unexpected<'_>, section: impl fmt::Display) -> E {
    E::invalid_type(unexpected, &format!("the {section} table").as_str())
}

#[cfg(test)]
mod tests;
