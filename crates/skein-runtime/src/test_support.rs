// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Helpers of this crate's own tests of the server and the client: an API with a daemon's routes,
//! and the log lines of a retried request.

use std::fmt::{self, Write as _};
use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::Router;
use tokio::sync::watch;
use tracing::field::{Field, Visit};
use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Event, Subscriber};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

use crate::Service;
use crate::metrics::MetricsBuilder;
use crate::server::Api;

/// An API with `routes`, an empty status and no metrics.
pub(crate) fn api_with(routes: Router) -> Api {
    let (_status, status) = watch::channel(());
    Api::new(status, MetricsBuilder::new(Service::Radiod).build()).routes(routes)
}

/// The lines `work` logs at debug level and above, each its level, its message and its `kind`,
/// `reason` and `retries` fields, run on a paused current-thread runtime: what a retry's log
/// policy shows, without the paths and error chains that change from run to run.
pub(crate) fn logged_on_paused_time<F: Future>(work: F) -> (F::Output, Vec<String>) {
    let lines = Lines::default();
    let subscriber =
        tracing_subscriber::registry().with(lines.clone().with_filter(LevelFilter::DEBUG));
    // tracing caches whether a callsite is on from the first thread that hits it; a second
    // subscriber set makes it ask every subscriber (tracing-core's `Rebuilder::JustOne`).
    let _second = Dispatch::new(NoSubscriber::default());
    let output = tracing::subscriber::with_default(subscriber, || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .expect("a runtime");
        runtime.block_on(work)
    });
    let logged = lines.0.lock().expect("the lines").clone();
    (output, logged)
}

/// The lines a [`logged_on_paused_time`] records.
#[derive(Debug, Clone, Default)]
struct Lines(Arc<Mutex<Vec<String>>>);

impl<S: Subscriber> Layer<S> for Lines {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let line = format!(
            "{} {}{}",
            event.metadata().level(),
            fields.message,
            fields.kept
        );
        self.0.lock().expect("the lines").push(line);
    }
}

/// An event's message and the fields a line keeps.
#[derive(Debug, Default)]
struct Fields {
    message: String,
    kept: String,
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        match field.name() {
            "message" => self.message = format!("{value:?}"),
            name @ ("kind" | "reason" | "retries") => {
                write!(self.kept, " {name}={value:?}").expect("a String takes any text");
            }
            _ => {}
        }
    }
}
