// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A network for the flows' tests, in memory, on tokio's clock (paused in the tests):
//! - **Datagrams** arrive after the network's latency (none by default), unless the network is cut
//!   when they are sent: then they are lost, as on a dead link. An unplugged EUD's kernel refuses
//!   to send. A datagram to a multicast group reaches each of the group's receivers but those at
//!   its sender's address, whether they join or listen. A datagram to the mesh subnet's broadcast
//!   address, on any port, reaches each receiver of the broadcasts but those at its sender's
//!   address; a socket not made to broadcast is refused (`EACCES`), as the kernel refuses one
//!   without `SO_BROADCAST`.
//! - **Connections** open at once to a listener, and hang while the network is cut, as a SYN that
//!   gets no answer. Both ends' bytes flow at a fixed rate, so a greedy writer lets the clock run,
//!   and none get through while the network is cut, as on a dead link; the network can reset
//!   every open one, which the client's next write learns. Each reports [`FULL_SEGMENT`] as its
//!   segment size, as at `bat0`'s MTU with nothing lowering it.

use std::collections::HashMap;
use std::future::{self, Future};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::ops::Range;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use skein_common::identity::MESH_BROADCAST;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use tokio::time::{Instant, Sleep};
use tokio_util::task::AbortOnDropHandle;

use super::multicast::{Marking, Membership};
use super::{Connection, Datagram, Endpoint, FULL_SEGMENT, Group, Listener, SocketError, Sockets};
use crate::testbed::lock;

/// The first port the network gives.
const FIRST_PORT: u16 = 40_000;
/// A connection's buffer.
const STREAM_BUFFER: usize = 256 * 1024;

/// The network, shared by every socket it makes.
#[derive(Debug, Clone)]
pub(super) struct FakeNet {
    state: Arc<Mutex<State>>,
}

/// A datagram as a group's receiver gets it: its payload and its source.
type GroupDatagram = (Vec<u8>, Ipv4Addr);

/// What a socket of the network is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Made {
    /// A UDP socket.
    Datagram,
    /// A UDP socket that sends to groups, marked so.
    Multicast(Marking),
    /// A receiver of a group.
    Group(SocketAddrV4, Membership),
    /// A UDP socket that may send to the broadcast address.
    BroadcastSender,
    /// A receiver of the broadcasts.
    BroadcastReceiver,
    /// A TCP listener.
    Listener,
}

#[derive(Debug)]
struct State {
    next_port: u16,
    datagrams: HashMap<SocketAddrV4, mpsc::UnboundedSender<Vec<u8>>>,
    /// Each group's receivers: the address each is at, and its inbox.
    groups: HashMap<SocketAddrV4, Vec<(Ipv4Addr, mpsc::UnboundedSender<GroupDatagram>)>>,
    /// The broadcasts' receivers: the address each is at, and its inbox.
    broadcasts: Vec<(Ipv4Addr, mpsc::UnboundedSender<GroupDatagram>)>,
    listeners: HashMap<SocketAddrV4, mpsc::UnboundedSender<FakeStream>>,
    /// When nothing gets through: from, until.
    cuts: Vec<(Instant, Instant)>,
    /// EUDs whose kernel refuses to send.
    unplugged: Vec<Ipv4Addr>,
    /// Each connection's bytes per second.
    stream_rate: u64,
    /// How long a datagram takes.
    latency: Duration,
    /// The datagrams on their way, each a task that delivers it after the latency: held, so none
    /// outlives the network (ADR-157 item 4).
    in_flight: Vec<AbortOnDropHandle<()>>,
    /// Connections opened before this reset are reset.
    resets: u64,
    /// Where a socket was made, and what it is, in order.
    made: Vec<(Endpoint, Made)>,
}

impl FakeNet {
    /// A network whose connections carry `stream_rate` bytes a second.
    pub(super) fn new(stream_rate: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                next_port: FIRST_PORT,
                datagrams: HashMap::new(),
                groups: HashMap::new(),
                broadcasts: Vec::new(),
                listeners: HashMap::new(),
                cuts: Vec::new(),
                unplugged: Vec::new(),
                stream_rate,
                latency: Duration::ZERO,
                in_flight: Vec::new(),
                resets: 0,
                made: Vec::new(),
            })),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// The same, whose datagrams take `latency`.
    pub(super) fn with_latency(self, latency: Duration) -> Self {
        self.state().latency = latency;
        self
    }

    /// Nothing gets through from `from` until `until`.
    pub(super) fn cut(&self, from: Instant, until: Instant) {
        self.state().cuts.push((from, until));
    }

    /// `eud`'s kernel refuses to send, as when it is unplugged.
    pub(super) fn unplug(&self, eud: Ipv4Addr) {
        self.state().unplugged.push(eud);
    }

    /// Resets every open connection.
    pub(super) fn reset_connections(&self) {
        let mut state = self.state();
        state.resets = state.resets.saturating_add(1);
    }

    /// Where sockets were made, in order.
    pub(super) fn made(&self) -> Vec<Endpoint> {
        self.state().made.iter().map(|&(at, _)| at).collect()
    }

    /// Where sockets were made and what they are, in order.
    pub(super) fn made_as(&self) -> Vec<(Endpoint, Made)> {
        self.state().made.clone()
    }

    fn is_cut(&self) -> bool {
        self.cut_until().is_some()
    }

    /// When the cut in force now ends, if one is.
    fn cut_until(&self) -> Option<Instant> {
        let now = Instant::now();
        self.state()
            .cuts
            .iter()
            .filter(|&&(from, until)| from <= now && now < until)
            .map(|&(_, until)| until)
            .max()
    }

    /// A new port at `at`, for a socket that is `made`.
    fn bind(&self, at: Endpoint, made: Made) -> SocketAddrV4 {
        let mut state = self.state();
        let port = state.next_port;
        state.next_port = port.saturating_add(1);
        state.made.push((at, made));
        SocketAddrV4::new(at.address(), port)
    }

    /// A UDP socket at `at`, which is `made`.
    fn udp(&self, at: Endpoint, made: Made) -> FakeDatagram {
        let address = self.bind(at, made);
        let (sender, inbox) = mpsc::unbounded_channel();
        self.state().datagrams.insert(address, sender);
        FakeDatagram {
            net: self.clone(),
            address,
            made,
            inbox: AsyncMutex::new(inbox),
        }
    }
}

/// A UDP socket of the fake network.
#[derive(Debug)]
pub(super) struct FakeDatagram {
    net: FakeNet,
    address: SocketAddrV4,
    /// What it is: only a broadcast sender may send to the broadcast address.
    made: Made,
    inbox: AsyncMutex<mpsc::UnboundedReceiver<Vec<u8>>>,
}

/// A receiver of a group of the fake network.
#[derive(Debug)]
pub(super) struct FakeGroup {
    inbox: AsyncMutex<mpsc::UnboundedReceiver<GroupDatagram>>,
}

impl FakeGroup {
    /// What arrived and was not received yet.
    pub(super) fn drain(&self) -> Vec<GroupDatagram> {
        let mut inbox = self.inbox.try_lock().expect("nothing receives");
        std::iter::from_fn(|| inbox.try_recv().ok()).collect()
    }
}

/// A TCP listener of the fake network.
#[derive(Debug)]
pub(super) struct FakeListener {
    address: SocketAddrV4,
    queue: AsyncMutex<mpsc::UnboundedReceiver<FakeStream>>,
}

/// A connection's end: its writes flow at the network's rate, and not at all while the network is
/// cut.
#[derive(Debug)]
pub(super) struct FakeStream {
    inner: DuplexStream,
    net: FakeNet,
    /// Its bytes a second.
    rate: u64,
    /// Until its last write's bytes have gone.
    pause: Option<Pin<Box<Sleep>>>,
    /// Until a cut in force ends.
    stalled: Option<Pin<Box<Sleep>>>,
    /// The client's end: the reset it opened after.
    client: Option<Client>,
}

#[derive(Debug)]
struct Client {
    opened_after: u64,
}

impl Sockets for FakeNet {
    type Datagram = FakeDatagram;
    type Group = FakeGroup;
    type Listener = FakeListener;
    type Stream = FakeStream;

    fn datagram(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<FakeDatagram, SocketError>> + Send {
        future::ready(Ok(self.udp(at, Made::Datagram)))
    }

    fn multicast(
        &self,
        at: Endpoint,
        marking: Marking,
    ) -> impl Future<Output = Result<FakeDatagram, SocketError>> + Send {
        future::ready(Ok(self.udp(at, Made::Multicast(marking))))
    }

    fn group(
        &self,
        at: Endpoint,
        group: SocketAddrV4,
        membership: Membership,
    ) -> impl Future<Output = Result<FakeGroup, SocketError>> + Send {
        self.bind(at, Made::Group(group, membership));
        let (sender, inbox) = mpsc::unbounded_channel();
        self.state()
            .groups
            .entry(group)
            .or_default()
            .push((at.address(), sender));
        future::ready(Ok(FakeGroup {
            inbox: AsyncMutex::new(inbox),
        }))
    }

    fn broadcast_sender(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<FakeDatagram, SocketError>> + Send {
        future::ready(Ok(self.udp(at, Made::BroadcastSender)))
    }

    fn broadcast_receiver(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<FakeGroup, SocketError>> + Send {
        self.bind(at, Made::BroadcastReceiver);
        let (sender, inbox) = mpsc::unbounded_channel();
        self.state().broadcasts.push((at.address(), sender));
        future::ready(Ok(FakeGroup {
            inbox: AsyncMutex::new(inbox),
        }))
    }

    fn listen(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<FakeListener, SocketError>> + Send {
        let address = self.bind(at, Made::Listener);
        let (sender, queue) = mpsc::unbounded_channel();
        self.state().listeners.insert(address, sender);
        future::ready(Ok(FakeListener {
            address,
            queue: AsyncMutex::new(queue),
        }))
    }

    fn connect(
        &self,
        _from: Endpoint,
        to: SocketAddrV4,
    ) -> impl Future<Output = io::Result<FakeStream>> + Send {
        let net = self.clone();
        async move {
            if net.is_cut() {
                // No answer to the SYN: the caller's timeout ends it.
                return future::pending().await;
            }
            let (client, server) = tokio::io::duplex(STREAM_BUFFER);
            let (listener, rate, resets) = {
                let state = net.state();
                (
                    state.listeners.get(&to).cloned(),
                    state.stream_rate,
                    state.resets,
                )
            };
            let listener = listener.ok_or(io::ErrorKind::ConnectionRefused)?;
            let server = FakeStream {
                inner: server,
                net: net.clone(),
                rate,
                pause: None,
                stalled: None,
                client: None,
            };
            if listener.send(server).is_err() {
                // The listener is gone: nobody answers.
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            Ok(FakeStream {
                inner: client,
                net,
                rate,
                pause: None,
                stalled: None,
                client: Some(Client {
                    opened_after: resets,
                }),
            })
        }
    }
}

impl Datagram for FakeDatagram {
    fn port(&self) -> u16 {
        self.address.port()
    }

    fn send_to(
        &self,
        payload: &[u8],
        to: SocketAddrV4,
    ) -> impl Future<Output = io::Result<()>> + Send {
        let source = *self.address.ip();
        let unplugged = self.net.state().unplugged.contains(&source);
        let broadcast = *to.ip() == MESH_BROADCAST;
        let sent = if unplugged {
            Err(io::Error::from(io::ErrorKind::NetworkUnreachable))
        } else if broadcast && self.made != Made::BroadcastSender {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            let (inbox, members, latency) = {
                let state = self.net.state();
                let receivers = if broadcast {
                    state.broadcasts.as_slice()
                } else {
                    state.groups.get(&to).map_or(&[][..], Vec::as_slice)
                };
                let members: Vec<_> = receivers
                    .iter()
                    .filter(|&&(at, _)| at != source)
                    .map(|(_, inbox)| inbox.clone())
                    .collect();
                (state.datagrams.get(&to).cloned(), members, state.latency)
            };
            if !self.net.is_cut() {
                let datagram = payload.to_vec();
                let delivery = tokio::spawn(async move {
                    tokio::time::sleep(latency).await;
                    // A receiver that is gone loses it, as a closed port would.
                    for member in members {
                        drop(member.send((datagram.clone(), source)));
                    }
                    if let Some(inbox) = inbox {
                        drop(inbox.send(datagram));
                    }
                });
                let mut state = self.net.state();
                // Those delivered are let go: the list holds only those on their way.
                state.in_flight.retain(|delivery| !delivery.is_finished());
                state.in_flight.push(AbortOnDropHandle::new(delivery));
            }
            Ok(())
        };
        future::ready(sent)
    }

    async fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let datagram = self
            .inbox
            .lock()
            .await
            .recv()
            .await
            .ok_or(io::ErrorKind::NotConnected)?;
        let length = datagram.len().min(buffer.len());
        buffer[..length].copy_from_slice(&datagram[..length]);
        Ok(length)
    }
}

impl Group for FakeGroup {
    async fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(Range<usize>, Ipv4Addr)> {
        let (datagram, source) = self
            .inbox
            .lock()
            .await
            .recv()
            .await
            .ok_or(io::ErrorKind::NotConnected)?;
        let length = datagram.len().min(buffer.len());
        buffer[..length].copy_from_slice(&datagram[..length]);
        Ok((0..length, source))
    }
}

impl Listener for FakeListener {
    type Stream = FakeStream;

    fn port(&self) -> u16 {
        self.address.port()
    }

    async fn accept(&self) -> io::Result<FakeStream> {
        self.queue
            .lock()
            .await
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

impl Connection for FakeStream {
    fn max_segment(&self) -> Option<u16> {
        Some(FULL_SEGMENT)
    }
}

impl AsyncRead for FakeStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for FakeStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        if let Some(until) = this.net.cut_until() {
            let stalled = this
                .stalled
                .get_or_insert_with(|| Box::pin(tokio::time::sleep_until(until)));
            stalled.as_mut().reset(until);
            ready!(stalled.as_mut().poll(cx));
        }
        this.stalled = None;
        if let Some(client) = &this.client
            && this.net.state().resets > client.opened_after
        {
            return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
        }
        if let Some(pause) = this.pause.as_mut() {
            ready!(pause.as_mut().poll(cx));
            this.pause = None;
        }
        // A tenth of a second's bytes at a time, then the time they take.
        let slice = usize::try_from(this.rate / 10).unwrap_or(usize::MAX).max(1);
        let written =
            ready!(Pin::new(&mut this.inner).poll_write(cx, &buf[..buf.len().min(slice)]))?;
        #[expect(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "no `From` makes an f64 of a usize or a u64; exact up to 2^53 bytes, beyond \
                      any test's"
        )]
        let takes = Duration::from_secs_f64(written as f64 / this.rate as f64);
        this.pause = Some(Box::pin(tokio::time::sleep(takes)));
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
