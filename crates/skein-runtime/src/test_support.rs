// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Helpers of this crate's own tests of the server and the client: an API with a daemon's routes.

use axum::Router;
use tokio::sync::watch;

use crate::Service;
use crate::metrics::MetricsBuilder;
use crate::server::Api;

/// An API with `routes`, an empty status and no metrics.
pub(crate) fn api_with(routes: Router) -> Api {
    let (_status, status) = watch::channel(());
    Api::new(status, MetricsBuilder::new(Service::Radiod).build()).routes(routes)
}
