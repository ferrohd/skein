// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A route of a daemon's API (07 §7): [`ApiPath`], one value that the server and its clients both
//! name.

use thiserror::Error;

/// A route of a daemon's API (`/status`, radiod's `/apply`): `/` and RFC 3986's path characters
/// (`pchar` and `/`: no `%`-escape, query or fragment), checked when it is made. A constant is
/// checked at compile time, so a route both ends name is one value that no typo splits.
///
/// ```compile_fail,E0080
/// use skein_common::api_path::ApiPath;
/// const NO_SLASH: ApiPath = ApiPath::new("status");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApiPath(&'static str);

impl ApiPath {
    /// The route `path`.
    ///
    /// # Panics
    /// If `path` is no route (see the type): in a constant, at compile time; else at the caller's
    /// line.
    #[must_use]
    #[track_caller]
    pub const fn new(path: &'static str) -> Self {
        assert!(
            is_route(path.as_bytes()),
            "a route is `/` and RFC 3986 path characters"
        );
        Self(path)
    }

    /// The route's text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

#[expect(
    clippy::try_from_instead_of_from_str,
    reason = "a route keeps its text, so it takes a `&'static str`, which `FromStr` cannot ask for"
)]
impl TryFrom<&'static str> for ApiPath {
    type Error = NotARoute;

    fn try_from(path: &'static str) -> Result<Self, NotARoute> {
        if is_route(path.as_bytes()) {
            Ok(Self(path))
        } else {
            Err(NotARoute { path })
        }
    }
}

/// A text that is no route of a daemon's API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{path:?} is no route: `/` and RFC 3986 path characters")]
pub struct NotARoute {
    path: &'static str,
}

/// Whether `bytes` is `/` followed by path characters.
const fn is_route(bytes: &[u8]) -> bool {
    match bytes {
        [b'/', rest @ ..] => all_path_characters(rest),
        _ => false,
    }
}

/// Whether every byte of `bytes` is a path character.
const fn all_path_characters(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let [first, after @ ..] = rest {
        if !is_path_character(*first) {
            return false;
        }
        rest = after;
    }
    true
}

/// RFC 3986 §3.3's `pchar` without `pct-encoded`, and `/`: `unreserved`, `sub-delims`, `:`, `@`.
const fn is_path_character(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
                | b'/'
        )
}

#[cfg(test)]
mod tests;
