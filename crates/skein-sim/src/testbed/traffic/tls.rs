// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a `tcp_tls` flow's sessions run on (ADR-126): rustls, TLS 1.3 only, with rind's provider
//! passed to each configuration rather than installed for the process; a CA of the flow's own and
//! a certificate it issues for the server EUD's address, ECDSA P-256 keys from rind, made when the
//! flow opens, in memory only. The keys are throwaway test keys (ADR-126), not secrets: they
//! protect nothing and die with the run.
//!
//! Every session is a full handshake (RFC 9411 §4.3.1.3): the client keeps no session to resume,
//! and the server issues no ticket and keeps no session either.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyUsagePurpose, SanType,
    SerialNumber,
};
use rind_rcgen::KeyPair;
use rustls::client::Resumption;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::server::NoServerSessionStorage;
use rustls::{ClientConfig, RootCertStore, ServerConfig};
use thiserror::Error;

/// The CA's common name.
const CA_NAME: &str = "skein-sim flow CA";
/// The serial numbers of the CA's certificate and of the one it issues. rcgen picks none without
/// its own crypto backend.
const CA_SERIAL: u64 = 1;
const SERVER_SERIAL: u64 = 2;

/// A flow's two ends: the client's configuration, which trusts the flow's CA alone, and the
/// server's, with the certificate the CA issued for the server's address.
#[derive(Debug, Clone)]
pub(super) struct SessionTls {
    /// The client's.
    pub(super) client: Arc<ClientConfig>,
    /// The server's.
    pub(super) server: Arc<ServerConfig>,
    /// The name the client checks the server's certificate against: its address.
    pub(super) server_name: ServerName<'static>,
}

impl SessionTls {
    /// A CA, a certificate it issues for `server`, and the two ends' configurations.
    pub(super) fn for_server(server: Ipv4Addr) -> Result<Self, TlsSetupError> {
        let provider = Arc::new(rind_rustls::default_provider());
        let ca_key = KeyPair::generate().map_err(TlsSetupError::Certificate)?;
        let mut ca = CertificateParams::default();
        ca.distinguished_name.push(DnType::CommonName, CA_NAME);
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        ca.serial_number = Some(SerialNumber::from(CA_SERIAL));
        let ca_certificate = ca
            .self_signed(&ca_key)
            .map_err(TlsSetupError::Certificate)?;
        let issuer = Issuer::new(ca, &ca_key);

        let server_key = KeyPair::generate().map_err(TlsSetupError::Certificate)?;
        let mut leaf = CertificateParams::default();
        leaf.subject_alt_names = vec![SanType::IpAddress(IpAddr::V4(server))];
        leaf.serial_number = Some(SerialNumber::from(SERVER_SERIAL));
        let server_certificate = leaf
            .signed_by(&server_key, &issuer)
            .map_err(TlsSetupError::Certificate)?;

        let mut roots = RootCertStore::empty();
        roots
            .add(ca_certificate.der().clone())
            .map_err(TlsSetupError::Config)?;
        let client = client_config(&provider, roots)?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(server_key.serialize_der()));
        let server_config = server_config(&provider)?
            .with_single_cert(vec![server_certificate.der().clone()], key)
            .map_err(TlsSetupError::Config)?;
        let server_config = finish_server(server_config);
        Ok(Self {
            client: Arc::new(client),
            server: Arc::new(server_config),
            server_name: ServerName::IpAddress(IpAddr::V4(server).into()),
        })
    }
}

/// A client of TLS 1.3 alone that trusts `roots` and resumes no session.
fn client_config(
    provider: &Arc<CryptoProvider>,
    roots: RootCertStore,
) -> Result<ClientConfig, TlsSetupError> {
    let mut config = ClientConfig::builder_with_provider(Arc::clone(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(TlsSetupError::Config)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.resumption = Resumption::disabled();
    Ok(config)
}

/// A server of TLS 1.3 alone, without client certificates; its certificate comes next.
fn server_config(
    provider: &Arc<CryptoProvider>,
) -> Result<rustls::ConfigBuilder<ServerConfig, rustls::server::WantsServerCert>, TlsSetupError> {
    Ok(ServerConfig::builder_with_provider(Arc::clone(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(TlsSetupError::Config)?
        .with_no_client_auth())
}

/// `config`, issuing no ticket and keeping no session, so none is resumed.
fn finish_server(mut config: ServerConfig) -> ServerConfig {
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config
}

/// Why a flow's TLS could not be set up.
#[derive(Debug, Error)]
pub enum TlsSetupError {
    /// A key or certificate could not be made.
    #[error("making a key or certificate")]
    Certificate(#[source] rcgen::Error),
    /// rustls refused a configuration.
    #[error("configuring rustls")]
    Config(#[source] rustls::Error),
}

impl TlsSetupError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Certificate(_) => "tls-certificate",
            Self::Config(_) => "tls-config",
        }
    }
}

#[cfg(test)]
mod tests;
