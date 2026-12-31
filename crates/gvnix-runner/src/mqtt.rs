//! mqtt out-ports (02 §7.1.2, a preview in release 0.1). A topic that names no field gets
//! what a file port would (the applet's text, `--emit`, `format=`), one message per line:
//! the port receives bytes. A topic with `{field}`s needs the row: the port receives rows
//! (`OutputTarget::Port { rows: true }`) and encodes each one (jsonl unless `format=`). Connections, credentials and the CA are s3's
//! (`crate::s3`): `net.connect` per resolved address, `@cred:NAME` bound to the broker's
//! host, `ca=` read under policy.

use crate::s3::{Stage, connector, read_ca};
use gvnix_core::{Frame, Message, Schema, Value};
use gvnix_formats::{Encoder, TemplateEncoder};
use gvnix_mqtt::{Publisher, Qos};
use gvnix_ports::{MqttTarget, OutPort, SendError};
use std::ffi::OsString;
use std::sync::Arc;

/// The publisher for a target: the broker, its credential (fields `username`, `password`),
/// TLS with `ca=`.
pub(crate) fn publisher(st: &Stage<'_>, t: &MqttTarget) -> Result<Publisher, String> {
    if t.will.is_some() && wants_rows(t) {
        return Err(format!(
            "{}: will= needs a topic without {{field}}s: the broker publishes it to one topic",
            t.uri()
        ));
    }
    let (username, password) = match &t.cred {
        None => (None, None),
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
            .map_err(|e| format!("{}: {e}", t.broker()))?;
            let user = secret.get("username").map(|u| {
                use secrecy::ExposeSecret;
                u.expose_secret().to_string()
            });
            if user.is_none() {
                return Err(format!(
                    "{}: @cred:{cred} has no field username (fields username[, password])",
                    t.broker()
                ));
            }
            (user, secret.get("password").cloned())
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
    Ok(Publisher::new(gvnix_mqtt::Config {
        endpoint: gvnix_s3::Endpoint {
            https: t.tls,
            host: t.host.clone(),
            port: t.port(),
        },
        connector: connector(st, if t.tls { "mqtts" } else { "mqtt" }),
        ca_pem: read_ca(st, &t.uri(), t.ca.as_deref())?,
        client_id: t
            .client_id
            .clone()
            .unwrap_or_else(|| format!("gvnix-{host}-{}", std::process::id())),
        username,
        password,
        qos: if t.qos == Some(0) {
            Qos::AtMostOnce
        } else {
            Qos::AtLeastOnce
        },
        retain: t.retain,
        name: t.broker(),
        will: t.will.as_ref().map(|w| gvnix_mqtt::Will {
            topic: t.topic.clone(),
            payload: w.as_bytes().to_vec(),
        }),
        keepalive: t.keepalive(),
    }))
}

/// Where a [`MsgPort`] sends its messages: an MQTT or NATS publisher.
pub(crate) trait Sink: Send {
    /// Publishes `(topic or subject, payload)` pairs; returns when the broker took them.
    fn send(&mut self, msgs: Vec<(String, Vec<u8>)>) -> std::io::Result<()>;
    /// The end of the stage (a polite goodbye); called again it does nothing.
    fn end(&mut self) -> std::io::Result<()>;
}

impl Sink for Publisher {
    fn send(&mut self, msgs: Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
        let msgs: Vec<gvnix_mqtt::Message> = msgs
            .into_iter()
            .map(|(topic, payload)| gvnix_mqtt::Message { topic, payload })
            .collect();
        self.publish(&msgs)
    }

    fn end(&mut self) -> std::io::Result<()> {
        self.disconnect();
        Ok(())
    }
}

/// Encoders for one schema: the topic's template and the payload's format.
struct Encoders {
    schema: Arc<Schema>,
    topic: TemplateEncoder,
    payload: Option<Box<dyn Encoder>>,
    header: Vec<u8>,
}

/// A message port (MQTT, NATS): rows or text lines in, one message per row or line out.
pub(crate) struct MsgPort {
    sink: Box<dyn Sink>,
    /// The topic's or subject's template.
    template: String,
    /// "topic" or "subject", for messages.
    what: &'static str,
    /// The port as messages show it.
    uri: String,
    format: Option<String>,
    enc: Option<Encoders>,
    /// Text mode: the start of a line not yet ended.
    pending: Vec<u8>,
}

/// Whether the topic names fields (then the port needs rows).
pub(crate) fn wants_rows(t: &MqttTarget) -> bool {
    !gvnix_formats::template_fields(&t.topic).is_empty()
}

impl MsgPort {
    pub(crate) fn new(
        sink: Box<dyn Sink>,
        template: String,
        what: &'static str,
        uri: String,
        format: Option<String>,
    ) -> Self {
        MsgPort {
            sink,
            template,
            what,
            uri,
            format,
            enc: None,
            pending: Vec::new(),
        }
    }

    /// Text mode: every complete line is a message (the last one, unended, at the end).
    fn lines(&mut self, b: &[u8], end: bool) -> Result<(), SendError> {
        self.pending.extend_from_slice(b);
        let cut = if end {
            self.pending.len()
        } else {
            match self.pending.iter().rposition(|&c| c == b'\n') {
                Some(i) => i + 1,
                None => return Ok(()),
            }
        };
        let rest = self.pending.split_off(cut);
        let done = std::mem::replace(&mut self.pending, rest);
        if done.is_empty() {
            return Ok(());
        }
        // every line, empty ones too; the terminator of the last one is not a line
        let body = done.strip_suffix(b"\n").unwrap_or(&done);
        let msgs: Vec<(String, Vec<u8>)> = body
            .split(|&c| c == b'\n')
            .map(|l| {
                (
                    self.template.clone(),
                    l.strip_suffix(b"\r").unwrap_or(l).to_vec(),
                )
            })
            .collect();
        if msgs.is_empty() {
            return Ok(());
        }
        self.sink.send(msgs).map_err(SendError::Io)
    }

    fn encoders(&mut self, schema: &Arc<Schema>) -> Result<&mut Encoders, String> {
        if self
            .enc
            .as_ref()
            .is_none_or(|e| !Arc::ptr_eq(&e.schema, schema))
        {
            let topic = TemplateEncoder::new(&self.template, schema)
                .map_err(|m| format!("{}: {}: {m}", self.uri, self.what))?;
            // text rows are sent as the line itself, other rows as jsonl, unless format=
            let text = schema.id == Schema::text().id;
            let name = self
                .format
                .clone()
                .unwrap_or_else(|| if text { "text".into() } else { "jsonl".into() });
            let payload = gvnix_formats::encoder(&name, schema)
                .map_err(|m| format!("{}: format: {m}", self.uri))?;
            if payload.is_none() && !text {
                // an applet's own text rendering is a whole report, not one row's message
                return Err(format!(
                    "{}: format=text is for text lines; these rows need jsonl, csv, … or \
                     fmt:TEMPLATE",
                    self.uri
                ));
            }
            let mut header = Vec::new();
            let mut payload = payload;
            if let Some(p) = &mut payload {
                // a CSV header line goes before every message's row: each message stands alone
                p.header(&mut header);
            }
            self.enc = Some(Encoders {
                schema: schema.clone(),
                topic,
                payload,
                header,
            });
        }
        Ok(self.enc.as_mut().expect("set"))
    }
}

fn chomp(mut b: Vec<u8>) -> Vec<u8> {
    if b.last() == Some(&b'\n') {
        b.pop();
        if b.last() == Some(&b'\r') {
            b.pop();
        }
    }
    b
}

fn io_err(m: String) -> SendError {
    SendError::Io(std::io::Error::other(m))
}

impl OutPort for MsgPort {
    fn send(&mut self, m: Message) -> Result<(), SendError> {
        let b = match m.body {
            Frame::Batch(b) => b,
            Frame::Bytes(b) => return self.lines(&b, false),
            Frame::Eos(_) => {
                self.lines(&[], true)?;
                return self.sink.end().map_err(SendError::Io);
            }
            _ => return Ok(()),
        };
        let (uri, what) = (self.uri.clone(), self.what);
        let e = self.encoders(&b.schema).map_err(io_err)?;
        let mut msgs = Vec::with_capacity(b.len());
        for row in b.iter() {
            let mut topic = Vec::new();
            e.topic.row(&e.schema, row, &mut topic);
            let topic = String::from_utf8(chomp(topic))
                .map_err(|_| io_err(format!("{uri}: a {what} that is not UTF-8")))?;
            let payload = match &mut e.payload {
                Some(p) => {
                    let mut out = e.header.clone();
                    p.row(&e.schema, row, &mut out);
                    chomp(out)
                }
                // text rows (format text): the line
                None => match row.first() {
                    Some(Value::Str(s)) => s.as_bytes().to_vec(),
                    Some(Value::Bytes(b)) => b.to_vec(),
                    _ => Vec::new(),
                },
            };
            msgs.push((topic, payload));
        }
        self.sink.send(msgs).map_err(SendError::Io)
    }

    fn close(&mut self, _st: gvnix_core::Status) {
        let _ = self.sink.end();
    }
}
