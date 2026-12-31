//! telegram out-ports (02 §7.1.4): messages from a bot to people and groups. The rows or
//! lines that come at one time are one message, cut at line ends where Telegram's limit is. The
//! port only sends. Connections and the credential are s3's (`crate::s3`).
//!
//! The bot's token is part of the request's address, so no message here may show one: they name
//! the port (`telegram://CHAT`) and what Telegram says.

use crate::mqtt::Sink;
use crate::s3::{Stage, connector};
use gvnix_http::{Connector, Endpoint};
use gvnix_ports::TelegramTarget;
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Telegram's longest message, counted in UTF-16 units (never less than its own count).
const LONGEST: usize = 4096;
/// At most one message a second to a chat (Telegram's FAQ).
const PACE: Duration = Duration::from_secs(1);
/// A command that keeps running may send `max` messages again after this time.
const AGAIN: Duration = Duration::from_secs(3600);

/// The bot: where its server is, its token, and how to connect.
pub(crate) struct Bot {
    server: Endpoint,
    token: SecretString,
    connector: Connector,
}

/// A chat that wrote to the bot.
#[derive(Clone, Debug)]
pub struct TelegramChat {
    pub id: i64,
    /// `private`, `group`, `supergroup` or `channel`.
    pub kind: String,
    pub name: String,
}

/// What became of a request.
enum Failed {
    /// Telegram, or the way there, may do better later; perhaps it said when.
    Later(String, Option<u64>),
    /// The group has another number now.
    Moved(i64),
    Never(String),
}

impl Bot {
    pub(crate) fn new(st: &Stage<'_>, t: &TelegramTarget) -> Result<Self, String> {
        let server = Endpoint::parse(t.api.as_deref().unwrap_or("https://api.telegram.org"))?;
        let Some(cred) = &t.cred else {
            return Err(format!(
                "{}: no credential (cred=NAME, or credential: \"@cred:NAME\" in the profile; \
                 field token, from @BotFather)",
                t.uri()
            ));
        };
        let env = st.env.clone();
        let secret = gvnix_applet_api::cred::lookup(
            st.authz,
            &|k| env.get(&OsString::from(k)).cloned(),
            st.secrets.profile.as_deref(),
            &format!("{} secret.read", st.name),
            &format!("@cred:{cred}"),
            Some(server.host.trim_start_matches('[').trim_end_matches(']')),
        )
        .map_err(|e| format!("{}: {e}", t.uri()))?;
        let token = secret
            .get("token")
            .ok_or_else(|| format!("{}: @cred:{cred} has no field token", t.uri()))?;
        // it goes into the request's address: nothing but what @BotFather gives
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-".contains(&b);
        let ok = token.expose_secret().split_once(':').is_some_and(|(n, k)| {
            !n.is_empty()
                && !k.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && k.bytes().all(plain)
        });
        if !ok {
            return Err(format!(
                "{}: @cred:{cred}: the token is not one from @BotFather (123456:ABC…)",
                t.uri()
            ));
        }
        let scheme = if server.https { "https" } else { "http" };
        Ok(Self {
            token: token.clone(),
            connector: connector(st, scheme),
            server,
        })
    }

    /// One method of the Bot API: its `result`.
    fn call(&self, method: &str, body: &Value) -> Result<Value, Failed> {
        let io = |e: io::Error| {
            let t = match e.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "no answer".to_string(),
                _ => gvnix_sys::error_text(&e),
            };
            match e.kind() {
                // the policy, a certificate, no TLS here: later is no better
                io::ErrorKind::PermissionDenied
                | io::ErrorKind::InvalidData
                | io::ErrorKind::InvalidInput
                | io::ErrorKind::Unsupported => Failed::Never(t),
                _ => Failed::Later(t, None),
            }
        };
        let host = &self.server.host;
        let s = gvnix_http::open(&self.server, host, &self.connector, None).map_err(io)?;
        let target = format!("/bot{}/{method}", self.token.expose_secret());
        let headers = [
            ("host".to_string(), self.server.host_header(host)),
            ("content-type".to_string(), "application/json".to_string()),
        ];
        let body = body.to_string();
        let a = gvnix_http::exchange(s, "POST", &target, &headers, body.as_bytes()).map_err(io)?;
        let status = a.status;
        let text = a.text(16 * 1024 * 1024).map_err(io)?;
        let mut v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if v["ok"] == true {
            return Ok(v["result"].take());
        }
        let why = v["description"].as_str().unwrap_or("not Telegram's answer");
        let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
        let why = why.replace(self.token.expose_secret(), "***");
        let why = format!("{why} ({status})");
        if let Some(n) = v["parameters"]["migrate_to_chat_id"].as_i64() {
            return Err(Failed::Moved(n));
        }
        Err(match status {
            429 => Failed::Later(why, v["parameters"]["retry_after"].as_u64()),
            500.. => Failed::Later(why, None),
            // Telegram's answer to a token it does not know
            401 | 404 => Failed::Never(format!("{why}: is the token right?")),
            _ => Failed::Never(why),
        })
    }

    fn ask(&self, method: &str, body: &Value) -> Result<Value, String> {
        self.call(method, body).map_err(|f| match f {
            Failed::Later(m, _) | Failed::Never(m) => m,
            Failed::Moved(n) => format!("the group's number is {n} now"),
        })
    }

    /// The bot's name: the token works.
    pub(crate) fn name(&self) -> Result<String, String> {
        let me = self.ask("getMe", &json!({}))?;
        Ok(format!("@{}", me["username"].as_str().unwrap_or("?")))
    }

    /// The chats that wrote to the bot in the last day. The messages
    /// stay with Telegram for whoever reads them.
    pub(crate) fn chats(&self) -> Result<Vec<TelegramChat>, String> {
        let all = self.ask("getUpdates", &json!({ "limit": 100 }))?;
        let mut out: BTreeMap<i64, TelegramChat> = BTreeMap::new();
        for u in all.as_array().into_iter().flatten() {
            for part in u.as_object().into_iter().flat_map(|o| o.values()) {
                let c = &part["chat"];
                let Some(id) = c["id"].as_i64() else { continue };
                let text = |k: &str| c[k].as_str().map(str::to_string);
                let name = text("title")
                    .or_else(|| text("username").map(|u| format!("@{u}")))
                    .or_else(|| text("first_name"))
                    .unwrap_or_default();
                let name = name.chars().filter(|c| !c.is_control()).collect();
                let kind = text("type").unwrap_or_default();
                out.insert(id, TelegramChat { id, kind, name });
            }
        }
        Ok(out.into_values().collect())
    }
}

/// One chat: its number (as Telegram has it now) and when something was last sent there.
struct Chat {
    id: Value,
    name: String,
    last: Option<Instant>,
}

/// The port's end: takes the lines of one time, sends messages.
pub(crate) struct TelegramSink {
    bot: Bot,
    t: TelegramTarget,
    chats: Vec<Chat>,
    cancel: Arc<AtomicBool>,
    /// Messages sent in this run, or this hour of it.
    sent: u64,
    since: Instant,
    /// Lines that were not sent because of `max`.
    left_out: u64,
}

pub(crate) fn sink(st: &Stage<'_>, t: &TelegramTarget) -> Result<TelegramSink, String> {
    let chats = t.chats.iter().map(|c| Chat {
        id: c.parse::<i64>().map_or_else(|_| json!(c), |n| json!(n)),
        name: c.clone(),
        last: None,
    });
    Ok(TelegramSink {
        bot: Bot::new(st, t)?,
        chats: chats.collect(),
        t: t.clone(),
        cancel: st.cancel.clone(),
        sent: 0,
        since: Instant::now(),
        left_out: 0,
    })
}

impl TelegramSink {
    /// Sleeps, unless the run is cancelled.
    fn wait(&self, d: Duration) -> bool {
        let until = Instant::now() + d;
        while Instant::now() < until {
            if self.cancel.load(Ordering::Relaxed) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50).min(d));
        }
        true
    }

    /// `text` to every chat. One that fails does not keep it from the others.
    fn message(&mut self, text: &str) -> io::Result<()> {
        let mut bad = Vec::new();
        for i in 0..self.chats.len() {
            if let Err(m) = self.deliver(i, text) {
                bad.push(format!("telegram://{}: {m}", self.chats[i].name));
            }
        }
        if bad.is_empty() {
            return Ok(());
        }
        Err(io::Error::other(bad.join("; ")))
    }

    fn deliver(&mut self, i: usize, text: &str) -> Result<(), String> {
        let give_up = Instant::now() + Duration::from_secs(self.t.timeout().into());
        let mut pause = 1;
        loop {
            if let Some(l) = self.chats[i].last
                && !self.wait(PACE.saturating_sub(l.elapsed()))
            {
                return Err("interrupted".into());
            }
            let mut body = json!({
                "chat_id": self.chats[i].id,
                "text": text,
                "link_preview_options": { "is_disabled": true },
            });
            if self.t.silent {
                body["disable_notification"] = json!(true);
            }
            if let Some(n) = self.t.thread {
                body["message_thread_id"] = json!(n);
            }
            let r = self.bot.call("sendMessage", &body);
            self.chats[i].last = Some(Instant::now());
            match r {
                Ok(_) => return Ok(()),
                Err(Failed::Never(m)) => return Err(m),
                Err(Failed::Moved(n)) => {
                    if self.chats[i].id == json!(n) {
                        return Err(format!("the group's number is {n} now"));
                    }
                    eprintln!(
                        "gvnix: note: telegram://{}: the group's number is {n} now; write that one",
                        self.chats[i].name
                    );
                    self.chats[i].id = json!(n);
                }
                // an answer that did not come may still have been a message: twice is better
                // than never
                Err(Failed::Later(m, secs)) => {
                    let d = Duration::from_secs(secs.unwrap_or(pause).max(1));
                    if Instant::now() + d > give_up {
                        let told = secs.map(|s| format!("; it wants us to wait {s} s"));
                        return Err(format!("{m}{}", told.unwrap_or_default()));
                    }
                    if !self.wait(d) {
                        return Err("interrupted".into());
                    }
                    pause = (pause * 2).min(15);
                }
            }
        }
    }

    /// Says how many lines `max` kept back.
    fn rest(&mut self) -> io::Result<()> {
        let n = std::mem::take(&mut self.left_out);
        if n == 0 {
            return Ok(());
        }
        let lines = if n == 1 { "line" } else { "lines" };
        self.message(&format!(
            "… and {n} more {lines}, not sent (max={})",
            self.t.max()
        ))
    }
}

impl Sink for TelegramSink {
    fn send(&mut self, msgs: Vec<(String, Vec<u8>)>) -> io::Result<()> {
        if self.since.elapsed() > AGAIN {
            self.rest()?;
            self.sent = 0;
            self.since = Instant::now();
        }
        let lines = msgs.iter().map(|(_, b)| String::from_utf8_lossy(b)); // lint: allow(lossy) a message to people is text
        let mut bad = None;
        for (text, n) in messages(lines, self.t.each) {
            if self.sent >= self.t.max() {
                self.left_out += n;
                continue;
            }
            self.sent += 1;
            if let Err(e) = self.message(&text) {
                bad.get_or_insert(e);
            }
        }
        bad.map_or(Ok(()), Err)
    }

    fn end(&mut self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.rest()
    }
}

/// Lines as messages, each with how many lines it holds: as many lines as fit, or one each. A
/// line that is too long alone goes on in the next message. What is only white space is no
/// message (Telegram refuses it).
fn messages<S: AsRef<str>>(lines: impl Iterator<Item = S>, each: bool) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let (mut text, mut units, mut n) = (String::new(), 0, 0);
    for line in lines {
        let line = line.as_ref();
        let long = line.encode_utf16().count();
        if n > 0 && (each || units + 1 + long > LONGEST) {
            out.push((std::mem::take(&mut text), n));
            (units, n) = (0, 0);
        }
        if n > 0 {
            text.push('\n');
            units += 1;
        }
        n += 1;
        for c in line.chars() {
            if units + c.len_utf16() > LONGEST {
                out.push((std::mem::take(&mut text), 0));
                units = 0;
            }
            text.push(c);
            units += c.len_utf16();
        }
    }
    out.push((text, n));
    out.retain(|(t, _)| !t.trim().is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_messages() {
        let m = |l: &[&str], each| messages(l.iter(), each);
        assert_eq!(m(&["a", "", "b"], false), [("a\n\nb".to_string(), 3)]);
        assert_eq!(m(&["a", "", "b"], true), [("a".into(), 1), ("b".into(), 1)]);
        assert!(m(&[], false).is_empty() && m(&["", " "], false).is_empty());
        let x = "x".repeat(3000);
        let two = m(&[&x, &x, "end"], false);
        assert_eq!(two.len(), 2);
        assert_eq!((two[0].1, two[1].1), (1, 2));
        // a character outside the basic plane is two units, and is not cut
        let long = "😀".repeat(5000);
        let parts = m(&[&long], false);
        assert_eq!(parts.iter().map(|p| p.1).sum::<u64>(), 1);
        assert!(parts.iter().all(|p| p.0.encode_utf16().count() <= LONGEST));
        assert_eq!(parts.iter().map(|p| p.0.as_str()).collect::<String>(), long);
    }
}
