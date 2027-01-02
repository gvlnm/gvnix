//! S3 requests: GetObject (streamed, resumed after a dropped connection), PutObject and the
//! multipart upload (committed by `finish`, aborted on error or when dropped unfinished).

use crate::http::{self, Connector, Endpoint, Response};
use crate::sign;
use secrecy::{ExposeSecret, SecretString};
use std::io::{self, Read, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Access key, secret key and an optional session token (STS).
#[derive(Clone)]
pub struct Credentials {
    pub access_key_id: String,
    pub secret_access_key: SecretString,
    pub session_token: Option<SecretString>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("access_key_id", &self.access_key_id)
            .finish_non_exhaustive()
    }
}

/// Credentials from a secret's fields (`access_key_id`, `secret_access_key`, optional
/// `session_token`); `name` is how messages call the secret. Never names a value.
pub fn cred_fields(
    get: impl Fn(&str) -> Option<SecretString>,
    name: &str,
) -> Result<Credentials, String> {
    let need = |f: &str| get(f).ok_or_else(|| format!("{name} has no field {f}"));
    let id = need("access_key_id")?;
    Ok(Credentials {
        access_key_id: id.expose_secret().to_string(),
        secret_access_key: need("secret_access_key")?,
        session_token: get("session_token"),
    })
}

/// Where and how to reach the store.
#[derive(Clone)]
pub struct Config {
    pub endpoint: Endpoint,
    pub region: String,
    /// `endpoint/bucket/key` instead of `bucket.endpoint/key` (MinIO, Ceph, most
    /// S3-compatible stores; also needed for bucket names with dots over https).
    pub path_style: bool,
    pub credentials: Credentials,
    pub connector: Connector,
    /// Size of a multipart part (S3: at least 5 MiB except the last; at most 10,000 parts).
    pub part_size: usize,
    /// Tries per request (a dropped connection, a 5xx, 429/503 SlowDown).
    pub tries: u32,
    /// PEM certificates trusted for this endpoint instead of the system's roots (a private
    /// CA, `ca=`); `None`: the system's roots.
    pub ca_pem: Option<Vec<u8>>,
}

impl Config {
    /// AWS: `https://s3.<region>.amazonaws.com`, virtual-hosted style.
    pub fn aws(region: &str, credentials: Credentials, connector: Connector) -> Self {
        Self {
            endpoint: Endpoint {
                https: true,
                host: format!("s3.{region}.amazonaws.com"),
                port: 443,
            },
            region: region.to_string(),
            path_style: false,
            credentials,
            connector,
            part_size: 8 << 20,
            tries: 3,
            ca_pem: None,
        }
    }
}

pub const MIN_PART: usize = 5 << 20;
const MAX_PARTS: u32 = 10_000;

/// `YYYYMMDDTHHMMSSZ` for a time.
pub fn amz_date(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rem) = (s / 86_400, s % 86_400);
    // civil from days (H. Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// The text between `<tag>` and `</tag>`, unescaped.
fn xml_field(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let i = xml.find(&open)? + open.len();
    let j = xml[i..].find(&format!("</{tag}>"))? + i;
    Some(
        xml[i..j]
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// `encoding-type=url`: as in a form, with `+` for a space.
fn url_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |i: usize| {
        let d = b.get(i..i + 2)?;
        u8::from_str_radix(std::str::from_utf8(d).ok()?, 16).ok()
    };
    let (mut v, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], hex(i + 1)) {
            (b'%', Some(x)) => {
                v.push(x);
                i += 2;
            }
            (b'+', _) => v.push(b' '),
            (c, _) => v.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&v).into_owned()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An S3 error answer as an `io::Error` naming the object, the code and S3's message.
fn s3_error(what: &str, status: u16, body: &str) -> io::Error {
    let code = xml_field(body, "Code").unwrap_or_else(|| format!("HTTP {status}"));
    let msg = xml_field(body, "Message").unwrap_or_default();
    let kind = match (status, code.as_str()) {
        (404, _) | (_, "NoSuchKey" | "NoSuchBucket" | "NoSuchUpload") => io::ErrorKind::NotFound,
        (401 | 403, _) => io::ErrorKind::PermissionDenied,
        (412, _) => io::ErrorKind::InvalidData,
        _ => io::ErrorKind::Other,
    };
    let text = if msg.is_empty() {
        format!("{what}: {code}")
    } else {
        format!("{what}: {code}: {msg}")
    };
    io::Error::new(kind, text)
}

fn retryable(e: &io::Error) -> bool {
    !matches!(
        e.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::InvalidData
    )
}

fn backoff(try_no: u32) {
    std::thread::sleep(Duration::from_millis(200 * (1 << try_no.min(5))));
}

/// An object: bucket, key, and how messages name it.
#[derive(Clone, Debug)]
struct Obj {
    bucket: String,
    key: String,
    what: String,
}

impl Obj {
    fn new(bucket: &str, key: &str) -> Self {
        Self {
            bucket: bucket.to_string(),
            key: key.to_string(),
            what: format!("s3://{bucket}/{key}"),
        }
    }
}

/// An object in a listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub size: Option<u64>,
    pub etag: Option<String>,
}

/// A client for one store.
#[derive(Clone)]
pub struct Client {
    cfg: Config,
}

impl Client {
    pub fn new(cfg: Config) -> Self {
        Self { cfg }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// The host connected to and the encoded path for an object.
    fn locate(&self, bucket: &str, key: &str) -> (String, String) {
        let key = sign::uri_encode(key, true);
        if self.cfg.path_style {
            (self.cfg.endpoint.host.clone(), format!("/{bucket}/{key}"))
        } else {
            (
                format!("{bucket}.{}", self.cfg.endpoint.host),
                format!("/{key}"),
            )
        }
    }

    /// One signed request, one try.
    fn send(
        &self,
        o: &Obj,
        method: &str,
        query: &[(String, String)],
        extra: &[(String, String)],
        body: &[u8],
    ) -> io::Result<Response> {
        let (host, path) = self.locate(&o.bucket, &o.key);
        let payload = if body.is_empty() {
            sign::EMPTY_SHA256.to_string()
        } else {
            sign::sha256_hex(body)
        };
        let date = amz_date(SystemTime::now());
        let mut headers = vec![
            ("host".to_string(), self.cfg.endpoint.host_header(&host)),
            ("x-amz-content-sha256".to_string(), payload.clone()),
            ("x-amz-date".to_string(), date.clone()),
        ];
        if let Some(t) = &self.cfg.credentials.session_token {
            headers.push((
                "x-amz-security-token".to_string(),
                t.expose_secret().to_string(),
            ));
        }
        headers.extend(extra.iter().cloned());
        let auth = sign::authorization(
            &sign::Request {
                method,
                path: &path,
                query,
                headers: &headers,
                payload_sha256: &payload,
            },
            &self.cfg.credentials.access_key_id,
            self.cfg.credentials.secret_access_key.expose_secret(),
            &self.cfg.region,
            &date,
        );
        headers.push(("authorization".to_string(), auth));
        let q = sign::canonical_query(query);
        let target = if q.is_empty() {
            path
        } else {
            format!("{path}?{q}")
        };
        // a connection or TLS failure names the object, as an S3 error does
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", o.what));
        let s = http::open(
            &self.cfg.endpoint,
            &host,
            &self.cfg.connector,
            self.cfg.ca_pem.as_deref(),
        )
        .map_err(named)?;
        http::exchange(s, method, &target, &headers, body).map_err(named)
    }

    /// A request whose answer is read whole; retried on 5xx, 429 and connection errors.
    /// Returns the response head (status, headers) and the body text.
    fn call(
        &self,
        o: &Obj,
        method: &str,
        query: &[(String, String)],
        extra: &[(String, String)],
        body: &[u8],
    ) -> io::Result<(Vec<(String, String)>, String)> {
        let mut last = None;
        for n in 0..self.cfg.tries.max(1) {
            if n > 0 {
                backoff(n);
            }
            let r = match self.send(o, method, query, extra, body) {
                Ok(r) => r,
                Err(e) if retryable(&e) => {
                    last = Some(e);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let status = r.status;
            let headers = r.headers.clone();
            // a page of a listing: up to 1000 keys of 1024 bytes, encoded
            let text = r.text(8 << 20)?;
            if (200..300).contains(&status) {
                // CompleteMultipartUpload may answer 200 with an error document
                if text.contains("<Error>") {
                    let e = s3_error(&o.what, 500, &text);
                    last = Some(e);
                    continue;
                }
                return Ok((headers, text));
            }
            let e = s3_error(&o.what, status, &text);
            if status >= 500 || status == 429 {
                last = Some(e);
                continue;
            }
            return Err(e);
        }
        Err(last.unwrap_or_else(|| io::Error::other(format!("{}: failed", o.what))))
    }

    /// Opens an object for reading, streamed. The object's ETag is pinned: if it changes
    /// while being read (a resume finds another version), the read fails.
    pub fn get(&self, bucket: &str, key: &str) -> io::Result<ObjectReader> {
        let mut r = ObjectReader {
            client: self.clone(),
            obj: Obj::new(bucket, key),
            body: None,
            offset: 0,
            etag: None,
            size: None,
        };
        r.open()?;
        Ok(r)
    }

    /// The objects whose keys start with `prefix`, in the order of their keys, page by page
    /// (ListObjectsV2). `each` says whether to go on.
    pub fn list(
        &self,
        bucket: &str,
        prefix: &str,
        each: &mut dyn FnMut(Listed) -> bool,
    ) -> io::Result<()> {
        let mut o = Obj::new(bucket, "");
        o.what = format!("s3://{bucket}/{prefix}*");
        let broken = || {
            io::Error::other(format!(
                "s3://{bucket}/{prefix}*: a listing without its end"
            ))
        };
        let mut token: Option<String> = None;
        loop {
            let mut q = vec![
                ("encoding-type".to_string(), "url".to_string()),
                ("list-type".to_string(), "2".to_string()),
                ("prefix".to_string(), prefix.to_string()),
            ];
            if let Some(t) = &token {
                q.push(("continuation-token".to_string(), t.clone()));
            }
            let (_, text) = self.call(&o, "GET", &q, &[], b"")?;
            let encoded = xml_field(&text, "EncodingType").is_some_and(|e| e == "url");
            for c in text.split("<Contents>").skip(1) {
                let c = c.split("</Contents>").next().unwrap_or("");
                let Some(key) = xml_field(c, "Key") else {
                    continue;
                };
                let one = Listed {
                    key: if encoded { url_decoded(&key) } else { key },
                    size: xml_field(c, "Size").and_then(|s| s.parse().ok()),
                    etag: xml_field(c, "ETag"),
                };
                if !each(one) {
                    return Ok(());
                }
            }
            match xml_field(&text, "IsTruncated").as_deref() {
                Some("true") => {}
                Some("false") => return Ok(()),
                // not a listing at all
                _ => return Err(broken()),
            }
            let next = xml_field(&text, "NextContinuationToken").ok_or_else(broken)?;
            if token.as_ref() == Some(&next) {
                return Err(broken());
            }
            token = Some(next);
        }
    }

    /// Starts writing an object. Nothing is visible until [`ObjectWriter::finish`]; an
    /// error or dropping the writer unfinished aborts the upload.
    pub fn put(&self, bucket: &str, key: &str, content_type: Option<&str>) -> ObjectWriter {
        ObjectWriter {
            client: self.clone(),
            obj: Obj::new(bucket, key),
            content_type: content_type.map(str::to_string),
            buf: Vec::new(),
            upload: None,
            parts: Vec::new(),
            done: false,
            failed: false,
        }
    }
}

/// A streamed GET.
pub struct ObjectReader {
    client: Client,
    obj: Obj,
    body: Option<http::Body>,
    offset: u64,
    etag: Option<String>,
    size: Option<u64>,
}

impl ObjectReader {
    /// The object's size, from the first answer.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    fn open(&mut self) -> io::Result<()> {
        let mut last = None;
        for n in 0..self.client.cfg.tries.max(1) {
            if n > 0 {
                backoff(n);
            }
            let mut extra = Vec::new();
            if self.offset > 0 {
                extra.push(("range".to_string(), format!("bytes={}-", self.offset)));
            }
            if let Some(e) = &self.etag {
                extra.push(("if-match".to_string(), e.clone()));
            }
            let r = match self.client.send(&self.obj, "GET", &[], &extra, &[]) {
                Ok(r) => r,
                Err(e) if retryable(&e) => {
                    last = Some(e);
                    continue;
                }
                Err(e) => return Err(e),
            };
            match r.status {
                200 | 206 => {
                    if r.status == 200 && self.offset > 0 {
                        return Err(io::Error::other(format!(
                            "{}: the store ignored the range of a resumed read",
                            self.obj.what
                        )));
                    }
                    let etag = r.header("etag").map(str::to_string);
                    if self.etag.is_some() && etag.is_some() && etag != self.etag {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("{}: the object changed while it was read", self.obj.what),
                        ));
                    }
                    if self.etag.is_none() {
                        self.etag = etag;
                        self.size = r.header("content-length").and_then(|v| v.parse().ok());
                    }
                    self.body = Some(r.body);
                    return Ok(());
                }
                412 => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{}: the object changed while it was read", self.obj.what),
                    ));
                }
                416 if self.size == Some(self.offset) => {
                    self.body = None;
                    return Ok(());
                }
                status => {
                    let text = r.text(1 << 20).unwrap_or_default();
                    let e = s3_error(&self.obj.what, status, &text);
                    if status >= 500 || status == 429 {
                        last = Some(e);
                        continue;
                    }
                    return Err(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other(format!("{}: failed", self.obj.what))))
    }
}

impl Read for ObjectReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut resumes = 0;
        loop {
            let Some(body) = self.body.as_mut() else {
                return Ok(0);
            };
            match body.read(buf) {
                Ok(0) if !body.complete() && self.size.is_some_and(|s| self.offset < s) => {
                    // a body read to the connection's end, short of the object's size
                }
                Ok(n) => {
                    self.offset += n as u64;
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if resumes >= self.client.cfg.tries || !retryable(&e) => return Err(e),
                Err(_) => {}
            }
            // the connection dropped: resume from the offset (same ETag)
            resumes += 1;
            self.body = None;
            self.open()?;
        }
    }
}

/// A streamed upload: one PUT if the object fits in one part, else a multipart upload.
pub struct ObjectWriter {
    client: Client,
    obj: Obj,
    content_type: Option<String>,
    buf: Vec<u8>,
    upload: Option<String>,
    parts: Vec<(u32, String)>,
    done: bool,
    failed: bool,
}

impl ObjectWriter {
    fn part_size(&self) -> usize {
        self.client.cfg.part_size.max(MIN_PART)
    }

    fn start(&mut self) -> io::Result<String> {
        let mut extra = Vec::new();
        if let Some(t) = &self.content_type {
            extra.push(("content-type".to_string(), t.clone()));
        }
        let (_, text) = self.client.call(
            &self.obj,
            "POST",
            &[("uploads".to_string(), String::new())],
            &extra,
            &[],
        )?;
        xml_field(&text, "UploadId").ok_or_else(|| {
            io::Error::other(format!(
                "{}: no UploadId in the store's answer",
                self.obj.what
            ))
        })
    }

    fn upload_part(&mut self, data: &[u8]) -> io::Result<()> {
        let id = match &self.upload {
            Some(id) => id.clone(),
            None => {
                let id = self.start()?;
                self.upload = Some(id.clone());
                id
            }
        };
        let n = self.parts.len() as u32 + 1;
        if n > MAX_PARTS {
            return Err(io::Error::other(format!(
                "{}: more than {MAX_PARTS} parts (raise the part size)",
                self.obj.what
            )));
        }
        let (headers, _) = self.client.call(
            &self.obj,
            "PUT",
            &[
                ("partNumber".to_string(), n.to_string()),
                ("uploadId".to_string(), id),
            ],
            &[],
            data,
        )?;
        let etag = headers
            .iter()
            .find(|(k, _)| k == "etag")
            .map(|(_, v)| v.clone())
            .ok_or_else(|| io::Error::other(format!("{}: part {n} has no ETag", self.obj.what)))?;
        self.parts.push((n, etag));
        Ok(())
    }

    fn fail<T>(&mut self, e: io::Error) -> io::Result<T> {
        self.failed = true;
        self.abort();
        Err(e)
    }

    /// Makes the object visible: the last part and CompleteMultipartUpload, or one PUT.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.done {
            return Ok(());
        }
        if self.failed {
            return Err(io::Error::other(format!(
                "{}: the upload failed",
                self.obj.what
            )));
        }
        if self.upload.is_none() {
            let mut extra = Vec::new();
            if let Some(t) = &self.content_type {
                extra.push(("content-type".to_string(), t.clone()));
            }
            let body = std::mem::take(&mut self.buf);
            if let Err(e) = self.client.call(&self.obj, "PUT", &[], &extra, &body) {
                self.failed = true;
                return Err(e);
            }
            self.done = true;
            return Ok(());
        }
        if !self.buf.is_empty() {
            let last = std::mem::take(&mut self.buf);
            if let Err(e) = self.upload_part(&last) {
                return self.fail(e);
            }
        }
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, etag) in &self.parts {
            xml.push_str(&format!(
                "<Part><PartNumber>{n}</PartNumber><ETag>{}</ETag></Part>",
                xml_escape(etag)
            ));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let id = self.upload.clone().unwrap_or_default();
        if let Err(e) = self.client.call(
            &self.obj,
            "POST",
            &[("uploadId".to_string(), id)],
            &[],
            xml.as_bytes(),
        ) {
            return self.fail(e);
        }
        self.done = true;
        Ok(())
    }

    /// Abandons the upload: the parts are deleted and nothing becomes visible.
    pub fn abort(&mut self) {
        self.buf = Vec::new();
        if self.done {
            return;
        }
        self.failed = true;
        if let Some(id) = self.upload.take() {
            let _ = self.client.call(
                &self.obj,
                "DELETE",
                &[("uploadId".to_string(), id)],
                &[],
                &[],
            );
        }
    }
}

impl Write for ObjectWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.failed || self.done {
            return Err(io::Error::other(format!(
                "{}: write after the upload ended",
                self.obj.what
            )));
        }
        self.buf.extend_from_slice(data);
        let ps = self.part_size();
        while self.buf.len() >= ps {
            let rest = self.buf.split_off(ps);
            let part = std::mem::replace(&mut self.buf, rest);
            if let Err(e) = self.upload_part(&part) {
                return self.fail(e);
            }
        }
        Ok(data.len())
    }

    /// Does not commit: only [`ObjectWriter::finish`] makes the object visible.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ObjectWriter {
    fn drop(&mut self) {
        if !self.done {
            self.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(amz_date(UNIX_EPOCH), "19700101T000000Z");
        assert_eq!(
            amz_date(UNIX_EPOCH + Duration::from_secs(1_369_353_600)),
            "20130524T000000Z"
        );
        assert_eq!(
            amz_date(UNIX_EPOCH + Duration::from_secs(951_782_400 + 3661)),
            "20000229T010101Z"
        );
    }

    #[test]
    fn xml() {
        let x = "<Error><Code>NoSuchKey</Code><Message>a &amp; b</Message></Error>";
        assert_eq!(xml_field(x, "Code").as_deref(), Some("NoSuchKey"));
        let e = s3_error("s3://b/k", 404, x);
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert_eq!(e.to_string(), "s3://b/k: NoSuchKey: a & b");
        assert_eq!(s3_error("w", 403, "").to_string(), "w: HTTP 403");
    }
}
