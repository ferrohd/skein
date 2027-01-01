// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The foreign crate of checks.public-api-foreign's fixture: what `leaky` names.

/// A type `leaky` must not name, but where its allow-list allows it.
pub struct Foreign;

/// A type `leaky`'s allow-list allows where it names it.
pub struct Allowed;

/// A type a union's field can hold.
#[derive(Clone, Copy)]
pub struct Copyable;

/// A trait `leaky` must not implement in its API, but where its allow-list allows it.
pub trait Shape {}
