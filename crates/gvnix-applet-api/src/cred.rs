//! Secrets for applets (api-0.119, docs/13-curl.md §5): what [`crate::RunCtx::cred`] and
//! [`crate::RunCtx::expand_creds`] give. A [`SecretString`] never prints (`Debug` shows
//! `[REDACTED]`); [`ExposeSecret::expose_secret`] is for the one place that sends it.

pub use gvnix_secrets::{ExposeSecret, Secret, SecretString};

/// [`crate::RunCtx::cred`] for code outside a stage (the runner opening a port that needs a
/// credential, api-0.125): `secret.read` authorized as `command` (`"<stage> secret.read"`),
/// the chain asked under `profile`, the secret's `hosts` binding checked for `host`.
pub fn lookup(
    authz: &crate::Authz,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    profile: Option<&str>,
    command: &str,
    reference: &str,
    host: Option<&str>,
) -> Result<Secret, crate::RunError> {
    use crate::RunError;
    let r = gvnix_secrets::SecretRef::parse(reference, profile).map_err(RunError::Other)?;
    authz
        .check_secret(command, &r.resource())
        .map_err(|m| RunError::Denied(format!("secret {}: {m}", r.resource())))?;
    let home = gvnix_sys::gvnix_home(&|k| env(k)).ok_or_else(|| {
        RunError::Other("secrets: no home directory (set GVNIX_HOME or HOME)".into())
    })?;
    let s = find(authz, env, command, &home, &r)
        .map_err(RunError::Other)?
        .map(|(s, _)| s)
        .ok_or_else(|| {
            RunError::Other(format!(
                "secret {}: not found (GVNIX_CRED_{}__FIELD, or {})",
                r.resource(),
                gvnix_secrets::env_word(&r.name).to_ascii_uppercase(),
                home.join("creds").join(format!("{}.yml", r.name)).display()
            ))
        })?;
    if let Some(h) = host
        && !s.allows_host(h)
    {
        return Err(RunError::Denied(format!(
            "secret {}: bound to {}; not sent to {h}",
            r.resource(),
            s.hosts.as_deref().unwrap_or_default().join(", ")
        )));
    }
    Ok(s)
}

/// The secret and what holds it (`env`, `file`, `vault`): the environment, then the files, then
/// the server of `$GVNIX_HOME/vault.yml` for the names in there (api-0.165). The caller has
/// authorized `secret.read` for `r` as `command` (`"<stage> secret.read"`); reading the login
/// for the server and connecting to it are authorized here.
pub fn find(
    authz: &crate::Authz,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    command: &str,
    home: &std::path::Path,
    r: &gvnix_secrets::SecretRef,
) -> Result<Option<(Secret, &'static str)>, String> {
    let chain = gvnix_secrets::default_chain(home);
    for p in &chain {
        if let Some(s) = p.get(r)? {
            return Ok(Some((s.take_hosts(), p.scheme())));
        }
    }
    let user = gvnix_sys::user_home(&|k| env(k)).map(std::path::PathBuf::from);
    let Some(vault) = gvnix_vault::Config::load(home, user.as_deref())? else {
        return Ok(None);
    };
    let local = |name: &str| {
        let r = gvnix_secrets::SecretRef::parse(name, None)?;
        authz
            .check_secret(command, &r.resource())
            .map_err(|m| format!("login: secret {name}: {m}"))?;
        gvnix_secrets::resolve(&chain, &r)?
            .ok_or_else(|| format!("login: secret {name}: not found"))
    };
    let stage = command.strip_suffix(" secret.read").unwrap_or(command);
    let connect = |scheme: &str, host: &str, port: u16, time| {
        let d = crate::net::Dest {
            scheme: if scheme == "https" { "https" } else { "http" },
            host,
            port,
            via_proxy: false,
        };
        let command = format!("{stage} net.connect");
        crate::net::connect(authz, env, &command, d, Some(time)).map(|c| c.stream)
    };
    Ok(gvnix_vault::get(&vault, r, &connect, &local)?.map(|s| (s, "vault")))
}

/// Whether an argument is a secret reference (`@cred:NAME`).
pub fn is_ref(arg: &str) -> bool {
    arg.starts_with("@cred:")
}
