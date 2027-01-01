// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::time::Duration;

use rstest::rstest;
use skein_api::fixtures::radiod::STATE_FRESH_NODE;
use skein_api::radiod::{Action, BandSteps as ApiSteps};
use skein_radio_core::{OutcomeKind, StopReasonKind};
use skein_runtime::WatchdogTimeout;
use skein_runtime::testing::{RecordingNotifier, daemon};
use skein_systemd::ActiveState;

use super::*;
use crate::testing::{Answer, FakeUnits, acting, fresh_node};

#[tokio::test(start_paused = true)]
async fn a_fresh_nodes_first_snapshot_is_the_golden_state() {
    let mut daemon = daemon(RecordingNotifier::default(), WatchdogTimeout::OFF);
    let (_started, snapshot) = Started::start(&fresh_node(), FakeUnits::inactive(), &mut daemon)
        .await
        .expect("started");
    let golden: State = serde_json::from_str(STATE_FRESH_NODE).expect("the golden file");
    assert_eq!(*snapshot.borrow(), golden);
}

#[rstest]
#[case::a_timeout(Answer::Timeout)]
#[case::a_state_it_does_not_know(Answer::UnknownState)]
#[tokio::test(start_paused = true)]
async fn a_unit_read_that_fails_is_unread_so_its_down_band_is_stopped(#[case] answer: Answer) {
    let units = FakeUnits::answering(Answer::State(ActiveState::Inactive), answer, Duration::ZERO);
    let mut daemon = daemon(RecordingNotifier::default(), WatchdogTimeout::OFF);
    let (_started, snapshot) = Started::start(&fresh_node(), units, &mut daemon)
        .await
        .expect("started");
    let state = snapshot.borrow();
    assert_eq!(state.plan.outcome(), OutcomeKind::Planned);
    // The unit unread may run, so the band its verdict keeps down is stopped (ADR-196 item 5).
    assert_eq!(
        state.plan.bands()[Band::Mesh5],
        acting(&[Action::Stop(StopReasonKind::Down)])
    );
    assert!(matches!(
        state.plan.bands()[Band::Mesh24],
        ApiSteps::Settled(_)
    ));
}
