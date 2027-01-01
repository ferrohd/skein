// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the command line: its definition, and how a failed teardown prints.

use super::*;

#[test]
fn the_command_line_is_well_formed() {
    use clap::CommandFactory as _;
    Cli::command().debug_assert();
}

#[test]
fn a_failed_teardown_prints_its_count_then_each_failed_step_with_its_cause() {
    use skein_common::non_empty::NonEmpty;
    use skein_common::testing::node_id;
    use skein_netlink::NetlinkError;
    use skein_sim::testbed::{LinkError, PortError, Removal, TeardownFailed};

    let failed = |step| RemovalFailed {
        step,
        source: PortError::Link(LinkError::Netlink(NetlinkError::NoReply)),
    };
    let mut steps = NonEmpty::new(failed(Removal::Detach(node_id(4))));
    steps.push(failed(Removal::Radios));
    steps.push(failed(Removal::Medium));
    let error = RunError::Teardown(TeardownFailed(steps));
    let also = also_failed(&error);
    assert_eq!(
        format!("{}{also}", ErrorChain(&error)),
        "removing the testbed: 3 step(s) of removing the testbed failed\n  \
         also failed: taking node 4's interfaces out of their masters: \
         the kernel did not reply\n  \
         also failed: destroying the radios: the kernel did not reply\n  \
         also failed: stopping the medium (wmediumd): the kernel did not reply"
    );
    assert_eq!(
        also_failed(&RunError::MediumStopped { teardown: None }),
        "",
        "nothing else failed"
    );
}
