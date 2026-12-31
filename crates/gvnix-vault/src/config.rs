//! `$GVNIX_HOME/vault.yml`: the server, the login, and which secrets come from it.

use gvnix_http::Endpoint;
use gvnix_secrets::SecretRef;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    address: String,
    ca: Option<String>,
    timeout: Option<u64>,
    #[serde(default = "two")]
    kv: u8,
    login: Login,
    #[serde(default)]
    secrets: BTreeMap<String, Entry>,
}

fn two() -> u8 {
    2
}

fn approle() -> String {
    "approle".into()
}

/// How gvnix proves who it is.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Login {
    /// Fields `role_id` and `secret_id` of a secret in the environment or the files.
    Approle {
        credential: String,
        #[serde(default = "approle")]
        mount: String,
    },
    /// Field `token` of such a secret, or a file that holds nothing else (an agent's sink).
    Token {
        credential: Option<String>,
        file: Option<String>,
    },
    /// An agent on this computer adds its own login.
    Agent {},
}

/// One secret there.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    /// The part of `path` that is the mount, when that is more than its first name.
    pub mount: Option<String>,
    pub kv: Option<u8>,
    /// Field here → field there. Without it, all of them under their own names.
    pub fields: Option<BTreeMap<String, String>>,
    /// Where it may be sent (`hosts:` of a file).
    pub hosts: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub server: Endpoint,
    pub address: String,
    pub ca: Option<PathBuf>,
    pub timeout: Duration,
    pub login: Login,
    secrets: BTreeMap<String, Entry>,
}

impl Config {
    /// The file, if there is one. It says where the login is sent, so nobody else may be able
    /// to write it. `user_home`: what `~/` in a path is.
    pub fn load(gvnix_home: &Path, user_home: Option<&Path>) -> Result<Option<Self>, String> {
        let file = gvnix_home.join("vault.yml");
        let bad = |m: String| format!("{}: {m}", file.display());
        let m = match gvnix_sys::sys().metadata(&file, true) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(bad(gvnix_sys::error_text(&e))),
            Ok(m) => m,
        };
        #[cfg(windows)]
        {
            let _ = m;
            let a = gvnix_sys::who_may(&file, true).map_err(|e| bad(gvnix_sys::error_text(&e)))?;
            if let Some(w) = a.wrong() {
                return Err(bad(format!("says where your login is sent, but {w}")));
            }
        }
        #[cfg(not(windows))]
        {
            let mine = m
                .uid
                .is_some_and(|u| u == 0 || gvnix_sys::euid() == Some(u));
            if !mine || m.mode.is_none_or(|m| m & 0o022 != 0) {
                return Err(bad(
                    "says where your login is sent, so it must be yours and writable by you only (chmod 600)".into(),
                ));
            }
        }
        let text = std::fs::read_to_string(&file).map_err(|e| bad(gvnix_sys::error_text(&e)))?;
        Self::parse(&text, gvnix_home, user_home)
            .map(Some)
            .map_err(bad)
    }

    pub(crate) fn parse(
        text: &str,
        gvnix_home: &Path,
        user_home: Option<&Path>,
    ) -> Result<Self, String> {
        let mut f: File = serde_norway::from_str(text).map_err(|e| e.to_string())?;
        if f.version != 1 {
            return Err(format!("version {} is not known (1)", f.version));
        }
        let path = |p: &str| match (p.strip_prefix("~/"), user_home) {
            (Some(rest), Some(h)) => h.join(rest),
            _ => gvnix_home.join(p),
        };
        let server = Endpoint::parse(&f.address)?;
        if !server.https && !here(&server.host) {
            return Err(format!(
                "address {}: only https (http is for an agent on this computer)",
                f.address
            ));
        }
        match &mut f.login {
            Login::Approle { credential, mount } => {
                name(credential)?;
                parts(mount)?;
            }
            Login::Token { credential, file } => match (credential, file) {
                (Some(c), None) => name(c)?,
                (None, Some(p)) => *p = path(p).to_string_lossy().into_owned(), // lint: allow(lossy) from UTF-8 text
                _ => return Err("login: a token needs credential: or file:".into()),
            },
            // with no login of ours the server's own rules decide: only an agent's
            Login::Agent {} if !here(&server.host) => {
                return Err("login: kind agent is for an address on this computer".into());
            }
            Login::Agent {} => {}
        }
        for (n, e) in &mut f.secrets {
            let wrong = |m: String| format!("secrets: {n}: {m}");
            name(n).map_err(wrong)?;
            let v = *e.kv.get_or_insert(f.kv);
            if !matches!(v, 1 | 2) {
                return Err(wrong(format!("kv {v} is not known (1, 2)")));
            }
            parts(&e.path).map_err(wrong)?;
            let mount = match &e.mount {
                Some(m) => m.trim_matches('/').to_string(),
                None => e.path.split('/').next().unwrap_or("").to_string(),
            };
            let below = e
                .path
                .strip_prefix(&mount)
                .and_then(|r| r.strip_prefix('/'));
            if below.is_none_or(str::is_empty) {
                return Err(wrong(format!("path: MOUNT/NAME, not '{}'", e.path)));
            }
            e.mount = Some(mount);
        }
        Ok(Self {
            server,
            address: f.address,
            ca: f.ca.as_deref().map(path),
            timeout: Duration::from_secs(f.timeout.unwrap_or(5).clamp(1, 300)),
            login: f.login,
            secrets: f.secrets,
        })
    }

    /// `NAME.PROFILE`, else `NAME`, as with files.
    pub fn entry(&self, r: &SecretRef) -> Option<&Entry> {
        let own = r.profile.as_ref().map(|p| format!("{}.{p}", r.name));
        own.and_then(|n| self.secrets.get(&n))
            .or_else(|| self.secrets.get(&r.name))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.secrets.keys().map(String::as_str)
    }
}

impl Entry {
    /// The address of the value below `/v1/`.
    pub(crate) fn target(&self) -> String {
        let mount = self.mount.as_deref().unwrap_or_default();
        let below = self.path[mount.len()..].trim_start_matches('/');
        let data = if self.kv == Some(1) { "" } else { "data/" };
        format!("{}/{data}{}", encode(mount), encode(below))
    }
}

/// Everything but plain characters as `%XX`; `/` stays.
pub(crate) fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            o.push(char::from(b));
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn name(n: &str) -> Result<(), String> {
    SecretRef::parse(n, None).map(|_| ())
}

/// No empty part, no `.` or `..`: the address must be the one that is written.
fn parts(p: &str) -> Result<(), String> {
    let bad = |s: &str| s.is_empty() || s == "." || s == "..";
    if p.split('/').any(bad) {
        return Err(format!("'{p}' is not a path like secret/apps/db"));
    }
    Ok(())
}

fn here(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h == "localhost" || h.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback())
}
