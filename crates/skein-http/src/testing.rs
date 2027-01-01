// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Test constructors for the tags and requests of skein-http's users (feature `test-util`).

use http::{HeaderMap, HeaderName, HeaderValue};

use crate::StrongETag;

/// The strong tag of the opaque-tag `opaque`.
///
/// # Panics
/// If `opaque` is no opaque-tag, at the caller's line.
#[track_caller]
#[must_use]
pub fn tag(opaque: &str) -> StrongETag {
    match StrongETag::from_opaque(opaque.to_owned()) {
        Ok(tag) => tag,
        Err(error) => panic!("{opaque:?}: {error}"),
    }
}

/// A request's fields: each `(name, value)` as received, a value's bytes as they came.
///
/// # Panics
/// If a name is no field name, or a value's bytes are none a field value may hold, at the
/// caller's line.
#[track_caller]
#[must_use]
pub fn request(fields: &[(&str, &[u8])]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for &(name, value) in fields {
        let name = HeaderName::from_bytes(name.as_bytes())
            .unwrap_or_else(|error| panic!("{name:?}: {error}"));
        let value =
            HeaderValue::from_bytes(value).unwrap_or_else(|error| panic!("{value:?}: {error}"));
        headers.append(name, value);
    }
    headers
}
