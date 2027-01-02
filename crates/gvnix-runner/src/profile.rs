//! Port profiles (02 §7.1, C4.9): `--port Big=@file/daily-logs[?params]`.
//!
//! `<scheme>/<name>.yml` is looked up in `ports/` under each search-path directory
//! (`./.gvnix`, `$GVNIX_HOME`, `/etc/gvnix`; the first that has it wins). With a profile
//! (`--profile prod` or `GVNIX_PROFILE=prod`), `<name>.prod.yml` next to it is laid over it.
//! Command-line parameters win over both. Each scheme defines its keys (`kind` must name the
//! scheme, `version` is 1; an unknown key is an error, so `pathh:` never passes silently),
//! and lists its secret keys: a file holding one must be mode 0600 and owned by the user,
//! or it is refused. The result is the same `PortSpec` an ad-hoc URI gives.

use gvnix_ports::{PortSpec, PortTarget};
use serde_norway::{Mapping, Value};
use std::path::{Path, PathBuf};

/// A resolved profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub spec: PortSpec,
    /// The files read, base first (for `port.profile.read` and messages).
    pub files: Vec<PathBuf>,
    /// Whether it holds a secret (then `port.profile.read` is about a `Secret` resource).
    pub secret: bool,
    /// `scheme/name`, as written.
    pub name: String,
}

/// One scheme's profile keys.
struct SchemeDef {
    name: &'static str,
    /// Keys besides `kind`, `version` and `options`.
    keys: &'static [&'static str],
    /// Keys whose values are secrets (none for the local schemes; F4's network schemes list
    /// `password`, `token`, `sasl_password`, `key`, …).
    secret_keys: &'static [&'static str],
}

const SCHEMES: &[SchemeDef] = &[
    SchemeDef {
        name: "file",
        keys: &["path", "schema", "schemas", "select"],
        secret_keys: &[],
    },
    SchemeDef {
        name: "fd",
        keys: &["fd"],
        secret_keys: &[],
    },
    SchemeDef {
        name: "null",
        keys: &[],
        secret_keys: &[],
    },
    SchemeDef {
        name: "stdout",
        keys: &[],
        secret_keys: &[],
    },
    SchemeDef {
        name: "stderr",
        keys: &[],
        secret_keys: &[],
    },
    // 02 §7.1 (a preview in 0.1): the credential is a reference, never a key in the file
    SchemeDef {
        name: "s3",
        keys: &[
            "bucket",
            "key",
            "region",
            "endpoint",
            "path_style",
            "credential",
            "ca",
            "schema",
            "schemas",
            "select",
        ],
        secret_keys: &[],
    },
    // 02 §7.1.5: input only; the credential is a reference
    SchemeDef {
        name: "http",
        keys: &["url", "credential", "ca", "schema", "schemas", "select"],
        secret_keys: &[],
    },
    // 02 §7.1.2 (a preview in 0.1): output only; the credential is a reference
    SchemeDef {
        name: "mqtt",
        keys: &[
            "broker",
            "topic",
            "qos",
            "retain",
            "credential",
            "ca",
            "client_id",
            "will",
            "keepalive",
        ],
        secret_keys: &[],
    },
    // 02 §7.1.3 (a preview in 0.1): out and in; the credential is a reference
    SchemeDef {
        name: "nats",
        keys: &[
            "server",
            "subject",
            "credential",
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
            "schema",
        ],
        secret_keys: &[],
    },
    // 02 §7.1.4: output only; the credential is a reference
    SchemeDef {
        name: "telegram",
        keys: &[
            "chats",
            "credential",
            "silent",
            "each",
            "max",
            "timeout",
            "thread",
            "api",
        ],
        secret_keys: &[],
    },
    // a scheme with a secret key, for the permission rule's tests
    #[cfg(test)]
    SchemeDef {
        name: "test",
        keys: &["host", "token"],
        secret_keys: &["token"],
    },
];

/// `options:` keys every scheme accepts (02 §7.1).
const OPTIONS: &[&str] = &[
    "format", "append", "on_error", "compress", "order", "parallel", "batch",
];

fn is_word(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// An `s3` profile's object (02 §7.1): `bucket` required, `key` here or as `?key=`.
fn s3_target(merged: &Mapping, base: &Path) -> Result<PortTarget, String> {
    let at = |k: &str| merged.get(Value::String(k.into()));
    let text = |k: &str| -> Result<Option<String>, String> {
        match at(k) {
            None => Ok(None),
            Some(Value::String(v)) if !v.is_empty() => Ok(Some(v.clone())),
            Some(other) => Err(format!(
                "{}: '{k}' is a non-empty string, not {}",
                base.display(),
                show(other)
            )),
        }
    };
    let Some(bucket) = text("bucket")? else {
        return Err(format!("{}: an s3 profile needs 'bucket'", base.display()));
    };
    if !gvnix_ports::valid_bucket(&bucket) {
        return Err(format!(
            "{}: bucket '{bucket}': 3-63 of a-z, 0-9, '.', '-'",
            base.display()
        ));
    }
    let cred = match text("credential")? {
        None => None,
        Some(c) => match c.strip_prefix("@cred:") {
            Some(n) if !n.is_empty() => Some(n.to_string()),
            _ => {
                return Err(format!(
                    "{}: credential is \"@cred:NAME\" (a secret), not a value",
                    base.display()
                ));
            }
        },
    };
    let path_style = match at("path_style") {
        None => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(other) => {
            return Err(format!(
                "{}: path_style is true or false, not {}",
                base.display(),
                show(other)
            ));
        }
    };
    Ok(PortTarget::S3(Box::new(gvnix_ports::S3Target {
        bucket,
        key: text("key")?.unwrap_or_default(),
        endpoint: text("endpoint")?,
        region: text("region")?,
        path_style,
        cred,
        ca: text("ca")?,
    })))
}

/// A `select:` line, checked.
fn select(v: &Value) -> Result<String, String> {
    let Some(text) = v.as_str().filter(|t| !t.trim().is_empty()) else {
        return Err(format!("select is a list of fields, not {}", show(v)));
    };
    crate::reshape::parse(text)?;
    Ok(text.to_string())
}

/// `schema: "@NAME"`, or `schemas:`, a list from the top: `{schema: "@NAME", from: DATE,
/// key: PATTERN, has: [FIELD, …], select: LIST}` (F47: versions of a log).
fn schemas(merged: &Mapping, base: &Path) -> Result<Vec<gvnix_ports::SchemaFor>, String> {
    use gvnix_ports::SchemaFor;
    let bad = |m: String| format!("{}: {m}", base.display());
    let at = |k: &str| merged.get(Value::String(k.into()));
    let name = |v: &Value| -> Result<String, String> {
        match v.as_str() {
            Some(n) if n.strip_prefix('@').is_some_and(is_word) => Ok(n.to_string()),
            _ => Err(bad(format!(
                "schema is \"@NAME\" (the file schemas/NAME.yml), not {}",
                show(v)
            ))),
        }
    };
    let list = match (at("schema"), at("schemas")) {
        (None, None) => return Ok(Vec::new()),
        (Some(_), Some(_)) => return Err(bad("schema: or schemas:, not both".into())),
        (Some(v), None) => return Ok(vec![SchemaFor::all(&name(v)?)]),
        (None, Some(Value::Sequence(l))) if !l.is_empty() => l,
        (None, Some(_)) => {
            return Err(bad(
                "schemas is a list: - { schema: \"@NAME\", from: 2026-07-01 }".into(),
            ));
        }
    };
    let mut all: Vec<SchemaFor> = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let bad = |m: String| bad(format!("schemas, entry {}: {m}", i + 1));
        if all.last().is_some_and(SchemaFor::is_for_all) {
            return Err(bad(
                "never used: the one before it is for every input".into()
            ));
        }
        let Value::Mapping(e) = e else {
            return Err(bad(format!("{{ schema: \"@NAME\", … }}, not {}", show(e))));
        };
        let mut one = SchemaFor::default();
        for (k, v) in e {
            let word = || v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            match k.as_str().unwrap_or("") {
                "schema" => one.schema = name(v)?,
                "from" => {
                    let d = word().filter(|d| crate::schema_file::date_in(d).as_ref() == Some(d));
                    one.from = Some(d.ok_or_else(|| {
                        bad(format!("from is a date, YYYY-MM-DD, not {}", show(v)))
                    })?);
                }
                "key" => {
                    one.key = Some(
                        word().ok_or_else(|| bad(format!("key is a pattern, not {}", show(v))))?,
                    );
                }
                "has" => {
                    let fields: Option<Vec<String>> = match v {
                        Value::Sequence(l) => {
                            l.iter().map(|f| f.as_str().map(str::to_string)).collect()
                        }
                        _ => word().map(|f| vec![f]),
                    };
                    one.has = fields
                        .filter(|f| !f.is_empty())
                        .ok_or_else(|| bad(format!("has is a list of fields, not {}", show(v))))?;
                }
                "select" => one.select = Some(select(v).map_err(bad)?),
                other => {
                    return Err(bad(format!(
                        "unknown key '{other}' (keys: schema, from, key, has, select)"
                    )));
                }
            }
        }
        if one.schema.is_empty() && one.select.is_none() {
            return Err(bad("no schema: and no select:".into()));
        }
        all.push(one);
    }
    Ok(all)
}

/// An `http` profile's address (02 §7.1.5): `url` required, with its own query.
fn http_target(merged: &Mapping, base: &Path) -> Result<PortTarget, String> {
    let bad = |m: String| format!("{}: {m}", base.display());
    let text = |k: &str| -> Result<Option<String>, String> {
        match merged.get(Value::String(k.into())) {
            None => Ok(None),
            Some(Value::String(v)) if !v.is_empty() => Ok(Some(v.clone())),
            Some(other) => Err(bad(format!(
                "'{k}' is a non-empty string, not {}",
                show(other)
            ))),
        }
    };
    let url = text("url")?
        .filter(|u| u.contains("://"))
        .ok_or_else(|| bad("an http profile needs 'url: https://HOST/PATH'".into()))?;
    if url.contains('#') {
        return Err(bad(
            "url: nothing after a # here; credential: and ca: have lines of their own".into(),
        ));
    }
    let mut t = gvnix_ports::HttpTarget::parse(&url).map_err(|m| bad(format!("url: {m}")))?;
    t.cred = cred_ref(text("credential")?, base)?;
    t.ca = text("ca")?;
    Ok(PortTarget::Http(Box::new(t)))
}

/// An `mqtt` profile's broker (02 §7.1.2): `broker` required (`mqtt[s]://HOST[:PORT]`),
/// `topic` here or as `?topic=`.
fn mqtt_target(merged: &Mapping, base: &Path) -> Result<PortTarget, String> {
    let at = |k: &str| merged.get(Value::String(k.into()));
    let text = |k: &str| -> Result<Option<String>, String> {
        match at(k) {
            None => Ok(None),
            Some(Value::String(v)) if !v.is_empty() => Ok(Some(v.clone())),
            Some(other) => Err(format!(
                "{}: '{k}' is a non-empty string, not {}",
                base.display(),
                show(other)
            )),
        }
    };
    let Some(broker) = text("broker")? else {
        return Err(format!(
            "{}: an mqtt profile needs 'broker: mqtt[s]://HOST[:PORT]'",
            base.display()
        ));
    };
    let (tls, hp) = match (
        broker.strip_prefix("mqtts://"),
        broker.strip_prefix("mqtt://"),
    ) {
        (Some(r), _) => (true, r),
        (None, Some(r)) => (false, r),
        _ => {
            return Err(format!(
                "{}: broker '{broker}': want mqtt://HOST[:PORT] or mqtts://HOST[:PORT]",
                base.display()
            ));
        }
    };
    let (host, port) = gvnix_ports::split_host_port(hp.trim_end_matches('/'))
        .map_err(|m| format!("{}: {m}", base.display()))?;
    let qos = match at("qos") {
        None => None,
        Some(v) => match v.as_u64() {
            Some(q @ 0..=1) => Some(q as u8),
            _ => {
                return Err(format!(
                    "{}: qos is 0 or 1, not {}",
                    base.display(),
                    show(v)
                ));
            }
        },
    };
    let retain = match at("retain") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(other) => {
            return Err(format!(
                "{}: retain is true or false, not {}",
                base.display(),
                show(other)
            ));
        }
    };
    let keepalive = match at("keepalive") {
        None => None,
        Some(v) => match v.as_u64().and_then(|n| u16::try_from(n).ok()) {
            Some(n) => Some(n),
            None => {
                return Err(format!(
                    "{}: keepalive is a number of seconds, 0 to 65535, not {}",
                    base.display(),
                    show(v)
                ));
            }
        },
    };
    Ok(PortTarget::Mqtt(Box::new(gvnix_ports::MqttTarget {
        tls,
        host,
        port,
        topic: text("topic")?.unwrap_or_default(),
        qos,
        retain,
        cred: cred_ref(text("credential")?, base)?,
        ca: text("ca")?,
        client_id: text("client_id")?,
        will: text("will")?,
        keepalive,
    })))
}

/// A `nats` profile's server (02 §7.1.3): `server` required (`nats://HOST[:PORT]`),
/// `subject` here or as `?subject=`.
fn nats_target(merged: &Mapping, base: &Path) -> Result<PortTarget, String> {
    let at = |k: &str| merged.get(Value::String(k.into()));
    let text = |k: &str| -> Result<Option<String>, String> {
        match at(k) {
            None => Ok(None),
            Some(Value::String(v)) if !v.is_empty() => Ok(Some(v.clone())),
            Some(other) => Err(format!(
                "{}: '{k}' is a non-empty string, not {}",
                base.display(),
                show(other)
            )),
        }
    };
    let flag = |k: &str| -> Result<Option<bool>, String> {
        match at(k) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(other) => Err(format!(
                "{}: {k} is true or false, not {}",
                base.display(),
                show(other)
            )),
        }
    };
    let num = |k: &str, max: u64| -> Result<Option<u64>, String> {
        match at(k) {
            None => Ok(None),
            Some(v) => match v.as_u64().filter(|n| (1..=max).contains(n)) {
                Some(n) => Ok(Some(n)),
                None => Err(format!(
                    "{}: {k} is a whole number, 1 to {max}, not {}",
                    base.display(),
                    show(v)
                )),
            },
        }
    };
    let secs = |k: &str| num(k, u64::from(u32::MAX)).map(|n| n.map(|n| n as u32));
    let Some(server) = text("server")? else {
        return Err(format!(
            "{}: a nats profile needs 'server: nats://HOST[:PORT]'",
            base.display()
        ));
    };
    let Some(hp) = server.strip_prefix("nats://") else {
        return Err(format!(
            "{}: server '{server}': want nats://HOST[:PORT]",
            base.display()
        ));
    };
    let (host, port) = gvnix_ports::split_host_port(hp.trim_end_matches('/'))
        .map_err(|m| format!("{}: {}", base.display(), m.replace("broker", "server")))?;
    Ok(PortTarget::Nats(Box::new(gvnix_ports::NatsTarget {
        host,
        port,
        subject: text("subject")?.unwrap_or_default(),
        cred: cred_ref(text("credential")?, base)?,
        ca: text("ca")?,
        tls: flag("tls")?,
        name: text("name")?,
        js: flag("js")?.unwrap_or(false),
        expect_stream: text("expect_stream")?,
        kv: text("kv")?,
        heartbeat: secs("heartbeat")?,
        timeout: secs("timeout")?,
        queue: text("queue")?,
        max: num("max", u64::MAX)?,
        idle: secs("idle")?,
        run_for: secs("for")?,
    })))
}

/// A `telegram` profile (02 §7.1.4): `chats`, a list or one, here or as `?chat=`.
fn telegram_target(merged: &Mapping, base: &Path) -> Result<PortTarget, String> {
    let mut t = gvnix_ports::TelegramTarget::default();
    for (k, v) in merged {
        let k = k.as_str().unwrap_or("");
        let bad = |want: &str| format!("{}: {k} is {want}, not {}", base.display(), show(v));
        let text = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let flag = || v.as_bool().ok_or_else(|| bad("true or false"));
        let count = || {
            let n = v.as_u64().and_then(|n| u32::try_from(n).ok());
            n.filter(|n| *n > 0)
                .ok_or_else(|| bad("a whole number, 1 or more"))
        };
        match k {
            "chats" => {
                let all: Option<Vec<String>> = match v {
                    Value::Sequence(l) => l.iter().map(text).collect(),
                    one => text(one).map(|c| vec![c]),
                };
                t.chats = all.ok_or_else(|| bad("a list of numbers or @names"))?;
            }
            "credential" => t.cred = cred_ref(text(v), base)?,
            "silent" => t.silent = flag()?,
            "each" => t.each = flag()?,
            "max" => t.max = Some(count()?.into()),
            "timeout" => t.timeout = Some(count()?),
            "thread" => t.thread = Some(count()?.into()),
            "api" => t.api = Some(text(v).ok_or_else(|| bad("an address"))?),
            _ => {}
        }
    }
    Ok(PortTarget::Telegram(Box::new(t)))
}

/// `credential: "@cred:NAME"` → `NAME`; a value instead of a reference is refused.
fn cred_ref(c: Option<String>, base: &Path) -> Result<Option<String>, String> {
    match c {
        None => Ok(None),
        Some(c) => match c.strip_prefix("@cred:") {
            Some(n) if !n.is_empty() => Ok(Some(n.to_string())),
            _ => Err(format!(
                "{}: credential is \"@cred:NAME\" (a secret), not a value",
                base.display()
            )),
        },
    }
}

/// Resolves `@scheme/name[?params]`.
pub fn resolve(uri: &str, profile: Option<&str>, dirs: &[PathBuf]) -> Result<Resolved, String> {
    let body = uri.strip_prefix('@').unwrap_or(uri);
    let (path, query) = match body.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (body, None),
    };
    let Some((scheme, name)) = path.split_once('/') else {
        return Err(format!("'{uri}': a profile is @<scheme>/<name>"));
    };
    if !is_word(scheme) || !is_word(name) {
        return Err(format!(
            "'{uri}': a profile is @<scheme>/<name> (letters, digits, _ . -)"
        ));
    }
    if let Some(p) = profile
        && !is_word(p)
    {
        return Err(format!("--profile '{p}': letters, digits, _ . - only"));
    }
    let Some(def) = SCHEMES.iter().find(|d| d.name == scheme) else {
        return Err(format!(
            "'{uri}': scheme '{scheme}' has no profiles yet (schemes: file, fd, null, stdout, \
             stderr, s3, http, mqtt, nats, telegram)"
        ));
    };
    let base = dirs
        .iter()
        .map(|d| d.join("ports").join(scheme).join(format!("{name}.yml")))
        .find(|p| p.is_file());
    let Some(base) = base else {
        let searched: Vec<String> = dirs
            .iter()
            .map(|d| d.join("ports").join(scheme).display().to_string())
            .collect();
        return Err(format!(
            "'{uri}': no profile '{name}.yml' in {}",
            searched.join(", ")
        ));
    };
    let mut files = vec![base.clone()];
    let mut merged = read_map(&base)?;
    if let Some(p) = profile {
        let overlay = base.with_file_name(format!("{name}.{p}.yml"));
        if overlay.is_file() {
            let o = read_map(&overlay)?;
            merge(&mut merged, o);
            files.push(overlay);
        }
    }
    // Secrets: every file that holds one must be private to the user.
    let mut secret = false;
    for f in &files {
        let m = read_map(f)?;
        if def
            .secret_keys
            .iter()
            .any(|k| m.contains_key(Value::String((*k).into())))
        {
            secret = true;
            private(f)?;
        }
    }
    let at = |k: &str| merged.get(Value::String(k.into()));
    // kind, version, then only the scheme's keys and options
    match at("kind") {
        Some(Value::String(k)) if k == scheme => {}
        // YAML reads a bare `kind: null` as the null value
        Some(Value::Null) if scheme == "null" => {}
        Some(other) => {
            return Err(format!(
                "{}: kind is {}, the directory says '{scheme}'",
                base.display(),
                show(other)
            ));
        }
        None => return Err(format!("{}: no 'kind: {scheme}'", base.display())),
    }
    match at("version") {
        Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
        Some(other) => {
            return Err(format!(
                "{}: version {} (this gvnix reads version 1)",
                base.display(),
                show(other)
            ));
        }
        None => return Err(format!("{}: no 'version: 1'", base.display())),
    }
    for (k, _) in &merged {
        let k = k.as_str().unwrap_or("");
        if matches!(scheme, "s3" | "http" | "mqtt" | "nats" | "telegram")
            && [
                "access_key_id",
                "secret_access_key",
                "session_token",
                "password",
                "username",
                "token",
            ]
            .contains(&k)
        {
            return Err(format!(
                "{}: '{k}' does not belong in a port profile; put the keys in a secret and \
                 write credential: \"@cred:NAME\" ($GVNIX_HOME/creds/NAME.yml, mode 0600)",
                files.last().unwrap_or(&base).display()
            ));
        }
        if !["kind", "version", "options"].contains(&k) && !def.keys.contains(&k) {
            let mut known = vec!["kind", "version", "options"];
            known.extend_from_slice(def.keys);
            return Err(format!(
                "{}: unknown key '{k}' for a {scheme} profile (keys: {})",
                files.last().unwrap_or(&base).display(),
                known.join(", ")
            ));
        }
    }
    let target = match scheme {
        "file" => match at("path") {
            Some(Value::String(p)) if !p.is_empty() => PortTarget::File(PathBuf::from(p)),
            _ => return Err(format!("{}: a file profile needs 'path'", base.display())),
        },
        "fd" => match at("fd").and_then(Value::as_i64) {
            Some(n) if n >= 0 && n <= i64::from(i32::MAX) => PortTarget::Fd(n as i32),
            _ => return Err(format!("{}: an fd profile needs 'fd: N'", base.display())),
        },
        "null" => PortTarget::Null,
        "stdout" => PortTarget::Stdout,
        "stderr" => PortTarget::Stderr,
        "s3" => s3_target(&merged, &base)?,
        "http" => http_target(&merged, &base)?,
        "mqtt" => mqtt_target(&merged, &base)?,
        "nats" => nats_target(&merged, &base)?,
        "telegram" => telegram_target(&merged, &base)?,
        _ => PortTarget::Null,
    };
    let mut spec = PortSpec::to(target);
    spec.schemas = schemas(&merged, &base)?;
    if let Some(v) = at("select") {
        spec.select = Some(select(v).map_err(|m| format!("{}: {m}", base.display()))?);
    }
    if let Some(o) = at("options") {
        let Value::Mapping(o) = o else {
            return Err(format!("{}: 'options' is a mapping", base.display()));
        };
        let mut q = Vec::new();
        for (k, v) in o {
            let k = k.as_str().unwrap_or("");
            if !OPTIONS.contains(&k) {
                return Err(format!(
                    "{}: unknown option '{k}' (options: {})",
                    base.display(),
                    OPTIONS.join(", ")
                ));
            }
            if k == "batch" {
                continue; // network schemes (F4)
            }
            let v = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => b.to_string(),
                other => show(other),
            };
            q.push(format!("{k}={v}"));
        }
        gvnix_ports::apply_params(&mut spec, &q.join("&"))
            .map_err(|m| format!("{}: {m}", base.display()))?;
    }
    if let Some(q) = query {
        gvnix_ports::apply_params(&mut spec, q).map_err(|m| format!("'{uri}': {m}"))?;
    }
    gvnix_ports::check(&spec).map_err(|m| format!("'{uri}': {m}"))?;
    Ok(Resolved {
        spec,
        files,
        secret,
        name: format!("{scheme}/{name}"),
    })
}

/// One profile file found on the search path (`gvnix ports list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// `scheme/name`.
    pub name: String,
    pub file: PathBuf,
    /// The overlays next to it (`prod` for `name.prod.yml`), sorted.
    pub overlays: Vec<String>,
    /// A file of the same name in an earlier directory wins over this one.
    pub shadowed: bool,
}

/// Every profile on the search path, in search order, then by name.
pub fn list(dirs: &[PathBuf]) -> Vec<Listed> {
    let mut out: Vec<Listed> = Vec::new();
    for d in dirs {
        let root = d.join("ports");
        let Ok(schemes) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut found = Vec::new();
        for s in schemes.flatten() {
            let scheme = s.file_name().to_string_lossy().into_owned(); // lint: allow(lossy) names are checked words
            if !is_word(&scheme) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(s.path()) else {
                continue;
            };
            let names: Vec<String> = files
                .flatten()
                .map(|f| f.file_name().to_string_lossy().into_owned()) // lint: allow(lossy) names are checked words
                .filter_map(|f| f.strip_suffix(".yml").map(str::to_string))
                .collect();
            for n in names.iter().filter(|n| !n.contains('.') && is_word(n)) {
                let mut overlays: Vec<String> = names
                    .iter()
                    .filter_map(|o| o.strip_prefix(&format!("{n}.")))
                    .filter(|p| is_word(p) && !p.contains('.'))
                    .map(str::to_string)
                    .collect();
                overlays.sort();
                found.push(Listed {
                    name: format!("{scheme}/{n}"),
                    file: s.path().join(format!("{n}.yml")),
                    overlays,
                    shadowed: false,
                });
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        for mut f in found {
            f.shadowed = out.iter().any(|e| e.name == f.name);
            out.push(f);
        }
    }
    out
}

/// The merged settings of a profile as YAML, secret values replaced by `***`
/// (`gvnix ports show`); the resolved spec comes from [`resolve`].
pub fn masked(name: &str, profile: Option<&str>, dirs: &[PathBuf]) -> Result<String, String> {
    let r = resolve(&format!("@{name}"), profile, dirs)?;
    let scheme = name.split('/').next().unwrap_or("");
    let secret_keys = SCHEMES
        .iter()
        .find(|d| d.name == scheme)
        .map_or(&[][..], |d| d.secret_keys);
    let mut merged = Mapping::new();
    for f in &r.files {
        merge(&mut merged, read_map(f)?);
    }
    for k in secret_keys {
        if let Some(v) = merged.get_mut(Value::String((*k).into())) {
            *v = Value::String("***".into());
        }
    }
    serde_norway::to_string(&Value::Mapping(merged)).map_err(|e| e.to_string())
}

/// A template for `gvnix ports new` (02 §7.1).
pub fn template(scheme: &str) -> Option<String> {
    let body = match scheme {
        "file" => "path: out.jsonl\noptions: { format: jsonl, append: false, on_error: fail }\n",
        "fd" => "fd: 3\noptions: { format: jsonl }\n",
        "null" | "stdout" | "stderr" => "options: { format: jsonl }\n",
        "s3" => concat!(
            "bucket: my-bucket\n",
            "key: reports/today.jsonl            # or per run: --port out=@s3/<name>?key=…\n",
            "region: us-east-1\n",
            "# endpoint: http://minio.lan:9000   # S3-compatible stores (path style by default)\n",
            "# ca: ~/.config/ubox-s3/tls/ca.pem  # a private CA for this endpoint only\n",
            "credential: \"@cred:my-s3\"          # $GVNIX_HOME/creds/my-s3.yml (0600):\n",
            "#   access_key_id, secret_access_key[, session_token], hosts: [...]\n",
            "# schema: \"@weblog\"               # read: the fields, from ~/.gvnix/schemas/weblog.yml\n",
            "options: { format: jsonl }\n",
        ),
        "http" => concat!(
            "url: https://logs.example/today.jsonl.gz   # with its query, if it has one\n",
            "# credential: \"@cred:my-web\"      # $GVNIX_HOME/creds/my-web.yml (0600):\n",
            "#   username, password (or token), hosts: [...]; https only\n",
            "# ca: ~/.config/my-ca.pem          # a private CA for this server only\n",
            "# options: { on_error: skip }      # for --port in= only\n",
        ),
        "mqtt" => concat!(
            "broker: mqtt://broker.lan          # mqtts://host:8883 for TLS\n",
            "topic: alarms/{host}               # a template over the row's fields; or ?topic=…\n",
            "qos: 1                             # 0 or 1\n",
            "retain: false\n",
            "# ca: ~/.config/ubox-mqtt/ca.pem   # a private CA for this broker only (mqtts)\n",
            "# credential: \"@cred:my-mqtt\"     # $GVNIX_HOME/creds/my-mqtt.yml (0600):\n",
            "#   username, password, hosts: [...]\n",
            "options: { format: jsonl }\n",
        ),
        "nats" => concat!(
            "server: nats://nats.lan            # port 4222; TLS when the server asks, or below\n",
            "subject: alarms.{host}             # a template over the row's fields; or ?subject=…\n",
            "# credential: \"@cred:my-nats\"     # $GVNIX_HOME/creds/my-nats.yml (0600):\n",
            "#   username, password (or token), hosts: [...]; TLS is then required\n",
            "# ca: ~/.config/ubox-nats/ca.pem   # a private CA for this server only\n",
            "# js: true                         # JetStream: each message acknowledged by its stream\n",
            "# kv: health                       # or a key-value bucket: the subject is the key\n",
            "# heartbeat: 30                    # with kv: put the last values again every 30 s\n",
            "options: { format: jsonl }\n",
        ),
        "telegram" => concat!(
            "chats: [-1001234567890]            # groups and people; gvnix ports chats my-bot shows the numbers\n",
            "credential: \"@cred:my-bot\"        # gvnix secret set my-bot token (from @BotFather)\n",
            "# silent: true                     # without a sound\n",
            "# max: 10                          # messages in a run, then \"and N more\"\n",
            "# each: true                       # a message for each row\n",
            "# options: { format: \"fmt:{host}: {target} is {use_pct}% full\" }\n",
        ),
        _ => return None,
    };
    Some(format!(
        "# port profile: --port NAME=@{scheme}/<name> (docs/02 §7.1)\nkind: \"{scheme}\"\nversion: 1\n{body}"
    ))
}

/// The schemes that have profiles.
pub fn schemes() -> Vec<&'static str> {
    SCHEMES
        .iter()
        .map(|d| d.name)
        .filter(|n| *n != "test")
        .collect()
}

fn show(v: &Value) -> String {
    serde_norway::to_string(v)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn read_map(p: &Path) -> Result<Mapping, String> {
    let text = std::fs::read_to_string(p)
        .map_err(|e| format!("{}: {}", p.display(), gvnix_sys::error_text(&e)))?;
    match serde_norway::from_str::<Value>(&text) {
        Ok(Value::Mapping(m)) => Ok(m),
        Ok(Value::Null) => Ok(Mapping::new()),
        Ok(_) => Err(format!("{}: a profile is a YAML mapping", p.display())),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// The overlay's keys win; mappings merge key by key (`options:`).
fn merge(base: &mut Mapping, over: Mapping) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(Value::Mapping(b)), Value::Mapping(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// A file holding a secret: only this user, the system and the administrators may read it.
#[cfg(windows)]
fn private(p: &Path) -> Result<(), String> {
    let r = gvnix_sys::who_may(p, false).map_err(|e| {
        format!(
            "{}: who may read it: {}",
            p.display(),
            gvnix_sys::error_text(&e)
        )
    })?;
    match r.wrong() {
        None => Ok(()),
        Some(w) => Err(format!("{}: holds a secret, but {w}", p.display())),
    }
}

/// A file holding a secret must be 0600 (no group or other bits) and the user's own.
#[cfg(not(windows))]
fn private(p: &Path) -> Result<(), String> {
    let m = gvnix_sys::sys()
        .metadata(p, true)
        .map_err(|e| format!("{}: {}", p.display(), gvnix_sys::error_text(&e)))?;
    let open = m.mode.is_some_and(|mode| mode & 0o077 != 0);
    let other_owner = matches!((m.uid, gvnix_sys::euid()), (Some(u), Some(me)) if u != me);
    if open || other_owner {
        return Err(format!(
            "{}: holds a secret, so it must be mode 0600 and yours (chmod 600 {})",
            p.display(),
            p.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn put(d: &Path, rel: &str, text: &str) -> PathBuf {
        let p = d.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn a_profile_and_an_ad_hoc_uri_give_the_same_spec() {
        let d = dir();
        put(
            d.path(),
            "ports/file/daily.yml",
            "kind: file\nversion: 1\npath: logs/daily.jsonl\noptions: { format: jsonl, append: true }\n",
        );
        let r = resolve("@file/daily", None, &[d.path().to_path_buf()]).unwrap();
        assert_eq!(
            r.spec,
            gvnix_ports::parse_port_uri("file:logs/daily.jsonl?format=jsonl&append=true").unwrap()
        );
        assert!(!r.secret);
        assert_eq!(r.name, "file/daily");
    }

    #[test]
    fn overlay_then_command_line_win_and_the_first_directory_wins() {
        let (a, b) = (dir(), dir());
        put(
            a.path(),
            "ports/file/x.yml",
            "kind: file\nversion: 1\npath: a.txt\n",
        );
        put(
            b.path(),
            "ports/file/x.yml",
            "kind: file\nversion: 1\npath: b.txt\n",
        );
        put(
            a.path(),
            "ports/file/x.prod.yml",
            "path: prod.txt\noptions: { format: csv }\n",
        );
        let dirs = [a.path().to_path_buf(), b.path().to_path_buf()];
        let r = resolve("@file/x", None, &dirs).unwrap();
        assert_eq!(r.spec.target, PortTarget::File("a.txt".into()));
        let r = resolve("@file/x?format=jsonl", Some("prod"), &dirs).unwrap();
        assert_eq!(r.spec.target, PortTarget::File("prod.txt".into()));
        assert_eq!(r.spec.format.as_deref(), Some("jsonl"));
        assert_eq!(r.files.len(), 2);
        // a profile without an overlay file is the base
        assert_eq!(
            resolve("@file/x", Some("dev"), &dirs).unwrap().spec.target,
            PortTarget::File("a.txt".into())
        );
    }

    #[test]
    fn typos_kind_and_version_are_errors() {
        let d = dir();
        let dirs = [d.path().to_path_buf()];
        put(
            d.path(),
            "ports/file/t.yml",
            "kind: file\nversion: 1\npathh: x\n",
        );
        let e = resolve("@file/t", None, &dirs).unwrap_err();
        assert!(
            e.contains(
                "unknown key 'pathh' for a file profile (keys: kind, version, options, path, schema, schemas, select)"
            ),
            "{e}"
        );
        put(
            d.path(),
            "ports/file/k.yml",
            "kind: fd\nversion: 1\npath: x\n",
        );
        assert!(
            resolve("@file/k", None, &dirs)
                .unwrap_err()
                .contains("kind is fd, the directory says 'file'")
        );
        put(
            d.path(),
            "ports/file/v.yml",
            "kind: file\nversion: 2\npath: x\n",
        );
        assert!(
            resolve("@file/v", None, &dirs)
                .unwrap_err()
                .contains("this gvnix reads version 1")
        );
        put(
            d.path(),
            "ports/file/o.yml",
            "kind: file\nversion: 1\npath: x\noptions: { formt: csv }\n",
        );
        assert!(
            resolve("@file/o", None, &dirs)
                .unwrap_err()
                .contains("unknown option 'formt'")
        );
        assert!(
            resolve("@file/none", None, &dirs)
                .unwrap_err()
                .contains("no profile 'none.yml' in")
        );
        assert!(resolve("@file/../x", None, &dirs).is_err());
        assert!(
            resolve("@pg/x", None, &dirs)
                .unwrap_err()
                .contains("scheme 'pg' has no profiles yet")
        );
        assert!(resolve("@file/t", Some("../x"), &dirs).is_err());
    }

    #[test]
    fn list_marks_shadowed_profiles_and_overlays() {
        let (a, b) = (dir(), dir());
        put(
            a.path(),
            "ports/file/x.yml",
            "kind: file\nversion: 1\npath: a\n",
        );
        put(a.path(), "ports/file/x.prod.yml", "path: p\n");
        put(
            b.path(),
            "ports/file/x.yml",
            "kind: file\nversion: 1\npath: b\n",
        );
        put(b.path(), "ports/null/drop.yml", "kind: null\nversion: 1\n");
        let l = list(&[a.path().to_path_buf(), b.path().to_path_buf()]);
        let names: Vec<(&str, bool, Vec<String>)> = l
            .iter()
            .map(|x| (x.name.as_str(), x.shadowed, x.overlays.clone()))
            .collect();
        assert_eq!(
            names,
            [
                ("file/x", false, vec!["prod".to_string()]),
                ("file/x", true, vec![]),
                ("null/drop", false, vec![])
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn show_masks_secrets() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        let p = put(
            d.path(),
            "ports/test/svc.yml",
            "kind: test\nversion: 1\nhost: h\ntoken: CANARY-9f3a\n",
        );
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        let m = masked("test/svc", None, &[d.path().to_path_buf()]).unwrap();
        assert!(
            m.contains("token: '***'") || m.contains("token: \"***\""),
            "{m}"
        );
        assert!(!m.contains("CANARY"), "{m}");
        assert!(m.contains("host: h"), "{m}");
    }

    #[test]
    fn s3_and_mqtt_profiles_take_their_keys() {
        let d = dir();
        let dirs = [d.path().to_path_buf()];
        put(
            d.path(),
            "ports/s3/loc.yml",
            "kind: s3\nversion: 1\nbucket: bkt\nendpoint: https://s3.example.net:8199\n\
             credential: \"@cred:adm\"\nca: ~/ca.pem\n",
        );
        let r = resolve("@s3/loc?key=k", None, &dirs).unwrap();
        let PortTarget::S3(t) = r.spec.target else {
            panic!()
        };
        assert_eq!(t.ca.as_deref(), Some("~/ca.pem"));
        put(
            d.path(),
            "ports/mqtt/al.yml",
            "kind: mqtt\nversion: 1\nbroker: mqtts://mq.lan:8884\ntopic: alarms/{host}\n\
             qos: 0\nretain: true\ncredential: \"@cred:mq\"\nca: ~/ca.pem\n",
        );
        let r = resolve("@mqtt/al?topic=x/{host}", None, &dirs).unwrap();
        let PortTarget::Mqtt(t) = r.spec.target else {
            panic!()
        };
        assert_eq!(
            (
                t.tls,
                t.host.as_str(),
                t.port,
                t.topic.as_str(),
                t.qos,
                t.retain
            ),
            (true, "mq.lan", Some(8884), "x/{host}", Some(0), true)
        );
        assert_eq!(t.cred.as_deref(), Some("mq"));
        for (body, why) in [
            ("broker: mq.lan\ntopic: t\n", "want mqtt://HOST"),
            ("broker: mqtt://h\ntopic: t\nqos: 2\n", "qos is 0 or 1"),
            (
                "broker: mqtt://h\ntopic: t\npassword: x\n",
                "does not belong in a port profile",
            ),
            (
                "broker: mqtt://h\ntopic: t\ncredential: pw\n",
                "credential is \"@cred:NAME\"",
            ),
            ("topic: t\n", "needs 'broker"),
        ] {
            put(
                d.path(),
                "ports/mqtt/bad.yml",
                &format!("kind: mqtt\nversion: 1\n{body}"),
            );
            let e = resolve("@mqtt/bad", None, &dirs).unwrap_err();
            assert!(e.contains(why), "{body}: {e}");
        }
    }

    #[test]
    fn nats_profiles_take_their_keys() {
        let d = dir();
        let dirs = [d.path().to_path_buf()];
        put(
            d.path(),
            "ports/nats/h.yml",
            "kind: nats\nversion: 1\nserver: nats://nats.lan:4223\nsubject: \"{host}.web\"\n\
             kv: health\nheartbeat: 30\ncredential: \"@cred:n\"\nca: ~/ca.pem\n",
        );
        let r = resolve("@nats/h?timeout=5", None, &dirs).unwrap();
        let PortTarget::Nats(t) = r.spec.target else {
            panic!()
        };
        assert_eq!(t.uri(), "nats://nats.lan:4223/$KV.health.{host}.web");
        assert_eq!(
            (t.heartbeat, t.timeout, t.cred.as_deref(), t.tls_required()),
            (Some(30), Some(5), Some("n"), Some(true))
        );
        for (body, why) in [
            ("server: nats.lan\nsubject: t\n", "want nats://HOST"),
            (
                "server: nats://h\nsubject: t\njs: yes\n",
                "js is true or false",
            ),
            (
                "server: nats://h\nsubject: t\nmax: 0\n",
                "max is a whole number",
            ),
            (
                "server: nats://h\nsubject: t\ntoken: x\n",
                "does not belong in a port profile",
            ),
            (
                "server: nats://h\nsubject: t\nheartbeat: 5\n",
                "heartbeat= is for key-value",
            ),
            ("subject: t\n", "needs 'server"),
        ] {
            put(
                d.path(),
                "ports/nats/bad.yml",
                &format!("kind: nats\nversion: 1\n{body}"),
            );
            let e = resolve("@nats/bad", None, &dirs).unwrap_err();
            assert!(e.contains(why), "{body}: {e}");
        }
    }

    #[test]
    fn templates_resolve() {
        for s in schemes() {
            let d = dir();
            put(d.path(), &format!("ports/{s}/t.yml"), &template(s).unwrap());
            let r = resolve(&format!("@{s}/t"), None, &[d.path().to_path_buf()]);
            assert!(r.is_ok(), "{s}: {r:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_world_readable_profile_with_a_secret_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        let dirs = [d.path().to_path_buf()];
        let p = put(
            d.path(),
            "ports/test/svc.yml",
            "kind: test\nversion: 1\nhost: h\ntoken: s3cr3t\n",
        );
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = resolve("@test/svc", None, &dirs).unwrap_err();
        assert!(
            e.contains("holds a secret, so it must be mode 0600 and yours"),
            "{e}"
        );
        assert!(!e.contains("s3cr3t"), "the secret is never shown: {e}");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        let r = resolve("@test/svc", None, &dirs).unwrap();
        assert!(r.secret);
        // a profile without a secret may be world-readable
        let q = put(
            d.path(),
            "ports/test/open.yml",
            "kind: test\nversion: 1\nhost: h\n",
        );
        std::fs::set_permissions(&q, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!resolve("@test/open", None, &dirs).unwrap().secret);
    }
}
