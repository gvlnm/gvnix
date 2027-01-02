//! An in-process fake S3 for tests (feature `fake`): path-style and virtual-hosted
//! requests, GET with ranges and If-Match, PUT, the multipart calls. Every request's
//! signature is checked against the one access key it knows. Faults can be injected.

use crate::sign;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub const ACCESS_KEY: &str = "AKIAFAKEFAKEFAKE";
pub const SECRET_KEY: &str = "fake/secret/key/0123456789";
pub const REGION: &str = "us-east-1";
/// The test-only CA that signed the TLS fake's certificate (its key was deleted).
pub const TEST_CA: &[u8] = include_bytes!("testdata/test-ca.pem");

/// Faults the next requests meet.
#[derive(Default, Debug)]
pub struct Faults {
    /// The next GET (of any object) sends this many body bytes, then closes.
    pub cut_get_after: Option<usize>,
    /// The next N UploadPart calls answer 500.
    pub fail_parts: u32,
    /// The next CompleteMultipartUpload answers 200 with an error document.
    pub complete_error: bool,
    /// Replace an object's content (as another writer would) after the next cut GET.
    pub replace_after_cut: Option<Vec<u8>>,
}

/// bucket, key, and the parts so far by number
pub type Upload = (String, String, BTreeMap<u32, Vec<u8>>);

#[derive(Default)]
pub struct State {
    pub objects: BTreeMap<(String, String), (Vec<u8>, String)>,
    /// upload id → (bucket, key, parts)
    pub uploads: HashMap<String, Upload>,
    pub aborted: Vec<String>,
    /// Every request: method, path with query.
    pub log: Vec<String>,
    pub faults: Faults,
    next: u64,
}

pub struct FakeS3 {
    pub addr: std::net::SocketAddr,
    pub state: Arc<Mutex<State>>,
}

impl FakeS3 {
    pub fn start() -> std::io::Result<Self> {
        Self::start_with(None)
    }

    /// The fake over TLS (`https://localhost:PORT`), with the test-only certificate for
    /// `localhost` and 127.0.0.1 signed by [`TEST_CA`].
    #[cfg(target_os = "linux")]
    pub fn start_tls() -> std::io::Result<Self> {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
        let certs: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(include_bytes!("testdata/test-server.pem"))
                .collect::<Result<_, _>>()
                .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        let key = PrivateKeyDer::from_pem_slice(include_bytes!("testdata/test-server-key.pem"))
            .map_err(|e| std::io::Error::other(format!("{e:?}")))?;
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(std::io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(std::io::Error::other)?;
        Self::start_with(Some(Arc::new(cfg)))
    }

    #[cfg(target_os = "linux")]
    fn start_with(tls: Option<Arc<rustls::ServerConfig>>) -> std::io::Result<Self> {
        Self::listen(move |c, st| match &tls {
            Some(cfg) => {
                if let Ok(conn) = rustls::ServerConnection::new(cfg.clone()) {
                    let _ = serve(rustls::StreamOwned::new(conn, c), st);
                }
            }
            None => {
                let _ = serve(c, st);
            }
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn start_with(_tls: Option<()>) -> std::io::Result<Self> {
        Self::listen(|c, st| {
            let _ = serve(c, st);
        })
    }

    fn listen(
        handle: impl Fn(TcpStream, &Mutex<State>) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let handle = Arc::new(handle);
        let l = TcpListener::bind("127.0.0.1:0")?;
        let addr = l.local_addr()?;
        let state = Arc::new(Mutex::new(State::default()));
        let st = state.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let st = st.clone();
                let h = handle.clone();
                std::thread::spawn(move || h(c, &st));
            }
        });
        Ok(Self { addr, state })
    }

    pub fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    /// The TLS fake's endpoint (the certificate names `localhost` and 127.0.0.1).
    pub fn https_endpoint(&self) -> String {
        format!("https://localhost:{}", self.addr.port())
    }

    pub fn put_object(&self, bucket: &str, key: &str, data: &[u8]) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let etag = format!("\"{}\"", &sign::sha256_hex(data)[..32]);
        s.objects
            .insert((bucket.into(), key.into()), (data.to_vec(), etag));
    }

    pub fn object(&self, bucket: &str, key: &str) -> Option<Vec<u8>> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.objects
            .get(&(bucket.to_string(), key.to_string()))
            .map(|(d, _)| d.clone())
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut s)
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            o.push(v);
            i += 3;
            continue;
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn respond(c: &mut dyn Write, status: u16, headers: &[(&str, String)], body: &[u8]) {
    let mut h = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\n", body.len());
    for (k, v) in headers {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    let _ = c.write_all(h.as_bytes());
    let _ = c.write_all(body);
}

fn error(c: &mut dyn Write, status: u16, code: &str) {
    let body = format!("<Error><Code>{code}</Code><Message>fake: {code}</Message></Error>");
    respond(c, status, &[], body.as_bytes());
}

fn serve<S: Read + Write>(c: S, st: &Mutex<State>) -> std::io::Result<()> {
    let mut r = BufReader::new(c);
    let mut raw = Vec::new();
    loop {
        let b = raw.len();
        if r.read_until(b'\n', &mut raw)? == 0 {
            return Ok(());
        }
        if raw[b..] == *b"\r\n" {
            break;
        }
    }
    let mut hs = [httparse::EMPTY_HEADER; 64];
    let mut req = httparse::Request::new(&mut hs);
    if !matches!(req.parse(&raw), Ok(httparse::Status::Complete(_))) {
        error(r.get_mut(), 400, "BadRequest");
        return Ok(());
    }
    let method = req.method.unwrap_or("").to_string();
    let target = req.path.unwrap_or("/").to_string();
    let headers: Vec<(String, String)> = req
        .headers
        .iter()
        .map(|h| {
            (
                h.name.to_ascii_lowercase(),
                String::from_utf8_lossy(h.value).trim().to_string(),
            )
        })
        .collect();
    let get = |n: &str| headers.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let len: usize = get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    // one request per connection: what the reader buffered beyond the body is nothing
    let mut c = r.into_inner();

    let (path, qs) = target.split_once('?').unwrap_or((&target, ""));
    let query: Vec<(String, String)> = qs
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (pct_decode(k), pct_decode(v))
        })
        .collect();
    let q = |n: &str| query.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    st.lock()
        .unwrap_or_else(|e| e.into_inner())
        .log
        .push(format!("{method} {target}"));

    // the signature: recomputed over the headers the client says it signed
    let Some(auth) = get("authorization") else {
        error(&mut c, 403, "AccessDenied");
        return Ok(());
    };
    let signed_names: Vec<String> = auth
        .split("SignedHeaders=")
        .nth(1)
        .and_then(|s| s.split(',').next())
        .map(|s| s.split(';').map(str::to_string).collect())
        .unwrap_or_default();
    let signed: Vec<(String, String)> = signed_names
        .iter()
        .filter_map(|n| get(n).map(|v| (n.clone(), v)))
        .collect();
    let date = get("x-amz-date").unwrap_or_default();
    let payload = get("x-amz-content-sha256").unwrap_or_default();
    if payload != sign::sha256_hex(&body)
        || !signed_names.iter().any(|n| n == "host")
        || signed.len() != signed_names.len()
    {
        error(&mut c, 400, "XAmzContentSHA256Mismatch");
        return Ok(());
    }
    let want = sign::authorization(
        &sign::Request {
            method: &method,
            path,
            query: &query,
            headers: &signed,
            payload_sha256: &payload,
        },
        ACCESS_KEY,
        SECRET_KEY,
        REGION,
        &date,
    );
    if want != auth {
        error(&mut c, 403, "SignatureDoesNotMatch");
        return Ok(());
    }

    // bucket from the virtual host, else the first path segment
    let host = get("host").unwrap_or_default();
    let host = host.split(':').next().unwrap_or("");
    let (bucket, key) = match host.strip_suffix(".127.0.0.1") {
        Some(b) => (b.to_string(), path.trim_start_matches('/').to_string()),
        None => {
            let p = path.trim_start_matches('/');
            let (b, k) = p.split_once('/').unwrap_or((p, ""));
            (b.to_string(), k.to_string())
        }
    };
    let key = pct_decode(&key);
    let id = (bucket.clone(), key.clone());
    let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
    match method.as_str() {
        "GET" if key.is_empty() && q("list-type").as_deref() == Some("2") => {
            // pages of three, so that every test of a listing has several
            let prefix = q("prefix").unwrap_or_default();
            let after = q("continuation-token").unwrap_or_default();
            let mut keys: Vec<(String, usize, String)> = s
                .objects
                .iter()
                .filter(|((b, k), _)| *b == bucket && k.starts_with(&prefix) && *k > after)
                .map(|((_, k), (d, e))| (k.clone(), d.len(), e.clone()))
                .collect();
            drop(s);
            keys.sort();
            let more = keys.len() > 3;
            keys.truncate(3);
            let mut x = format!(
                "<?xml version=\"1.0\"?><ListBucketResult><EncodingType>url</EncodingType>\
                 <IsTruncated>{more}</IsTruncated>"
            );
            if more && let Some((k, ..)) = keys.last() {
                x.push_str(&format!(
                    "<NextContinuationToken>{}</NextContinuationToken>",
                    k.replace('&', "&amp;")
                ));
            }
            for (k, n, e) in keys {
                let k = sign::uri_encode(&k, true).replace("%20", "+");
                let e = e.replace('"', "&quot;");
                x.push_str(&format!(
                    "<Contents><Key>{k}</Key><ETag>{e}</ETag><Size>{n}</Size></Contents>"
                ));
            }
            x.push_str("</ListBucketResult>");
            let _ = write!(
                c,
                "HTTP/1.1 200 X\r\ncontent-length: {}\r\n\r\n{x}",
                x.len()
            );
        }
        "GET" => {
            let Some((data, etag)) = s.objects.get(&id).cloned() else {
                drop(s);
                error(&mut c, 404, "NoSuchKey");
                return Ok(());
            };
            if get("if-match").is_some_and(|m| m != etag) {
                drop(s);
                error(&mut c, 412, "PreconditionFailed");
                return Ok(());
            }
            let from: usize = get("range")
                .and_then(|r| {
                    r.strip_prefix("bytes=")
                        .and_then(|x| x.strip_suffix('-'))
                        .and_then(|x| x.parse().ok())
                })
                .unwrap_or(0);
            if from > data.len() || (from == data.len() && from > 0) {
                drop(s);
                error(&mut c, 416, "InvalidRange");
                return Ok(());
            }
            let cut = s.faults.cut_get_after.take();
            if cut.is_some()
                && let Some(new) = s.faults.replace_after_cut.take()
            {
                let etag = format!("\"{}\"", &sign::sha256_hex(&new)[..32]);
                s.objects.insert(id.clone(), (new, etag));
            }
            drop(s);
            let status = if from > 0 { 206 } else { 200 };
            let part = &data[from..];
            match cut {
                Some(n) if n < part.len() => {
                    let h = format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\netag: {etag}\r\n\r\n",
                        part.len()
                    );
                    let _ = c.write_all(h.as_bytes());
                    let _ = c.write_all(&part[..n]);
                    let _ = c.flush();
                    // dropped without a proper end: the client sees the body cut short
                }
                _ => respond(&mut c, status, &[("etag", etag)], part),
            }
        }
        "PUT" => {
            if let (Some(n), Some(up)) = (q("partNumber"), q("uploadId")) {
                if s.faults.fail_parts > 0 {
                    s.faults.fail_parts -= 1;
                    drop(s);
                    error(&mut c, 500, "InternalError");
                    return Ok(());
                }
                let n: u32 = n.parse().unwrap_or(0);
                let etag = format!("\"p{}\"", &sign::sha256_hex(&body)[..16]);
                match s.uploads.get_mut(&up) {
                    Some((_, _, parts)) => {
                        parts.insert(n, body);
                        drop(s);
                        respond(&mut c, 200, &[("etag", etag)], b"");
                    }
                    None => {
                        drop(s);
                        error(&mut c, 404, "NoSuchUpload");
                    }
                }
            } else {
                let etag = format!("\"{}\"", &sign::sha256_hex(&body)[..32]);
                s.objects.insert(id, (body, etag.clone()));
                drop(s);
                respond(&mut c, 200, &[("etag", etag)], b"");
            }
        }
        "POST" if q("uploads").is_some() => {
            s.next += 1;
            let up = format!("up-{}", s.next);
            s.uploads
                .insert(up.clone(), (bucket.clone(), key.clone(), BTreeMap::new()));
            drop(s);
            let x = format!(
                "<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{key}</Key>\
                 <UploadId>{up}</UploadId></InitiateMultipartUploadResult>"
            );
            respond(&mut c, 200, &[], x.as_bytes());
        }
        "POST" if q("uploadId").is_some() => {
            let up = q("uploadId").unwrap_or_default();
            if std::mem::take(&mut s.faults.complete_error) {
                drop(s);
                respond(
                    &mut c,
                    200,
                    &[],
                    b"<Error><Code>InternalError</Code><Message>late</Message></Error>",
                );
                return Ok(());
            }
            let Some((_, _, parts)) = s.uploads.remove(&up) else {
                drop(s);
                error(&mut c, 404, "NoSuchUpload");
                return Ok(());
            };
            let text = String::from_utf8_lossy(&body).into_owned();
            let listed = text.matches("<Part>").count();
            if listed != parts.len() {
                drop(s);
                error(&mut c, 400, "InvalidPart");
                return Ok(());
            }
            let data: Vec<u8> = parts.into_values().flatten().collect();
            let etag = format!("\"{}-{listed}\"", &sign::sha256_hex(&data)[..32]);
            s.objects.insert(id, (data, etag));
            drop(s);
            respond(&mut c, 200, &[], b"<CompleteMultipartUploadResult/>");
        }
        "DELETE" if q("uploadId").is_some() => {
            let up = q("uploadId").unwrap_or_default();
            s.uploads.remove(&up);
            s.aborted.push(up);
            drop(s);
            respond(&mut c, 204, &[], b"");
        }
        _ => {
            drop(s);
            error(&mut c, 405, "MethodNotAllowed");
        }
    }
    Ok(())
}
