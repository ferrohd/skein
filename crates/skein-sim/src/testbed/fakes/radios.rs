// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake hwsim, for the setup, its teardown and the play.

use std::future::Future;

use skein_common::identity::NodeId;
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;

use super::{Call, CallLog};
use crate::testbed::netns::{InNetns, Placed};
use crate::testbed::plan::{Netns, Radio};
use crate::testbed::ports::{PortError, RadioPower, Radios};

/// What every radio's card allows unless told otherwise: simhost's regdb on mesh24, 20 dBm.
pub(in crate::testbed) const FAKE_CARD_MAX: TxLevel = TxLevel::from_dbm(20);

/// Fake hwsim: every card allows [`FAKE_CARD_MAX`], or the level it is given.
#[derive(Debug)]
pub(in crate::testbed) struct FakeRadios {
    log: CallLog,
    card_max: TxLevel,
}

impl FakeRadios {
    /// Radios whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self {
            log: log.clone(),
            card_max: FAKE_CARD_MAX,
        }
    }

    /// The same, whose cards allow `level`.
    pub(in crate::testbed) fn with_card_max(self, level: TxLevel) -> Self {
        Self {
            card_max: level,
            ..self
        }
    }
}

/// A radio [`FakeRadios`] created.
#[derive(Debug)]
pub(in crate::testbed) struct FakeRadio(Radio);

impl InNetns for FakeRadio {
    fn netns(&self) -> Netns {
        self.0.netns()
    }
}

impl Radios for FakeRadios {
    type Created = FakeRadio;

    fn create(&self, radio: Radio) -> impl Future<Output = Result<FakeRadio, PortError>> + Send {
        self.log.answer(Call::CreateRadio(radio), FakeRadio(radio))
    }

    fn card_max(
        &self,
        radio: &FakeRadio,
        frequency: Khz,
    ) -> impl Future<Output = Result<TxLevel, PortError>> + Send {
        self.log
            .answer(Call::ReadCardMax(radio.0, frequency), self.card_max)
    }

    fn move_to(
        &self,
        radio: Placed<'_, FakeRadio>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        let (FakeRadio(radio), into) = radio.into_parts();
        self.log.call(Call::MoveRadio(radio, into.netns()))
    }

    fn destroy_all(self) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log.call(Call::DestroyRadios)
    }
}

impl RadioPower for FakeRadios {
    fn destroy(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log.call(Call::DestroyNodeRadios(node))
    }
}
