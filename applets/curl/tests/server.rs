//! curl against a local HTTP/1.1 server (the cases a golden cannot set up: card §8 note).
//! Each server thread answers one connection per request and records what it received,
//! so a test checks both what curl printed and what it sent.

use applet_curl::Curl;
use gvnix_applet_api::testing::run_env;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A request as the server saw it: the request line, the headers (names lower-case), the body.
#[derive(Clone, Debug, Default)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, n: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == n)
            .map(|(_, v)| v.as_str())
    }
}

/// A response: status, extra headers, body.
type Answer = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// Starts a server on 127.0.0.1; `answer(path)` gives the response.
fn serve(answer: fn(&str) -> Answer) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut s = Seen::default();
            r.read_line(&mut s.line).unwrap();
            s.line = s.line.trim_end().to_string();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap() == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                s.headers
                    .push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
            let n: usize = s.header("content-length").map_or(0, |v| v.parse().unwrap());
            s.body = vec![0; n];
            r.read_exact(&mut s.body).unwrap();
            let path = s.line.split(' ').nth(1).unwrap_or("/").to_string();
            log.lock().unwrap().push(s);
            let (code, extra, body) = answer(&path);
            if code == 0 {
                // the body is the whole response, as written (chunked, a slow server)
                if path == "/slow" {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
                let _ = c.write_all(&body);
                continue;
            }
            let mut head = format!(
                "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nContent-Type: text/plain\r\n",
                body.len()
            );
            for (k, v) in extra {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = c.write_all(head.as_bytes());
            let _ = c.write_all(&body);
        }
    });
    (base, seen)
}

fn site(path: &str) -> Answer {
    match path {
        "/hello" => (200, vec![], b"hello\n".to_vec()),
        "/404" => (404, vec![], b"nope\n".to_vec()),
        p if p.starts_with("/redir/") => {
            let n: u32 = p[7..].parse().unwrap();
            let to = if n > 1 {
                format!("/redir/{}", n - 1)
            } else {
                "/hello".into()
            };
            (302, vec![("Location", to)], Vec::new())
        }
        "/away" => (
            302,
            vec![("Location", "http://localhost-other/x".into())],
            Vec::new(),
        ),
        "/503" => (503, vec![], b"busy\n".to_vec()),
        "/slow" => (0, vec![], b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()),
        "/chunked" => (
            0,
            vec![],
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n7\r\n, world\r\n0\r\n\r\n"
                .to_vec(),
        ),
        "/short" => (
            0,
            vec![],
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc".to_vec(),
        ),
        _ => (200, vec![], b"ok\n".to_vec()),
    }
}

fn curl(args: &[&str], env: &[(&str, &str)]) -> (String, String, u8) {
    let o = run_env::<Curl>(args, b"", env);
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.code,
    )
}

#[test]
fn a_body_and_curls_default_headers() {
    let (b, seen) = serve(site);
    let (out, err, code) = curl(&["-sS", &format!("{b}/hello")], &[]);
    assert_eq!((out.as_str(), err.as_str(), code), ("hello\n", "", 0));
    let s = &seen.lock().unwrap()[0];
    assert_eq!(s.line, "GET /hello HTTP/1.1");
    assert_eq!(s.header("accept"), Some("*/*"));
    assert!(s.header("user-agent").unwrap().starts_with("gvnix-curl/"));
    assert_eq!(
        s.header("content-length"),
        None,
        "no Content-Length: 0 on a GET"
    );
}

#[test]
fn fail_on_an_error_status() {
    let (b, _) = serve(site);
    let u = format!("{b}/404");
    assert_eq!(curl(&["-sS", &u], &[]), ("nope\n".into(), String::new(), 0));
    let (out, err, code) = curl(&["-sSf", &u], &[]);
    assert_eq!((out.as_str(), code), ("", 22));
    assert!(
        err.ends_with("(22) The requested URL returned error: 404\n"),
        "{err}"
    );
    let (out, _, code) = curl(&["-s", "--fail-with-body", &u], &[]);
    assert_eq!((out.as_str(), code), ("nope\n", 22));
}

#[test]
fn redirects_and_their_limit() {
    let (b, _) = serve(site);
    let (out, _, code) = curl(&["-sS", &format!("{b}/redir/2")], &[]);
    assert_eq!((out.as_str(), code), ("", 0), "not followed without -L");
    let (out, _, code) = curl(
        &[
            "-sSL",
            "-w",
            "%{http_code} %{num_redirects} %{url_effective}\\n",
            &format!("{b}/redir/2"),
        ],
        &[],
    );
    assert_eq!(code, 0);
    assert_eq!(out, format!("hello\n200 2 {b}/hello\n"));
    let (_, err, code) = curl(&["-sSL", "--max-redirs", "1", &format!("{b}/redir/3")], &[]);
    assert_eq!(code, 47);
    assert!(
        err.ends_with("(47) Maximum (1) redirects followed\n"),
        "{err}"
    );
}

#[test]
fn data_methods_and_the_query() {
    let (b, seen) = serve(site);
    let u = format!("{b}/p");
    assert_eq!(curl(&["-sS", "-d", "a=1", "-d", "b=2", &u], &[]).2, 0);
    assert_eq!(curl(&["-sS", "--json", "{\"x\":1}", &u], &[]).2, 0);
    assert_eq!(curl(&["-sS", "-X", "PUT", "-d", "z", &u], &[]).2, 0);
    assert_eq!(curl(&["-sS", "-G", "-d", "q=1", "-d", "r=2", &u], &[]).2, 0);
    assert_eq!(curl(&["-sS", "-I", &format!("{b}/hello")], &[]).2, 0);
    let s = seen.lock().unwrap();
    assert_eq!(s[0].line, "POST /p HTTP/1.1");
    assert_eq!(s[0].body, b"a=1&b=2");
    assert_eq!(
        s[0].header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(s[1].body, b"{\"x\":1}");
    assert_eq!(s[1].header("content-type"), Some("application/json"));
    assert_eq!(s[1].header("accept"), Some("application/json"));
    assert_eq!(s[2].line, "PUT /p HTTP/1.1");
    assert_eq!(s[3].line, "GET /p?q=1&r=2 HTTP/1.1");
    assert!(s[3].body.is_empty());
    assert_eq!(s[4].line, "HEAD /hello HTTP/1.1");
}

#[test]
fn include_prints_the_head_as_received() {
    let (b, _) = serve(site);
    let (out, _, code) = curl(&["-sSi", &format!("{b}/hello")], &[]);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "HTTP/1.1 200 X\r\nContent-Length: 6\r\nContent-Type: text/plain\r\n\r\nhello\n"
    );
}

const CANARY: &str = "canary-9f2c";

#[test]
fn credentials_by_reference_never_shown_and_dropped_on_another_host() {
    let (b, seen) = serve(site);
    // GVNIX_CRED_* is taken from the process environment at start-up, not a stage's: the
    // test writes the store's files instead ($GVNIX_HOME/creds, owner-only)
    use std::os::unix::fs::PermissionsExt as _;
    let home = std::env::temp_dir().join(format!("curl-cred-{}", std::process::id()));
    let creds = home.join("creds");
    std::fs::create_dir_all(&creds).unwrap();
    std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o700)).unwrap();
    for (f, text) in [
        ("svc.yml", format!("user: app\npassword: {CANARY}\n")),
        ("api.yml", format!("token: {CANARY}\n")),
    ] {
        std::fs::write(creds.join(f), text).unwrap();
        std::fs::set_permissions(creds.join(f), std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let home = home.to_str().unwrap().to_string();
    let env = [("GVNIX_HOME", home.as_str())];
    let (out, err, code) = curl(&["-sSv", "-u", "@cred:svc", &format!("{b}/hello")], &env);
    assert_eq!(code, 0, "{err}");
    assert!(
        !out.contains(CANARY) && !err.contains(CANARY),
        "the secret never printed"
    );
    assert!(err.contains("> Authorization: ***"), "{err}");
    let (_, err, code) = curl(
        &["-sS", "--oauth2-bearer", "@cred:api", &format!("{b}/hello")],
        &env,
    );
    assert_eq!(code, 0, "{err}");
    // a redirect to another host: the credential is not sent there (it fails to resolve
    // under the test resolver, which is the point: nothing reached it with the secret)
    let (_, _, code) = curl(
        &["-sSL", "-u", "@cred:svc", &format!("{b}/away")],
        &[env[0], ("GVNIX_TEST_RESOLVE", "known=127.0.0.1")],
    );
    assert_eq!(code, 6);
    let s = seen.lock().unwrap();
    use base64::Engine as _;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("app:{CANARY}"));
    assert_eq!(
        s[0].header("authorization"),
        Some(format!("Basic {basic}").as_str())
    );
    assert_eq!(
        s[1].header("authorization"),
        Some(format!("Bearer {CANARY}").as_str())
    );
    assert_eq!(s.len(), 3, "the other host was never reached");
    drop(s);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn stdin_data_and_crlf_stripping() {
    let (b, seen) = serve(site);
    let o = run_env::<Curl>(
        &["-sS", "-d", "@-", &format!("{b}/p")],
        b"a=1\r\nb=2\n",
        &[],
    );
    assert_eq!(o.code, 0);
    let o = run_env::<Curl>(
        &["-sS", "--data-binary", "@-", &format!("{b}/p")],
        b"x\ny\n",
        &[],
    );
    assert_eq!(o.code, 0);
    let s = seen.lock().unwrap();
    assert_eq!(s[0].body, b"a=1b=2");
    assert_eq!(s[1].body, b"x\ny\n");
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("curl-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn output_files_data_files_and_write_out_files() {
    let (b, seen) = serve(site);
    let d = scratch("files");
    let out = d.join("o.txt");
    let data = d.join("d.txt");
    let fmt = d.join("w.txt");
    std::fs::write(&data, "x=1\ny=2\n").unwrap();
    std::fs::write(&fmt, "%{http_code} %{size_download}\\n").unwrap();
    let (o, err, code) = curl(
        &[
            "-sS",
            "-o",
            out.to_str().unwrap(),
            "-d",
            &format!("@{}", data.display()),
            "-w",
            &format!("@{}", fmt.display()),
            &format!("{b}/hello"),
        ],
        &[],
    );
    assert_eq!((o.as_str(), err.as_str(), code), ("200 6\n", "", 0));
    assert_eq!(std::fs::read(&out).unwrap(), b"hello\n");
    assert_eq!(
        seen.lock().unwrap()[0].body,
        b"x=1y=2",
        "-d @FILE drops the newlines"
    );
    // a data file that is not there: curl's 26, and nothing is sent
    let (_, err, code) = curl(&["-sS", "-d", "@/nonexistent/d", &format!("{b}/p")], &[]);
    assert_eq!(code, 26, "{err}");
    let (_, _, code) = curl(&["-sS", "-w", "@/nonexistent/w", &format!("{b}/p")], &[]);
    assert_eq!(code, 26);
    // an output that cannot be written: 23
    let (_, err, code) = curl(&["-sS", "-o", "/nonexistent/o", &format!("{b}/hello")], &[]);
    assert_eq!(code, 23, "{err}");
    assert!(
        err.contains("Failure writing output to destination"),
        "{err}"
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn retries_on_a_transient_status() {
    let (b, seen) = serve(site);
    let (out, err, code) = curl(
        &[
            "-sS",
            "--retry",
            "2",
            "--retry-delay",
            "0.1",
            &format!("{b}/503"),
        ],
        &[],
    );
    assert_eq!((out.as_str(), code), ("busy\nbusy\nbusy\n", 0), "{err}");
    assert_eq!(seen.lock().unwrap().len(), 3);
    let (_, err, code) = curl(
        &[
            "-f",
            "--retry",
            "1",
            "--retry-delay",
            "0",
            &format!("{b}/503"),
        ],
        &[],
    );
    assert_eq!(code, 22);
    // curl 8.5's order: the attempt's error, the warning (`--retry-delay 0` is the 1 s
    // default), the last attempt's error
    let e = "curl: (22) The requested URL returned error: 503\n";
    assert_eq!(
        err,
        format!("{e}Warning: Problem : HTTP error. Will retry in 1 seconds. 1 retries left.\n{e}")
    );
}

#[test]
fn verbose_heads_and_header_options() {
    let (b, seen) = serve(site);
    let (_, err, code) = curl(
        &[
            "-sSv",
            "-H",
            "Accept:",
            "-H",
            "X-One: 1",
            "-A",
            "agent/2",
            "-e",
            "http://ref/",
            &format!("{b}/hello"),
        ],
        &[],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("> GET /hello HTTP/1.1"), "{err}");
    assert!(err.contains("< HTTP/1.1 200 X"), "{err}");
    let s = &seen.lock().unwrap()[0];
    assert_eq!(s.header("accept"), None, "`Accept:` removes the default");
    assert_eq!(s.header("x-one"), Some("1"));
    assert_eq!(s.header("user-agent"), Some("agent/2"));
    assert_eq!(s.header("referer"), Some("http://ref/"));
}

#[test]
fn bodies_chunked_short_and_slow() {
    let (b, _) = serve(site);
    let (out, _, code) = curl(&["-sS", &format!("{b}/chunked")], &[]);
    assert_eq!((out.as_str(), code), ("hello, world", 0));
    let (out, err, code) = curl(&["-sS", &format!("{b}/short")], &[]);
    assert_eq!((out.as_str(), code), ("abc", 18), "{err}");
    let (_, err, code) = curl(&["-sS", "-m", "0.3", &format!("{b}/slow")], &[]);
    assert_eq!(code, 28, "{err}");
    assert!(err.contains("(28) "), "{err}");
}
