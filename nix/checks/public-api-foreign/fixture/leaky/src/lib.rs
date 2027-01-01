// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The crate checks.public-api-foreign must refuse: its public API names `outside`'s types, in every
//! construct the check's walk reads, some where its allow-list allows them and some where it does
//! not. default.nix holds the report it must give, line for line. Built by the check alone.

pub use inner::*;
pub use outside::Foreign as Reexported;

/// A glob re-export's items.
mod inner {
    /// A foreign type through a glob re-export.
    #[must_use]
    pub const fn globbed() -> outside::Foreign {
        outside::Foreign
    }
}

/// A foreign type in a public variant's field, the leak an `rg` of the signatures missed (#972).
pub enum Leak {
    /// The foreign type.
    Variant(outside::Foreign),
    /// Nothing foreign.
    Plain,
}

impl outside::Shape for Leak {}

/// A foreign type where its allow-list allows it.
#[must_use]
pub const fn allowed() -> outside::Allowed {
    outside::Allowed
}

/// A foreign type in a constant.
pub const MADE: outside::Allowed = outside::Allowed;

/// A foreign type behind an alias.
pub type Alias = outside::Foreign;

/// A foreign trait as a bound.
pub fn bounded<T: outside::Shape>(_: T) {}

/// A public field's foreign type.
pub struct Open {
    /// The field.
    pub field: outside::Foreign,
}

/// A union's public field.
pub union Raw {
    /// A number.
    pub number: u32,
    /// The foreign type.
    pub other: outside::Copyable,
}

/// A public struct whose foreign field is private: no API.
pub struct Kept(outside::Foreign);

impl Kept {
    /// A public method's foreign type.
    #[must_use]
    pub const fn get(&self) -> &outside::Foreign {
        &self.0
    }

    /// A private method: no API.
    const fn private(&self) -> &outside::Foreign {
        &self.0
    }
}

/// A trait whose item names a foreign type, implemented for it.
pub trait Shaped {
    /// The item.
    fn shape(&self) -> outside::Foreign;
}

impl Shaped for outside::Foreign {
    fn shape(&self) -> outside::Foreign {
        outside::Foreign
    }
}

/// A seal, crate-private as skein-netlink's, so rustdoc strips it.
pub(crate) mod sealed {
    /// No crate but this one implements it.
    pub(crate) trait Sealed {}

    /// A type no other crate can name.
    pub(crate) struct Unnameable;
}

/// A public trait with a crate-private supertrait, the seal: no foreign type.
#[expect(private_bounds, reason = "the seal, as skein-netlink's `Dump` has")]
pub trait Closed: sealed::Sealed {}

/// A type rustdoc stripped where no seal sits: the check cannot tell its crate.
#[must_use]
#[expect(
    private_interfaces,
    reason = "the check must refuse what it cannot tell"
)]
pub const fn unnameable() -> sealed::Unnameable {
    sealed::Unnameable
}

/// A crate-visible struct: no API either.
pub(crate) struct Hidden(pub outside::Foreign);

/// A private function: no API either.
fn private(_: outside::Foreign) {}
