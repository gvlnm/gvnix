//! A minimal HTTP/1.1 exchange over a stream the caller connected (one request per
//! connection): enough for S3, MQTT over TLS and gvnix's `curl`. TLS by rustls with the
//! system's roots, a private CA, or (`curl -k`) no verification.

pub mod url;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

/// Opens a TCP connection to `host:port` for the client. The caller decides whether it is
/// allowed (gvnix's `net.connect` policy, audited) and how it resolves the name.
pub type Connector = Arc<dyn Fn(&str, u16) -> io::Result<TcpStream> + Send + Sync>;

pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Where requests go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    /// `https://host[:port]` or `http://host[:port]` (no path).
    pub fn parse(url: &str) -> Result<Self, String> {
        let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(format!(
                "endpoint {url}: must start with https:// or http://"
            ));
        };
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() || rest.contains('/') || rest.contains('@') {
            return Err(format!(
                "endpoint {url}: want scheme://host[:port], no path or user"
            ));
        }
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => match p.parse::<u16>() {
                Ok(p) => (h.to_string(), p),
                Err(_) => return Err(format!("endpoint {url}: bad port")),
            },
            _ => (rest.to_string(), if https { 443 } else { 80 }),
        };
        Ok(Self { https, host, port })
    }

    /// The `Host` header for `host` on this endpoint's port.
    pub fn host_header(&self, host: &str) -> String {
        let default = if self.https { 443 } else { 80 };
        if self.port == default {
            host.to_string()
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

#[cfg(any(target_os = "linux", all(target_os = "macos", feature = "desktop")))]
fn tls_config() -> io::Result<Arc<rustls::ClientConfig>> {
    use std::sync::OnceLock;
    static CFG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CFG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        for c in system_roots() {
            let _ = roots.add(c);
        }
        if roots.is_empty() {
            return Err("no CA certificates found (set SSL_CERT_FILE or SSL_CERT_DIR)".into());
        }
        // ring, as liburlx (vendor/urlx): no cmake or Go needed to build. rustls 0.23.48
        // deprecated it for lacking post-quantum key exchange; aws-lc-rs has it (a later
        // choice, with curl's TLS, after the 0.1 preview).
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map(|b| Arc::new(b.with_root_certificates(roots).with_no_client_auth()))
            .map_err(|e| format!("TLS setup: {e}"))
    })
    .clone()
    .map_err(io::Error::other)
}

/// Windows checks the certificate itself.
#[cfg(all(windows, feature = "desktop"))]
fn tls_config() -> io::Result<Arc<rustls::ClientConfig>> {
    checked::config(checked::By::Windows)
}

/// The system's trusted roots. Linux: rustls-native-certs (honours SSL_CERT_FILE and
/// SSL_CERT_DIR).
#[cfg(target_os = "linux")]
fn system_roots() -> Vec<rustls::pki_types::CertificateDer<'static>> {
    rustls_native_certs::load_native_certs().certs
}

/// macOS: `SSL_CERT_FILE`, else `/etc/ssl/cert.pem`, the roots macOS ships as a file (128 on
/// a Mac, macOS 27) and updates with the system. Not the Keychain: rustls-native-certs reads it
/// through the Security framework, which the zig cross-build cannot link; a CA added only to
/// the Keychain is not trusted (LIMITATIONS §13; an endpoint's `ca=` still works).
#[cfg(all(target_os = "macos", feature = "desktop"))]
fn system_roots() -> Vec<rustls::pki_types::CertificateDer<'static>> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    let file = std::env::var_os("SSL_CERT_FILE").unwrap_or_else(|| "/etc/ssl/cert.pem".into());
    std::fs::read(file)
        .map(|pem| {
            CertificateDer::pem_slice_iter(&pem)
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default()
}

/// Connects to `connect_host` (the endpoint or the bucket's virtual host) on the endpoint's
/// port, with TLS for https (SNI and the certificate checked against that name). `ca`: PEM
/// certificates to trust for this endpoint **instead of** the system's roots (a private CA).
pub fn open(
    ep: &Endpoint,
    connect_host: &str,
    connector: &Connector,
    ca: Option<&[u8]>,
) -> io::Result<Box<dyn Stream>> {
    let tcp = connector(connect_host, ep.port)?;
    let _ = tcp.set_nodelay(true);
    if !ep.https {
        return Ok(Box::new(tcp));
    }
    tls(tcp, connect_host, ca)
}

/// A client configuration trusting only the certificates in `pem` (api-0.125+, `ca=`).
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
pub fn tls_config_for(pem: &[u8]) -> io::Result<Arc<rustls::ClientConfig>> {
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_slice_iter(pem) {
        let c =
            c.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("CA file: {e:?}")))?;
        roots
            .add(c)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("CA file: {e}")))?;
    }
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "CA file: no PEM certificate in it",
        ));
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map(|b| Arc::new(b.with_root_certificates(roots).with_no_client_auth()))
        .map_err(|e| io::Error::other(format!("TLS setup: {e}")))
}

fn tls(tcp: TcpStream, connect_host: &str, ca: Option<&[u8]>) -> io::Result<Box<dyn Stream>> {
    tls_over(tcp, connect_host, ca.map_or(Trust::System, Trust::Ca))
}

/// Which certificates a TLS connection trusts.
#[derive(Clone, Copy, Debug)]
pub enum Trust<'a> {
    /// The system's roots (`SSL_CERT_FILE`, `SSL_CERT_DIR` honoured, except on Windows).
    System,
    /// Only the PEM certificates given (a private CA; `curl --cacert`).
    Ca(&'a [u8]),
    /// None: any certificate for any name is accepted (`curl -k`). The connection is still
    /// encrypted, but not authenticated.
    Insecure,
}

/// TLS over a connected stream, `server` used for SNI and (unless [`Trust::Insecure`]) the
/// certificate's name. The handshake happens on the first read or write.
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
pub fn tls_over(tcp: TcpStream, server: &str, trust: Trust) -> io::Result<Box<dyn Stream>> {
    let name = rustls::pki_types::ServerName::try_from(
        server
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string(),
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("{server}: {e}")))?;
    let cfg = match trust {
        Trust::System => tls_config()?,
        Trust::Ca(pem) => tls_config_for(pem)?,
        Trust::Insecure => checked::config(checked::By::Nobody)?,
    };
    let conn = rustls::ClientConnection::new(cfg, name).map_err(io::Error::other)?;
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
pub fn tls_over(_tcp: TcpStream, server: &str, _trust: Trust) -> io::Result<Box<dyn Stream>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "https://{server}: TLS is not built in on this platform (on macOS and Windows a build with `--features desktop` has it)"
        ),
    ))
}

/// The certificate checked by no one (`curl -k`), or by Windows. Both still check the handshake's
/// signatures with the provider's algorithms (so the peer holds the key it presented).
#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod checked {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme};
    use std::io;
    use std::sync::Arc;

    #[derive(Clone, Copy, Debug)]
    pub(super) enum By {
        Nobody,
        #[cfg(windows)]
        Windows,
    }

    #[derive(Debug)]
    struct Verifier(Arc<CryptoProvider>, By);

    /// The usual answers of Windows in the words that Linux has.
    #[cfg(windows)]
    fn refused(e: io::Error) -> rustls::Error {
        use rustls::CertificateError::{Expired, Revoked, UnknownIssuer};
        match e.raw_os_error().map(i32::cast_unsigned) {
            Some(0x800B_0101) => Expired.into(),
            Some(0x8009_2010) => Revoked.into(),
            Some(0x800B_0109 | 0x800B_010A) => UnknownIssuer.into(),
            _ => rustls::Error::General(format!("the certificate is refused: {e}")),
        }
    }

    impl ServerCertVerifier for Verifier {
        fn verify_server_cert(
            &self,
            cert: &CertificateDer<'_>,
            others: &[CertificateDer<'_>],
            name: &ServerName<'_>,
            ocsp: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            match self.1 {
                By::Nobody => {
                    let _ = (cert, others, name, ocsp);
                }
                #[cfg(windows)]
                By::Windows => {
                    let parsed = rustls::server::ParsedCertificate::try_from(cert)?;
                    rustls::client::verify_server_name(&parsed, name)?;
                    let others: Vec<&[u8]> = others.iter().map(|c| c.as_ref()).collect();
                    gvnix_sys::check_server(cert, &others, ocsp).map_err(refused)?;
                }
            }
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            m: &[u8],
            c: &CertificateDer<'_>,
            d: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn verify_tls13_signature(
            &self,
            m: &[u8],
            c: &CertificateDer<'_>,
            d: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }

    pub(super) fn config(by: By) -> io::Result<Arc<rustls::ClientConfig>> {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map(|b| {
                Arc::new(
                    b.dangerous()
                        .with_custom_certificate_verifier(Arc::new(Verifier(provider, by)))
                        .with_no_client_auth(),
                )
            })
            .map_err(|e| io::Error::other(format!("TLS setup: {e}")))
    }
}

/// A response: status, headers (names lower-case) and the body as a stream.
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// The status line and headers as received, with the empty line that ends them
    /// (`curl -i`, `-v`).
    pub head: Vec<u8>,
    pub body: Body,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The whole body, at most `cap` bytes (error documents, XML answers).
    pub fn text(mut self, cap: u64) -> io::Result<String> {
        let mut v = Vec::new();
        (&mut self.body).take(cap).read_to_end(&mut v)?;
        Ok(String::from_utf8_lossy(&v).into_owned())
    }
}

enum Mode {
    Len(u64),
    Chunked { left: u64, done: bool },
    Eof,
}

/// A response body: by `Content-Length`, chunked, or to the end of the connection.
pub struct Body {
    r: BufReader<Box<dyn Stream>>,
    mode: Mode,
}

impl Body {
    /// Whether the body was read to its declared end (not cut short).
    pub fn complete(&self) -> bool {
        matches!(self.mode, Mode::Len(0) | Mode::Chunked { done: true, .. })
    }
}

fn read_line(r: &mut impl BufRead) -> io::Result<String> {
    let mut l = String::new();
    if r.read_line(&mut l)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "connection closed",
        ));
    }
    Ok(l.trim_end_matches(['\r', '\n']).to_string())
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.mode {
            Mode::Eof => self.r.read(buf),
            Mode::Len(left) => {
                if *left == 0 || buf.is_empty() {
                    return Ok(0);
                }
                let want = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                let n = self.r.read(&mut buf[..want])?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "connection closed before the end of the body",
                    ));
                }
                *left -= n as u64;
                Ok(n)
            }
            Mode::Chunked { left, done } => {
                if *done || buf.is_empty() {
                    return Ok(0);
                }
                if *left == 0 {
                    let line = read_line(&mut self.r)?;
                    let size = line.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size, 16).map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "bad chunk size")
                    })?;
                    if size == 0 {
                        // trailers, then the empty line
                        while !read_line(&mut self.r)?.is_empty() {}
                        *done = true;
                        return Ok(0);
                    }
                    *left = size;
                }
                let want = buf.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
                let n = self.r.read(&mut buf[..want])?;
                if n == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "connection closed inside a chunk",
                    ));
                }
                *left -= n as u64;
                if *left == 0 {
                    // the CRLF after the chunk
                    let _ = read_line(&mut self.r)?;
                }
                Ok(n)
            }
        }
    }
}

/// Sends one request and reads the response head. `target` is the encoded path with its
/// query; `headers` are sent as given (plus `Content-Length` and `Connection: close`).
pub fn exchange(
    mut s: Box<dyn Stream>,
    method: &str,
    target: &str,
    headers: &[(String, String)],
    body: &[u8],
) -> io::Result<Response> {
    let mut head = format!("{method} {target} HTTP/1.1\r\n");
    for (k, v) in headers {
        if v.contains(['\r', '\n']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a header with a line break",
            ));
        }
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    // no `Content-Length: 0` on a request without a body (curl's GET, HEAD, DELETE); a PUT
    // or POST of nothing still says 0 (an empty S3 object)
    if !body.is_empty() || matches!(method, "POST" | "PUT" | "PATCH") {
        head.push_str(&format!("content-length: {}\r\n", body.len()));
    }
    head.push_str("connection: close\r\n\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    let mut r = BufReader::with_capacity(64 * 1024, s);
    let mut raw = Vec::new();
    loop {
        let before = raw.len();
        let n = r.read_until(b'\n', &mut raw)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed before the response",
            ));
        }
        if raw.len() > 64 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "response head too long",
            ));
        }
        if raw[before..] == *b"\r\n" || raw[before..] == *b"\n" {
            break;
        }
    }
    let mut hs = [httparse::EMPTY_HEADER; 64];
    let mut resp = httparse::Response::new(&mut hs);
    match resp.parse(&raw) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bad response head",
            ));
        }
    }
    let status = resp.code.unwrap_or(0);
    let headers: Vec<(String, String)> = resp
        .headers
        .iter()
        .map(|h| {
            (
                h.name.to_ascii_lowercase(),
                String::from_utf8_lossy(h.value).trim().to_string(),
            )
        })
        .collect();
    let get = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.as_str())
    };
    let mode = if method == "HEAD" || status == 204 || status == 304 {
        Mode::Len(0)
    } else if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        Mode::Chunked {
            left: 0,
            done: false,
        }
    } else if let Some(n) = get("content-length").and_then(|v| v.parse::<u64>().ok()) {
        Mode::Len(n)
    } else {
        Mode::Eof
    };
    Ok(Response {
        status,
        headers,
        head: raw,
        body: Body { r, mode },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        let e = Endpoint::parse("https://s3.eu-central-1.amazonaws.com").unwrap();
        assert_eq!(
            (e.https, e.host.as_str(), e.port),
            (true, "s3.eu-central-1.amazonaws.com", 443)
        );
        let e = Endpoint::parse("http://minio.lan:9000/").unwrap();
        assert_eq!(
            (e.https, e.host.as_str(), e.port),
            (false, "minio.lan", 9000)
        );
        assert_eq!(e.host_header("minio.lan"), "minio.lan:9000");
        let e = Endpoint::parse("http://[::1]:9000").unwrap();
        assert_eq!((e.host.as_str(), e.port), ("[::1]", 9000));
        assert!(Endpoint::parse("ftp://x").is_err());
        assert!(Endpoint::parse("https://u@x").is_err());
        assert!(Endpoint::parse("https://x/path").is_err());
    }
}
