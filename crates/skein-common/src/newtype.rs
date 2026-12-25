// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The skeletons of newtypes (AGENTS.md *Newtypes with private fields and fallible constructors*):
//! [`ranged!`](crate::ranged) for an integer within a range and [`word_name!`](crate::word_name)
//! for a name of lowercase words. Each writes the type with its private field, its getter, its
//! checked constructors, its serde `Deserialize` through the check and its `Display`, and the
//! type's own error; a type's other derives and methods are written beside it. Other crates use
//! them too: their expansions name only `core`, `std` and this crate, so a crate needs no
//! dependency of its own.
//!
//! [`getters!`](crate::getters) writes the plain getters of any type, newtype or not: read access
//! to private fields, the only access a newtype or a proof type gives (AGENTS.md *Proof types*).
//!
//! ADR-094 rejected a local `macro_rules!` for the text forms of enums only, which strum derives;
//! for these skeletons the owner chose local macros (2026-12-25, S2.33), and for the getters too
//! (S2.35): `getset` and `derive-getters` write neither a `const fn` nor `#[must_use]`. The
//! expansions of `ranged!` and `word_name!` write out two impls a derive would give, as neither
//! derive runs from another crate's macro: serde's takes its crate's path as a string, where
//! `$crate` does not expand, and thiserror's names `::thiserror`, which a crate using the macros
//! may not depend on. So `Deserialize` is the impl serde's `try_from` expands to, and an error's
//! `Display` formats its text as thiserror does, the value as `{0}` and constants by name.

/// Whether `name` is lowercase letters and digits in words joined by single hyphens: a name that
/// is safe in a path and reads the same everywhere.
#[must_use]
pub fn is_word_list(name: &str) -> bool {
    name.split('-').all(|w| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// An integer newtype that holds only the values of a range, checked where a value is built.
///
/// ```text
/// ranged! {
///     $(#[$attr])* $vis struct $Name($storage): $range, display $format;
///     $(#[$getter_attr])* $getter_vis const fn $getter;
///     $(/// $error_doc)* #[error($text)] $error_vis struct $Error($source);
/// }
/// ```
///
/// generates:
/// - the struct with its attributes (docs, more derives), deriving `Debug`, `Clone`, `Copy`,
///   `PartialEq`, `Eq`, `PartialOrd`, `Ord` and `Hash`, its field private;
/// - `$vis const fn new(n: $storage) -> Option<Self>`: `n` if it matches `$range`, a pattern
///   such as `MIN..=MAX`;
/// - the getter, `#[must_use]`, which returns the `$storage`;
/// - `pub(crate) const fn constant(n: $storage) -> Self`, for the code's constants: a value out
///   of range fails the build in a `const`, and panics at the caller's line elsewhere;
/// - `TryFrom<$source>`, and serde's `Deserialize` from a `$source` through it (as
///   `#[serde(try_from = "$source")]`), so a parser reports a bad value at its position;
/// - `Display`, which formats the value with `$format` (`"{}"`, `"TG{}"`);
/// - the error: a `$source` that is not a value, deriving `Debug`, `Clone`, `Copy`, `PartialEq`
///   and `Eq`, its field private. It is an `Error`, and its `Display` formats `$text`, where
///   `{0}` is the value and a constant is written by name (`{MAX}`), as with thiserror. Unlike
///   thiserror, the text must format the value (`{0}`, `{0:?}`): one that does not fails to
///   compile ("argument never used").
///
/// A type whose error is not its own, shared with other types or with other failures, names the
/// error and builds it from the rejected value `$v` in place of the last line:
///
/// ```text
///     TryFrom<$source, Error = $Error> = |$v| $error;
/// ```
///
/// # Examples
///
/// ```
/// mod share {
///     skein_common::ranged! {
///         /// A share of a whole, 0–100 %.
///         pub struct Percent(u8): 0..=100, display "{} %";
///         /// The share in percent.
///         pub const fn get;
///         /// A share outside 0–100 %.
///         #[error("a share is 0–100 %, got {0}")]
///         pub struct PercentError(i64);
///     }
///
///     /// Half of the whole.
///     pub const HALF: Percent = Percent::constant(50);
/// }
/// use share::{HALF, Percent};
///
/// assert_eq!(Percent::new(50), Some(HALF));
/// assert_eq!(HALF.get(), 50);
/// assert_eq!(HALF.to_string(), "50 %");
/// let error = Percent::try_from(101).map_err(|e| e.to_string());
/// assert_eq!(error, Err("a share is 0–100 %, got 101".to_owned()));
/// ```
///
/// The field is private, so code outside the type's module cannot build one unchecked:
///
/// ```compile_fail,E0603
/// mod share {
///     skein_common::ranged! {
///         /// A share of a whole, 0–100 %.
///         pub struct Percent(u8): 0..=100, display "{} %";
///         /// The share in percent.
///         pub const fn get;
///         /// A share outside 0–100 %.
///         #[error("a share is 0–100 %, got {0}")]
///         pub struct PercentError(i64);
///     }
/// }
///
/// let too_much = share::Percent(101);
/// ```
#[macro_export]
macro_rules! ranged {
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident($repr:ty): $range:pat, display $format:literal;
        $(#[$getter_attr:meta])*
        $getter_vis:vis const fn $getter:ident;
        $(#[doc = $error_doc:literal])*
        #[error($text:literal)]
        $error_vis:vis struct $error:ident($source:ty);
    ) => {
        $(#[doc = $error_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $error_vis struct $error($source);

        impl ::core::fmt::Display for $error {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::write!(f, $text, self.0)
            }
        }

        impl ::core::error::Error for $error {}

        $crate::ranged! {
            $(#[$attr])*
            $vis struct $name($repr): $range, display $format;
            $(#[$getter_attr])*
            $getter_vis const fn $getter;
            TryFrom<$source, Error = $error> = |n| $error(n);
        }
    };
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident($repr:ty): $range:pat, display $format:literal;
        $(#[$getter_attr:meta])*
        $getter_vis:vis const fn $getter:ident;
        TryFrom<$source:ty, Error = $error:ty> = |$v:ident| $out_of_range:expr;
    ) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        $vis struct $name($repr);

        impl $name {
            /// The value `n`, if it is in range.
            #[must_use]
            $vis const fn new(n: $repr) -> ::core::option::Option<Self> {
                match n {
                    $range => ::core::option::Option::Some(Self(n)),
                    _ => ::core::option::Option::None,
                }
            }

            $(#[$getter_attr])*
            #[must_use]
            $getter_vis const fn $getter(self) -> $repr {
                self.0
            }

            /// The value `n`, a constant of the code.
            ///
            /// # Panics
            /// If `n` is out of range: as the build evaluates a `const`, or at the caller's line.
            #[expect(
                clippy::allow_attributes,
                reason = "`dead_code` fires only for the types without constants: an `expect` \
                          would be unfulfilled for the others"
            )]
            #[allow(dead_code, reason = "generated for every type; used by those with constants")]
            #[track_caller]
            pub(crate) const fn constant(n: $repr) -> Self {
                match Self::new(n) {
                    ::core::option::Option::Some(value) => value,
                    ::core::option::Option::None => ::core::panic!(
                        "{}",
                        ::core::concat!(
                            ::core::stringify!($name),
                            " must be ",
                            ::core::stringify!($range)
                        )
                    ),
                }
            }
        }

        impl ::core::convert::TryFrom<$source> for $name {
            type Error = $error;

            fn try_from($v: $source) -> ::core::result::Result<Self, Self::Error> {
                <$repr as ::core::convert::TryFrom<$source>>::try_from($v)
                    .ok()
                    .and_then(Self::new)
                    .ok_or_else(|| $out_of_range)
            }
        }

        impl<'de> $crate::__private::serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> ::core::result::Result<Self, D::Error>
            where
                D: $crate::__private::serde::Deserializer<'de>,
            {
                let n: $source = $crate::__private::serde::Deserialize::deserialize(deserializer)?;
                <Self as ::core::convert::TryFrom<$source>>::try_from(n)
                    .map_err($crate::__private::serde::de::Error::custom)
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::write!(f, $format, self.0)
            }
        }
    };
}

/// A name of lowercase letters and digits in words joined by single hyphens ([`is_word_list`]),
/// at most a number of bytes: safe in a path and the same everywhere.
///
/// ```text
/// word_name! {
///     $(#[$attr])* $vis struct $Name(String): len <= $max_bytes;
///     $(#[$as_str_attr])* $as_str_vis fn as_str;
///     $(/// $error_doc)* #[error($text)] $error_vis struct $Error(String);
/// }
/// ```
///
/// generates:
/// - the struct with its attributes (docs, more derives), deriving `Debug`, `Clone`,
///   `PartialEq`, `Eq`, `PartialOrd`, `Ord` and `Hash`, its `String` private;
/// - `as_str`, a `const fn`, `#[must_use]`, with its attributes (e.g. `#[cfg(test)]`);
/// - `TryFrom<String>`, and serde's `Deserialize` from a string through it (as
///   `#[serde(try_from = "String")]`), so a parser reports a bad name at its position;
/// - `Display`, which writes the name;
/// - the error: a `String` that is not a name, deriving `Debug`, `Clone`, `PartialEq` and `Eq`,
///   its field private. It is an `Error`, and its `Display` formats `$text`, where `{0}` is the
///   text and a constant is written by name (`{MAX}`), as with thiserror. Unlike thiserror, the
///   text must format the text it rejects (`{0}`, `{0:?}`): one that does not fails to compile
///   ("argument never used").
///
/// # Examples
///
/// ```
/// mod host {
///     /// The longest label of a domain name, bytes (RFC 1035 §2.3.4).
///     const LABEL_MAX_BYTES: usize = 63;
///
///     skein_common::word_name! {
///         /// A host's name: one label of lowercase words, at most 63 bytes.
///         pub struct HostName(String): len <= LABEL_MAX_BYTES;
///         pub fn as_str;
///         /// A host name that is not a lowercase, hyphenated word list of at most 63 bytes.
///         #[error(
///             "a host name is lowercase words joined by hyphens, at most {LABEL_MAX_BYTES} \
///              bytes: {0:?}"
///         )]
///         pub struct HostNameError(String);
///     }
/// }
/// use host::HostName;
///
/// let name = HostName::try_from("relay-7".to_owned());
/// assert_eq!(name.as_ref().map(HostName::as_str), Ok("relay-7"));
/// let error = HostName::try_from("Relay_7".to_owned()).map_err(|e| e.to_string());
/// let message = "a host name is lowercase words joined by hyphens, at most 63 bytes: \"Relay_7\"";
/// assert_eq!(error, Err(message.to_owned()));
/// ```
///
/// The field is private, so code outside the type's module cannot build one unchecked:
///
/// ```compile_fail,E0603
/// mod host {
///     /// The longest label of a domain name, bytes (RFC 1035 §2.3.4).
///     const LABEL_MAX_BYTES: usize = 63;
///
///     skein_common::word_name! {
///         /// A host's name: one label of lowercase words, at most 63 bytes.
///         pub struct HostName(String): len <= LABEL_MAX_BYTES;
///         pub fn as_str;
///         /// A host name that is not a lowercase, hyphenated word list of at most 63 bytes.
///         #[error(
///             "a host name is lowercase words joined by hyphens, at most {LABEL_MAX_BYTES} \
///              bytes: {0:?}"
///         )]
///         pub struct HostNameError(String);
///     }
/// }
///
/// let name = host::HostName("Relay_7".to_owned());
/// ```
#[macro_export]
macro_rules! word_name {
    (
        $(#[$attr:meta])*
        $vis:vis struct $name:ident(String): len <= $max_bytes:expr;
        $(#[$as_str_attr:meta])*
        $as_str_vis:vis fn as_str;
        $(#[doc = $error_doc:literal])*
        #[error($text:literal)]
        $error_vis:vis struct $error:ident(String);
    ) => {
        $(#[$attr])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        $vis struct $name(::std::string::String);

        impl $name {
            /// The name.
            $(#[$as_str_attr])*
            #[must_use]
            $as_str_vis const fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }

        impl ::core::convert::TryFrom<::std::string::String> for $name {
            type Error = $error;

            fn try_from(
                name: ::std::string::String,
            ) -> ::core::result::Result<Self, Self::Error> {
                if name.len() <= $max_bytes && $crate::newtype::is_word_list(&name) {
                    ::core::result::Result::Ok(Self(name))
                } else {
                    ::core::result::Result::Err($error(name))
                }
            }
        }

        impl<'de> $crate::__private::serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> ::core::result::Result<Self, D::Error>
            where
                D: $crate::__private::serde::Deserializer<'de>,
            {
                let name: ::std::string::String =
                    $crate::__private::serde::Deserialize::deserialize(deserializer)?;
                <Self as ::core::convert::TryFrom<::std::string::String>>::try_from(name)
                    .map_err($crate::__private::serde::de::Error::custom)
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(&self.0)
            }
        }

        $(#[doc = $error_doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        $error_vis struct $error(::std::string::String);

        impl ::core::fmt::Display for $error {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::write!(f, $text, self.0)
            }
        }

        impl ::core::error::Error for $error {}
    };
}

/// Plain getters, among the items of an impl: each reads one field of `self`, a copy of it, a
/// reference to it or an `Option` of a reference into it, and is `#[must_use]`.
///
/// ```text
/// getters! {
///     $(#[$attr])* $vis const fn $getter(&self) -> $Type = self.$field;
///     $(#[$attr])* $vis const fn $getter(self) -> $Type = self.$field;
///     $(#[$attr])* $vis const fn $getter(&self) -> &$Type = &self.$field;
///     $(#[$attr])* $vis const fn $getter(&self) -> Option<&$Type> = self.$field.as_ref();
///     $(#[$attr])* $vis fn $getter(&self) -> &$Target = &self.$field;
/// }
/// ```
///
/// generates each getter with its attributes (docs, `cfg`), `#[must_use]` and the body after `=`.
/// A line has one of these five forms, whose other tokens the macro writes itself: from the call
/// it takes only the attributes, the visibility, the name, the return type and the field, a name
/// or the tuple index `0`. So a getter that writes, an `unsafe fn`, a body with logic or a nested
/// field has no form and fails the build (see below). The macro writes no impl and takes the
/// return type as written, so it works in any impl, generic or bounded; `$field` may differ from
/// `$getter`, and `(self)` takes a `Copy` type by value. The form without `const` is for a
/// reference through a deref coercion that is not `const`, such as `&String` to `&str` or
/// `&Arc<T>` to `&T`. A getter with logic, or whose type is `#[must_use]` already (clippy's
/// `double_must_use`), is written out.
///
/// Lints that do not look into the expansion: clippy's `missing_const_for_fn`, so a getter of the
/// form without `const` that could be `const` goes unflagged, and `double_must_use`; and rustc's
/// `unreachable_pub` where another crate calls the macro. `missing_docs` does look. Each getter is
/// a step of its own, so the default `recursion_limit` (128) bounds a call to 127 getters.
///
/// # Examples
///
/// The last statement pins `#[must_use]`: without it, the expected lint would not fire, which the
/// example denies.
///
/// ```
/// #![deny(unfulfilled_lint_expectations)]
///
/// mod plan {
///     /// A node's plan, its fields private.
///     pub struct Plan<M: Clone> {
///         node: u8,
///         mesh: M,
///         callsign: Option<String>,
///     }
///
///     impl<M: Clone> Plan<M> {
///         /// The plan of `node`, joining `mesh`.
///         pub const fn new(node: u8, mesh: M, callsign: Option<String>) -> Self {
///             Self { node, mesh, callsign }
///         }
///
///         skein_common::getters! {
///             /// The node's ID.
///             pub const fn node_id(&self) -> u8 = self.node;
///             /// The mesh to join.
///             pub const fn mesh(&self) -> &M = &self.mesh;
///             /// The callsign, if any.
///             pub const fn callsign(&self) -> Option<&String> = self.callsign.as_ref();
///         }
///     }
/// }
///
/// let plan = plan::Plan::new(7, "skein-alpha", None);
/// assert_eq!((plan.node_id(), *plan.mesh(), plan.callsign()), (7, "skein-alpha", None));
/// #[expect(unused_must_use, reason = "a getter is `#[must_use]`: discarding its value warns")]
/// plan.node_id();
/// ```
///
/// A line of no form fails with "no rules expected", an error without a code, so these tests name
/// none. No token slips in after an `@`, as `mut` in `&@mut self`
///
/// ```compile_fail
/// struct Counter(u8);
///
/// impl Counter {
///     skein_common::getters! {
///         /// The count, to change.
///         pub const fn count_mut(&@mut self) -> &mut u8 = &@mut self.0;
///     }
/// }
/// ```
///
/// or `unsafe` in `const @unsafe fn`,
///
/// ```compile_fail
/// struct Counter(u8);
///
/// impl Counter {
///     skein_common::getters! {
///         /// The count.
///         pub const @unsafe fn count(&self) -> u8 = self.0;
///     }
/// }
/// ```
///
/// and neither does a body with logic
///
/// ```compile_fail
/// struct Counter(u8);
///
/// impl Counter {
///     skein_common::getters! {
///         /// The next count.
///         pub const fn next(&self) -> u8 = self.0 + 1;
///     }
/// }
/// ```
///
/// or a nested field:
///
/// ```compile_fail
/// struct Span((u8, u8));
///
/// impl Span {
///     skein_common::getters! {
///         /// The start.
///         pub const fn start(&self) -> u8 = self.0.0;
///     }
/// }
/// ```
#[macro_export]
macro_rules! getters {
    // One arm per form; each writes one getter, checks its field and passes the rest on.
    () => {};
    (
        $(#[$attr:meta])*
        $vis:vis const fn $getter:ident(&self) -> $ty:ty = self.$field:tt;
        $($rest:tt)*
    ) => {
        $crate::getters!(@field $field);
        $(#[$attr])*
        #[must_use]
        $vis const fn $getter(&self) -> $ty {
            self.$field
        }
        $crate::getters! { $($rest)* }
    };
    (
        $(#[$attr:meta])*
        $vis:vis const fn $getter:ident(self) -> $ty:ty = self.$field:tt;
        $($rest:tt)*
    ) => {
        $crate::getters!(@field $field);
        $(#[$attr])*
        #[must_use]
        $vis const fn $getter(self) -> $ty {
            self.$field
        }
        $crate::getters! { $($rest)* }
    };
    (
        $(#[$attr:meta])*
        $vis:vis const fn $getter:ident(&self) -> $ty:ty = &self.$field:tt;
        $($rest:tt)*
    ) => {
        $crate::getters!(@field $field);
        $(#[$attr])*
        #[must_use]
        $vis const fn $getter(&self) -> $ty {
            &self.$field
        }
        $crate::getters! { $($rest)* }
    };
    (
        $(#[$attr:meta])*
        $vis:vis const fn $getter:ident(&self) -> $ty:ty = self.$field:tt.as_ref();
        $($rest:tt)*
    ) => {
        $crate::getters!(@field $field);
        $(#[$attr])*
        #[must_use]
        $vis const fn $getter(&self) -> $ty {
            self.$field.as_ref()
        }
        $crate::getters! { $($rest)* }
    };
    (
        $(#[$attr:meta])*
        $vis:vis fn $getter:ident(&self) -> $ty:ty = &self.$field:tt;
        $($rest:tt)*
    ) => {
        $crate::getters!(@field $field);
        $(#[$attr])*
        #[must_use]
        $vis fn $getter(&self) -> $ty {
            &self.$field
        }
        $crate::getters! { $($rest)* }
    };
    // A field is a name or the tuple index `0`. A `tt` takes both, and a float such as the `0.0`
    // of `self.0.0` too, which no arm here matches.
    (@field $field:ident) => {};
    (@field 0) => {};
}

#[cfg(test)]
mod tests;
