// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The power limits' names for the crate's `testing` (feature `test-util`), which builds them; the
//! module that defines them stays private to the profile data. No binary compiles it.

pub(crate) use super::band::{MaxConducted, MaxEirp};
