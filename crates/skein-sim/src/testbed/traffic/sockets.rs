// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The flows' sockets in the run's namespaces (ADR-110). A socket stays in the namespace it was
//! made in, so a thread made for it enters the namespace through its file under `/run/netns`, as
//! `ip netns exec` does, makes and binds the socket, and ends (`netns.rs`: a runtime's thread must
//! not change namespace). The socket then joins the runtime that asked for it. A TCP connection's
//! socket is bound there to its source address, and connects from the runtime, so the flow's
//! timeout applies to it.

use std::fs::File;
use std::io;
use std::net::{SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};

use nix::sched::{CloneFlags, setns};
use tokio::net::{TcpListener, TcpSocket, TcpStream, UdpSocket};

use super::Endpoint;
use crate::testbed::netns::on_own_thread;
use crate::testbed::ports::{Datagram, Listener, PortError, Sockets};

/// Sockets in the named namespaces under a directory, `/run/netns` on simhost.
#[derive(Debug, Clone)]
pub struct NetnsSockets {
    dir: PathBuf,
}

impl NetnsSockets {
    /// Sockets in the namespaces under `dir`.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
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
        let netns = at.netns();
        let path = self.dir.join(netns.to_string());
        let entered = move |source| PortError::Enter { netns, source };
        on_own_thread(format!("netns {netns}"), move || {
            let file = File::open(&path).map_err(entered)?;
            setns(&file, CloneFlags::CLONE_NEWNET).map_err(|errno| entered(errno.into()))?;
            make().map_err(|e| PortError::FlowSocket(at, e))
        })
        .await
    }
}

/// A UDP socket of [`NetnsSockets`].
#[derive(Debug)]
pub struct UdpDatagram {
    socket: UdpSocket,
    port: u16,
}

/// A TCP listener of [`NetnsSockets`].
#[derive(Debug)]
pub struct TcpListen {
    listener: TcpListener,
    port: u16,
}

impl Sockets for NetnsSockets {
    type Datagram = UdpDatagram;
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
        let bound = |e| PortError::FlowSocket(at, e);
        let port = socket.local_addr().map_err(bound)?.port();
        let socket = UdpSocket::from_std(socket).map_err(bound)?;
        Ok(UdpDatagram { socket, port })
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
            .in_netns(from, move || {
                let socket = TcpSocket::new_v4()?;
                socket.bind(SocketAddr::from((from.address(), 0)))?;
                Ok(socket)
            })
            .await
            .map_err(io::Error::other)?;
        socket.connect(to.into()).await
    }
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

impl Listener for TcpListen {
    type Stream = TcpStream;

    fn port(&self) -> u16 {
        self.port
    }

    async fn accept(&self) -> io::Result<TcpStream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }
}
