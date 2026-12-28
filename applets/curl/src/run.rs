//! One transfer per URL: connect through `RunCtx::net_connect` (authorized and audited per
//! resolved address), TLS, one HTTP/1.1 exchange, redirects, retries, and curl's exit codes
//! and messages (spec card §7).

use crate::args::{CurlArgs, Data};
use crate::url::{Url, UrlError};
use gvnix_applet_api::cred::ExposeSecret;
use gvnix_applet_api::prelude::*;
use std::io::Read;
use std::time::{Duration, Instant};

const USER_AGENT: &str = concat!("gvnix-curl/", env!("CARGO_PKG_VERSION"));
/// Headers whose values `-v` never shows.
const SECRET_HEADERS: &[&str] = &["authorization", "proxy-authorization", "cookie"];

/// A failed transfer: curl's exit code and its message (without `curl: (N) `).
#[derive(Debug)]
struct Fail {
    code: u8,
    message: String,
}

fn fail(code: u8, message: impl Into<String>) -> Fail {
    Fail {
        code,
        message: message.into(),
    }
}

impl From<UrlError> for Fail {
    fn from(e: UrlError) -> Fail {
        fail(e.code, e.message)
    }
}

/// What `-w` reports about the last transfer.
#[derive(Default)]
struct Info {
    code: u16,
    size: u64,
    url: String,
    content_type: String,
    redirects: u32,
    method: String,
    exit: u8,
    started: Option<Instant>,
}

pub fn run(a: &CurlArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.urls.is_empty() {
        // the core's text (08 §2, api-0.137) with the lines scripts probe curl's with
        let meta = <crate::Curl as gvnix_applet_api::AppletImpl>::META;
        let text =
            gvnix_applet_api::version_text_with(&meta, "Protocols: http https\nFeatures: SSL\n");
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    let body = match request_body(a, ctx, io) {
        Ok(b) => b,
        Err(f) => return Ok(report(a, io, &f)),
    };
    let write_out = match &a.write_out {
        Some(w) => match w.strip_prefix('@') {
            Some(f) => match read_file(ctx, Path::new(f)) {
                Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()), // lint: allow(lossy) a -w file is a format, written back as text
                Err(e) => {
                    return Ok(report(
                        a,
                        io,
                        &fail(26, format!("Failed to open {f}: {}", e)),
                    ));
                }
            },
            None => Some(w.clone()),
        },
        None => None,
    };
    let mut last = 0u8;
    for (i, raw) in a.urls.iter().enumerate() {
        let mut info = Info {
            started: Some(ctx.monotonic()),
            ..Info::default()
        };
        let r = with_retries(a, ctx, io, raw, i, body.as_deref(), &mut info);
        info.exit = match &r {
            Ok(()) => 0,
            Err(f) => f.code,
        };
        if let Err(f) = &r {
            report(a, io, f);
            last = f.code;
        }
        if let Some(w) = &write_out {
            io.out().bytes(write_out_text(w, &info).as_bytes());
        }
        if ctx.cancelled() {
            break;
        }
    }
    let _ = io.out().flush();
    Ok(if last == 0 {
        io.status()
    } else {
        Status::code(last)
    })
}

/// A whole file through the core's file access (`-d @FILE`, `-w @FILE`, `--cacert`).
fn read_file(ctx: &RunCtx, p: &Path) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    ctx.fs().open_read(p)?.read_to_end(&mut v)?;
    Ok(v)
}

/// `curl: (N) message` on stderr (unless `-s` without `-S`); the status to end with.
fn report(a: &CurlArgs, io: &mut StageIo, f: &Fail) -> Status {
    if a.show_errors() {
        let _ = io.out().flush();
        io.err()
            .bytes(format!("curl: ({}) {}\n", f.code, f.message).as_bytes());
        let _ = io.err().flush();
    }
    Status::code(f.code)
}

/// The request body from every `-d`/`--data-*`/`--json`, joined with `&` (`--json` pieces are
/// concatenated). `None`: no data option.
fn request_body(a: &CurlArgs, ctx: &RunCtx, io: &mut StageIo) -> Result<Option<Vec<u8>>, Fail> {
    if a.data.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::new();
    for (i, d) in a.data.iter().enumerate() {
        if i > 0 && !a.json {
            out.push(b'&');
        }
        let (mut bytes, strip) = match d {
            Data::Literal(b) => (b.clone(), false),
            Data::File { path, strip } => match read_file(ctx, Path::new(path)) {
                Ok(b) => (b, *strip),
                Err(e) => {
                    return Err(fail(
                        26,
                        format!(
                            "Failed to open/read local data from file/application: {}: {e}",
                            Path::new(path).display()
                        ),
                    ));
                }
            },
            Data::Stdin { strip } => {
                let mut b = Vec::new();
                let mut chunks = io.input(0).chunks();
                while let Some(c) = chunks.next_chunk() {
                    match c {
                        Ok(c) => b.extend_from_slice(c),
                        Err(e) => return Err(fail(26, format!("Failed reading stdin: {e}"))),
                    }
                }
                (b, *strip)
            }
        };
        if strip {
            bytes.retain(|&c| c != b'\r' && c != b'\n');
        }
        out.extend_from_slice(&bytes);
    }
    Ok(Some(out))
}

/// HTTP statuses `--retry` treats as transient (curl's list).
fn transient_status(code: u16) -> bool {
    matches!(code, 408 | 429 | 500 | 502 | 503 | 504)
}

fn with_retries(
    a: &CurlArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    raw: &str,
    index: usize,
    body: Option<&[u8]>,
    info: &mut Info,
) -> Result<(), Fail> {
    let start = ctx.monotonic();
    let mut left = a.retry;
    // curl 8.5: `--retry-delay 0` is the default, 1 s doubling (measured 2026-12-07)
    let fixed = a.retry_delay.filter(|d| !d.is_zero());
    let mut delay = fixed.unwrap_or(Duration::from_secs(1));
    loop {
        let r = transfer(a, ctx, io, raw, index, body, info);
        // each attempt's body is written, as curl does to stdout (a file is opened again)
        let transient = match &r {
            Ok(()) => transient_status(info.code),
            Err(f) if f.code == 22 => transient_status(info.code),
            Err(f) => matches!(f.code, 7 | 28 | 35 | 56),
        };
        let budget_ok = a
            .retry_max_time
            .is_none_or(|m| m.is_zero() || ctx.monotonic() - start + delay <= m);
        if !transient || left == 0 || !budget_ok || ctx.cancelled() {
            return r;
        }
        // curl prints `-f`'s error for the attempt, then the warning
        if let Err(f) = &r
            && f.code == 22
        {
            report(a, io, f);
        }
        if a.show_errors() && !a.silent {
            let what = match &r {
                Ok(()) => "HTTP error".to_string(),
                Err(f) if f.code == 22 => "HTTP error".to_string(),
                Err(f) if f.code == 28 => "timeout".to_string(),
                Err(_) => "connection problem".to_string(),
            };
            io.err().bytes(
                format!(
                    "Warning: Problem : {what}. Will retry in {} seconds. {left} retries left.\n",
                    delay.as_secs()
                )
                .as_bytes(),
            );
        }
        if ctx.sleep(delay) == Flow::Stop {
            return r;
        }
        left -= 1;
        if fixed.is_none() {
            delay = (delay * 2).min(Duration::from_secs(600));
        }
    }
}

/// Where the body goes.
enum Sink {
    Stdout,
    File(Box<dyn std::io::Write>),
}

fn open_sink(a: &CurlArgs, ctx: &RunCtx, index: usize, url: &Url) -> Result<Sink, Fail> {
    let path: Option<OsString> = match a.outputs.get(index) {
        Some(p) => Some(p.clone()),
        None if a.remote_name => Some(
            url.remote_name()
                .ok_or_else(|| fail(23, "Remote file name has no length"))?
                .into(),
        ),
        None => None,
    };
    match path {
        None => Ok(Sink::Stdout),
        Some(p) if p == "-" => Ok(Sink::Stdout),
        Some(p) => ctx
            .fs()
            .open_write(Path::new(&p), WriteOpts::truncate())
            .map(|h| Sink::File(Box::new(h)))
            .map_err(|e| {
                fail(
                    23,
                    format!(
                        "Failure writing output to destination ({}: {e})",
                        Path::new(&p).display()
                    ),
                )
            }),
    }
}

#[allow(clippy::too_many_arguments)]
fn transfer(
    a: &CurlArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    raw: &str,
    index: usize,
    body: Option<&[u8]>,
    info: &mut Info,
) -> Result<(), Fail> {
    let started = ctx.monotonic();
    let deadline = a.max_time.filter(|d| !d.is_zero()).map(|d| started + d);
    let mut url = Url::parse(raw)?;
    if url.userinfo.is_some() && !ctx.allow_inline_secrets() {
        return Err(inline_refused("a user name and password in the URL"));
    }
    if a.get
        && let Some(b) = body
    {
        url = url.with_query(&String::from_utf8_lossy(b)); // lint: allow(lossy) -G data is a query string; curl sends it as given
    }
    let mut method = a.method.clone().unwrap_or_else(|| {
        if a.head {
            "HEAD".into()
        } else if body.is_some() && !a.get {
            "POST".into()
        } else {
            "GET".into()
        }
    });
    let mut send_body = if a.get { None } else { body };
    let first_host = url.host.clone();
    info.redirects = 0;
    loop {
        info.url = url.display();
        info.method = method.clone();
        let headers = request_headers(a, ctx, &url, &first_host, send_body.is_some())?;
        let resp = exchange(
            a,
            ctx,
            io,
            &url,
            &method,
            &headers,
            send_body.unwrap_or(&[]),
            deadline,
        )?;
        info.code = resp.status;
        info.content_type = resp.header("content-type").unwrap_or_default().to_string();
        let location = resp.header("location").map(str::to_string);
        let redirect =
            a.location && matches!(resp.status, 301 | 302 | 303 | 307 | 308) && location.is_some();
        if a.include || a.head {
            io.out().bytes(&resp.head);
        }
        if redirect {
            drain(resp);
            if a.max_redirs >= 0 && i64::from(info.redirects) >= a.max_redirs {
                return Err(fail(
                    47,
                    format!("Maximum ({}) redirects followed", a.max_redirs),
                ));
            }
            info.redirects += 1;
            url = url.join(location.as_deref().unwrap_or("/"))?;
            if resp_changes_to_get(info.code, &method) {
                method = "GET".into();
                send_body = None;
            }
            continue;
        }
        let failing = info.code >= 400 && (a.fail || a.fail_with_body);
        if failing && a.fail && !a.fail_with_body {
            drain(resp);
            return Err(fail(
                22,
                format!("The requested URL returned error: {}", info.code),
            ));
        }
        let mut sink = open_sink(a, ctx, index, &url)?;
        let n = copy_body(ctx, io, resp, &mut sink)?;
        info.size = n;
        if failing {
            return Err(fail(
                22,
                format!("The requested URL returned error: {}", info.code),
            ));
        }
        return Ok(());
    }
}

/// 301 and 302 turn a POST into a GET (curl, browsers); 303 turns everything but HEAD into GET.
fn resp_changes_to_get(code: u16, method: &str) -> bool {
    match code {
        301 | 302 => method == "POST",
        303 => method != "HEAD",
        _ => false,
    }
}

fn inline_refused(what: &str) -> Fail {
    fail(
        2,
        format!(
            "{what} on the command line is refused: store it as a credential and use @cred:NAME \
             (docs/13-curl.md §5); to allow it, add --allow-inline-secrets to this command, or \
             `secrets: {{allow_inline: true}}` to ~/.gvnix/config.yml for every command"
        ),
    )
}

/// The request's headers: curl's defaults, the credential (only for the first host: a
/// redirect elsewhere drops it), then `-H` (which replaces a default of the same name, or
/// removes it with `Name:`).
fn request_headers(
    a: &CurlArgs,
    ctx: &RunCtx,
    url: &Url,
    first_host: &str,
    has_body: bool,
) -> Result<Vec<(String, String)>, Fail> {
    let mut h: Vec<(String, String)> = vec![
        ("Host".into(), url.host_header()),
        (
            "User-Agent".into(),
            a.user_agent.clone().unwrap_or_else(|| USER_AGENT.into()),
        ),
        (
            "Accept".into(),
            if a.json { "application/json" } else { "*/*" }.into(),
        ),
    ];
    if let Some(r) = &a.referer {
        h.push(("Referer".into(), r.clone()));
    }
    if has_body {
        h.push((
            "Content-Type".into(),
            if a.json {
                "application/json"
            } else {
                "application/x-www-form-urlencoded"
            }
            .into(),
        ));
    }
    let same_host = url.host.eq_ignore_ascii_case(first_host);
    if same_host && let Some(auth) = authorization(a, ctx, url)? {
        h.push(("Authorization".into(), auth));
    }
    for line in &a.headers {
        let Some((name, value)) = line.split_once(':') else {
            continue; // curl ignores a header without a colon
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            continue;
        }
        let value = match ctx.expand_creds(value, Some(&url.host)) {
            Ok(Some(v)) => v.expose_secret().to_string(),
            Ok(None) => {
                if is_secret_header(name) && !value.is_empty() && !ctx.allow_inline_secrets() {
                    return Err(inline_refused(&format!("a literal {name} header")));
                }
                value.to_string()
            }
            Err(e) => return Err(fail(2, e.to_string())),
        };
        h.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        if !value.is_empty() {
            h.push((name.to_string(), value));
        }
    }
    Ok(h)
}

fn is_secret_header(name: &str) -> bool {
    SECRET_HEADERS.iter().any(|s| name.eq_ignore_ascii_case(s))
}

/// `-u` and `--oauth2-bearer`: from the credential named `@cred:NAME`, for this URL's host.
fn authorization(a: &CurlArgs, ctx: &RunCtx, url: &Url) -> Result<Option<String>, Fail> {
    use base64::Engine as _;
    let lookup = |r: &str| {
        ctx.cred(r, Some(&url.host))
            .map_err(|e| fail(2, e.to_string()))
    };
    if let Some(b) = &a.bearer {
        let token = if b.starts_with("@cred:") {
            let s = lookup(b)?;
            let t = s
                .get("token")
                .ok_or_else(|| fail(2, format!("{b}: the credential has no 'token' field")))?;
            t.expose_secret().to_string()
        } else if ctx.allow_inline_secrets() {
            b.clone()
        } else {
            return Err(inline_refused("a bearer token"));
        };
        return Ok(Some(format!("Bearer {token}")));
    }
    let pair = match (&a.user, &url.userinfo) {
        (Some(u), _) if u.starts_with("@cred:") => {
            let s = lookup(u)?;
            let user = s.get("user").or_else(|| s.get("username")).ok_or_else(|| {
                fail(
                    2,
                    format!("{u}: the credential has no 'user' (or 'username') field"),
                )
            })?;
            let pass = s.get("password").map(|p| p.expose_secret().to_string());
            format!("{}:{}", user.expose_secret(), pass.unwrap_or_default())
        }
        (Some(u), _) => {
            if u.contains(':') && !ctx.allow_inline_secrets() {
                return Err(inline_refused("a password"));
            }
            u.clone()
        }
        (None, Some(ui)) => ui.clone(),
        (None, None) => return Ok(None),
    };
    Ok(Some(format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(pair)
    )))
}

/// Connects, does TLS, sends the request and reads the response head.
#[allow(clippy::too_many_arguments)]
fn exchange(
    a: &CurlArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    url: &Url,
    method: &str,
    headers: &[(String, String)],
    body: &[u8],
    deadline: Option<Instant>,
) -> Result<gvnix_http::Response, Fail> {
    let scheme = if url.https { "https" } else { "http" };
    let t0 = ctx.monotonic();
    let left = |what: &str| -> Result<Option<Duration>, Fail> {
        match deadline {
            None => Ok(None),
            Some(d) => match d.checked_duration_since(ctx.monotonic()) {
                Some(l) if !l.is_zero() => Ok(Some(l)),
                _ => Err(fail(
                    28,
                    format!(
                        "{what} timed out after {} milliseconds",
                        a.max_time.unwrap_or_default().as_millis()
                    ),
                )),
            },
        }
    };
    let connect_limit = match (a.connect_timeout, left("Connection")?) {
        (Some(c), Some(l)) => Some(c.min(l)),
        (c, l) => c.or(l),
    };
    let conn = ctx
        .net_connect(scheme, &url.host, url.port, false, connect_limit)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                fail(6, format!("Could not resolve host: {}", url.host))
            }
            std::io::ErrorKind::PermissionDenied => fail(7, e.to_string()),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => fail(
                28,
                format!(
                    "Connection timed out after {} milliseconds",
                    connect_limit.unwrap_or_else(|| t0.elapsed()).as_millis()
                ),
            ),
            _ => fail(
                7,
                format!(
                    "Failed to connect to {} port {} after {} ms: Couldn't connect to server",
                    url.host,
                    url.port,
                    t0.elapsed().as_millis()
                ),
            ),
        })?;
    let tcp = conn.stream;
    let io_limit = left("Operation")?;
    let _ = tcp.set_read_timeout(io_limit);
    let _ = tcp.set_write_timeout(io_limit);
    let stream: Box<dyn gvnix_http::Stream> = if url.https {
        let ca = match &a.cacert {
            Some(p) => Some(read_file(ctx, Path::new(p)).map_err(|e| {
                fail(
                    77,
                    format!(
                        "error setting certificate file: {}: {e}",
                        Path::new(p).display()
                    ),
                )
            })?),
            None => None,
        };
        let trust = if a.insecure {
            gvnix_http::Trust::Insecure
        } else if let Some(pem) = &ca {
            gvnix_http::Trust::Ca(pem)
        } else {
            gvnix_http::Trust::System
        };
        gvnix_http::tls_over(tcp, &url.host, trust)
            .map_err(|e| fail(35, format!("SSL connect error: {e}")))?
    } else {
        Box::new(tcp)
    };
    if a.verbose {
        let mut v = format!("> {method} {} HTTP/1.1\n", url.target);
        for (k, val) in headers {
            let shown = if is_secret_header(k) {
                "***"
            } else {
                val.as_str()
            };
            v.push_str(&format!("> {k}: {shown}\n"));
        }
        v.push_str(">\n");
        io.err().bytes(v.as_bytes());
    }
    let resp = gvnix_http::exchange(stream, method, &url.target, headers, body).map_err(|e| {
        let msg = e.to_string();
        if url.https && msg.contains("certificate") {
            fail(60, format!("SSL certificate problem: {msg}"))
        } else if url.https
            && (msg.contains("handshake") || msg.contains("TLS") || msg.contains("alert"))
        {
            fail(35, format!("SSL connect error: {msg}"))
        } else if matches!(
            e.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ) {
            fail(
                28,
                format!(
                    "Operation timed out after {} milliseconds with 0 bytes received",
                    t0.elapsed().as_millis()
                ),
            )
        } else {
            fail(
                56,
                format!("Failure when receiving data from the peer: {msg}"),
            )
        }
    })?;
    if a.verbose {
        let head = String::from_utf8_lossy(&resp.head); // lint: allow(lossy) -v shows the head as text, as curl does
        let mut v = String::new();
        for l in head.split_inclusive('\n') {
            let l = l.trim_end_matches(['\r', '\n']);
            let shown = match l.split_once(':') {
                Some((k, _)) if k.eq_ignore_ascii_case("set-cookie") => format!("{k}: ***"),
                _ => l.to_string(),
            };
            v.push_str(&format!("< {shown}\n"));
        }
        io.err().bytes(v.as_bytes());
    }
    Ok(resp)
}

/// Reads and drops a body (a redirect's, or a failed one), at most 1 MiB.
fn drain(resp: gvnix_http::Response) {
    let mut b = resp.body;
    let _ = std::io::copy(&mut (&mut b).take(1 << 20), &mut std::io::sink());
}

fn copy_body(
    ctx: &RunCtx,
    io: &mut StageIo,
    resp: gvnix_http::Response,
    sink: &mut Sink,
) -> Result<u64, Fail> {
    let declared = resp.header("content-length").is_some();
    let mut body = resp.body;
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = 0u64;
    loop {
        if ctx.cancelled() {
            return Err(fail(42, "Operation was aborted"));
        }
        let k = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(k) => k,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Err(fail(
                    28,
                    format!("Operation timed out with {n} bytes received"),
                ));
            }
            Err(e) => {
                return Err(fail(
                    if e.kind() == std::io::ErrorKind::UnexpectedEof {
                        18
                    } else {
                        56
                    },
                    format!("Failure when receiving data from the peer: {e}"),
                ));
            }
        };
        n += k as u64;
        match sink {
            Sink::Stdout => {
                if io.out().bytes(&buf[..k]) == Flow::Stop {
                    return Err(fail(23, "Failure writing output to destination"));
                }
            }
            Sink::File(f) => f
                .write_all(&buf[..k])
                .map_err(|e| fail(23, format!("Failure writing output to destination: {e}")))?,
        }
    }
    if declared && !body.complete() {
        return Err(fail(
            18,
            "transfer closed with outstanding read data remaining",
        ));
    }
    if let Sink::File(f) = sink {
        f.flush()
            .map_err(|e| fail(23, format!("Failure writing output to destination: {e}")))?;
    }
    Ok(n)
}

/// `-w FORMAT`: `%{var}`, `%%`, `\n`, `\r`, `\t`, `\\`. An unknown variable prints nothing
/// (curl warns; the 0.1 preview stays silent).
fn write_out_text(fmt: &str, i: &Info) -> String {
    let mut out = String::new();
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            },
            '%' if it.peek() == Some(&'%') => {
                it.next();
                out.push('%');
            }
            '%' if it.peek() == Some(&'{') => {
                it.next();
                let name: String = it.by_ref().take_while(|&c| c != '}').collect();
                let elapsed = i.started.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0);
                match name.as_str() {
                    "http_code" | "response_code" => out.push_str(&format!("{:03}", i.code)),
                    "size_download" => out.push_str(&i.size.to_string()),
                    "time_total" => out.push_str(&format!("{elapsed:.6}")),
                    "url_effective" | "url" => out.push_str(&i.url),
                    "content_type" => out.push_str(&i.content_type),
                    "num_redirects" => out.push_str(&i.redirects.to_string()),
                    "exitcode" => out.push_str(&i.exit.to_string()),
                    "method" => out.push_str(&i.method),
                    _ => {}
                }
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_out_variables_and_escapes() {
        let i = Info {
            code: 200,
            size: 6,
            url: "http://h/x".into(),
            content_type: "text/plain".into(),
            redirects: 1,
            method: "GET".into(),
            exit: 0,
            started: None,
        };
        assert_eq!(
            write_out_text(
                "%{http_code} %{size_download} %{num_redirects} %{url_effective} %{content_type}\\n",
                &i
            ),
            "200 6 1 http://h/x text/plain\n"
        );
        assert_eq!(
            write_out_text("100%% %{nope}\\t%{method}", &i),
            "100% \tGET"
        );
        let none = Info::default();
        assert_eq!(write_out_text("%{http_code}", &none), "000");
    }

    #[test]
    fn redirects_change_the_method_as_curl() {
        assert!(resp_changes_to_get(302, "POST"));
        assert!(!resp_changes_to_get(302, "PUT"));
        assert!(resp_changes_to_get(303, "PUT"));
        assert!(!resp_changes_to_get(303, "HEAD"));
        assert!(!resp_changes_to_get(307, "POST"));
    }
}
