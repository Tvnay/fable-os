//! Who this computer is, and the encrypted connections. Certificates are signed by the devices themselves: the first time, the code on
//! both screens proves them, after that only the very same certificate counts.
use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::{
    ClientConfig, ClientConnection, Connection, DigitallySignedStruct, DistinguishedName, Error, ServerConfig, ServerConnection, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, ring, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    server::{ParsedCertificate, danger::{ClientCertVerified, ClientCertVerifier}},
};
use sha2::{Digest, Sha256};
use std::{io::{self, Read, Write}, net::TcpStream, sync::Arc, time::Duration};

pub fn other(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::other(e)
}

/// A new id with its key and certificate.
pub fn create() -> io::Result<(String, Vec<u8>, Vec<u8>)> {
    let mut b = [0; 16];
    getrandom::fill(&mut b).map_err(|e| other(e.to_string()))?;
    let id = b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let key = KeyPair::generate().map_err(other)?;
    let mut p = CertificateParams::default();
    p.distinguished_name = rcgen::DistinguishedName::new();
    p.distinguished_name.push(DnType::CommonName, id.as_str());
    p.distinguished_name.push(DnType::OrganizationName, "KDE");
    p.distinguished_name.push(DnType::OrganizationalUnitName, "KDE Connect");
    // Phones with a wrong clock would refuse a certificate that starts today.
    p.not_before = rcgen::date_time_ymd(2020, 1, 1);
    p.not_after = rcgen::date_time_ymd(2099, 1, 1);
    let cert = p.self_signed(&key).map_err(other)?;
    Ok((id, key.serialize_der(), cert.der().to_vec()))
}

/// Whether every name in the certificate is this id.
pub fn named(cert: &[u8], id: &str) -> bool {
    let mut names = cert.windows(5).enumerate().filter(|(_, w)| *w == [6, 3, 0x55, 4, 3]).peekable();
    names.peek().is_some() && names.all(|(at, _)| cert.get(at + 6).is_some_and(|n| *n as usize == id.len()) && cert[at + 7..].starts_with(id.as_bytes()))
}

fn public(cert: &[u8]) -> io::Result<Vec<u8>> {
    let cert = CertificateDer::from(cert);
    Ok(ParsedCertificate::try_from(&cert).map_err(other)?.subject_public_key_info().to_vec())
}

/// What both screens show while pairing.
pub fn code(ours: &[u8], theirs: &[u8], time: i64) -> io::Result<String> {
    let mut keys = [public(ours)?, public(theirs)?];
    keys.sort();
    let h = Sha256::new().chain_update(&keys[1]).chain_update(&keys[0]).chain_update(time.to_string()).finalize();
    Ok(h[..4].iter().map(|b| format!("{b:02X}")).collect())
}

/// Lets any certificate in, but only from someone who has its key. `Stream::open` then compares it.
#[derive(Debug)]
struct Any(CryptoProvider);

impl ServerCertVerifier for Any {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

impl ClientCertVerifier for Any {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: UnixTime) -> Result<ClientCertVerified, Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub struct Keys {
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
}

impl Keys {
    // "Deprecated" because it lacks key exchanges that phones do not have either; the other provider needs a C library.
    #[allow(deprecated)]
    pub fn new(key: &[u8], cert: &[u8]) -> io::Result<Self> {
        let provider = Arc::new(ring::default_provider());
        let any = Arc::new(Any(ring::default_provider()));
        let chain = vec![CertificateDer::from(cert.to_vec())];
        let key = || PrivatePkcs8KeyDer::from(key.to_vec()).into();
        let mut server = ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(other)?.with_client_cert_verifier(any.clone()).with_single_cert(chain.clone(), key()).map_err(other)?;
        server.send_tls13_tickets = 0;
        let mut client = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(other)?.dangerous().with_custom_certificate_verifier(any).with_client_auth_cert(chain, key()).map_err(other)?;
        client.resumption = rustls::client::Resumption::disabled();
        Ok(Self { server: server.into(), client: client.into() })
    }
}

pub struct Stream {
    pub conn: Connection,
    pub sock: TcpStream,
    pub cert: Vec<u8>,
}

impl Stream {
    /// Encrypts the connection. With `pinned`, only for the owner of that certificate.
    pub fn open(keys: &Keys, mut sock: TcpStream, server: bool, pinned: Option<&[u8]>) -> io::Result<Self> {
        sock.set_read_timeout(Some(Duration::from_secs(10)))?;
        sock.set_write_timeout(Some(Duration::from_secs(10)))?;
        sock.set_nodelay(true)?;
        let mut conn: Connection = if server {
            ServerConnection::new(keys.server.clone()).map_err(other)?.into()
        } else {
            ClientConnection::new(keys.client.clone(), ServerName::IpAddress(sock.peer_addr()?.ip().into())).map_err(other)?.into()
        };
        while conn.is_handshaking() {
            if conn.complete_io(&mut sock)?.0 == 0 && conn.is_handshaking() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        let cert = conn.peer_certificates().and_then(|c| c.first()).ok_or_else(|| other("it has no certificate"))?.to_vec();
        if pinned.is_some_and(|p| p != cert) {
            return Err(other("this is not the device that was paired"));
        }
        Ok(Self { conn, sock, cert })
    }
}
impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match &mut self.conn {
            Connection::Client(c) => rustls::Stream::new(c, &mut self.sock).read(b),
            Connection::Server(c) => rustls::Stream::new(c, &mut self.sock).read(b),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match &mut self.conn {
            Connection::Client(c) => rustls::Stream::new(c, &mut self.sock).write(b),
            Connection::Server(c) => rustls::Stream::new(c, &mut self.sock).write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match &mut self.conn {
            Connection::Client(c) => rustls::Stream::new(c, &mut self.sock).flush(),
            Connection::Server(c) => rustls::Stream::new(c, &mut self.sock).flush(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn only_the_paired_device_gets_in() {
        let (a, b, c) = (create().unwrap(), create().unwrap(), create().unwrap());
        assert!(named(&a.2, &a.0) && !named(&a.2, &b.0) && !named(b"no name", &a.0));
        let try_it = |pin_a: Vec<u8>, pin_b: Vec<u8>| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let at = l.local_addr().unwrap();
            let ka = Keys::new(&a.1, &a.2).unwrap();
            let t = std::thread::spawn(move || {
                let mut s = Stream::open(&ka, TcpStream::connect(at).unwrap(), true, Some(&pin_b))?;
                s.write_all(b"hi")
            });
            let mut s = Stream::open(&Keys::new(&b.1, &b.2).unwrap(), l.accept().unwrap().0, false, Some(&pin_a)).and_then(|mut s| {
                let mut got = [0; 2];
                s.read_exact(&mut got).map(|_| got)
            });
            if t.join().unwrap().is_err() {
                s = Err(other("refused"));
            }
            s.is_ok_and(|g| &g == b"hi")
        };
        assert!(try_it(a.2.clone(), b.2.clone()));
        assert!(!try_it(c.2.clone(), b.2.clone()));
        assert!(!try_it(a.2.clone(), c.2.clone()));
    }

    #[test]
    fn both_screens_show_the_same_code() {
        let (a, b) = (create().unwrap(), create().unwrap());
        let code_a = code(&a.2, &b.2, 5).unwrap();
        assert_eq!(code_a.len(), 8);
        assert_eq!(code_a, code(&b.2, &a.2, 5).unwrap());
        assert_ne!(code_a, code(&b.2, &a.2, 6).unwrap());
        // The whole key with its kind, as KDE Connect counts it.
        assert_eq!(public(&a.2).unwrap(), KeyPair::try_from(a.1).unwrap().public_key_der());
    }
}
