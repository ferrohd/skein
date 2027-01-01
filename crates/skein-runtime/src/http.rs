// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What both ends of a daemon's API share, whichever feature builds one: the body limit and the
//! built-in routes.

use skein_common::api_path::ApiPath;

/// The longest body either end of a daemon's API reads, a request's at the server and a reply's
/// at the client: 2 MiB (owner decision of 2027-01-01, ADR-215, amending ADR-184).
pub const BODY_LIMIT: usize = 2_097_152;

/// `GET /status`: the daemon's snapshot as JSON (07 §7).
pub const STATUS: ApiPath = ApiPath::new("/status");
/// `GET /metrics`: its OpenMetrics text (ADR-184 item 3).
pub const METRICS: ApiPath = ApiPath::new("/metrics");
/// `GET /events`: its events as SSE (ADR-175 item 5).
pub const EVENTS: ApiPath = ApiPath::new("/events");

#[cfg(test)]
mod tests;
