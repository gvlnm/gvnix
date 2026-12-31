//! nats ports (02 §7.1.3, a preview in release 0.1). Out: as mqtt ports (`crate::mqtt`'s
//! [`MsgPort`]): a subject that names no field gets the applet's text, one message per
//! line; one with `{field}`s gets one message per row. Core publish, JetStream (`js=true`)
//! or key-value puts (`kv=`, the subject is the key, `heartbeat=`). In: a subscription read
//! as the first stage's input. Connections, credentials and the CA are s3's (`crate::s3`):
//! `net.connect` per resolved address, `@cred:NAME` bound to the server's host, `ca=` read
//! under policy.

use crate::mqtt::{MsgPort, Sink};
use crate::s3::{Stage, TIMEOUT, connector, read_ca};
use gvnix_nats::{Auth, Config, Message, Mode, PubConfig, Publisher, SubConfig, Subscriber, Tls};
use gvnix_ports::NatsTarget;
use std::ffi::OsString;
use std::io;
use std::time::Duration;

/// The connection settings for a target: the server, its credential (fields `username`
/// and `password`, or `token`), TLS and `ca=`.
fn config(st: &Stage<'_>, t: &NatsTarget) -> Result<Config, String> {
    let auth = match &t.cred {
        None => Auth::None,
        Some(cred) => {
            let env = st.env.clone();
            let lookup_env = |k: &str| env.get(&OsString::from(k)).cloned();
            let host = t.host.trim_start_matches('[').trim_end_matches(']');
            let secret = gvnix_applet_api::cred::lookup(
                st.authz,
                &lookup_env,
                st.secrets.profile.as_deref(),
                &format!("{} secret.read", st.name),
                &format!("@cred:{cred}"),
                Some(host),
            )
            .map_err(|e| format!("{}: {e}", t.server()))?;
            use secrecy::ExposeSecret;
            match (
                secret.get("username"),
                secret.get("password"),
                secret.get("token"),
            ) {
                (Some(u), Some(p), _) => Auth::User {
                    user: u.expose_secret().to_string(),
                    pass: p.clone(),
                },
                (None, None, Some(tok)) => Auth::Token(tok.clone()),
                _ => {
                    return Err(format!(
                        "{}: @cred:{cred} needs the fields username and password, or token",
                        t.server()
                    ));
                }
            }
        }
    };
    let host = std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|h| h.trim().to_string())
        })
        .unwrap_or_else(|| "host".into());
    Ok(Config {
        host: t
            .host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string(),
        port: t.port(),
        connector: connector(st, "nats"),
        tls: match t.tls_required() {
            Some(true) => Tls::Required,
            Some(false) => Tls::Off,
            None => Tls::Auto,
        },
        ca_pem: read_ca(st, &t.uri(), t.ca.as_deref())?,
        name: t
            .name
            .clone()
            .unwrap_or_else(|| format!("gvnix-{host}-{}", std::process::id())),
        auth,
        timeout: t
            .timeout
            .map_or(TIMEOUT, |s| Duration::from_secs(u64::from(s))),
        needs_headers: t.jetstream(),
        label: t.server(),
    })
}

/// The publisher's side of an out-port.
pub(crate) struct NatsSink {
    publ: Publisher,
    /// `kv=`: `$KV.BUCKET.`, before every key.
    kv_prefix: Option<String>,
}

impl Sink for NatsSink {
    fn send(&mut self, msgs: Vec<(String, Vec<u8>)>) -> io::Result<()> {
        let mut out = Vec::with_capacity(msgs.len());
        for (subject, payload) in msgs {
            let subject = match &self.kv_prefix {
                Some(p) => {
                    gvnix_nats::valid_key(&subject)
                        .map_err(|w| io::Error::new(io::ErrorKind::InvalidInput, w))?;
                    format!("{p}{subject}")
                }
                None => subject,
            };
            out.push(Message { subject, payload });
        }
        self.publ.publish(&out)
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.publ.close();
        Ok(())
    }
}

/// An out-port's publisher (connected now, so a wrong server or credential fails the stage
/// before its applet runs).
pub(crate) fn publisher(st: &Stage<'_>, t: &NatsTarget) -> Result<NatsSink, String> {
    if t.subject.contains(['*', '>']) {
        return Err(format!(
            "{}: a subject to publish to has no wildcard (* or >); wildcards are for --port in=",
            t.uri()
        ));
    }
    if t.queue.is_some() || t.max.is_some() || t.idle.is_some() || t.run_for.is_some() {
        return Err(format!(
            "{}: queue=, max=, idle= and for= are for --port in=",
            t.uri()
        ));
    }
    let mut publ = Publisher::new(PubConfig {
        conn: config(st, t)?,
        mode: if t.jetstream() {
            Mode::JetStream {
                expect_stream: t.expect_stream.clone(),
            }
        } else {
            Mode::Core
        },
        heartbeat: t.heartbeat.map(|s| Duration::from_secs(u64::from(s))),
    });
    publ.connect().map_err(|e| e.to_string())?;
    Ok(NatsSink {
        publ,
        kv_prefix: t.kv.as_ref().map(|b| format!("$KV.{b}.")),
    })
}

/// Whether the subject (the key, with `kv=`) names fields (then the port needs rows).
pub(crate) fn wants_rows(t: &NatsTarget) -> bool {
    !gvnix_formats::template_fields(&t.subject).is_empty()
}

/// The out-port.
pub(crate) fn port(sink: NatsSink, t: &NatsTarget, format: Option<String>) -> MsgPort {
    MsgPort::new(
        Box::new(sink),
        t.subject.clone(),
        if t.kv.is_some() { "key" } else { "subject" },
        t.uri(),
        format,
    )
}

/// An in-port: the subscription as bytes, each message a line.
pub(crate) fn reader(st: &Stage<'_>, t: &NatsTarget) -> Result<Box<dyn io::Read + Send>, String> {
    if t.jetstream() || t.heartbeat.is_some() || t.expect_stream.is_some() {
        return Err(format!(
            "{}: js=, kv=, expect_stream= and heartbeat= are for output ports (reading \
             JetStream and key-value buckets comes after 0.1)",
            t.uri()
        ));
    }
    let secs = |s: Option<u32>| s.map(|s| Duration::from_secs(u64::from(s)));
    let s = Subscriber::new(SubConfig {
        conn: config(st, t)?,
        subject: t.subject.clone(),
        queue: t.queue.clone(),
        max: t.max,
        idle: secs(t.idle),
        run_for: secs(t.run_for),
        cancel: st.cancel.clone(),
    })
    .map_err(|e| e.to_string())?;
    Ok(Box::new(s))
}
