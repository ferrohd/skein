// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The flows' sockets in the run's namespaces (ADR-110). A socket stays in the namespace it was
//! made in, so a thread made for it enters the namespace through its file under `/run/netns`, as
//! `ip netns exec` does, makes and binds the socket, and ends (`netns.rs`: a runtime's thread must
//! not change namespace). The socket then joins the runtime that asked for it.
//!
//! A TCP connection's socket is made there unbound ([`client_socket`]), and connects from the
//! runtime, so the flow's timeout applies to it (ADR-167). As an app on a phone connects without
//! binding, the kernel picks its port at `connect()`, from the namespace's range: Linux's choice
//! per destination (RFC 6056's Algorithm 4), the even ports first, where `bind()` to port 0 takes
//! an odd one at random whatever the destination. Its address is the EUD's: a node has one EUD,
//! whose namespace holds that one address, which the route picks.
//!
//! A multicast group's receiver that joins is a UDP socket bound to the group's address and port,
//! which other receivers in its namespace may share (`SO_REUSEADDR`: the kernel gives each of them
//! every datagram), joined on its endpoint's address. One that never joins is a packet socket of
//! the IPv4 packets that reach the namespace, without their link-layer headers, from which it
//! takes the group's UDP datagrams ([`udp_to`]); bound to IPv4, not to every protocol, it gets no
//! copy of what the namespace sends. Neither gets the namespace's own datagrams, as the senders
//! turn loopback off; each still leaves out any from its own address. A receiver of the mesh
//! subnet's broadcasts is such a packet socket too, taking what goes to the broadcast address on
//! any port (ADR-140); its sender may send there (`SO_BROADCAST`), which the kernel refuses
//! otherwise (`EACCES`).
//!
//! tokio's `UdpSocket` carries the packet socket: it only waits on the descriptor and reads it
//! with `recv(2)`, which a packet socket answers as a UDP socket does, while tokio's own wrapper
//! of any descriptor, `AsyncFd`, now takes `unsafe` code to make.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};

use rustix::net::{AddressFamily, SocketFlags, SocketType, eth, sockopt};
use skein_common::identity::MESH_BROADCAST;
use tokio::net::{TcpListener, TcpSocket, TcpStream, UdpSocket};

use super::Endpoint;
use super::multicast::{MULTICAST_TTL, Marking, Membership, Takes, udp_to};
use crate::testbed::netns::{self, Entrance};
use crate::testbed::ports::{Connection, Datagram, Group, Listener, PortError, Sockets};

/// Sockets in the named namespaces under a directory, `/run/netns` on simhost.
#[derive(Debug, Clone)]
pub(crate) struct NetnsSockets {
    dir: PathBuf,
}

impl NetnsSockets {
    /// Sockets in the namespaces under `dir`.
    #[must_use]
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }

    /// Runs `make` on a thread that entered `at`'s namespace.
    async fn in_netns<T: Send + 'static>(
        &self,
        at: Endpoint,
        make: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<T, PortError> {
        let entrance = Entrance::Named {
            dir: &self.dir,
            netns: at.netns(),
        };
        netns::in_netns(entrance, move || {
            make().map_err(|e| PortError::FlowSocket(at, e))
        })
        .await
    }
}

/// A UDP socket of [`NetnsSockets`].
#[derive(Debug)]
pub(crate) struct UdpDatagram {
    socket: UdpSocket,
    port: u16,
}

/// A receiver of a group, or of the mesh subnet's broadcasts, of [`NetnsSockets`].
#[derive(Debug)]
pub(crate) struct GroupSocket {
    /// How it receives.
    receiver: GroupReceiver,
    /// What a packet socket takes: the group's datagrams, or the broadcasts.
    takes: Takes,
    /// Its endpoint's address: what it receives from there is its own.
    own: Ipv4Addr,
}

/// How a [`GroupSocket`] receives.
#[derive(Debug)]
enum GroupReceiver {
    /// A UDP socket that joined the group.
    Joined(UdpSocket),
    /// A packet socket of the namespace's IPv4 packets.
    Packets(UdpSocket),
}

/// A TCP listener of [`NetnsSockets`].
#[derive(Debug)]
pub(crate) struct TcpListen {
    listener: TcpListener,
    port: u16,
}

/// `socket`, made at `at`, in the runtime.
fn udp_datagram(at: Endpoint, socket: std::net::UdpSocket) -> Result<UdpDatagram, PortError> {
    let bound = |e| PortError::FlowSocket(at, e);
    let port = socket.local_addr().map_err(bound)?.port();
    let socket = UdpSocket::from_std(socket).map_err(bound)?;
    Ok(UdpDatagram { socket, port })
}

/// A UDP socket bound to `group`, which it joins on `interface`.
fn joined(group: SocketAddrV4, interface: Ipv4Addr) -> io::Result<std::net::UdpSocket> {
    let socket = rustix::net::socket_with(
        AddressFamily::INET,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    sockopt::set_socket_reuseaddr(&socket, true)?;
    rustix::net::bind(&socket, &group)?;
    let socket = std::net::UdpSocket::from(socket);
    socket.join_multicast_v4(group.ip(), &interface)?;
    Ok(socket)
}

/// A packet socket of its namespace's IPv4 packets, without their link-layer headers, as a UDP
/// socket for tokio to carry.
fn ipv4_packets() -> io::Result<std::net::UdpSocket> {
    let socket = rustix::net::socket_with(
        AddressFamily::PACKET,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        Some(eth::IP),
    )?;
    Ok(std::net::UdpSocket::from(socket))
}

impl Sockets for NetnsSockets {
    type Datagram = UdpDatagram;
    type Group = GroupSocket;
    type Listener = TcpListen;
    type Stream = TcpStream;

    async fn datagram(&self, at: Endpoint) -> Result<UdpDatagram, PortError> {
        let socket = self
            .in_netns(at, move || {
                let socket = std::net::UdpSocket::bind((at.address(), 0))?;
                socket.set_nonblocking(true)?;
                Ok(socket)
            })
            .await?;
        udp_datagram(at, socket)
    }

    async fn multicast(&self, at: Endpoint, marking: Marking) -> Result<UdpDatagram, PortError> {
        let socket = self
            .in_netns(at, move || {
                let socket = std::net::UdpSocket::bind((at.address(), 0))?;
                sockopt::set_ip_multicast_if(&socket, &at.address())?;
                socket.set_multicast_ttl_v4(MULTICAST_TTL)?;
                socket.set_multicast_loop_v4(false)?;
                sockopt::set_ip_tos(&socket, marking.tos())?;
                socket.set_nonblocking(true)?;
                Ok(socket)
            })
            .await?;
        udp_datagram(at, socket)
    }

    async fn group(
        &self,
        at: Endpoint,
        group: SocketAddrV4,
        membership: Membership,
    ) -> Result<GroupSocket, PortError> {
        let bound = |e| PortError::FlowSocket(at, e);
        let receiver = match membership {
            Membership::Joins => {
                let socket = self
                    .in_netns(at, move || joined(group, at.address()))
                    .await?;
                GroupReceiver::Joined(UdpSocket::from_std(socket).map_err(bound)?)
            }
            Membership::Listens => {
                let socket = self.in_netns(at, ipv4_packets).await?;
                GroupReceiver::Packets(UdpSocket::from_std(socket).map_err(bound)?)
            }
        };
        Ok(GroupSocket {
            receiver,
            takes: Takes::Group(group),
            own: at.address(),
        })
    }

    async fn broadcast_sender(&self, at: Endpoint) -> Result<UdpDatagram, PortError> {
        let socket = self
            .in_netns(at, move || {
                let socket = std::net::UdpSocket::bind((at.address(), 0))?;
                socket.set_broadcast(true)?;
                socket.set_nonblocking(true)?;
                Ok(socket)
            })
            .await?;
        udp_datagram(at, socket)
    }

    async fn broadcast_receiver(&self, at: Endpoint) -> Result<GroupSocket, PortError> {
        let socket = self.in_netns(at, ipv4_packets).await?;
        let socket = UdpSocket::from_std(socket).map_err(|e| PortError::FlowSocket(at, e))?;
        Ok(GroupSocket {
            receiver: GroupReceiver::Packets(socket),
            takes: Takes::Address(MESH_BROADCAST),
            own: at.address(),
        })
    }

    async fn listen(&self, at: Endpoint) -> Result<TcpListen, PortError> {
        let listener = self
            .in_netns(at, move || {
                let listener = std::net::TcpListener::bind((at.address(), 0))?;
                listener.set_nonblocking(true)?;
                Ok(listener)
            })
            .await?;
        let bound = |e| PortError::FlowSocket(at, e);
        let port = listener.local_addr().map_err(bound)?.port();
        let listener = TcpListener::from_std(listener).map_err(bound)?;
        Ok(TcpListen { listener, port })
    }

    async fn connect(&self, from: Endpoint, to: SocketAddrV4) -> io::Result<TcpStream> {
        let socket = self
            .in_netns(from, client_socket)
            .await
            .map_err(io::Error::other)?;
        socket.connect(to.into()).await
    }
}

/// A TCP client's socket, unbound: `connect()` picks its port and the route its address (ADR-167).
fn client_socket() -> io::Result<TcpSocket> {
    TcpSocket::new_v4()
}

impl Datagram for UdpDatagram {
    fn port(&self) -> u16 {
        self.port
    }

    async fn send_to(&self, payload: &[u8], to: SocketAddrV4) -> io::Result<()> {
        self.socket.send_to(payload, to).await.map(drop)
    }

    async fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
        self.socket.recv(buffer).await
    }
}

impl Group for GroupSocket {
    async fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, Ipv4Addr)> {
        loop {
            match &self.receiver {
                GroupReceiver::Joined(socket) => {
                    let (length, source) = socket.recv_from(buffer).await?;
                    if let SocketAddr::V4(source) = source
                        && *source.ip() != self.own
                    {
                        return Ok((length, *source.ip()));
                    }
                }
                GroupReceiver::Packets(socket) => {
                    let length = socket.recv(buffer).await?;
                    let packet = buffer.get(..length).unwrap_or_default();
                    if let Some((source, payload)) = udp_to(packet, self.takes, self.own) {
                        let payload_length = payload.len();
                        buffer.copy_within(payload, 0);
                        return Ok((payload_length, source));
                    }
                }
            }
        }
    }
}

impl Connection for TcpStream {
    fn max_segment(&self) -> Option<u16> {
        let segment =
            nix::sys::socket::getsockopt(self, nix::sys::socket::sockopt::TcpMaxSeg).ok()?;
        u16::try_from(segment).ok()
    }
}

impl Listener for TcpListen {
    type Stream = TcpStream;

    fn port(&self) -> u16 {
        self.port
    }

    async fn accept(&self) -> io::Result<TcpStream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }
}

#[cfg(test)]
mod tests;
