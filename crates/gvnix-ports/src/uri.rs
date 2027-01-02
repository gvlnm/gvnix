//! `--port NAME=URI` (02 §7, C4.3): the local schemes. `file:PATH`, `file:///ABS`, or a bare
//! path; `fd:N` (an inherited descriptor: `--port Big=fd:3 3>big.txt`); `null:`; `stdout:`;
//! `stderr:`. Parameters after `?`: `format=` (the port's own `--emit` format) and
//! `append=true` (`>>` instead of `>`). `s3://BUCKET/KEY` (02 §7.1, a preview in 0.1) takes
//! `key=`, `cred=NAME`, `region=`, `endpoint=` and `path_style=` too.
//! `mqtt://HOST[:PORT]/TOPIC` and `mqtts://…` (02 §7.1.2, a preview in 0.1; output only) take
//! `topic=`, `qos=0|1`, `retain=`, `cred=NAME`, `ca=PATH`, `client_id=`, `will=TEXT` and
//! `keepalive=S` (api-0.135); the topic is a template over the row's fields (`{field}`).
//! `nats://HOST[:PORT]/SUBJECT` (02 §7.1.3, a preview in 0.1; out and in) takes `subject=`,
//! `cred=`, `ca=`, `tls=`, `name=`, `js=`, `expect_stream=`, `kv=`, `heartbeat=`, `timeout=`
//! and, read, `queue=`, `max=`, `idle=`, `for=`.
//! `telegram://CHAT[,CHAT]` (02 §7.1.4; output only) takes `cred=`, `chat=`, `silent=`, `each=`,
//! `max=`, `timeout=`, `thread=` and `api=`. `https://HOST/PATH?QUERY#cred=NAME&ca=PATH` and
//! `http://…` (02 §7.1.5; input only): the query is the server's, ours come after the `#`.
//! Other network schemes are F4.

use std::path::PathBuf;

/// Where a port writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortTarget {
    /// One S3 object (02 §7.1, api-0.125).
    S3(Box<S3Target>),
    /// An MQTT broker and topic template (02 §7.1.2, api-0.127).
    Mqtt(Box<MqttTarget>),
    /// A NATS server and subject (02 §7.1.3, api-0.139).
    Nats(Box<NatsTarget>),
    /// People and groups that a Telegram bot writes to (02 §7.1.4, api-0.166).
    Telegram(Box<TelegramTarget>),
    /// A page or file of a web server, read only (02 §7.1.5, api-0.171).
    Http(Box<HttpTarget>),
    File(PathBuf),
    Fd(i32),
    Null,
    Stdout,
    Stderr,
}

/// A page or file of a web server (02 §7.1.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpTarget {
    pub url: gvnix_http::url::Url,
    /// The credential's name (fields `username` and `password`, or `token`).
    pub cred: Option<String>,
    /// A PEM file of CA certificates trusted for this server (as [`S3Target::ca`]).
    pub ca: Option<String>,
}

impl HttpTarget {
    pub fn parse(url: &str) -> Result<Self, String> {
        Ok(HttpTarget {
            url: gvnix_http::url::Url::parse(url).map_err(|e| e.message)?,
            cred: None,
            ca: None,
        })
    }

    /// As messages and actions show it: without its query.
    pub fn uri(&self) -> String {
        self.url.masked()
    }
}

/// An S3 object and how to reach it (02 §7.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct S3Target {
    pub bucket: String,
    pub key: String,
    /// `https://host[:port]` or `http://host[:port]`; `None`: AWS for the region.
    pub endpoint: Option<String>,
    /// `None`: `us-east-1`.
    pub region: Option<String>,
    /// `None`: virtual-hosted for AWS, path style for any other endpoint.
    pub path_style: Option<bool>,
    /// The credential's name (`cred=NAME`, a profile's `credential: "@cred:NAME"`).
    pub cred: Option<String>,
    /// A PEM file of CA certificates trusted for this endpoint instead of the system's
    /// roots (`ca=PATH`; `~/` is the home directory, a relative path the working directory).
    pub ca: Option<String>,
}

impl S3Target {
    /// `s3://bucket/key`, as messages show it.
    pub fn uri(&self) -> String {
        format!("s3://{}/{}", self.bucket, self.key)
    }
}

/// An MQTT broker and the topic its rows go to (02 §7.1.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MqttTarget {
    /// `mqtts://` (TLS).
    pub tls: bool,
    pub host: String,
    /// `None`: 1883, or 8883 with TLS.
    pub port: Option<u16>,
    /// A template over the row's fields (`alarms/{host}/disk`), `fmt:`'s syntax.
    pub topic: String,
    /// `None`: 1.
    pub qos: Option<u8>,
    pub retain: bool,
    /// The credential's name (fields `username`, `password`); `None`: anonymous.
    pub cred: Option<String>,
    /// A PEM file of CA certificates trusted for this broker (as [`S3Target::ca`]).
    pub ca: Option<String>,
    /// `None`: `gvnix-<host>-<pid>`.
    pub client_id: Option<String>,
    /// The last will (api-0.135, F34): what the broker publishes to the topic, with the
    /// port's QoS and retain flag, when the connection is lost without a goodbye (a crash,
    /// a dead node or network). Needs a topic without `{field}`s.
    pub will: Option<String>,
    /// Seconds (api-0.135); `None`: 60 with a will, else 0 (off). See [`Self::keepalive`].
    pub keepalive: Option<u16>,
}

impl MqttTarget {
    /// The keepalive in seconds: the given one, else 60 when there is a will (so the broker
    /// notices a dead node), else 0.
    pub fn keepalive(&self) -> u16 {
        self.keepalive
            .unwrap_or(if self.will.is_some() { 60 } else { 0 })
    }

    /// The port that is used: the given one, else 8883 with TLS, 1883 without.
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(if self.tls { 8883 } else { 1883 })
    }

    /// `mqtt://host[:port]` (no topic), as the broker's name in messages.
    pub fn broker(&self) -> String {
        let s = if self.tls { "mqtts" } else { "mqtt" };
        match self.port {
            Some(p) => format!("{s}://{}:{p}", self.host),
            None => format!("{s}://{}", self.host),
        }
    }

    /// `mqtt://host[:port]/topic-template`, as messages and actions show it.
    pub fn uri(&self) -> String {
        format!("{}/{}", self.broker(), self.topic)
    }
}

/// A NATS server and the subject (02 §7.1.3): a template over the row's fields for an
/// out-port (the key's, with `kv=`), a filter with wildcards for an in-port.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NatsTarget {
    pub host: String,
    /// `None`: 4222.
    pub port: Option<u16>,
    pub subject: String,
    /// The credential's name (fields `username` and `password`, or `token`).
    pub cred: Option<String>,
    /// A PEM file of CA certificates trusted for this server (as [`S3Target::ca`]).
    pub ca: Option<String>,
    /// `tls=`: `None` is TLS when the server requires it, or always with a credential or
    /// `ca=` (see [`Self::tls_required`]).
    pub tls: Option<bool>,
    /// The connection's name; `None`: `gvnix-<host>-<pid>`.
    pub name: Option<String>,
    /// JetStream: wait for each message's acknowledgement.
    pub js: bool,
    pub expect_stream: Option<String>,
    /// A key-value bucket: the subject is the key.
    pub kv: Option<String>,
    /// Seconds (kv): put the last value of each key again this often.
    pub heartbeat: Option<u32>,
    /// Seconds an answer may take; `None`: 30.
    pub timeout: Option<u32>,
    /// In-port: a queue group.
    pub queue: Option<String>,
    /// In-port: end after this many messages.
    pub max: Option<u64>,
    /// In-port: end after this many seconds without a message.
    pub idle: Option<u32>,
    /// In-port: end after this many seconds (`for=`).
    pub run_for: Option<u32>,
}

/// Telegram chats and how a bot writes to them (02 §7.1.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TelegramTarget {
    /// Numbers (a group's is negative) or `@name`s of public channels and groups.
    pub chats: Vec<String>,
    /// The credential's name (field `token`).
    pub cred: Option<String>,
    /// Without a sound.
    pub silent: bool,
    /// A message for each row or line.
    pub each: bool,
    /// Messages in one run (and one hour of a long one); `None`: 10.
    pub max: Option<u64>,
    /// Seconds to keep trying; `None`: 60.
    pub timeout: Option<u32>,
    /// A topic of a group that has them.
    pub thread: Option<i64>,
    /// Another Bot API server; `None`: Telegram's.
    pub api: Option<String>,
}

impl TelegramTarget {
    pub fn max(&self) -> u64 {
        self.max.unwrap_or(10)
    }

    pub fn timeout(&self) -> u32 {
        self.timeout.unwrap_or(60)
    }

    pub fn uri(&self) -> String {
        if self.chats.is_empty() {
            return "telegram".into(); // `gvnix ports chats CRED`: which chats is the question
        }
        format!("telegram://{}", self.chats.join(","))
    }

    /// `A,B` as chats.
    pub fn set_chats(&mut self, list: &str) {
        self.chats = list
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
    }
}

/// `-1001234`, `5550123` or `@some_channel`.
fn is_chat(c: &str) -> bool {
    match c.strip_prefix('@') {
        Some(n) => n.len() >= 4 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        None => c.parse::<i64>().is_ok_and(|n| n != 0),
    }
}

impl NatsTarget {
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(4222)
    }

    /// `nats://host[:port]` (no subject), as the server's name in messages.
    pub fn server(&self) -> String {
        match self.port {
            Some(p) => format!("nats://{}:{p}", self.host),
            None => format!("nats://{}", self.host),
        }
    }

    /// The subject published to: `$KV.BUCKET.<key template>` with `kv=`, else the subject.
    pub fn wire_subject(&self) -> String {
        match &self.kv {
            Some(b) => format!("$KV.{b}.{}", self.subject),
            None => self.subject.clone(),
        }
    }

    /// `nats://host[:port]/subject` (the `$KV.` subject with `kv=`), as messages and
    /// actions show it.
    pub fn uri(&self) -> String {
        format!("{}/{}", self.server(), self.wire_subject())
    }

    /// `Some(true)`: TLS is required; `Some(false)`: never; `None`: when the server asks.
    pub fn tls_required(&self) -> Option<bool> {
        match self.tls {
            Some(t) => Some(t),
            None if self.cred.is_some() || self.ca.is_some() => Some(true),
            None => None,
        }
    }

    /// JetStream (a `js=true` publish or a key-value put).
    pub fn jetstream(&self) -> bool {
        self.js || self.kv.is_some()
    }

    /// An in-port that ends by itself (`max=`, `idle=` or `for=`).
    pub fn bounded(&self) -> bool {
        self.max.is_some() || self.idle.is_some() || self.run_for.is_some()
    }
}

/// `HOST[:PORT]` of a broker (`[v6]:port` too).
pub fn split_host_port(hp: &str) -> Result<(String, Option<u16>), String> {
    if hp.is_empty() || hp.contains(['@', '/', '?', '#']) {
        return Err(format!("broker '{hp}': want HOST[:PORT], no user or path"));
    }
    match hp.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && (!h.contains(':') || h.ends_with(']')) => p
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .map(|p| (h.to_string(), Some(p)))
            .ok_or_else(|| format!("broker '{hp}': bad port")),
        _ => Ok((hp.to_string(), None)),
    }
}

/// A bucket name as S3 allows (3-63 of `a-z 0-9 . -`), so it is safe in a host name.
pub fn valid_bucket(b: &str) -> bool {
    (3..=63).contains(&b.len())
        && b.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-')
        && !b.starts_with(['.', '-'])
        && !b.ends_with(['.', '-'])
}

/// `?on_error=` (02 §7, C4.6): what a failed write to the port does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OnError {
    /// Stop the stage and report it (exit 1).
    #[default]
    Fail,
    /// Discard the port's rows from then on.
    Drop,
    /// Send them to another port of the same stage (a dead-letter port).
    Port(String),
    /// `--port in=` only: the other inputs are read when this one fails (exit 1 at the end).
    Skip,
}

/// A compression format of `?compress=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Packing {
    pub fn name(self) -> &'static str {
        match self {
            Packing::Gzip => "gzip",
            Packing::Bzip2 => "bzip2",
            Packing::Xz => "xz",
            Packing::Zstd => "zstd",
        }
    }

    /// The format a name ends in (`.tgz` is a packed name too).
    pub fn of_name(name: &str) -> Option<Packing> {
        let (stem, end) = name.rsplit('/').next()?.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        Some(match end {
            "gz" | "tgz" => Packing::Gzip,
            "bz2" | "tbz2" => Packing::Bzip2,
            "xz" | "txz" => Packing::Xz,
            "zst" | "tzst" => Packing::Zstd,
            _ => return None,
        })
    }
}

/// `?compress=`: how a port packs what it writes or unpacks what it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unpacking {
    /// Written: as the name ends, unless the data is packed already. Read: by the first bytes.
    #[default]
    Auto,
    /// Never.
    None,
    /// Always, in this format.
    As(Packing),
}

/// A parsed port URI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortSpec {
    pub target: PortTarget,
    /// `?format=jsonl`: overrides the stage's `--emit` for this port.
    pub format: Option<String>,
    /// `?append=true`.
    pub append: bool,
    /// `?on_error=fail|drop|port:NAME`.
    pub on_error: OnError,
    /// `?compress=auto|none|gzip|bzip2|xz|zstd`.
    pub compress: Unpacking,
    /// `?order=any` (`--port in=`): rows of several inputs as they arrive.
    pub any_order: bool,
    /// `?parallel=N` (`--port in=`): inputs that are read at the same time.
    pub parallel: Option<usize>,
    /// `?schema=@NAME|FILE|none` (`--port in=`): the fields of its records.
    pub schema: Option<String>,
    /// A profile's `schema:` or `schemas:`: the first that fits an input counts.
    pub schemas: Vec<SchemaFor>,
    /// `?select=LIST`, or a profile's `select:`: what each record of an input becomes.
    pub select: Option<String>,
}

/// A schema, and the inputs it is for (all conditions that are given have to hold).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaFor {
    /// `@NAME`, or a file; empty: an entry with `select` only.
    pub schema: String,
    /// `YYYY-MM-DD`: the date in the name of the input is this or a later one.
    pub from: Option<String>,
    /// A pattern for the key or path of the input.
    pub key: Option<String>,
    /// Fields that the first records have.
    pub has: Vec<String>,
    /// As [`PortSpec::select`], for these inputs.
    pub select: Option<String>,
}

impl SchemaFor {
    /// For every input.
    pub fn all(schema: &str) -> Self {
        SchemaFor {
            schema: schema.to_string(),
            ..SchemaFor::default()
        }
    }

    pub fn is_for_all(&self) -> bool {
        self.from.is_none() && self.key.is_none() && self.has.is_empty()
    }
}

impl PortSpec {
    /// A target with no settings.
    pub fn to(target: PortTarget) -> Self {
        PortSpec {
            target,
            format: None,
            append: false,
            on_error: OnError::Fail,
            compress: Unpacking::Auto,
            any_order: false,
            parallel: None,
            schema: None,
            schemas: Vec::new(),
            select: None,
        }
    }

    /// How this output packs, and whether also data that is packed already.
    pub fn packing(&self) -> Option<(Packing, bool)> {
        match (self.compress, &self.target) {
            (Unpacking::As(p), _) => Some((p, true)),
            (Unpacking::None, _) => None,
            // a name that is not UTF-8 may still end in .gz
            (Unpacking::Auto, PortTarget::File(f)) => {
                Packing::of_name(&f.to_string_lossy()).map(|p| (p, false)) // lint: allow(lossy) only the ending counts
            }
            (Unpacking::Auto, PortTarget::S3(t)) => Packing::of_name(&t.key).map(|p| (p, false)),
            _ => None,
        }
    }
}

/// `https://HOST/PATH?QUERY#cred=NAME&…`. A query belongs to the server; what comes after the
/// `#` is never sent, so our parameters are there. Messages do not repeat the query.
fn parse_web(uri: &str) -> Result<PortSpec, String> {
    let (url, ours) = uri.split_once('#').unwrap_or((uri, ""));
    let t = HttpTarget::parse(url)
        .map_err(|m| format!("{}: {m}", url.split(['?', '@']).next().unwrap_or("")))?;
    let name = t.uri();
    let query = t.url.target.split_once('?').map(|(_, q)| q.to_string());
    let mut spec = PortSpec::to(PortTarget::Http(Box::new(t)));
    for kv in query.iter().flat_map(|q| q.split('&')) {
        let k = kv.split('=').next().unwrap_or("");
        if !matches!(k, "" | "format" | "append" | "schema" | "select")
            && apply_params(&mut spec.clone(), kv).is_ok()
        {
            return Err(format!(
                "{name}: {k}= would be sent to the server: settings of the port come after a # \
                 (https://HOST/PATH#{k}=…); if it is the server's, write its first letter as \
                 %{:02X}",
                k.as_bytes()[0]
            ));
        }
    }
    apply_params(&mut spec, ours).map_err(|m| format!("{name}: {m}"))?;
    check(&spec)?;
    Ok(spec)
}

/// Parses one URI. A scheme is letters/digits/`+-.` of length ≥ 2 before `:` (so `C:\x` and
/// `./a:b` are paths); `file:` with a path that itself holds `:` keeps it.
pub fn parse_port_uri(uri: &str) -> Result<PortSpec, String> {
    let low = uri.get(..8).unwrap_or(uri).to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return parse_web(uri);
    }
    let (body, query) = match uri.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (uri, None),
    };
    let scheme = body.split_once(':').and_then(|(s, _)| {
        (s.len() >= 2
            && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
        .then_some(s)
    });
    let target = match scheme {
        None => {
            if body.is_empty() {
                return Err("an empty port URI".into());
            }
            PortTarget::File(PathBuf::from(body))
        }
        Some(s) => {
            let rest = &body[s.len() + 1..];
            match s {
                "file" => {
                    let p = rest.strip_prefix("//").unwrap_or(rest);
                    if p.is_empty() {
                        return Err(format!("'{uri}': file: needs a path"));
                    }
                    PortTarget::File(PathBuf::from(p))
                }
                "fd" => match rest.parse::<i32>() {
                    Ok(n) if n >= 0 => PortTarget::Fd(n),
                    _ => return Err(format!("'{uri}': fd: needs a descriptor number")),
                },
                "null" | "stdout" | "stderr" if !rest.is_empty() => {
                    return Err(format!("'{uri}': {s}: takes nothing after the colon"));
                }
                "s3" => {
                    let Some(rest) = rest.strip_prefix("//") else {
                        return Err(format!("'{uri}': s3: wants s3://BUCKET/KEY"));
                    };
                    let (bucket, key) = rest.split_once('/').unwrap_or((rest, ""));
                    if !valid_bucket(bucket) {
                        return Err(format!(
                            "'{uri}': bucket '{bucket}': 3-63 of a-z, 0-9, '.', '-'"
                        ));
                    }
                    PortTarget::S3(Box::new(S3Target {
                        bucket: bucket.to_string(),
                        key: key.to_string(),
                        ..S3Target::default()
                    }))
                }
                "mqtt" | "mqtts" => {
                    let Some(rest) = rest.strip_prefix("//") else {
                        return Err(format!("'{uri}': {s}: wants {s}://HOST[:PORT]/TOPIC"));
                    };
                    let (hp, topic) = rest.split_once('/').unwrap_or((rest, ""));
                    let (host, port) = split_host_port(hp).map_err(|m| format!("'{uri}': {m}"))?;
                    PortTarget::Mqtt(Box::new(MqttTarget {
                        tls: s == "mqtts",
                        host,
                        port,
                        topic: pct_decode(topic).map_err(|m| format!("'{uri}': {m}"))?,
                        ..MqttTarget::default()
                    }))
                }
                "nats" => {
                    let Some(rest) = rest.strip_prefix("//") else {
                        return Err(format!("'{uri}': nats: wants nats://HOST[:PORT]/SUBJECT"));
                    };
                    let (hp, subject) = rest.split_once('/').unwrap_or((rest, ""));
                    let (host, port) = split_host_port(hp)
                        .map_err(|m| format!("'{uri}': {}", m.replace("broker", "server")))?;
                    PortTarget::Nats(Box::new(NatsTarget {
                        host,
                        port,
                        subject: pct_decode(subject).map_err(|m| format!("'{uri}': {m}"))?,
                        ..NatsTarget::default()
                    }))
                }
                "telegram" => {
                    let Some(rest) = rest.strip_prefix("//") else {
                        return Err(format!("'{uri}': telegram: wants telegram://CHAT[,CHAT]"));
                    };
                    let mut t = TelegramTarget::default();
                    let list = pct_decode(rest).map_err(|m| format!("'{uri}': {m}"))?;
                    t.set_chats(list.trim_end_matches('/'));
                    PortTarget::Telegram(Box::new(t))
                }
                "null" => PortTarget::Null,
                "stdout" => PortTarget::Stdout,
                "stderr" => PortTarget::Stderr,
                other => {
                    return Err(format!(
                        "'{uri}': scheme '{other}' is not available yet (schemes: file:, fd:, \
                         null:, stdout:, stderr:, s3:, https:, http:, mqtt:, mqtts:, nats:, telegram:; write file:{body} for a path with a colon)"
                    ));
                }
            }
        }
    };
    let mut spec = PortSpec::to(target);
    if let Some(q) = query {
        apply_params(&mut spec, q).map_err(|m| format!("'{uri}': {m}"))?;
    }
    check(&spec).map_err(|m| format!("'{uri}': {m}"))?;
    Ok(spec)
}

/// Applies `format=…&append=…&on_error=…` to `spec` (an ad-hoc URI's, or a resolved
/// profile's: command-line parameters win, 02 §7.1).
pub fn apply_params(spec: &mut PortSpec, query: &str) -> Result<(), String> {
    for kv in query.split('&').filter(|p| !p.is_empty()) {
        // a scheme's own values are %-decoded; format=, append=, on_error= are as for files
        if let PortTarget::S3(t) = &mut spec.target
            && let Some((k, v)) = kv.split_once('=')
            && ["key", "cred", "region", "endpoint", "ca", "path_style"].contains(&k)
        {
            let v = pct_decode(v)?;
            match k {
                "key" => {
                    t.key = v;
                    continue;
                }
                "cred" if !v.is_empty() => {
                    t.cred = Some(v.strip_prefix("@cred:").unwrap_or(&v).to_string());
                    continue;
                }
                "region" if !v.is_empty() => {
                    t.region = Some(v);
                    continue;
                }
                "endpoint" if !v.is_empty() => {
                    t.endpoint = Some(v);
                    continue;
                }
                "ca" if !v.is_empty() => {
                    t.ca = Some(v);
                    continue;
                }
                "path_style" if v == "true" || v == "false" => {
                    t.path_style = Some(v == "true");
                    continue;
                }
                _ => {}
            }
        }
        if let PortTarget::Http(t) = &mut spec.target
            && let Some((k @ ("cred" | "ca"), v)) = kv.split_once('=')
            && !v.is_empty()
        {
            let v = pct_decode(v)?;
            match k {
                "cred" => t.cred = Some(v.strip_prefix("@cred:").unwrap_or(&v).to_string()),
                _ => t.ca = Some(v),
            }
            continue;
        }
        if let PortTarget::Mqtt(t) = &mut spec.target
            && let Some((k, v)) = kv.split_once('=')
            && [
                "topic",
                "qos",
                "retain",
                "cred",
                "ca",
                "client_id",
                "will",
                "keepalive",
            ]
            .contains(&k)
        {
            let v = pct_decode(v)?;
            match k {
                "topic" => {
                    t.topic = v;
                    continue;
                }
                "qos" if v == "0" || v == "1" => {
                    t.qos = Some(if v == "1" { 1 } else { 0 });
                    continue;
                }
                "retain" if v == "true" || v == "false" => {
                    t.retain = v == "true";
                    continue;
                }
                "cred" if !v.is_empty() => {
                    t.cred = Some(v.strip_prefix("@cred:").unwrap_or(&v).to_string());
                    continue;
                }
                "ca" if !v.is_empty() => {
                    t.ca = Some(v);
                    continue;
                }
                "client_id" if !v.is_empty() && v.len() <= 65535 => {
                    t.client_id = Some(v);
                    continue;
                }
                "will" if v.len() <= 65535 => {
                    t.will = Some(v);
                    continue;
                }
                "keepalive" => {
                    if let Ok(n) = v.parse::<u16>() {
                        t.keepalive = Some(n);
                        continue;
                    }
                }
                _ => {}
            }
        }
        if let PortTarget::Nats(t) = &mut spec.target
            && let Some((k, v)) = kv.split_once('=')
            && [
                "subject",
                "cred",
                "ca",
                "tls",
                "name",
                "js",
                "expect_stream",
                "kv",
                "heartbeat",
                "timeout",
                "queue",
                "max",
                "idle",
                "for",
            ]
            .contains(&k)
        {
            let v = pct_decode(v)?;
            let secs = |v: &str| v.parse::<u32>().ok().filter(|n| *n > 0);
            match k {
                "subject" => {
                    t.subject = v;
                    continue;
                }
                "cred" if !v.is_empty() => {
                    t.cred = Some(v.strip_prefix("@cred:").unwrap_or(&v).to_string());
                    continue;
                }
                "ca" if !v.is_empty() => {
                    t.ca = Some(v);
                    continue;
                }
                "tls" if v == "true" || v == "false" => {
                    t.tls = Some(v == "true");
                    continue;
                }
                "name" if !v.is_empty() && !v.chars().any(char::is_control) => {
                    t.name = Some(v);
                    continue;
                }
                "js" if v == "true" || v == "false" => {
                    t.js = v == "true";
                    continue;
                }
                "expect_stream" if !v.is_empty() => {
                    t.expect_stream = Some(v);
                    continue;
                }
                "kv" if !v.is_empty() => {
                    t.kv = Some(v);
                    continue;
                }
                "queue" if !v.is_empty() => {
                    t.queue = Some(v);
                    continue;
                }
                "max" => {
                    if let Some(n) = v.parse::<u64>().ok().filter(|n| *n > 0) {
                        t.max = Some(n);
                        continue;
                    }
                }
                "heartbeat" | "timeout" | "idle" | "for" => {
                    if let Some(n) = secs(&v) {
                        match k {
                            "heartbeat" => t.heartbeat = Some(n),
                            "timeout" => t.timeout = Some(n),
                            "idle" => t.idle = Some(n),
                            _ => t.run_for = Some(n),
                        }
                        continue;
                    }
                }
                _ => {}
            }
        }
        if let PortTarget::Telegram(t) = &mut spec.target
            && let Some((k, v)) = kv.split_once('=')
            && [
                "chat", "cred", "silent", "each", "max", "timeout", "thread", "api",
            ]
            .contains(&k)
        {
            let v = pct_decode(v)?;
            let flag = v == "true" || v == "false";
            let count = v.parse::<u32>().ok().filter(|n| *n > 0);
            let known = match k {
                "chat" => {
                    t.set_chats(&v);
                    true
                }
                "cred" if !v.is_empty() => {
                    t.cred = Some(v.strip_prefix("@cred:").unwrap_or(&v).to_string());
                    true
                }
                "api" if !v.is_empty() => {
                    t.api = Some(v);
                    true
                }
                "silent" if flag => {
                    t.silent = v == "true";
                    true
                }
                "each" if flag => {
                    t.each = v == "true";
                    true
                }
                "max" if count.is_some() => {
                    t.max = count.map(u64::from);
                    true
                }
                "timeout" if count.is_some() => {
                    t.timeout = count;
                    true
                }
                "thread" if count.is_some() => {
                    t.thread = count.map(i64::from);
                    true
                }
                _ => false,
            };
            if known {
                continue;
            }
        }
        match kv.split_once('=') {
            Some(("format", f)) if !f.is_empty() => spec.format = Some(f.to_string()),
            Some(("append", "true")) => spec.append = true,
            Some(("append", "false")) => spec.append = false,
            Some(("compress", "auto")) => spec.compress = Unpacking::Auto,
            Some(("compress", "none")) => spec.compress = Unpacking::None,
            Some(("compress", "gzip")) => spec.compress = Unpacking::As(Packing::Gzip),
            Some(("compress", "bzip2")) => spec.compress = Unpacking::As(Packing::Bzip2),
            Some(("compress", "xz")) => spec.compress = Unpacking::As(Packing::Xz),
            Some(("compress", "zstd")) => spec.compress = Unpacking::As(Packing::Zstd),
            Some(("order", "input")) => spec.any_order = false,
            Some(("order", "any")) => spec.any_order = true,
            Some(("parallel", n)) if matches!(n.parse(), Ok(1..=64)) => {
                spec.parallel = n.parse().ok();
            }
            Some(("schema", n)) if !n.is_empty() => spec.schema = Some(pct_decode(n)?),
            Some(("select", l)) if !l.is_empty() => {
                spec.select = Some(pct_decode(l)?);
                // it goes before those of a profile
                spec.schemas.iter_mut().for_each(|s| s.select = None);
            }
            Some(("on_error", "skip")) => spec.on_error = OnError::Skip,
            Some(("on_error", "fail")) => spec.on_error = OnError::Fail,
            Some(("on_error", "drop")) => spec.on_error = OnError::Drop,
            Some(("on_error", p)) if p.strip_prefix("port:").is_some_and(|n| !n.is_empty()) => {
                spec.on_error = OnError::Port(p["port:".len()..].to_string());
            }
            _ => {
                let s3 = match spec.target {
                    PortTarget::S3(_) => {
                        ", key=KEY, cred=NAME, region=R, endpoint=URL, path_style=true|false, \
                         ca=PATH"
                    }
                    PortTarget::Mqtt(_) => {
                        ", topic=T, qos=0|1, retain=true|false, cred=NAME, ca=PATH, client_id=ID, \
                         will=TEXT, keepalive=SECONDS"
                    }
                    PortTarget::Http(_) => ", cred=NAME, ca=PATH",
                    PortTarget::Nats(_) => {
                        ", subject=S, cred=NAME, ca=PATH, tls=true|false, name=N, js=true|false, \
                         expect_stream=NAME, kv=BUCKET, heartbeat=SECONDS, timeout=SECONDS, \
                         queue=GROUP, max=N, idle=SECONDS, for=SECONDS"
                    }
                    PortTarget::Telegram(_) => {
                        ", chat=NUMBER, cred=NAME, silent=true|false, each=true|false, max=N, \
                         timeout=SECONDS, thread=N, api=URL"
                    }
                    _ => "",
                };
                return Err(format!(
                    "unknown parameter '{kv}' (parameters: format=FMT, append=true, \
                     on_error=fail|drop|port:NAME (in: fail|skip), \
                     compress=auto|none|gzip|bzip2|xz|zstd; in: order=input|any, \
                     parallel=1..64, schema=@NAME|FILE|none, select=LIST{s3})"
                ));
            }
        }
    }
    Ok(())
}

/// What a whole spec must satisfy (after a profile's settings and the command line's).
pub fn check(spec: &PortSpec) -> Result<(), String> {
    if let Unpacking::As(_) = spec.compress
        && matches!(
            spec.target,
            PortTarget::Mqtt(_) | PortTarget::Nats(_) | PortTarget::Telegram(_)
        )
    {
        return Err("compress= is for files and S3 objects, not for messages".into());
    }
    if let PortTarget::Mqtt(t) = &spec.target {
        if t.topic.is_empty() {
            return Err(format!(
                "{}: a topic is needed ({}/TOPIC or ?topic=TOPIC)",
                t.broker(),
                t.broker()
            ));
        }
        if t.topic.contains(['+', '#']) {
            return Err(format!(
                "{}: a topic to publish to has no wildcard (+ or #)",
                t.uri()
            ));
        }
        if spec.append {
            return Err(format!("{}: append= is for files", t.uri()));
        }
        if t.ca.is_some() && !t.tls {
            return Err(format!("{}: ca= is for mqtts://", t.uri()));
        }
    }
    if let PortTarget::Telegram(t) = &spec.target {
        if t.chats.is_empty() {
            return Err(
                "telegram: a chat is needed (telegram://NUMBER; gvnix ports chats \
                        lists those that wrote to your bot)"
                    .into(),
            );
        }
        if let Some(c) = t.chats.iter().find(|c| !is_chat(c)) {
            return Err(format!(
                "telegram: chat '{c}' is not a number or an @name (a person's number: gvnix \
                 ports chats)"
            ));
        }
        if spec.append {
            return Err(format!("{}: append= is for files", t.uri()));
        }
        if let Some(a) = &t.api {
            // the token is part of every request
            let local = ["http://127.0.0.1", "http://[::1]", "http://localhost"];
            let here = local.iter().any(|l| {
                let rest = a.strip_prefix(l);
                rest.is_some_and(|r| r.is_empty() || r.starts_with(':') || r == "/")
            });
            if !a.starts_with("https://") && !here {
                return Err(format!(
                    "{}: api={a}: only https (http on this computer)",
                    t.uri()
                ));
            }
        }
    }
    if let PortTarget::Nats(t) = &spec.target {
        if t.subject.is_empty() {
            return Err(format!(
                "{}: a subject is needed ({}/SUBJECT or ?subject=SUBJECT)",
                t.server(),
                t.server()
            ));
        }
        if spec.append {
            return Err(format!("{}: append= is for files", t.uri()));
        }
        if spec.select.is_some() {
            return Err(format!(
                "{}: select= is for files, S3 objects and web addresses",
                t.uri()
            ));
        }
        if t.ca.is_some() && t.tls == Some(false) {
            return Err(format!("{}: ca= needs TLS (tls=false given)", t.uri()));
        }
        if let Some(b) = &t.kv
            && (b.is_empty()
                || !b
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)))
        {
            return Err(format!(
                "{}: bucket '{b}' is not [a-zA-Z0-9_-]+",
                t.server()
            ));
        }
        if t.heartbeat.is_some() && t.kv.is_none() {
            return Err(format!(
                "{}: heartbeat= is for key-value ports (kv=BUCKET)",
                t.uri()
            ));
        }
        if t.expect_stream.is_some() && !t.jetstream() {
            return Err(format!("{}: expect_stream= is for js=true or kv=", t.uri()));
        }
    }
    if let PortTarget::Http(t) = &spec.target {
        let u = t.uri();
        if t.url.userinfo.is_some() {
            return Err(format!(
                "{u}: a login in the address: keep it in a secret and write #cred=NAME"
            ));
        }
        if spec.append {
            return Err(format!("{u}: append= is for files"));
        }
        if t.ca.is_some() && !t.url.https {
            return Err(format!("{u}: ca= is for https://"));
        }
        if t.cred.is_some() && !t.url.https && !t.url.is_here() {
            return Err(format!(
                "{u}: a credential would be sent in the clear: only https:// (http:// on this \
                 computer)"
            ));
        }
    }
    if let PortTarget::S3(t) = &spec.target {
        if t.key.is_empty() || t.key.ends_with('/') {
            return Err(format!(
                "{}: an object key is needed (s3://BUCKET/KEY or ?key=KEY); prefixes are not \
                 supported yet",
                t.uri()
            ));
        }
        if spec.append {
            return Err(format!("{}: S3 objects cannot be appended to", t.uri()));
        }
        if let Some(e) = &t.endpoint
            && !(e.starts_with("https://") || e.starts_with("http://"))
        {
            return Err(format!(
                "{}: endpoint '{e}': want https://HOST[:PORT]",
                t.uri()
            ));
        }
        if t.ca.is_some()
            && t.endpoint
                .as_deref()
                .is_some_and(|e| e.starts_with("http://"))
        {
            return Err(format!("{}: ca= is for an https endpoint", t.uri()));
        }
    }
    Ok(())
}

/// `%XX` decoding of a parameter value (an object key may hold `&`, `?`, `%`).
fn pct_decode(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| format!("bad %-escape in '{s}'"))?;
            o.push(h);
            i += 3;
        } else {
            o.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(o).map_err(|_| format!("'{s}' is not UTF-8 after %-decoding"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(u: &str) -> PortTarget {
        parse_port_uri(u).unwrap().target
    }

    #[test]
    fn web_addresses() {
        let t = |u: &str| parse_port_uri(u).unwrap();
        let s =
            t("https://h:8443/a.gz?day=3&format=json&order=up#cred=@cred:w&order=any&ca=~/c.pem");
        let PortTarget::Http(h) = &s.target else {
            panic!("{s:?}");
        };
        assert_eq!(h.url.target, "/a.gz?day=3&format=json&order=up");
        assert_eq!(h.uri(), "https://h:8443/a.gz?…");
        assert_eq!(
            (h.cred.as_deref(), h.ca.as_deref()),
            (Some("w"), Some("~/c.pem"))
        );
        assert!(s.any_order && s.format.is_none());
        t("HTTP://localhost/x#cred=w");
        t("https://h/x?%63red=w");
        for (u, want) in [
            (
                "https://h/x?k=CANARY&cred=w",
                "cred= would be sent to the server",
            ),
            ("https://h/x?on_error=skip", "on_error= would be sent"),
            ("http://h/x?k=CANARY#cred=w", "in the clear"),
            ("http://127.evil.test/x#cred=w", "in the clear"),
            ("http://h/x#ca=c.pem", "ca= is for https"),
            ("https://u:CANARY@h/x", "a login in the address"),
            ("https://h/x?k=CANARY#key=v", "unknown parameter 'key=v'"),
            ("https://?k=CANARY", "No host part"),
            ("https://h/a b?k=CANARY", "Malformed"),
        ] {
            let e = parse_port_uri(u).unwrap_err();
            assert!(e.contains(want) && !e.contains("CANARY"), "{u}: {e}");
        }
    }

    #[test]
    fn nats_uris() {
        let PortTarget::Nats(n) = t("nats://h:4223/alarms.{host}.disk?cred=@cred:n&js=true") else {
            panic!()
        };
        assert_eq!(
            (n.host.as_str(), n.port(), n.subject.as_str()),
            ("h", 4223, "alarms.{host}.disk")
        );
        assert_eq!(
            (n.cred.as_deref(), n.js, n.tls_required()),
            (Some("n"), true, Some(true))
        );
        assert_eq!(n.uri(), "nats://h:4223/alarms.{host}.disk");
        let PortTarget::Nats(n) = t("nats://h/{host}.web?kv=health&heartbeat=30&tls=false") else {
            panic!()
        };
        assert_eq!(n.uri(), "nats://h/$KV.health.{host}.web");
        assert_eq!(
            (n.jetstream(), n.heartbeat, n.tls_required()),
            (true, Some(30), Some(false))
        );
        let PortTarget::Nats(n) = t("nats://h?subject=a.%3E&max=5&idle=2&queue=g") else {
            panic!()
        };
        assert_eq!(
            (n.subject.as_str(), n.max, n.bounded()),
            ("a.>", Some(5), true)
        );
        assert_eq!(n.tls_required(), None);
        for (u, why) in [
            ("nats://h", "a subject is needed"),
            ("nats://h/a?heartbeat=5", "heartbeat= is for key-value"),
            ("nats://h/a?kv=a.b", "bucket 'a.b'"),
            ("nats://h/a?expect_stream=S", "expect_stream= is for"),
            ("nats://h/a?ca=x&tls=false", "ca= needs TLS"),
            ("nats://h/a?max=0", "unknown parameter 'max=0'"),
            ("nats://h/a?append=true", "append= is for files"),
            ("nats:h/a", "wants nats://"),
            ("nats://u@h/a", "want HOST[:PORT]"),
        ] {
            let e = parse_port_uri(u).unwrap_err();
            assert!(e.contains(why), "{u}: {e}");
        }
    }

    #[test]
    fn telegram_uris() {
        let PortTarget::Telegram(g) =
            t("telegram://-1001234,@our_alarms?cred=@cred:ops&silent=true&max=3")
        else {
            panic!()
        };
        assert_eq!(g.chats, ["-1001234", "@our_alarms"]);
        assert_eq!(
            (g.cred.as_deref(), g.silent, g.each),
            (Some("ops"), true, false)
        );
        assert_eq!((g.max(), g.timeout()), (3, 60));
        assert_eq!(g.uri(), "telegram://-1001234,@our_alarms");
        for (u, why) in [
            ("telegram://", "a chat is needed"),
            ("telegram:5", "wants telegram://"),
            ("telegram://bob", "chat 'bob' is not a number"),
            ("telegram://5?token=1:A", "unknown parameter"),
            ("telegram://5?max=0", "unknown parameter"),
            ("telegram://5?append=true", "append= is for files"),
            ("telegram://5?api=http://bots.lan", "only https"),
            (
                "telegram://5?api=http://127.0.0.1.evil.example",
                "only https",
            ),
        ] {
            let e = parse_port_uri(u).unwrap_err();
            assert!(e.contains(why), "{u}: {e}");
        }
        t("telegram://5?api=http://127.0.0.1:8081");
        let s = parse_port_uri("telegram://5?format=fmt:{t} is {p}% full&cred=a").unwrap();
        assert_eq!(s.format.as_deref(), Some("fmt:{t} is {p}% full"));
    }

    #[test]
    fn mqtt_will_and_keepalive() {
        let PortTarget::Mqtt(t) =
            parse_port_uri("mqtt://h/health/web-1?will=%7B%22state%22%3A%22unknown%22%7D")
                .unwrap()
                .target
        else {
            panic!()
        };
        assert_eq!(t.will.as_deref(), Some(r#"{"state":"unknown"}"#));
        assert_eq!((t.keepalive, t.keepalive()), (None, 60));
        let PortTarget::Mqtt(t) = parse_port_uri("mqtt://h/t?keepalive=0&will=")
            .unwrap()
            .target
        else {
            panic!()
        };
        assert_eq!((t.will.as_deref(), t.keepalive()), (Some(""), 0));
        let PortTarget::Mqtt(t) = parse_port_uri("mqtt://h/t").unwrap().target else {
            panic!()
        };
        assert_eq!((t.will.as_deref(), t.keepalive()), (None, 0));
        for bad in [
            "mqtt://h/t?keepalive=70000",
            "mqtt://h/t?keepalive=-1",
            "mqtt://h/t?keepalive=x",
        ] {
            let e = parse_port_uri(bad).unwrap_err();
            assert!(e.contains("keepalive=SECONDS"), "{bad}: {e}");
        }
    }

    #[test]
    fn mqtt_brokers() {
        let sp = parse_port_uri(
            "mqtts://mq.lan:8884/alarms/{host}/disk?qos=0&retain=true&cred=@cred:mq&ca=~/ca.pem&format=fmt:{use_pct}",
        )
        .unwrap();
        assert_eq!(sp.format.as_deref(), Some("fmt:{use_pct}"));
        let PortTarget::Mqtt(t) = sp.target else {
            panic!()
        };
        assert_eq!(
            *t,
            MqttTarget {
                tls: true,
                host: "mq.lan".into(),
                port: Some(8884),
                topic: "alarms/{host}/disk".into(),
                qos: Some(0),
                retain: true,
                cred: Some("mq".into()),
                ca: Some("~/ca.pem".into()),
                client_id: None,
                will: None,
                keepalive: None,
            }
        );
        assert_eq!(t.uri(), "mqtts://mq.lan:8884/alarms/{host}/disk");
        let PortTarget::Mqtt(t) = parse_port_uri("mqtt://[::1]/a%20b").unwrap().target else {
            panic!()
        };
        assert_eq!(
            (t.host.as_str(), t.port(), t.topic.as_str()),
            ("[::1]", 1883, "a b")
        );
        let PortTarget::Mqtt(t) = parse_port_uri("mqtt://h?topic=x/y").unwrap().target else {
            panic!()
        };
        assert_eq!(t.topic, "x/y");
        // the scheme's own values are %-decoded, format= is taken as written (as for files)
        let sp = parse_port_uri("mqtt://h/t?topic=a%2Fb&format=fmt:{x}%").unwrap();
        assert_eq!(sp.format.as_deref(), Some("fmt:{x}%"));
        let PortTarget::Mqtt(t) = sp.target else {
            panic!()
        };
        assert_eq!(t.topic, "a/b");
        for (bad, why) in [
            ("mqtt://h", "a topic is needed"),
            ("mqtt://h/a/+", "no wildcard"),
            ("mqtt://h/a/#", "no wildcard"),
            ("mqtt:h/t", "wants mqtt://HOST[:PORT]/TOPIC"),
            ("mqtt://u@h/t", "no user"),
            ("mqtt://h:0/t", "bad port"),
            ("mqtt://h/t?qos=2", "qos=0|1"),
            ("mqtt://h/t?ca=/c.pem", "ca= is for mqtts://"),
            ("mqtt://h/t?append=true", "append= is for files"),
        ] {
            let e = parse_port_uri(bad).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }

    #[test]
    fn s3_objects() {
        let sp = parse_port_uri(
            "s3://logs-a/2026/12/06.csv?format=csv&cred=@cred:arch&region=eu-central-1\
             &endpoint=http://minio.lan:9000&path_style=true",
        )
        .unwrap();
        assert_eq!(sp.format.as_deref(), Some("csv"));
        let PortTarget::S3(got) = sp.target else {
            panic!()
        };
        assert_eq!(
            *got,
            S3Target {
                bucket: "logs-a".into(),
                key: "2026/12/06.csv".into(),
                endpoint: Some("http://minio.lan:9000".into()),
                region: Some("eu-central-1".into()),
                path_style: Some(true),
                cred: Some("arch".into()),
                ca: None,
            }
        );
        let PortTarget::S3(c) = t("s3://bkt/k?endpoint=https://s3.example:8199&ca=~/ca.pem") else {
            panic!()
        };
        assert_eq!(c.ca.as_deref(), Some("~/ca.pem"));
        let PortTarget::S3(t) = t("s3://bkt/x?key=a%26b%20c.txt") else {
            panic!()
        };
        assert_eq!(t.key, "a&b c.txt");
        for (bad, why) in [
            ("s3://bkt", "an object key is needed"),
            ("s3://bkt/dir/", "prefixes are not supported"),
            ("s3://Bkt/k", "bucket 'Bkt'"),
            ("s3:bkt/k", "wants s3://BUCKET/KEY"),
            ("s3://bkt/k?append=true", "cannot be appended"),
            ("s3://bkt/k?endpoint=ftp://x", "want https://"),
            ("s3://bkt/k?acl=public", "key=KEY, cred=NAME"),
            ("file:x?key=k", "unknown parameter 'key=k'"),
            (
                "s3://bkt/k?endpoint=http://x:9&ca=/c.pem",
                "ca= is for an https endpoint",
            ),
        ] {
            let e = parse_port_uri(bad).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }

    #[test]
    fn local_schemes_and_bare_paths() {
        assert_eq!(t("big.txt"), PortTarget::File("big.txt".into()));
        assert_eq!(t("./a:b"), PortTarget::File("./a:b".into()));
        assert_eq!(t("C:\\x.txt"), PortTarget::File("C:\\x.txt".into()));
        assert_eq!(t("file:logs.txt"), PortTarget::File("logs.txt".into()));
        assert_eq!(
            t("file:///var/out/l.jsonl"),
            PortTarget::File("/var/out/l.jsonl".into())
        );
        assert_eq!(t("file:a:b.txt"), PortTarget::File("a:b.txt".into()));
        assert_eq!(t("fd:3"), PortTarget::Fd(3));
        assert_eq!(t("null:"), PortTarget::Null);
        assert_eq!(t("stdout:"), PortTarget::Stdout);
        assert_eq!(t("stderr:"), PortTarget::Stderr);
        let s = parse_port_uri("file:x.jsonl?format=jsonl&append=true").unwrap();
        assert_eq!((s.format.as_deref(), s.append), (Some("jsonl"), true));
        assert_eq!(parse_port_uri("x").unwrap().on_error, OnError::Fail);
        assert_eq!(
            parse_port_uri("x?on_error=drop").unwrap().on_error,
            OnError::Drop
        );
        assert_eq!(
            parse_port_uri("x?on_error=port:Dead").unwrap().on_error,
            OnError::Port("Dead".into())
        );
        assert!(parse_port_uri("x?on_error=port:").is_err());
        assert!(parse_port_uri("x?on_error=retry").is_err());
    }

    #[test]
    fn errors_name_the_problem() {
        assert!(parse_port_uri("").is_err());
        assert!(
            parse_port_uri("fd:x")
                .unwrap_err()
                .contains("descriptor number")
        );
        assert!(
            parse_port_uri("null:x")
                .unwrap_err()
                .contains("takes nothing")
        );
        assert!(
            parse_port_uri("kafka://h/t")
                .unwrap_err()
                .contains("scheme 'kafka' is not available yet")
        );
        assert!(
            parse_port_uri("a.txt?mode=x")
                .unwrap_err()
                .contains("unknown parameter 'mode=x'")
        );
    }
}
