// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A netlink socket and its connection: netlink-proto's future, which owns the socket and answers
//! the requests of its handle, run as a task of its own (ADR-168 item 3). The task is aborted when
//! what holds it is dropped (ADR-157), or closed on request ([`Connection::close`]), which returns
//! once the socket's descriptor is closed.
//!
//! A socket stays in the network namespace it was opened in, so a thread that entered the
//! namespace opens it for a runtime ([`Opened::open`]), whose reactor it registers with, and that
//! runtime runs its connection ([`Opened::spawn`]). Until then, what the connection hands on can be
//! set ([`Opened::forward_acks`]) and the socket's descriptor duplicated
//! ([`Opened::duplicate_fd`]).

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::os::fd::{AsFd as _, OwnedFd};

use genetlink::{GenetlinkHandle, RawGenlMessage};
use rtnetlink::packet_route::RouteNetlinkMessage;
use rtnetlink::proto::{self, NetlinkProtoError};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
// netlink-sys, the socket layer genetlink shares with rtnetlink, which re-exports it.
use rtnetlink::sys::AsyncSocket as _;
use tokio::runtime::Handle;
use tokio::task::JoinError;
use tokio_util::task::AbortOnDropHandle;

use super::NetlinkError;

/// A netlink socket this crate opens, as its errors and log name it.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetlinkSocket {
    /// Generic netlink, for hwsim and nl80211.
    #[strum(to_string = "generic netlink")]
    Generic,
    /// rtnetlink, for links.
    #[strum(to_string = "rtnetlink")]
    Route,
}

impl TextForm for NetlinkSocket {
    const WHAT: &'static str = "netlink socket";
}

/// A netlink protocol whose sockets this crate opens, named by the handle its requests go through:
/// how its errors and log name its socket. Sealed: the crate's protocols are all there are, and a
/// socket of one is opened only by [`Opened::open`], for a runtime, not even by a caller generic
/// over the protocol:
///
/// ```compile_fail,E0624
/// fn open<P: skein_netlink::Protocol>() {
///     let _ = P::open();
/// }
/// ```
#[expect(
    private_bounds,
    reason = "the seal is crate-private so that its opening is, even through a generic bound"
)]
pub trait Protocol: Sized + sealed::Sealed {
    /// Its socket.
    const SOCKET: NetlinkSocket;
}

/// The seal of [`Protocol`]: only this crate implements it, and only it opens a socket of one.
mod sealed {
    use std::fmt;

    use netlink_packet_core::{NetlinkDeserializable, NetlinkMessagePayload};
    use rtnetlink::proto;

    use crate::NetlinkError;

    /// What only this crate's protocols are: what their connection carries, and their socket's
    /// opening, which only [`Opened::open`](super::Opened::open) calls.
    pub(crate) trait Sealed: Sized {
        /// The messages its connection carries.
        type Message: fmt::Debug
            + NetlinkMessagePayload
            + NetlinkDeserializable
            + Unpin
            + Send
            + 'static;

        /// Opens a socket of the protocol: its connection, not running yet, and its handle.
        ///
        /// # Errors
        /// The error of a socket that cannot be opened.
        fn open() -> Result<(proto::Connection<Self::Message>, Self), NetlinkError>;
    }
}

/// Generic netlink, for hwsim, nl80211 and batman-adv.
impl Protocol for GenetlinkHandle {
    const SOCKET: NetlinkSocket = NetlinkSocket::Generic;
}

impl sealed::Sealed for GenetlinkHandle {
    type Message = RawGenlMessage;

    fn open() -> Result<(proto::Connection<RawGenlMessage>, Self), NetlinkError> {
        let (connection, handle, _) =
            genetlink::new_connection().map_err(NetlinkError::generic_socket)?;
        Ok((connection, handle))
    }
}

/// rtnetlink, for links.
impl Protocol for rtnetlink::Handle {
    const SOCKET: NetlinkSocket = NetlinkSocket::Route;
}

impl sealed::Sealed for rtnetlink::Handle {
    type Message = RouteNetlinkMessage;

    fn open() -> Result<(proto::Connection<RouteNetlinkMessage>, Self), NetlinkError> {
        let (connection, handle, _) =
            rtnetlink::new_connection().map_err(|e| NetlinkError::socket(Self::SOCKET, e))?;
        Ok((connection, handle))
    }
}

/// A socket opened for a runtime, its connection not running yet: until [`Self::spawn`] runs it on
/// that runtime, its handle's requests wait.
#[must_use = "a socket's requests are answered only once its connection runs (`Opened::spawn`)"]
pub struct Opened<H: Protocol> {
    connection: proto::Connection<H::Message>,
    handle: H,
    /// The runtime whose reactor the socket is registered with, which runs its connection.
    runtime: Handle,
}

impl<H: Protocol + fmt::Debug> fmt::Debug for Opened<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // netlink-proto's connection has no `Debug`.
        f.debug_struct("Opened")
            .field("handle", &self.handle)
            .finish_non_exhaustive()
    }
}

impl<H: Protocol> Opened<H> {
    /// Opens a socket on the calling thread, in the network namespace it is in, registered with
    /// the reactor of `runtime`, which runs its connection ([`Self::spawn`]).
    ///
    /// # Errors
    /// [`NetlinkError::Socket`] if the socket cannot be opened.
    pub fn open(runtime: &Handle) -> Result<Self, NetlinkError> {
        let (connection, handle) = {
            // The socket registers with the reactor of the runtime the thread is in.
            let _entered = runtime.enter();
            H::open()?
        };
        Ok(Self {
            connection,
            handle,
            runtime: runtime.clone(),
        })
    }

    /// Has every request get its acknowledgement, a plain one too, which netlink-proto drops unless
    /// told to hand it on.
    pub fn forward_acks(&mut self) {
        self.connection.set_forward_ack(true);
    }

    /// A duplicate of the socket's descriptor: the socket stays open until it is closed too.
    ///
    /// # Errors
    /// [`NetlinkError::Socket`] if the descriptor cannot be duplicated.
    pub fn duplicate_fd(&self) -> Result<OwnedFd, NetlinkError> {
        self.connection
            .socket_ref()
            .socket_ref()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|e| NetlinkError::socket(H::SOCKET, e))
    }

    /// Runs its connection on the runtime it was opened for.
    pub fn spawn(self) -> Connection<H> {
        let Self {
            connection,
            handle,
            runtime,
        } = self;
        Connection {
            handle,
            task: AbortOnDropHandle::new(runtime.spawn(run(H::SOCKET, connection))),
        }
    }
}

/// A netlink socket's handle, which requests go through, and the task running its connection,
/// which owns the socket: aborted when this is dropped (ADR-157), or closed ([`Self::close`]).
#[derive(Debug)]
pub struct Connection<H> {
    handle: H,
    task: AbortOnDropHandle<()>,
}

impl<H> Connection<H> {
    /// The handle requests go through; its clones share the socket.
    pub const fn handle(&self) -> &H {
        &self.handle
    }

    /// Closes the socket: its connection's task is aborted and waited for, so the connection's
    /// descriptor, which it owns, is closed when this returns. A drop would only schedule the abort
    /// (ADR-157).
    ///
    /// # Errors
    /// The task's failure if it panicked.
    pub async fn close(self) -> Result<(), JoinError> {
        let Self { handle, task } = self;
        drop(handle);
        task.abort();
        closed(task.await)
    }
}

/// Runs the `connection` of a netlink socket of kind `socket` until it ends. One that ends with an
/// error, the socket's, has already failed every request still waiting with it (netlink-proto), so
/// here it is only logged.
async fn run(
    socket: NetlinkSocket,
    connection: impl Future<Output = Result<(), NetlinkProtoError>>,
) {
    if let Err(e) = connection.await {
        // `tracing` records a `dyn Error` with its sources; a concrete error is no field value.
        let error: &(dyn Error + 'static) = &e;
        tracing::warn!(%socket, error, "a netlink connection ended");
    }
}

/// How a connection's task ended once aborted: cancelled as asked, or with a panic, which is the
/// task's failure.
fn closed(ended: Result<(), JoinError>) -> Result<(), JoinError> {
    match ended {
        Ok(()) => Ok(()),
        Err(e) if e.is_cancelled() => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(any(test, feature = "test-util"))]
mod testing;
#[cfg(test)]
mod tests;
