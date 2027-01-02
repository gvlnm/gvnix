//! The 0.1 audit log and network deny rules (02 §9.4a, owner 2026-12-07 option B): a JSON
//! line per audited check, appended to a file named in `config.yml`, and a policy that
//! refuses a stage when that file cannot be opened (fail closed).

use crate::{AuditEvent, AuditSink, Decision, PolicyStore, Principal};
use gvnix_core::{Action, ActionClass};
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Appends one JSON line per [`AuditEvent`] to a file opened `O_APPEND` (created `0600`).
/// Each line is one `write`, so processes sharing the file do not interleave lines.
#[derive(Debug)]
pub struct JsonlAudit {
    file: Mutex<File>,
    path: PathBuf,
    uid: Option<u32>,
}

impl JsonlAudit {
    /// Opens (or creates, owner-only) `path` for appending. `uid` is the process's effective
    /// user, recorded on every line.
    pub fn open(path: &Path, uid: Option<u32>) -> std::io::Result<JsonlAudit> {
        let mut o = std::fs::OpenOptions::new();
        o.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            o.mode(0o600);
        }
        Ok(JsonlAudit {
            file: Mutex::new(o.open(path)?),
            path: path.to_path_buf(),
            uid,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The JSON line for `e` (without the newline), at `ts_ms`.
    pub fn line(&self, e: &AuditEvent<'_>, ts_ms: u128) -> String {
        let actions: Vec<serde_json::Value> = e.actions.iter().map(action_json).collect();
        let (decision, reason) = match e.decision {
            Decision::Allow | Decision::AllowWith(_) => ("allow", None),
            Decision::Deny { reason } => ("deny", Some(reason.as_str())),
        };
        let mut v = serde_json::json!({
            "ts_ms": ts_ms as u64,
            "pid": std::process::id(),
            "ppid": parent_pid(),
            "uid": self.uid,
            "principal": e.principal.id,
            "command": redact_command(e.command),
            "actions": actions,
            "decision": decision,
        });
        if let Some(r) = reason {
            v["reason"] = serde_json::Value::from(redact_command(r));
        }
        v.to_string()
    }
}

/// The parent process (api-0.134): a command started by another links to it in the log,
/// `retry`'s attempts to the `retry` line, a `gvnix sh` command to its shell's. `null` where
/// the platform has no parent id.
fn parent_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

fn action_json(a: &Action) -> serde_json::Value {
    let class = a.class.map(|c: ActionClass| format!("{c:?}"));
    let resources: Vec<serde_json::Value> = a
        .resources
        .iter()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null))
        .collect();
    serde_json::json!({ "name": a.name, "class": class, "resources": resources })
}

impl AuditSink for JsonlAudit {
    fn record(&self, e: &AuditEvent<'_>) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut line = self.line(e, ts);
        line.push('\n');
        if let Ok(mut f) = self.file.lock() {
            // one write: O_APPEND puts the whole line at the end
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// Refuses every action with one reason: the configuration cannot be honoured (the audit
/// file cannot be opened), so nothing runs unlogged.
#[derive(Clone, Debug)]
pub struct RefuseAll(pub String);

impl PolicyStore for RefuseAll {
    fn check(&self, _w: &Principal, _a: &[Action]) -> Decision {
        Decision::Deny {
            reason: self.0.clone(),
        }
    }
    fn check_path(&self, _w: &Principal, _p: &Path, _c: ActionClass, _a: &str) -> Decision {
        Decision::Deny {
            reason: self.0.clone(),
        }
    }
}

const SECRET_HEADERS: &[&str] = &["authorization:", "proxy-authorization:", "cookie:"];
const USER_OPTS: &[&str] = &["-u", "--user", "-U", "--proxy-user"];

/// `command` with literal secrets replaced by `***` (02 §9.4a): the password of
/// `scheme://user:pass@host`, of `-u user:pass` (and `--user`, `-U`, `--proxy-user`), the
/// value of an `Authorization`, `Proxy-Authorization` or `Cookie` header (up to the next
/// option or `|`), a literal `--oauth2-bearer TOKEN`, and the query of a web address. A `@cred:` reference is kept. The
/// command is argv joined by spaces, so this works on words.
pub fn redact_command(command: &str) -> String {
    let words: Vec<&str> = command.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut header = false;
    let mut curl = false;
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        match w {
            "curl" => curl = true,
            "|" | "__p__" => curl = false,
            _ => {}
        }
        if header {
            if w.starts_with('-') || w == "|" {
                header = false;
            } else {
                if out
                    .last()
                    .is_some_and(|l| l != "***" && !l.ends_with("***"))
                {
                    out.push("***".into());
                }
                i += 1;
                continue;
            }
        }
        let lower = w.to_ascii_lowercase();
        if let Some(h) = SECRET_HEADERS
            .iter()
            .find(|h| lower.trim_start_matches(['\'', '"']).starts_with(*h))
        {
            let start = w.len() - lower.trim_start_matches(['\'', '"']).len();
            let rest = &w[start + h.len()..];
            // the header's value: the rest of this word and the words up to the next option
            let value_words = words[i + 1..]
                .iter()
                .take_while(|x| !x.starts_with('-') && **x != "|");
            let by_reference = rest.contains("@cred:")
                || (rest.trim().is_empty() && value_words.clone().any(|x| x.contains("@cred:")));
            if by_reference {
                // a reference is not a secret; keep the header and its value as written
                out.push(w.to_string());
                let n = value_words.count();
                out.extend(words[i + 1..i + 1 + n].iter().map(|x| x.to_string()));
                i += 1 + n;
                continue;
            } else if rest.trim().is_empty() {
                out.push(w.to_string());
                header = true;
            } else {
                out.push(format!("{}***", &w[..start + h.len()]));
                header = true;
            }
            i += 1;
            continue;
        }
        if USER_OPTS.contains(&w) && i + 1 < words.len() {
            out.push(w.to_string());
            out.push(redact_user(words[i + 1]));
            i += 2;
            continue;
        }
        if w == "--oauth2-bearer" && i + 1 < words.len() {
            out.push(w.to_string());
            let t = words[i + 1];
            out.push(if t.starts_with("@cred:") {
                t.to_string()
            } else {
                "***".into()
            });
            i += 2;
            continue;
        }
        out.push(redact_query(&redact_url(w), curl));
        i += 1;
    }
    out.join(" ")
}

fn redact_user(u: &str) -> String {
    if u.starts_with("@cred:") {
        return u.to_string();
    }
    match u.split_once(':') {
        Some((name, _)) => format!("{name}:***"),
        None => u.to_string(),
    }
}

/// The query of a web address may hold a key (a signed link): `https://h/p?***`, also in
/// `--port in=https://h/p?QUERY#cred=NAME`. `curl`: an address may have no scheme there.
fn redact_query(w: &str, curl: bool) -> String {
    let low = w.to_ascii_lowercase();
    let web = low.contains("http://") || low.contains("https://");
    if !web && !(curl && (!w.starts_with('-') || low.starts_with("--url="))) {
        return w.to_string();
    }
    let (url, rest) = w.split_once('#').unwrap_or((w, ""));
    match (url.split_once('?'), rest) {
        (None, _) => w.to_string(),
        (Some((path, _)), "") => format!("{path}?***"),
        (Some((path, _)), rest) => format!("{path}?***#{rest}"),
    }
}

/// `scheme://user:pass@host…` → `scheme://user:***@host…`, in any word.
fn redact_url(w: &str) -> String {
    let Some(i) = w.find("://") else {
        return w.to_string();
    };
    let auth_start = i + 3;
    let rest = &w[auth_start..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let Some(at) = authority.rfind('@') else {
        return w.to_string();
    };
    let Some(colon) = authority[..at].find(':') else {
        return w.to_string();
    };
    format!(
        "{}{}:***{}",
        &w[..auth_start],
        &authority[..colon],
        &w[auth_start + at..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "canary-7d1e";

    #[test]
    fn secrets_are_redacted_and_references_kept() {
        let c = format!(
            "curl -sS -u bob:{CANARY} -H Authorization: Bearer {CANARY} -o x https://u:{CANARY}@h/p?q | to jsonl"
        );
        let r = redact_command(&c);
        assert!(!r.contains(CANARY), "{r}");
        assert_eq!(
            r,
            "curl -sS -u bob:*** -H Authorization: *** -o x https://u:***@h/p?*** | to jsonl"
        );
        for (c, want) in [
            (
                "curl -s h.test/a?sig=K --url=h/b?K http://h/c?K#top",
                "curl -s h.test/a?*** --url=h/b?*** http://h/c?***#top",
            ),
            ("curl h/a | ls what?.txt", "curl h/a | ls what?.txt"),
            ("retry curl HTTPS://h?K", "retry curl HTTPS://h?***"),
        ] {
            assert_eq!(redact_command(c), want);
        }
        let c = format!(
            "curl --oauth2-bearer {CANARY} --proxy-user p:{CANARY} -H Cookie: a={CANARY} u"
        );
        let r = redact_command(&c);
        assert!(!r.contains(CANARY), "{r}");
        let keep = "curl -u @cred:svc --oauth2-bearer @cred:api -H Authorization: Bearer {@cred:api.token} https://h/";
        assert_eq!(redact_command(keep), keep);
        for p in ["--port ", "--port="] {
            assert_eq!(
                redact_command(&format!("cat {p}in=https://h/a?sig={CANARY}#cred=w -n")),
                format!("cat {p}in=https://h/a?***#cred=w -n")
            );
        }
        let keep = "cat --port in=https://h/a#cred=w --port in=s3://b/k?cred=w";
        assert_eq!(redact_command(keep), keep);
        assert_eq!(redact_command("ls -l /etc"), "ls -l /etc");
        assert_eq!(
            redact_command("curl https://h:8080/x"),
            "curl https://h:8080/x"
        );
    }

    #[test]
    fn a_line_per_event_with_the_decision() {
        let dir = std::env::temp_dir().join(format!("gvnix-audit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.jsonl");
        let a = JsonlAudit::open(&p, Some(1000)).unwrap();
        let who = Principal::anonymous();
        let act = Action::new("curl.connect").resource(gvnix_core::Resource::Host("h".into()));
        let cmd = format!("curl -u x:{CANARY} https://h/");
        let deny = Decision::Deny {
            reason: "permission denied by policy: private address".into(),
        };
        for d in [&Decision::Allow, &deny] {
            a.record(&AuditEvent {
                principal: &who,
                command: &cmd,
                actions: std::slice::from_ref(&act),
                decision: d,
            });
        }
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains(CANARY));
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["decision"], "allow");
        assert_eq!(lines[0]["uid"], 1000);
        #[cfg(unix)]
        assert_eq!(
            lines[0]["ppid"],
            u64::from(std::os::unix::process::parent_id())
        );
        assert_eq!(lines[0]["actions"][0]["name"], "curl.connect");
        assert_eq!(lines[1]["decision"], "deny");
        assert_eq!(
            lines[1]["reason"],
            "permission denied by policy: private address"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
