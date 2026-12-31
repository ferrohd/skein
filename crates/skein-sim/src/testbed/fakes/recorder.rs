// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A fake recorder of a run's traffic and metrics.

use std::future::{self, Future};
use std::time::Duration;

use tokio::time::Instant;

use super::{Call, CallLog, Refused};
use crate::testbed::events::PlayError;
use crate::testbed::ports::Entrances;
use crate::testbed::recorder::{Recorder, RecorderError, Recording};

/// A fake recorder: its start and its stop are calls of the log, and it fails `fails_after` its
/// start if told to.
#[derive(Debug)]
pub(in crate::testbed) struct FakeRecorder {
    log: CallLog,
    fails_after: Option<Duration>,
}

impl FakeRecorder {
    /// A recorder whose start and stop go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self {
            log: log.clone(),
            fails_after: None,
        }
    }

    /// The same, which fails `after` its start.
    pub(in crate::testbed) fn failing_after(self, after: Duration) -> Self {
        Self {
            fails_after: Some(after),
            ..self
        }
    }
}

/// A recording [`FakeRecorder`] started.
#[derive(Debug)]
pub(in crate::testbed) struct FakeRecording {
    log: CallLog,
    fails_at: Option<Instant>,
}

/// What a fake recording fails with.
fn recording_failed() -> PlayError {
    PlayError::Traffic(RecorderError::WriterGone)
}

impl Recorder for FakeRecorder {
    type Recording = FakeRecording;

    fn start(
        &mut self,
        start: Instant,
        _: &Entrances,
    ) -> impl Future<Output = Result<FakeRecording, PlayError>> + Send {
        let recording = FakeRecording {
            log: self.log.clone(),
            fails_at: self.fails_after.and_then(|after| start.checked_add(after)),
        };
        let made = self.log.answer(Call::StartRecording, recording);
        async move { made.await.map_err(|Refused| recording_failed()) }
    }
}

impl Recording for FakeRecording {
    async fn failed(&mut self) -> PlayError {
        match self.fails_at {
            Some(at) => {
                tokio::time::sleep_until(at).await;
                recording_failed()
            }
            None => future::pending().await,
        }
    }

    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send {
        let made = self.log.call(Call::StopRecording);
        async move { made.await.map_err(|Refused| recording_failed()) }
    }
}
