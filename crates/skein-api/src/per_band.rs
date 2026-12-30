// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! skein-common's [`PerBand`] written as an object keyed by each band's text form (`mesh24`,
//! `mesh5`). `PerBand` derives only `Deserialize`, which reads exactly those keys and refuses any
//! other (ADR-177), so a field names this with
//! `#[serde(serialize_with = "crate::per_band::serialize")]`.

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use skein_common::regulatory::{Band, PerBand};
use strum::VariantArray;

/// Writes each band's value under the band's text form, in [`Band::VARIANTS`] order.
pub(crate) fn serialize<T, S>(bands: &PerBand<T>, serializer: S) -> Result<S::Ok, S::Error>
where
    T: Serialize,
    S: Serializer,
{
    let mut map = serializer.serialize_map(Some(Band::VARIANTS.len()))?;
    for (band, value) in bands.iter() {
        map.serialize_entry(<&'static str>::from(band), value)?;
    }
    map.end()
}
