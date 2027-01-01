// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! skein-sim's systemd units (ADR-097, ADR-098): simhost's wmediumd, which the medium's adapter
//! starts, stops and looks at through the [`MediumUnit`] port, and the nodes' containers, which the
//! containers' adapter boots, stops and kills through the [`ContainerUnits`] port, both on
//! systemd's client ([`Systemd`], ADR-186). A node's crash kills its container's init through
//! machined (`org.freedesktop.machine1`'s `KillMachine`), and resets its unit's failed state
//! (`ResetFailedUnit`, ADR-108), which are no jobs. The client waits as `systemctl` does
//! (ADR-199): a D-Bus call without its reply in sd-bus's default timeout fails a client method with
//! [`SystemdError::Timeout`], machined's with a bus error.

use std::fmt;
use std::future::Future;

use skein_common::identity::NodeId;
use skein_systemd::{ActiveState, Stopped, Systemd, SystemdError, UnitName};
use zbus::proxy::CacheProperties;

use super::plan::Netns;

/// `KillMachine`'s target: the machine's leader, its init, as `machinectl kill --kill-whom=leader`.
const KILL_WHOM: &str = "leader";
/// simhost's wmediumd unit (`nixosModules.simhost`).
const WMEDIUMD_UNIT: &str = "wmediumd.service";
/// NixOS's container template (`nixos-containers.nix`); `container@<name>.service` is a
/// container's.
const CONTAINER_TEMPLATE: &str = "container@";

#[zbus::proxy(
    interface = "org.freedesktop.machine1.Manager",
    default_service = "org.freedesktop.machine1",
    default_path = "/org/freedesktop/machine1"
)]
trait Machines {
    /// Sends `signal` to the machine's processes `whom` names.
    fn kill_machine(&self, name: &str, whom: &str, signal: i32) -> zbus::Result<()>;
}

/// simhost's wmediumd unit (ADR-096), as the medium's adapter starts, stops and looks at it
/// (AGENTS.md: external systems behind ports, one per consumer): [`Systemd`] over D-Bus.
pub(crate) trait MediumUnit {
    /// Starts wmediumd and waits until it has started.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the start did not succeed,
    /// [`SystemdError::Timeout`] if a D-Bus call had no reply in time, or a bus error.
    fn start(&self) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Stops wmediumd and waits until it has stopped.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the stop did not succeed,
    /// [`SystemdError::Timeout`] if a D-Bus call had no reply in time, or a bus error.
    fn stop(&self) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// The state wmediumd is in.
    ///
    /// # Errors
    /// [`SystemdError::UnknownState`] for a state this systemd added, [`SystemdError::Timeout`] if
    /// a D-Bus call had no reply in time, or a bus error.
    fn state(&self) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send;
}

/// The nodes' container units (ADR-098), as the containers' adapter boots, stops and kills them
/// (AGENTS.md: external systems behind ports, one per consumer): [`Systemd`] over D-Bus.
pub(crate) trait ContainerUnits {
    /// Starts `node`'s container and waits until it has started.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the start did not succeed,
    /// [`SystemdError::Timeout`] if a D-Bus call had no reply in time, or a bus error.
    fn start(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Stops `node`'s container and waits until it has stopped.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the stop did not succeed,
    /// [`SystemdError::Timeout`] if a D-Bus call had no reply in time, or a bus error.
    fn stop(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Kills every process in `node`'s container at once, waiting for nothing: `SIGKILL` to its
    /// init, whose death takes every other process of its PID namespace. systemd-nspawn, which
    /// runs it, survives it, cleans up and exits; killed itself, it would leave its runtime
    /// directory, and the next boot of the container would refuse to start (measured in the VM
    /// test `sim-power`, 2026-12-22).
    ///
    /// # Errors
    /// A bus error, as when the container does not run.
    fn kill(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Resets the failed state and the start rate limit of `node`'s container's unit, as
    /// `systemctl reset-failed`.
    ///
    /// # Errors
    /// [`SystemdError::Timeout`] if a D-Bus call had no reply in time, or a bus error.
    fn reset_failed(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send;
}

/// The client's own methods, on wmediumd's unit name.
impl MediumUnit for Systemd {
    async fn start(&self) -> Result<(), SystemdError> {
        Systemd::start(self, &Unit::Wmediumd.into()).await
    }

    async fn stop(&self) -> Result<(), SystemdError> {
        // How wmediumd's run ended is no verdict of skein-sim's: the run's asserts judge the medium.
        ignoring_how_it_ended(Systemd::stop(self, &Unit::Wmediumd.into()).await)
    }

    async fn state(&self) -> Result<ActiveState, SystemdError> {
        Systemd::state(self, &Unit::Wmediumd.into()).await
    }
}

/// The client's own methods, on each container's unit name; machined through a proxy on its
/// connection.
impl ContainerUnits for Systemd {
    async fn start(&self, node: NodeId) -> Result<(), SystemdError> {
        Systemd::start(self, &Unit::Container(node).into()).await
    }

    async fn stop(&self, node: NodeId) -> Result<(), SystemdError> {
        // A container's stop ends the node's run, whose asserts judge it, not how its init exited.
        ignoring_how_it_ended(Systemd::stop(self, &Unit::Container(node).into()).await)
    }

    async fn kill(&self, node: NodeId) -> Result<(), SystemdError> {
        // The template names the machine after its instance (`--machine`): the node's namespace.
        let machine = Netns::Node(node).to_string();
        let machines = MachinesProxy::builder(self.connection())
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok(machines
            .kill_machine(&machine, KILL_WHOM, nix::libc::SIGKILL)
            .await?)
    }

    async fn reset_failed(&self, node: NodeId) -> Result<(), SystemdError> {
        Systemd::reset_failed(self, &Unit::Container(node).into()).await
    }
}

/// A stop's outcome without how the unit's run ended, which skein-sim keeps no verdict on: an
/// unclean end, and a result this systemd added, are a stop like any other.
fn ignoring_how_it_ended(stop: Result<Stopped, SystemdError>) -> Result<(), SystemdError> {
    if let Err(SystemdError::UnknownServiceResult { .. }) = stop {
        return Ok(());
    }
    match stop? {
        Stopped::Clean | Stopped::Unclean(_) | Stopped::NoServiceResult => Ok(()),
    }
}

/// A unit skein-sim starts and stops; it displays as systemd names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// simhost's wmediumd (ADR-096).
    Wmediumd,
    /// A node's container: the instance of NixOS's container template named like the node's
    /// namespace, `container@skein-<N>.service` (ADR-098).
    Container(NodeId),
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wmediumd => f.write_str(WMEDIUMD_UNIT),
            Self::Container(node) => {
                write!(f, "{CONTAINER_TEMPLATE}{}.service", Netns::Node(*node))
            }
        }
    }
}

impl From<Unit> for UnitName {
    #[expect(
        clippy::expect_used,
        reason = "every unit's name is a unit name: `every_unit_has_a_unit_name` reads each"
    )]
    fn from(unit: Unit) -> Self {
        unit.to_string().try_into().expect("a unit's name")
    }
}

#[cfg(test)]
mod tests;
