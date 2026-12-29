//! A small HTTP/1.1 server side: one request per connection (`Connection: close`), headers
//! parsed by `httparse`, bounded sizes, chunked responses for the streamed results. Plain TCP
//! or TLS (rustls) underneath, behind one `Read + Write` stream.

use std::io::{self, Read, Write};

/// The headers of a request: at most this many bytes.
const MAX_HEAD: usize = 16 * 1024;
/// A request body (a login, the values of a form, a saved snippet): at most this many bytes.
pub const MAX_BODY: usize = 1024 * 1024;

pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// The path without the query.
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub enum ReadError {
    /// The client went away or sent nothing.
    Closed,
    /// A malformed or oversized request: answer with this status and message.
    Bad(u16, &'static str),
}

pub fn read_request(s: &mut dyn Stream) -> Result<Request, ReadError> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let head_len = loop {
        let n = s.read(&mut chunk).map_err(|_| ReadError::Closed)?;
        if n == 0 {
            return Err(ReadError::Closed);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            if i + 4 > MAX_HEAD {
                return Err(ReadError::Bad(431, "request headers too large"));
            }
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            return Err(ReadError::Bad(431, "request headers too large"));
        }
    };
    let mut hs = [httparse::EMPTY_HEADER; 48];
    let mut req = httparse::Request::new(&mut hs);
    match req.parse(&buf[..head_len]) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => return Err(ReadError::Bad(400, "malformed request")),
    }
    let method = req.method.unwrap_or("").to_string();
    let target = req.path.unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };
    let mut headers = Vec::with_capacity(req.headers.len());
    for h in req.headers.iter() {
        let v = std::str::from_utf8(h.value).map_err(|_| ReadError::Bad(400, "bad header"))?;
        headers.push((h.name.to_string(), v.to_string()));
    }
    let mut r = Request {
        method,
        path,
        query,
        headers,
        body: Vec::new(),
    };
    if r.header("transfer-encoding").is_some() {
        return Err(ReadError::Bad(411, "send a Content-Length"));
    }
    let len: usize = match r.header("content-length") {
        None => 0,
        Some(v) => v
            .trim()
            .parse()
            .map_err(|_| ReadError::Bad(400, "bad Content-Length"))?,
    };
    if len > MAX_BODY {
        return Err(ReadError::Bad(413, "request body too large"));
    }
    let mut body = buf[head_len..].to_vec();
    if body.len() > len {
        return Err(ReadError::Bad(400, "more bytes than Content-Length"));
    }
    while body.len() < len {
        let n = s.read(&mut chunk).map_err(|_| ReadError::Closed)?;
        if n == 0 {
            return Err(ReadError::Closed);
        }
        body.extend_from_slice(&chunk[..n.min(len - body.len())]);
    }
    r.body = body;
    Ok(r)
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// The headers every response carries: nothing is cached, framed, sniffed or loaded from
/// elsewhere (docs/ideas/web-local.md, "Browser attacks").
const SECURITY_HEADERS: &str = "Cache-Control: no-store\r\n\
X-Content-Type-Options: nosniff\r\n\
X-Frame-Options: DENY\r\n\
Referrer-Policy: no-referrer\r\n\
Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'\r\n\
Connection: close\r\n";

pub fn respond(
    s: &mut dyn Stream,
    status: u16,
    content_type: &str,
    extra: &[(&str, String)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{SECURITY_HEADERS}",
        reason(status),
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

pub fn json(s: &mut dyn Stream, status: u16, v: &serde_json::Value) -> io::Result<()> {
    respond(s, status, "application/json", &[], v.to_string().as_bytes())
}

pub fn error(s: &mut dyn Stream, status: u16, msg: &str) -> io::Result<()> {
    json(s, status, &serde_json::json!({ "error": msg }))
}

/// A chunked response: each [`Chunked::send`] is one chunk, flushed at once, so the page sees
/// rows as they come; a failed write means the page went away.
pub struct Chunked<'a> {
    s: &'a mut dyn Stream,
}

impl<'a> Chunked<'a> {
    pub fn start(s: &'a mut dyn Stream, content_type: &str) -> io::Result<Self> {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nTransfer-Encoding: chunked\r\n{SECURITY_HEADERS}\r\n"
        );
        s.write_all(head.as_bytes())?;
        s.flush()?;
        Ok(Self { s })
    }

    pub fn send(&mut self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        write!(self.s, "{:x}\r\n", data.len())?;
        self.s.write_all(data)?;
        self.s.write_all(b"\r\n")?;
        self.s.flush()
    }

    pub fn finish(self) -> io::Result<()> {
        self.s.write_all(b"0\r\n\r\n")?;
        self.s.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem {
        input: io::Cursor<Vec<u8>>,
        out: Vec<u8>,
    }
    impl Read for Mem {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.input.read(b)
        }
    }
    impl Write for Mem {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.out.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    fn mem(s: &str) -> Mem {
        Mem {
            input: io::Cursor::new(s.as_bytes().to_vec()),
            out: Vec::new(),
        }
    }

    #[test]
    fn parses_a_post() {
        let mut m = mem(
            "POST /api/run?x=1 HTTP/1.1\r\nHost: 127.0.0.1:8090\r\nContent-Length: 4\r\n\r\nabcd",
        );
        let r = read_request(&mut m).unwrap();
        assert_eq!(
            (r.method.as_str(), r.path.as_str(), r.query.as_str()),
            ("POST", "/api/run", "x=1")
        );
        assert_eq!(r.header("host"), Some("127.0.0.1:8090"));
        assert_eq!(r.body, b"abcd");
    }

    #[test]
    fn refuses_oversized_and_chunked_requests() {
        let big = format!(
            "POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert!(matches!(
            read_request(&mut mem(&big)),
            Err(ReadError::Bad(413, _))
        ));
        let te = "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert!(matches!(
            read_request(&mut mem(te)),
            Err(ReadError::Bad(411, _))
        ));
        let head = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        assert!(matches!(
            read_request(&mut mem(&head)),
            Err(ReadError::Bad(431, _))
        ));
        assert!(matches!(read_request(&mut mem("")), Err(ReadError::Closed)));
    }

    #[test]
    fn chunks() {
        let mut m = mem("");
        let mut c = Chunked::start(&mut m, "application/x-ndjson").unwrap();
        c.send(b"{\"a\":1}\n").unwrap();
        c.finish().unwrap();
        let out = String::from_utf8(m.out).unwrap();
        assert!(out.contains("Transfer-Encoding: chunked"));
        assert!(out.ends_with("8\r\n{\"a\":1}\n\r\n0\r\n\r\n"));
    }
}
