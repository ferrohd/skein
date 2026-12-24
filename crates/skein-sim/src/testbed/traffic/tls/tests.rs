// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the sessions' TLS over an in-memory connection.

use rustls::{CertificateError, HandshakeKind, NamedGroup, ProtocolVersion};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, duplex};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use super::*;

const EUD_7: Ipv4Addr = Ipv4Addr::new(10, 73, 7, 100);

/// What a client of `client` got from a server of `server`: the handshake's kind, version and
/// group as the client saw them, and the server's answer; or the client's error.
async fn handshake(
    client: &SessionTls,
    server: &SessionTls,
) -> std::io::Result<(
    Option<HandshakeKind>,
    Option<ProtocolVersion>,
    Option<NamedGroup>,
    Vec<u8>,
)> {
    let (near, far) = duplex(1 << 16);
    let acceptor = TlsAcceptor::from(Arc::clone(&server.server));
    let serve = tokio::spawn(async move {
        let mut tls = acceptor.accept(far).await?;
        tls.write_all(b"answer").await?;
        tls.shutdown().await
    });
    let connector = TlsConnector::from(Arc::clone(&client.client));
    let mut tls = connector.connect(client.server_name.clone(), near).await?;
    let mut answer = Vec::new();
    tls.read_to_end(&mut answer).await?;
    serve.await.expect("served")?;
    let (_, connection) = tls.get_ref();
    Ok((
        connection.handshake_kind(),
        connection.protocol_version(),
        connection
            .negotiated_key_exchange_group()
            .map(rustls::crypto::SupportedKxGroup::name),
        answer,
    ))
}

#[tokio::test]
async fn every_session_is_a_full_tls_1_3_handshake_with_the_hybrid_group() {
    let tls = SessionTls::for_server(EUD_7).expect("set up");
    for session in 0..2 {
        let got = handshake(&tls, &tls).await.expect("handshake");
        assert_eq!(
            got,
            (
                Some(HandshakeKind::Full),
                Some(ProtocolVersion::TLSv1_3),
                Some(NamedGroup::X25519MLKEM768),
                b"answer".to_vec()
            ),
            "session {session}: no resumption, whatever came before"
        );
    }
}

/// The rustls error inside `error`, as tokio-rustls hands it over.
fn rustls_error(error: &std::io::Error) -> Option<&rustls::Error> {
    error.get_ref()?.downcast_ref::<rustls::Error>()
}

#[tokio::test]
async fn a_client_trusts_only_its_flows_ca() {
    let mine = SessionTls::for_server(EUD_7).expect("set up");
    let other = SessionTls::for_server(EUD_7).expect("set up");
    let refused = handshake(&other, &mine)
        .await
        .expect_err("another CA's server");
    // Every flow's CA has the one name: the client finds its own CA as the issuer, whose
    // signature the certificate does not carry.
    assert!(
        matches!(
            rustls_error(&refused),
            Some(rustls::Error::InvalidCertificate(
                CertificateError::BadSignature
            ))
        ),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_server_is_checked_against_its_address() {
    let mut tls = SessionTls::for_server(EUD_7).expect("set up");
    tls.server_name = ServerName::IpAddress(IpAddr::V4(Ipv4Addr::new(10, 73, 4, 100)).into());
    let refused = handshake(&tls, &tls).await.expect_err("another address");
    assert!(
        matches!(
            rustls_error(&refused),
            Some(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForNameContext { .. } | CertificateError::NotValidForName
            ))
        ),
        "{refused:?}"
    );
}
