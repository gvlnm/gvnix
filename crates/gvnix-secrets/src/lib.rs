//! Secrets (02 §10; owner, 2026-12-02: the minimal C6.5 for release 0.1). A secret is a
//! named set of fields (`password`, `token`, …), each a [`SecretString`] that never prints:
//! `Debug` shows `[REDACTED]`, and nothing here renders a value. Providers sit behind the
//! [`SecretProvider`] trait so a later, stronger store (Vault, a keyring, F2) is one more
//! provider and changes no caller.
//!
//! - [`EnvProvider`]: `GVNIX_CRED_<NAME>__<FIELD>`, or `GVNIX_CRED_<PROFILE>__<NAME>__<FIELD>`
//!   for a profile (double underscores: names may hold single ones). Captured once at the
//!   start of `main` and removed from the environment before any thread starts, so no child
//!   process inherits them ([`capture_env`]).
//! - [`FileProvider`]: `$GVNIX_HOME/creds/<name>.yml` (fields as a flat YAML map), with
//!   `<name>.<profile>.yml` laid over it. The directory must be 0700 and each file 0600, both
//!   the user's own, regular files and not links; anything else is refused unread. A value may
//!   be `@cred:NAME.FIELD`, the field of another secret from wherever that one is
//!   ([`Secret::take_refs`]), or be encrypted (`enc:v1:…`, `gvnix secret set`) with a master key that only this computer's
//!   TPM gives back (`creds/.master`, `gvnix secret init`).
//!
//! Reading a secret is the action `secret.read` on `Resource::Secret(<profile>/<name>)`: the
//! runner authorizes it before calling [`resolve`] (`gvnix_runner::read_secret`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod store;
mod tpm;

pub use store::check_field;

pub use secrecy::{ExposeSecret, SecretString};

/// What a secret is asked for by: `name`, or `name` under a profile (`--profile`,
/// `GVNIX_PROFILE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretRef {
    pub profile: Option<String>,
    pub name: String,
}

impl SecretRef {
    /// `@cred:NAME` (the form a port profile's `password_ref` holds) or a bare `NAME`. A
    /// name is letters, digits, `_`, `-` and `.`, not starting with `.`.
    pub fn parse(s: &str, profile: Option<&str>) -> Result<Self, String> {
        let name = s.strip_prefix("@cred:").unwrap_or(s);
        let ok = !name.is_empty()
            && !name.starts_with('.')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b));
        if !ok {
            return Err(format!(
                "'{s}': a secret's name is letters, digits, '_', '-' and '.'"
            ));
        }
        Ok(Self {
            profile: profile.filter(|p| !p.is_empty()).map(str::to_string),
            name: name.to_string(),
        })
    }

    /// `profile/name`, or `name`: the `secret.read` action's resource.
    pub fn resource(&self) -> String {
        match &self.profile {
            Some(p) => format!("{p}/{}", self.name),
            None => self.name.clone(),
        }
    }
}

/// A secret's fields. `Debug` names the fields, never the values.
#[derive(Default)]
pub struct Secret {
    pub fields: BTreeMap<String, SecretString>,
    /// The hosts it may be sent to (docs/13-curl.md §5): the `hosts` field, a YAML list
    /// or comma-separated text (`GVNIX_CRED_API__HOSTS=api.example.com,*.corp.example`).
    /// `None`: any host. Not a field (it is not secret, and is never sent).
    pub hosts: Option<Vec<String>>,
    /// The hosts of the secrets that gave it a field: each list must allow a host as well.
    bounds: Vec<Vec<String>>,
    /// Fields that are another secret's, not filled in yet: this field, (that secret, its field).
    refs: BTreeMap<String, (String, String)>,
    /// Where [`Secret::fill`] took a field from, for `gvnix secret check`.
    origins: BTreeMap<String, String>,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret")
            .field("fields", &self.fields.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Secret {
    /// The value of `field`, for the one place that must hand it on (a connection).
    pub fn get(&self, field: &str) -> Option<&SecretString> {
        self.fields.get(field)
    }

    /// Whether this secret may be sent to `host` (api-0.119). Without `hosts`, to any. A
    /// pattern is a host name (case ignored, a trailing dot ignored) or `*.suffix`, which
    /// matches names below `suffix` but not `suffix` itself; an IP address matches only
    /// itself. An empty list allows none.
    pub fn allows_host(&self, host: &str) -> bool {
        self.hosts
            .iter()
            .chain(&self.bounds)
            .all(|l| allows(l, host))
    }

    /// The hosts it is bound to, for a message.
    pub fn bound_to(&self) -> String {
        let lists: Vec<String> = self
            .hosts
            .iter()
            .chain(&self.bounds)
            .map(|l| l.join(", "))
            .collect();
        lists.join("; and to ")
    }

    /// The fields that name another secret's: `(field, secret, its field)`. They are not in
    /// [`Secret::fields`] until [`Secret::fill`] puts them there.
    pub fn take_refs(&mut self) -> Vec<(String, String, String)> {
        std::mem::take(&mut self.refs)
            .into_iter()
            .map(|(k, (n, f))| (k, n, f))
            .collect()
    }

    /// Puts `field_there` of `other` in as `field`; `origin` says where `other` is. From then on
    /// the hosts of both count. Another reference is not followed: one step, so no circles.
    pub fn fill(
        &mut self,
        field: String,
        other: &Secret,
        field_there: &str,
        origin: String,
    ) -> Result<(), String> {
        if other.refs.contains_key(field_there) {
            return Err(format!(
                "its field {field_there} refers to another secret itself; only one step is allowed"
            ));
        }
        let v = other
            .get(field_there)
            .ok_or_else(|| format!("it has no field {field_there}"))?;
        self.fields.insert(field.clone(), v.clone());
        self.origins.insert(field, origin);
        for l in other.hosts.iter().chain(&other.bounds) {
            if !self.bounds.contains(l) {
                self.bounds.push(l.clone());
            }
        }
        Ok(())
    }

    /// Where a field that [`Secret::fill`] put in came from.
    pub fn origin(&self, field: &str) -> Option<&str> {
        self.origins.get(field).map(String::as_str)
    }

    /// Moves a `hosts` field into [`Secret::hosts`].
    pub fn take_hosts(mut self) -> Self {
        if let Some(h) = self.fields.remove("hosts") {
            self.hosts = Some(
                h.expose_secret()
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect(),
            );
        }
        self
    }
}

/// Whether one of the patterns names `host`.
fn allows(list: &[String], host: &str) -> bool {
    let norm = |h: &str| {
        h.trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_ascii_lowercase()
    };
    let host = norm(host);
    list.iter().any(|p| {
        let p = norm(p);
        match p.strip_prefix("*.") {
            Some(suffix) => {
                host.len() > suffix.len() + 1
                    && host.ends_with(suffix)
                    && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
            }
            None => p == host,
        }
    })
}

/// `NAME.FIELD` of a file's plain value `@cred:NAME.FIELD`. `Some(None)`: it begins like one
/// but is none.
fn reference(v: &str) -> Option<Option<(String, String)>> {
    let r = v.strip_prefix("@cred:")?;
    Some(r.rsplit_once('.').and_then(|(name, field)| {
        SecretRef::parse(name, None).ok()?;
        check_field(field).ok()?;
        Some((name.to_string(), field.to_string()))
    }))
}

/// A store of secrets.
pub trait SecretProvider: Send + Sync {
    /// `env`, `file`, …: for messages and `gvnix secret list`.
    fn scheme(&self) -> &'static str;
    /// The secret, `None` when this provider does not have it, `Err` when it has it but must
    /// not or cannot give it (a file with loose permissions).
    fn get(&self, r: &SecretRef) -> Result<Option<Secret>, String>;
    /// The names (with their profiles) this provider holds, for `gvnix secret list`.
    fn list(&self) -> Result<Vec<SecretRef>, String>;
}

static ENV: OnceLock<BTreeMap<String, String>> = OnceLock::new();

/// Takes every `GVNIX_CRED_*` variable out of the environment. Call once at the start of
/// `main`, before any thread starts; later calls find nothing new.
pub fn capture_env() {
    let taken = gvnix_sys::take_env_prefix("GVNIX_CRED_");
    let map: BTreeMap<String, String> = taken
        .into_iter()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    let _ = ENV.set(map);
}

/// `GVNIX_CRED_[<PROFILE>__]<NAME>__<FIELD>` variables captured by [`capture_env`].
#[derive(Default)]
pub struct EnvProvider {
    vars: BTreeMap<String, String>,
}

impl EnvProvider {
    /// The variables [`capture_env`] took (none if it was not called).
    pub fn captured() -> Self {
        Self {
            vars: ENV.get().cloned().unwrap_or_default(),
        }
    }

    /// For tests: the given `KEY=VALUE` pairs as if captured.
    pub fn from_vars(vars: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            vars: vars.into_iter().collect(),
        }
    }

    /// `(profile, name, field)` of a captured key.
    fn split(key: &str) -> Option<(Option<String>, String, String)> {
        let rest = key.strip_prefix("GVNIX_CRED_")?;
        let parts: Vec<&str> = rest.split("__").collect();
        match parts.as_slice() {
            [name, field] => Some((None, low(name), low(field))),
            [profile, name, field] => Some((Some(low(profile)), low(name), low(field))),
            _ => None,
        }
    }
}

/// A secret's or profile's name as the environment has it, in lower case: `ops-bot` is
/// `OPS_BOT`, because a variable's name has only letters, digits and `_`.
pub fn env_word(s: &str) -> String {
    low(s).replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

fn low(s: &str) -> String {
    s.to_ascii_lowercase()
}

impl SecretProvider for EnvProvider {
    fn scheme(&self) -> &'static str {
        "env"
    }

    fn get(&self, r: &SecretRef) -> Result<Option<Secret>, String> {
        let mut s = Secret::default();
        for (k, v) in &self.vars {
            if let Some((p, name, field)) = Self::split(k)
                && name == env_word(&r.name)
                && p == r.profile.as_deref().map(env_word)
            {
                s.fields.insert(field, SecretString::from(v.clone()));
            }
        }
        Ok((!s.fields.is_empty()).then_some(s))
    }

    fn list(&self) -> Result<Vec<SecretRef>, String> {
        let mut out: Vec<SecretRef> = Vec::new();
        for k in self.vars.keys() {
            if let Some((profile, name, _)) = Self::split(k) {
                let r = SecretRef { profile, name };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        Ok(out)
    }
}

/// `<dir>/<name>.yml` and `<dir>/<name>.<profile>.yml`, 0600 in a 0700 directory.
pub struct FileProvider {
    dir: PathBuf,
}

impl FileProvider {
    /// `$GVNIX_HOME/creds` (`~/.gvnix/creds` by default).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The directory, if it exists: 0700 and the user's (`Ok(false)`: not there).
    fn check_dir(&self) -> Result<bool, String> {
        match gvnix_sys::sys().metadata(&self.dir, false) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!(
                "{}: {}",
                self.dir.display(),
                gvnix_sys::error_text(&e)
            )),
            Ok(m) => {
                if m.kind != gvnix_sys::FileKind::Dir {
                    return Err(format!("{}: not a directory", self.dir.display()));
                }
                private(&self.dir, &m, 0o700)?;
                Ok(true)
            }
        }
    }

    /// One file's fields, if it exists: 0600, the user's, a regular file.
    fn read(&self, file: &Path) -> Result<Option<BTreeMap<String, String>>, String> {
        let m = match gvnix_sys::sys().metadata(file, false) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {}", file.display(), gvnix_sys::error_text(&e))),
            Ok(m) => m,
        };
        if m.kind != gvnix_sys::FileKind::File {
            return Err(format!(
                "{}: a secret file must be a regular file (not a link)",
                file.display()
            ));
        }
        private(file, &m, 0o600)?;
        let text = std::fs::read_to_string(file)
            .map_err(|e| format!("{}: {}", file.display(), gvnix_sys::error_text(&e)))?;
        let v: serde_norway::Value = serde_norway::from_str(&text)
            .map_err(|_| format!("{}: not a YAML map of fields", file.display()))?;
        let serde_norway::Value::Mapping(map) = v else {
            return Err(format!("{}: not a YAML map of fields", file.display()));
        };
        let mut out = BTreeMap::new();
        for (k, v) in map {
            // `hosts: [a, "*.b"]` (api-0.119): kept as comma-separated text like the env form
            let v = match (k.as_str(), &v) {
                (Some("hosts"), serde_norway::Value::Sequence(items)) => {
                    let hs: Option<Vec<String>> = items.iter().map(scalar).collect();
                    let Some(hs) = hs else {
                        return Err(format!("{}: hosts must be a list of names", file.display()));
                    };
                    serde_norway::Value::String(hs.join(","))
                }
                _ => v,
            };
            let (Some(k), Some(v)) = (k.as_str(), scalar(&v)) else {
                // never echo the value: name the file only
                return Err(format!(
                    "{}: every field must be a name with a text value",
                    file.display()
                ));
            };
            out.insert(k.to_string(), v);
        }
        Ok(Some(out))
    }
}

fn scalar(v: &serde_norway::Value) -> Option<String> {
    match v {
        serde_norway::Value::String(s) => Some(s.clone()),
        serde_norway::Value::Number(n) => Some(n.to_string()),
        serde_norway::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// No group or other bits beyond `want` allows, and the user's own. A platform without
/// modes or owners cannot show that, so it is refused rather than trusted.
#[cfg(not(windows))]
fn private(p: &Path, m: &gvnix_sys::FileMeta, want: u32) -> Result<(), String> {
    let (Some(mode), Some(uid)) = (m.mode, m.uid) else {
        return Err(format!(
            "{}: this platform cannot show the file's mode and owner; secrets need both",
            p.display()
        ));
    };
    let loose = mode & 0o077 != 0;
    let theirs = gvnix_sys::euid().is_some_and(|me| me != uid);
    if loose || theirs {
        return Err(format!(
            "{}: holds secrets, so it must be mode {want:04o} and yours (chmod {want:o} {})",
            p.display(),
            p.display()
        ));
    }
    Ok(())
}

/// Only this user, the system and the administrators, who can read everything anyway, have a
/// right to it, and one of them owns it.
#[cfg(windows)]
fn private(p: &Path, _: &gvnix_sys::FileMeta, _: u32) -> Result<(), String> {
    let a = gvnix_sys::who_may(p, false).map_err(|e| {
        format!(
            "{}: who may read it: {}",
            p.display(),
            gvnix_sys::error_text(&e)
        )
    })?;
    match a.wrong() {
        None => Ok(()),
        Some(w) => Err(format!("{}: holds secrets, but {w}", p.display())),
    }
}

impl SecretProvider for FileProvider {
    fn scheme(&self) -> &'static str {
        "file"
    }

    fn get(&self, r: &SecretRef) -> Result<Option<Secret>, String> {
        if !self.check_dir()? {
            return Ok(None);
        }
        let mut files = Vec::new();
        for stem in store::stems(r) {
            if let Some(f) = self.read(&self.path(&stem))? {
                files.push((stem, f));
            }
        }
        if files.is_empty() {
            return Ok(None);
        }
        let mut s = Secret::default();
        for (stem, mut fields) in files {
            // before decrypting: an encrypted value is a value, however it begins
            let mut refs = BTreeMap::new();
            for (k, v) in &fields {
                match reference(v) {
                    Some(Some(r)) if k != "hosts" => refs.insert(k.clone(), r),
                    // never echo the value: it may be a password after all
                    Some(_) => {
                        return Err(format!(
                            "{}: field {k}: begins with @cred: but is not @cred:NAME.FIELD, the \
                             field of another secret",
                            self.path(&stem).display()
                        ));
                    }
                    None => None,
                };
            }
            fields.retain(|k, _| !refs.contains_key(k));
            self.open_fields(&stem, &mut fields)?;
            for (k, v) in fields {
                s.refs.remove(&k);
                s.fields.insert(k, SecretString::from(v));
            }
            for (k, r) in refs {
                s.fields.remove(&k);
                s.refs.insert(k, r);
            }
        }
        Ok(Some(s))
    }

    fn list(&self) -> Result<Vec<SecretRef>, String> {
        if !self.check_dir()? {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let rd = std::fs::read_dir(&self.dir)
            .map_err(|e| format!("{}: {}", self.dir.display(), gvnix_sys::error_text(&e)))?;
        for e in rd.flatten() {
            let n = e.file_name();
            let Some(n) = n.to_str() else { continue };
            let Some(stem) = n.strip_suffix(".yml") else {
                continue;
            };
            let (name, profile) = match stem.split_once('.') {
                Some((a, b)) => (a, Some(b.to_string())),
                None => (stem, None),
            };
            out.push(SecretRef {
                profile,
                name: name.to_string(),
            });
        }
        out.sort_by(|a, b| (&a.name, &a.profile).cmp(&(&b.name, &b.profile)));
        Ok(out)
    }
}

/// The providers in order: the environment, then the files. The first hit wins.
pub fn default_chain(gvnix_home: &Path) -> Vec<Box<dyn SecretProvider>> {
    vec![
        Box::new(EnvProvider::captured()),
        Box::new(FileProvider::new(gvnix_home.join("creds"))),
    ]
}

/// The secret from the first provider that has it. The caller has authorized `secret.read`
/// on [`SecretRef::resource`] first.
pub fn resolve(chain: &[Box<dyn SecretProvider>], r: &SecretRef) -> Result<Option<Secret>, String> {
    for p in chain {
        if let Some(s) = p.get(r)? {
            if let Some(k) = s.refs.keys().next() {
                return Err(format!(
                    "secret {}: field {k} refers to another secret; this one must have it itself",
                    r.resource()
                ));
            }
            return Ok(Some(s.take_hosts()));
        }
    }
    Ok(None)
}

/// A URI with a password in it (`scheme://user:password@host`): refused unless
/// `--allow-inline-secrets` (02 §10). The text without the password, for messages.
pub fn inline_secret(uri: &str) -> Option<String> {
    let (scheme, rest) = uri.split_once("://")?;
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..auth_end];
    let (userinfo, host) = auth.rsplit_once('@')?;
    let (user, _password) = userinfo.split_once(':')?;
    Some(format!("{scheme}://{user}:***@{host}{}", &rest[auth_end..]))
}

#[cfg(test)]
mod tests;
