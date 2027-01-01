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
use wl_nl80211::Nl80211Handle;

use super::NetlinkError;
use crate::error::ConnectionPanic;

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

/// A netlink protocol whose sockets this crate opens: [`GenericNetlink`] or [`Rtnetlink`], how
/// its errors and log name its socket. Sealed: the crate's protocols are all there are, and a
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
pub trait Protocol: sealed::Sealed {
    /// Its socket.
    const SOCKET: NetlinkSocket;
}

/// The seal of [`Protocol`]: only this crate implements it, and only it opens a socket of one.
mod sealed {
    use std::fmt;

    use netlink_packet_core::{NetlinkDeserializable, NetlinkMessagePayload};
    use rtnetlink::proto;

    use crate::NetlinkError;

    /// What only this crate's protocols are: the handle their requests go through, what their
    /// connection carries, and their socket's opening, which only
    /// [`Opened::open`](super::Opened::open) calls.
    pub(crate) trait Sealed {
        /// The handle its requests go through; its clones share the socket.
        type Handle: Clone + fmt::Debug;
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
        fn open() -> Result<(proto::Connection<Self::Message>, Self::Handle), NetlinkError>;
    }
}

/// Generic netlink, for hwsim, nl80211 and batman-adv: the crate's requests ([`genl`](crate::genl),
/// [`nl80211`](crate::nl80211)) go through its [`GenericHandle`].
#[derive(Debug)]
pub enum GenericNetlink {}

impl Protocol for GenericNetlink {
    const SOCKET: NetlinkSocket = NetlinkSocket::Generic;
}

impl sealed::Sealed for GenericNetlink {
    type Handle = GenericHandle;
    type Message = RawGenlMessage;

    fn open() -> Result<(proto::Connection<RawGenlMessage>, GenericHandle), NetlinkError> {
        let (connection, handle, _) =
            genetlink::new_connection().map_err(NetlinkError::generic_socket)?;
        Ok((connection, GenericHandle(handle)))
    }
}

/// rtnetlink, for links: its requests are rtnetlink's own, made with rtnetlink's handle, which a
/// connection of it gives (`Connection<Rtnetlink>::handle`), until radiod's come here (S3.08).
#[derive(Debug)]
pub enum Rtnetlink {}

impl Protocol for Rtnetlink {
    const SOCKET: NetlinkSocket = NetlinkSocket::Route;
}

impl sealed::Sealed for Rtnetlink {
    type Handle = rtnetlink::Handle;
    type Message = RouteNetlinkMessage;

    fn open() -> Result<(proto::Connection<RouteNetlinkMessage>, rtnetlink::Handle), NetlinkError> {
        let (connection, handle, _) =
            rtnetlink::new_connection().map_err(|e| NetlinkError::socket(Self::SOCKET, e))?;
        Ok((connection, handle))
    }
}

/// A generic netlink socket's handle, which the crate's generic netlink requests go through: a
/// family's ([`genl::dump`](crate::genl::dump), [`genl::acknowledged`](crate::genl::acknowledged))
/// and nl80211's ([`nl80211`](crate::nl80211)). Its clones share the socket.
#[derive(Debug, Clone)]
pub struct GenericHandle(GenetlinkHandle);

impl GenericHandle {
    /// genetlink's handle, which a generic netlink request goes through.
    pub(crate) const fn genetlink(&self) -> &GenetlinkHandle {
        &self.0
    }

    /// wl-nl80211's handle over the same socket, which an nl80211 request goes through.
    pub(crate) fn nl80211(&self) -> Nl80211Handle {
        Nl80211Handle::from(self.0.clone())
    }
}

/// A socket opened for a runtime, its connection not running yet: until [`Self::spawn`] runs it on
/// that runtime, its handle's requests wait.
#[must_use = "a socket's requests are answered only once its connection runs (`Opened::spawn`)"]
pub struct Opened<P: Protocol> {
    connection: proto::Connection<P::Message>,
    handle: P::Handle,
    /// The runtime whose reactor the socket is registered with, which runs its connection.
    runtime: Handle,
}

impl<P: Protocol> fmt::Debug for Opened<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // netlink-proto's connection has no `Debug`.
        f.debug_struct("Opened")
            .field("handle", &self.handle)
            .finish_non_exhaustive()
    }
}

impl<P: Protocol> Opened<P> {
    /// Opens a socket on the calling thread, in the network namespace it is in, registered with
    /// the reactor of `runtime`, which runs its connection ([`Self::spawn`]).
    ///
    /// # Errors
    /// [`NetlinkError::Socket`] if the socket cannot be opened.
    pub fn open(runtime: &Handle) -> Result<Self, NetlinkError> {
        let (connection, handle) = {
            // The socket registers with the reactor of the runtime the thread is in.
            let _entered = runtime.enter();
            P::open()?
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
            .map_err(|e| NetlinkError::socket(P::SOCKET, e))
    }

    /// Runs its connection on the runtime it was opened for.
    pub fn spawn(self) -> Connection<P> {
        let Self {
            connection,
            handle,
            runtime,
        } = self;
        Connection {
            handle,
            task: Task(AbortOnDropHandle::new(
                runtime.spawn(run(P::SOCKET, connection)),
            )),
        }
    }
}

/// A netlink socket's handle, which requests go through, and the task running its connection,
/// which owns the socket: aborted when this is dropped (ADR-157), or closed ([`Self::close`]).
pub struct Connection<P: Protocol> {
    handle: P::Handle,
    task: Task,
}

impl<P: Protocol> fmt::Debug for Connection<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("handle", &self.handle)
            .field("task", &self.task)
            .finish()
    }
}

impl<P: Protocol> Connection<P> {
    /// Closes the socket: its connection's task is aborted and waited for, so the connection's
    /// descriptor, which it owns, is closed when this returns. A drop would only schedule the abort
    /// (ADR-157).
    ///
    /// # Errors
    /// [`NetlinkError::Panicked`] if the connection's task panicked: a value, so a teardown goes on
    /// to release and remove the rest and reports it (ADR-158 item 1).
    pub async fn close(self) -> Result<(), NetlinkError> {
        let Self { handle, task } = self;
        drop(handle);
        task.close().await
    }
}

impl Connection<GenericNetlink> {
    /// The handle the crate's generic netlink requests go through; its clones share the socket.
    pub const fn handle(&self) -> &GenericHandle {
        &self.handle
    }
}

impl Connection<Rtnetlink> {
    /// rtnetlink's handle, which rtnetlink's own requests go through; its clones share the socket.
    pub const fn handle(&self) -> &rtnetlink::Handle {
        &self.handle
    }
}

/// The task running a connection: aborted when this is dropped (ADR-157), or closed.
#[derive(Debug)]
struct Task(AbortOnDropHandle<()>);

impl Task {
    /// Aborts the task and waits for it: it is gone when this returns.
    ///
    /// # Errors
    /// [`NetlinkError::Panicked`] if the task panicked ([`closed`]).
    async fn close(self) -> Result<(), NetlinkError> {
        let Self(task) = self;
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

/// How a connection's task ended once aborted: on its own or cancelled as asked, which closed it,
/// or with a panic, a bug, which is the close's [`NetlinkError::Panicked`] with tokio's
/// `JoinError` as its source alone.
fn closed(ended: Result<(), JoinError>) -> Result<(), NetlinkError> {
    match ended {
        Err(e) if e.is_panic() => Err(NetlinkError::Panicked(ConnectionPanic::new(e))),
        // Ended, or cancelled as asked.
        Ok(()) | Err(_) => Ok(()),
    }
}

#[cfg(any(test, feature = "test-util"))]
mod testing;
#[cfg(test)]
mod tests;
