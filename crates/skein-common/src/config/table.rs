// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The sections of the TOML files that are structs, read as tables only (07 §9): a `[section]`
//! header, dotted keys or an inline table, never an array (#500). `serde_derive` gives every struct
//! without `flatten` a `visit_seq` (1.0.230 `src/de/struct_.rs:70-92`), and toml hands it an array
//! (1.2.3 `src/de/deserializer/array.rs:21-26`), which would set the section's keys by their
//! position. Here an array is refused, naming the section; every other value reaches the derived
//! visitor, so its errors keep their text and span. The service sections are [`toml::Table`]s,
//! whose visitor has no `visit_seq` (toml 1.2.3 `src/table.rs:74-123`).
//!
//! One function per section, for `#[serde(deserialize_with)]`, which hands it the value alone.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Unexpected, Visitor};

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

/// The derived visitor of a section, whose `visit_seq` refuses the array. Every other `visit_`
/// method keeps serde's default, an `invalid_type` error with `expecting`, the derived visitor's
/// own: the derived visitor has only `expecting`, `visit_seq` and `visit_map` (`serde_derive`
/// 1.0.230 `src/de/struct_.rs:172-189`).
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
        self.visitor.visit_map(map)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<V::Value, A::Error> {
        let table = format!("the {} table", self.section);
        Err(de::Error::invalid_type(Unexpected::Seq, &table.as_str()))
    }
}
