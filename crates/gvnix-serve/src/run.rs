//! Runs one command for the page: gvnix itself as a child process (no shell), read-only by
//! policy, streamed to the page as NDJSON events, bounded in time and rows, killed when the
//! page goes away.
//!
//! Events, one JSON object per line:
//! - `{"type":"start","argv":[…],"output":"rows"|"text"}`
//! - `{"type":"rows","rows":[{…},…]}`: rows as gvnix emitted them (field order kept)
//! - `{"type":"lines","lines":["…",…]}`: a text command's lines
//! - `{"type":"end","code":N,"rows":N,"truncated":B,"timed_out":B,"ms":N,"stderr":"…"}`

use crate::snippets::Output;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The policy every command from the page runs under (on top of the system's and the user's
/// policy files): nothing is written, deleted, executed or signalled, whatever the command
/// line says (`find -delete`, `-exec`, a redirect inside `gvnix sh`).
pub const READ_ONLY_POLICY: &str = r#"{"version":1,"deny":[{"class":"write"},{"class":"delete"},{"class":"exec"},{"class":"admin"}]}"#;

/// The same for a run that saves a snapshot (owner 2026-12-28): that one write is allowed. The
/// server puts the option in itself, with a name it checked; a typed one meets the policy above.
pub const SNAPSHOT_POLICY: &str = r#"{"version":1,"deny":[{"class":"write","except_actions":["gvnix.snapshot.write"]},{"class":"delete"},{"class":"exec"},{"class":"admin"}]}"#;

/// The same for a run that makes a file index (owner 2026-12-28): the server builds the whole
/// command, with a file of the user's own place.
pub const INDEX_POLICY: &str = r#"{"version":1,"deny":[{"class":"write","except_actions":["updatedb.write"]},{"class":"delete"},{"class":"exec"},{"class":"admin"}]}"#;

/// How long making an index may take: a whole computer has millions of files.
pub const INDEX_TIME: Duration = Duration::from_secs(3 * 3600);

/// One run's handles: its id (in the start event), the page's socket (a hang-up stops the
/// run) and the flag `POST /api/cancel` sets (owner 2026-12-12: Cancel stops it as ^C does,
/// even when a tunnel or a proxy keeps the connection open).
pub struct RunCtl {
    /// The run's place among those that may run at once; given back when the command has
    /// ended, before the page hears of the end: it may start the next one at once.
    pub slot: Option<Slot>,
    pub id: String,
    pub peer_fd: Option<PeerFd>,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
    /// The processors that all commands share.
    pub cpu: Option<Arc<gvnix_sys::CpuShare>>,
    /// The page may offer to delete files of this result, except in these folders; `None`:
    /// none of them.
    pub deletable: Option<serde_json::Value>,
    /// The fields to ask for so that each row also has its file's kind ([`kinds_select`]).
    pub kinds: Option<String>,
}

/// The `--select` with which a list of files also tells what each file is, for the page's
/// icons: the fields it has anyway, then `kind`. `None`: the rows have it, cannot have it, or
/// the user chose the fields. The page gets the kinds beside the rows ([`take_kind`]), so that
/// the result stays that of the command typed.
pub fn kinds_select(argv: &[String], described: &serde_json::Value) -> Option<String> {
    // for these it costs nothing: the directory tells it (the same number of `statx` calls
    // with it). The schema cannot say so: its cost there is `Stat`, for the files whose
    // directory does not tell.
    if !matches!(argv[0].as_str(), "find" | "ls") || argv.iter().any(|a| a.starts_with("--")) {
        return None;
    }
    let fields = described["schema"]["fields"].as_array()?;
    let present: Option<Vec<&str>> = described["present"]
        .as_array()?
        .iter()
        .map(serde_json::Value::as_str)
        .collect();
    let present = present?;
    let path = |f: &serde_json::Value| {
        f["type"] == "Path" && f["name"].as_str().is_some_and(|n| present.contains(&n))
    };
    let can = described["output"] == "Rows"
        && described["supports"]["projection_pushdown"] == true
        && !present.contains(&"kind")
        && fields.iter().any(|f| f["name"] == "kind")
        && fields.iter().any(path);
    can.then(|| format!("{},kind", present.join(",")))
}

/// Takes the kind, the last field asked for, out of a row. In a text a quote is escaped, so
/// this cannot be part of a name.
fn take_kind(row: &mut String) -> Option<String> {
    // not known: no kind, and no column of its own either
    if let Some(rest) = row.strip_suffix(",\"kind\":null}") {
        row.truncate(rest.len());
        row.push('}');
        return None;
    }
    let at = row.rfind(",\"kind\":\"")?;
    let kind = row[at + 9..].strip_suffix("\"}")?;
    if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let kind = kind.to_string();
    row.truncate(at);
    row.push('}');
    Some(kind)
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub timeout: Duration,
    pub max_rows: usize,
    pub max_stderr: usize,
    /// Threads for one command; `None`: as many as it likes.
    pub threads: Option<usize>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(300),
            max_rows: 10_000,
            max_stderr: 64 * 1024,
            threads: None,
        }
    }
}

/// The read-only policy merged with one already in the environment (both apply).
pub fn restrict_policy(existing: Option<&str>) -> String {
    merged(existing, READ_ONLY_POLICY)
}

/// `ours` merged with a policy already in the environment (both apply).
pub fn merged(existing: Option<&str>, ours: &str) -> String {
    let Some(e) = existing.filter(|e| !e.trim().is_empty()) else {
        return ours.to_string();
    };
    let mine: serde_json::Value = serde_json::from_str(ours).expect("valid");
    match serde_json::from_str::<serde_json::Value>(e) {
        Ok(mut v) => {
            let extra = mine["deny"].as_array().cloned().unwrap_or_default();
            match v.get_mut("deny").and_then(|d| d.as_array_mut()) {
                Some(d) => d.extend(extra),
                None => v["deny"] = serde_json::Value::Array(extra),
            }
            v.to_string()
        }
        // the child refuses everything with an unparsable policy, as it should
        Err(_) => e.to_string(),
    }
}

/// Where the events go; `false` from `send` means the page went away.
pub trait Sink {
    fn send(&mut self, line: &str) -> bool;
}

/// Kills the child when dropped (the page went away, a limit was hit, a panic).
struct Guard(Arc<Mutex<Child>>);
impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut c) = self.0.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub struct Outcome {
    pub code: Option<i32>,
    pub rows: usize,
    /// How it ended, for the log: `done`, `cancelled`, `page hung up`, `page gone`,
    /// `row limit`, `time limit`, `not started`.
    pub how: &'static str,
}

/// The page's socket, to ask whether it is still there.
#[cfg(unix)]
pub type PeerFd = std::os::fd::RawFd;
#[cfg(windows)]
pub type PeerFd = std::os::windows::io::RawSocket;

pub fn peer_fd(s: &std::net::TcpStream) -> PeerFd {
    #[cfg(unix)]
    return std::os::fd::AsRawFd::as_raw_fd(s);
    #[cfg(windows)]
    return std::os::windows::io::AsRawSocket::as_raw_socket(s);
}

#[cfg(windows)]
use gvnix_sys::peer_hung_up;

/// Whether the other end of the connection has closed it (the page cancelled, the tab
/// closed): `poll` with no wait for a hang-up on the socket.
#[cfg(target_os = "linux")]
fn peer_hung_up(fd: std::os::fd::RawFd) -> bool {
    // libc's poll: nix 0.31 neither names POLLRDHUP nor reports it in `revents`
    let hangup = libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR;
    let mut p = libc::pollfd {
        fd,
        events: hangup,
        revents: 0,
    };
    // SAFETY: one valid pollfd, no wait. The connection's socket stays open for as long as
    // `run` runs (the caller owns it), and `run` joins the watchdog, the only caller, before
    // it returns.
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    n > 0 && p.revents & hangup != 0
}

/// macOS has no POLLRDHUP; kqueue's read filter sets EV_EOF as soon as the peer shuts its side,
/// even with bytes still unread (a TLS close_notify before the FIN).
#[cfg(target_os = "macos")]
fn peer_hung_up(fd: std::os::fd::RawFd) -> bool {
    // SAFETY: a fresh kqueue, closed below; one change and one event buffer on the stack; no
    // wait. `fd` stays open while the watchdog runs (as on Linux).
    unsafe {
        let kq = libc::kqueue();
        if kq < 0 {
            return false;
        }
        let change = libc::kevent {
            ident: fd as libc::uintptr_t,
            filter: libc::EVFILT_READ,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: 0,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let mut ev: libc::kevent = std::mem::zeroed();
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let n = libc::kevent(kq, &change, 1, &mut ev, 1, &zero);
        libc::close(kq);
        n > 0 && (ev.flags & (libc::EV_EOF | libc::EV_ERROR) != 0)
    }
}

/// One running command, counted while this lives.
pub struct Slot(Arc<std::sync::atomic::AtomicUsize>);

impl Slot {
    /// A place among `max`; `None` when all are taken.
    pub fn take(running: &Arc<std::sync::atomic::AtomicUsize>, max: usize) -> Option<Slot> {
        let before = running.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let slot = Slot(running.clone());
        (before < max).then_some(slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Runs `argv` (an applet and its arguments) with `exe` (gvnix itself) and streams it to `out`.
#[allow(clippy::too_many_arguments)]
pub fn run(
    exe: &Path,
    argv: &[String],
    output: Output,
    fields: &serde_json::Value,
    cwd: &Path,
    restrict: &str,
    limits: &Limits,
    out: &mut dyn Sink,
    mut ctl: RunCtl,
) -> Outcome {
    let t0 = Instant::now();
    let start = serde_json::json!({"type": "start", "id": ctl.id, "argv": argv,
        "output": output, "fields": fields, "protected": ctl.deletable});
    if !out.send(&start.to_string()) {
        return Outcome {
            code: None,
            rows: 0,
            how: "page gone",
        };
    }
    let mut cmd = Command::new(exe);
    // `--emit jsonl` right after the applet's name: at the end it would follow a `--` in the
    // snippet and be read as an operand (`grep -r -- TEXT DIR --emit jsonl`)
    // (`snapshot diff`: after both words)
    let head = if argv[0] == "snapshot" { 2 } else { 1 };
    cmd.args(&argv[..head]);
    if output == Output::Rows {
        cmd.args(["--emit", "jsonl"]);
        if let Some(select) = &ctl.kinds {
            cmd.args(["--select", select]);
        }
    }
    cmd.args(&argv[head..])
        .current_dir(cwd)
        .env("GVNIX_RESTRICT_POLICY", restrict)
        // the page shows them with the result
        .env("GVNIX_NOTES", "on")
        .env_remove("GVNIX_PIPE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(n) = limits.threads {
        cmd.env("GVNIX_THREADS", n.to_string());
    }
    // a group of its own: when the server is killed while a command is stopped (its share of the
    // processors was used up), the system ends it, instead of leaving it stopped for ever
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    // no console window of its own when the server has none (started by an icon)
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            drop(ctl.slot.take());
            let end = serde_json::json!({"type": "end", "code": null, "rows": 0,
                "truncated": false, "timed_out": false, "stopped": null, "ms": 0,
                "stderr_truncated": false,
                "stderr": format!("cannot start {}: {e}", exe.display())});
            out.send(&end.to_string());
            return Outcome {
                code: None,
                rows: 0,
                how: "not started",
            };
        }
    };
    // it ends with this server, however that ends; without that it runs all the same
    #[cfg(windows)]
    let _ = gvnix_sys::end_with_us(&child);
    let member = ctl.cpu.take().and_then(|c| c.add(&child).ok());
    let stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let child = Arc::new(Mutex::new(child));
    // dropped in this order also by a panic: nobody waits for the command before it has left
    let guard = Guard(child.clone());
    let member = member;

    // stderr, bounded, in its own thread (a full stderr pipe must not stall the child)
    let max_err = limits.max_stderr;
    let err_thread = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut cut = false;
        let mut buf = [0u8; 8192];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = max_err.saturating_sub(kept.len());
                    cut |= n > room;
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        (kept, cut)
    });

    // a watchdog kills the child at the time limit, or as soon as the page hangs up: a
    // command that prints only at its end (`du … ORDER BY size`) gives no write that could
    // notice it, and would walk on for minutes for nobody (owner 2026-12-12: 13 du at once)
    let timed_out = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hung_up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watchdog = {
        let (child, timed_out, hung_up, done, timeout) = (
            child.clone(),
            timed_out.clone(),
            hung_up.clone(),
            done.clone(),
            limits.timeout,
        );
        let (peer_fd, cancel, cancelled) = (ctl.peer_fd, ctl.cancel.clone(), cancelled.clone());
        std::thread::spawn(move || {
            let end = Instant::now() + timeout;
            while Instant::now() < end {
                if done.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    // Cancel: SIGKILL at once (a read-only command has nothing to save)
                    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                    if let Ok(mut c) = child.lock() {
                        let _ = c.kill();
                    }
                    return;
                }
                if peer_fd.is_some_and(peer_hung_up) {
                    hung_up.store(true, std::sync::atomic::Ordering::Relaxed);
                    if let Ok(mut c) = child.lock() {
                        let _ = c.kill();
                    }
                    return;
                }
                std::thread::park_timeout(Duration::from_millis(100));
            }
            if !done.load(std::sync::atomic::Ordering::Relaxed) {
                timed_out.store(true, std::sync::atomic::Ordering::Relaxed);
                if let Ok(mut c) = child.lock() {
                    let _ = c.kill();
                }
            }
        })
    };

    let mut rows = 0usize;
    let mut truncated = false;
    let mut gone = false;
    let mut batch: Vec<String> = Vec::new();
    let mut last = Instant::now();
    let kind = if output == Output::Rows {
        "rows"
    } else {
        "lines"
    };
    // the file's kind of each row of the batch
    let with_kinds = output == Output::Rows && ctl.kinds.is_some();
    let mut kinds: Vec<Option<String>> = Vec::new();
    let flush = |batch: &mut Vec<String>, kinds: &mut Vec<Option<String>>, out: &mut dyn Sink| {
        if batch.is_empty() {
            return true;
        }
        let mut line = format!("{{\"type\":\"{kind}\",\"{kind}\":[{}]", batch.join(","));
        if with_kinds {
            line += &format!(",\"kinds\":{}", serde_json::json!(kinds));
        }
        line.push('}');
        batch.clear();
        kinds.clear();
        out.send(&line)
    };
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        let text = String::from_utf8_lossy(&line);
        let mut item = match output {
            // a row from gvnix is one JSON object; anything else is shown as text
            Output::Rows => {
                if serde_json::from_str::<serde::de::IgnoredAny>(&text).is_ok()
                    && text.starts_with('{')
                {
                    text.into_owned()
                } else {
                    serde_json::json!({ "line": text }).to_string()
                }
            }
            Output::Text => serde_json::Value::String(text.into_owned()).to_string(),
        };
        if rows == limits.max_rows {
            truncated = true;
            break;
        }
        if with_kinds {
            kinds.push(take_kind(&mut item));
        }
        batch.push(item);
        rows += 1;
        if batch.len() >= 500 || last.elapsed() >= Duration::from_millis(100) {
            if !flush(&mut batch, &mut kinds, out) {
                gone = true;
                break;
            }
            last = Instant::now();
        }
    }
    if !gone && !flush(&mut batch, &mut kinds, out) {
        gone = true;
    }
    gone |= hung_up.load(std::sync::atomic::Ordering::Relaxed);
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    watchdog.thread().unpark();
    let _ = watchdog.join();
    // a truncated run or a page that went away: stop the child now
    if (truncated || gone)
        && let Ok(mut c) = child.lock()
    {
        let _ = c.kill();
    }
    drop(member);
    let code = child
        .lock()
        .ok()
        .and_then(|mut c| c.wait().ok())
        .and_then(|s| s.code());
    drop(guard);
    drop(ctl.slot.take());
    let (err, err_cut) = err_thread.join().unwrap_or_default();
    let timed_out = timed_out.load(std::sync::atomic::Ordering::Relaxed);
    if !gone {
        // why the command stopped early: the row limit, the time limit, or not early at all
        let stopped = if truncated {
            Some("limit")
        } else if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            Some("cancelled")
        } else if timed_out {
            Some("timeout")
        } else {
            None
        };
        let end = serde_json::json!({"type": "end", "code": code, "rows": rows,
            "truncated": truncated, "timed_out": timed_out, "stopped": stopped,
            "stderr_truncated": err_cut,
            "ms": t0.elapsed().as_millis() as u64,
            "stderr": String::from_utf8_lossy(&err)});
        out.send(&end.to_string());
    }
    let how = if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
        "cancelled"
    } else if hung_up.load(std::sync::atomic::Ordering::Relaxed) {
        "page hung up"
    } else if gone {
        "page gone"
    } else if truncated {
        "row limit"
    } else if timed_out {
        "time limit"
    } else {
        "done"
    };
    Outcome { code, rows, how }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page may start its next command as soon as it reads the end of this one: the
    /// place is free by then (CI 848d720d: "4 commands are running already" after they ended).
    #[test]
    fn the_place_is_free_when_the_page_hears_of_the_end() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        struct Seen(Arc<AtomicUsize>, Vec<(bool, usize)>);
        impl Sink for Seen {
            fn send(&mut self, line: &str) -> bool {
                let end = line.contains(r#""type":"end""#);
                self.1.push((end, self.0.load(Ordering::SeqCst)));
                true
            }
        }
        let running = Arc::new(AtomicUsize::new(0));
        for exe in ["/bin/echo", "/no/such/program"] {
            let mut seen = Seen(running.clone(), Vec::new());
            run(
                Path::new(exe),
                &["hi".to_string()],
                Output::Text,
                &serde_json::Value::Null,
                Path::new("/"),
                READ_ONLY_POLICY,
                &Limits::default(),
                &mut seen,
                RunCtl {
                    slot: Slot::take(&running, 1),
                    cpu: None,
                    id: "x".into(),
                    peer_fd: None,
                    cancel: Arc::new(AtomicBool::new(false)),
                    deletable: None,
                    kinds: None,
                },
            );
            assert_eq!(
                seen.1.first(),
                Some(&(false, 1)),
                "{exe}: counted at the start"
            );
            assert_eq!(seen.1.last(), Some(&(true, 0)), "{exe}: free at the end");
        }
        let one = Slot::take(&running, 1);
        assert!(one.is_some() && Slot::take(&running, 1).is_none());
        assert_eq!(
            running.load(Ordering::SeqCst),
            1,
            "a refusal is not counted"
        );
    }

    #[test]
    fn the_kind_is_asked_for_only_when_the_user_chose_nothing() {
        let d = serde_json::json!({"output": "Rows", "present": ["path", "size"],
            "supports": {"projection_pushdown": true},
            "schema": {"fields": [{"name": "path", "type": "Path"}, {"name": "kind", "type": "Str"}]}});
        let ask = |line: &str, d: &serde_json::Value| {
            let argv: Vec<String> = line.split(' ').map(String::from).collect();
            kinds_select(&argv, d)
        };
        assert_eq!(ask("find t", &d).as_deref(), Some("path,size,kind"));
        assert_eq!(ask("ls t", &d).as_deref(), Some("path,size,kind"));
        for own in ["--select path", "--select=path", "--sql x", "--diff a"] {
            assert_eq!(ask(&format!("find t {own}"), &d), None, "{own}");
        }
        assert_eq!(ask("grep t", &d), None);
        let but = |k: &str, v: serde_json::Value| {
            let mut d = d.clone();
            d[k] = v;
            ask("find t", &d)
        };
        assert_eq!(but("present", serde_json::json!(["path", "kind"])), None);
        assert_eq!(but("present", serde_json::json!(["line", "lineno"])), None);
        assert_eq!(but("supports", serde_json::json!({})), None);
        assert_eq!(ask("find t", &serde_json::Value::Null), None);
    }

    #[test]
    fn a_row_without_its_kind_is_the_row_of_the_command() {
        let take = |s: &str| {
            let mut s = s.to_string();
            let k = take_kind(&mut s);
            (s, k)
        };
        let dir = Some("dir".to_string());
        assert_eq!(
            take(r#"{"path":"a","kind":"dir"}"#),
            (r#"{"path":"a"}"#.into(), dir)
        );
        // a file named `x,"kind":"dir` whose own kind is not known
        let odd = r#"{"path":"x,\"kind\":\"dir","kind":null}"#;
        let plain = r#"{"path":"x,\"kind\":\"dir"}"#;
        assert_eq!(take(odd), (plain.into(), None));
        assert_eq!(take(r#"{"line":"x"}"#), (r#"{"line":"x"}"#.into(), None));
    }

    #[test]
    fn merges_with_a_policy_already_in_the_environment() {
        let m = restrict_policy(Some(r#"{"version":1,"deny":[{"applets":["ps"]}]}"#));
        let v: serde_json::Value = serde_json::from_str(&m).unwrap();
        let d = v["deny"].as_array().unwrap();
        assert_eq!(d.len(), 5);
        assert_eq!(d[0]["applets"][0], "ps");
        assert_eq!(restrict_policy(None), READ_ONLY_POLICY);
        // unparsable stays as it is: the child then refuses everything
        assert_eq!(restrict_policy(Some("{bad")), "{bad");
    }
}
