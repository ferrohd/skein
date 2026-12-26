// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The columns of a run's CSV files (ADR-110, ADR-111, ADR-127): each file's are the fields of its
//! rows' record struct, in their order ([`columns`]), so no list of them is written by hand. The
//! measurements' files take their headers from it, and so does the report's `asserts.csv`: it is
//! the run directory's, a layer below the testbed (the crate's doc), so both can.

use std::any::type_name;
use std::fmt;

use serde::Deserializer;
use serde::de::{DeserializeOwned, Visitor};
use thiserror::Error;

/// The columns of a file whose rows are `T`s: the names of `T`'s fields, in their order.
///
/// serde documents the `fields` it hands `deserialize_struct` only as a hint. `serde_derive` hands
/// it the fields a struct reads, in their declaration order, each by its name after `rename` and
/// `rename_all`, with its `alias`es beside it; and it writes the fields in that order
/// (`de/struct_.rs` and `ser.rs` of `serde_derive` 1.0.230). The columns and a row's values fall
/// out of step only for a field with an `alias`, a `skip_*` or a `rename` for one of the two ways:
/// no record has one, and each file's header test pins its columns.
///
/// # Errors
/// [`NotAStruct`] if `T` is not a struct of named fields, for which serde hands over no list of
/// them: a tuple, a map, an enum, or a struct with a `#[serde(flatten)]` field.
pub(crate) fn columns<T: DeserializeOwned>() -> Result<&'static [&'static str], NotAStruct> {
    match T::deserialize(FieldNames) {
        Err(Stop::Fields(fields)) => Ok(fields),
        Ok(_) | Err(Stop::Other) => Err(NotAStruct(type_name::<T>())),
    }
}

/// A deserializer that reads nothing: it stops at a struct's list of fields, or at what is not
/// a struct.
#[derive(Debug, Clone, Copy)]
struct FieldNames;

/// Where [`FieldNames`] stopped.
#[derive(Debug, Error)]
enum Stop {
    /// At a struct's fields.
    #[error("a struct's fields")]
    Fields(&'static [&'static str]),
    /// At what is not a struct of named fields.
    #[error("not a struct of named fields")]
    Other,
}

impl serde::de::Error for Stop {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self::Other
    }
}

impl<'de> Deserializer<'de> for FieldNames {
    type Error = Stop;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        Err(Stop::Other)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Stop> {
        Err(Stop::Fields(fields))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option
        unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

/// A record type that is not a struct of named fields, so it names no columns: a bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} is not a struct of named fields: it names no columns")]
pub struct NotAStruct(&'static str);

/// The header of a file of `T` rows, as it is written, without its line's end: for the tests.
///
/// # Panics
/// If `T` names no columns: at the caller's line.
#[cfg(test)]
#[track_caller]
pub(crate) fn header<T: DeserializeOwned>() -> String {
    columns::<T>().expect("a record").join(",")
}

#[cfg(test)]
mod tests;
