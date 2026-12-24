// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake debugfs, for the play.

use std::future::Future;

use super::{Call, CallLog};
use crate::testbed::plan::Radio;
use crate::testbed::ports::{PortError, Radar};

/// Fake debugfs.
#[derive(Debug)]
pub(in crate::testbed) struct FakeRadar {
    log: CallLog,
}

impl FakeRadar {
    /// Radar whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self { log: log.clone() }
    }
}

impl Radar for FakeRadar {
    fn simulate_radar(
        &mut self,
        radio: Radio,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log.call(Call::SimulateRadar(radio))
    }
}
