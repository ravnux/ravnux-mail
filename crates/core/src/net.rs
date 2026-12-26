//! Encrypted connections, used for receiving and for sending.

use crate::{t, Res};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub type Stream = StreamOwned<ClientConnection, TcpStream>;

pub fn unclear() -> String {
    t("Der Server hat eine unverständliche Antwort geschickt.", "The server sent an answer that makes no sense.").into()
}

pub fn net(e: std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        WouldBlock | TimedOut => t("Der Server antwortet nicht.", "The server does not respond.").into(),
        _ => format!("{} {e}", t("Verbindungsfehler:", "Connection error:")),
    }
}

fn tls() -> Res<Arc<ClientConfig>> {
    static CONF: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(c) = CONF.get() {
        return Ok(c.clone());
    }
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if roots.is_empty() {
        return Err(t("Auf diesem System fehlen die Zertifikate (Paket ca-certificates).", "This system has no certificates (package ca-certificates).").into());
    }
    let c = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?.with_root_certificates(roots).with_no_client_auth();
    Ok(CONF.get_or_init(|| Arc::new(c)).clone())
}

/// What the lock on a connection consists of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Security {
    pub version: String,
    /// The key exchange also resists quantum computers.
    pub quantum: bool,
}

/// Plain connection. Nothing secret may be sent before `secure`.
pub fn tcp(host: &str, port: u16) -> Res<TcpStream> {
    let all = (host, port).to_socket_addrs().map_err(|_| format!("{} {host}", t("Server nicht gefunden:", "Server not found:")))?;
    for a in all.take(6) {
        if let Ok(s) = TcpStream::connect_timeout(&a, Duration::from_secs(8)) {
            let _ = s.set_read_timeout(Some(Duration::from_secs(40)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(40)));
            return Ok(s);
        }
    }
    Err(format!("{} {host}", t("Server nicht erreichbar:", "Server cannot be reached:")))
}

/// Starts TLS and checks the certificate against the host name.
pub fn secure(host: &str, sock: TcpStream) -> Res<(Stream, Security)> {
    let name = ServerName::try_from(host.to_owned()).map_err(|_| t("Der Servername ist ungültig.", "The server name is not valid.").to_owned())?;
    let mut s = StreamOwned::new(ClientConnection::new(tls()?, name).map_err(|e| e.to_string())?, sock);
    while s.conn.is_handshaking() {
        if let Err(e) = s.conn.complete_io(&mut s.sock) {
            return Err(match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
                Some(rustls::Error::InvalidCertificate(_)) => format!("{} {host}", t("Verbindung abgebrochen, das Zertifikat passt nicht:", "Connection stopped, the certificate is not valid:")),
                _ => net(e),
            });
        }
    }
    let version = match s.conn.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => "TLS 1.3",
        Some(rustls::ProtocolVersion::TLSv1_2) => "TLS 1.2",
        _ => "TLS",
    };
    let quantum = s.conn.negotiated_key_exchange_group().is_some_and(|g| format!("{:?}", g.name()).contains("MLKEM"));
    Ok((s, Security { version: version.into(), quantum }))
}
