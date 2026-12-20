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
    use std::path::PathBuf;
    let r = gvnix_secrets::SecretRef::parse(reference, profile).map_err(RunError::Other)?;
    authz
        .check_secret(command, &r.resource())
        .map_err(|m| RunError::Denied(format!("secret {}: {m}", r.resource())))?;
    let home = env("GVNIX_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".gvnix")))
        .ok_or_else(|| {
            RunError::Other("secrets: no home directory (set GVNIX_HOME or HOME)".into())
        })?;
    let s = gvnix_secrets::resolve(&gvnix_secrets::default_chain(&home), &r)
        .map_err(RunError::Other)?
        .ok_or_else(|| {
            RunError::Other(format!(
                "secret {}: not found (GVNIX_CRED_{}__FIELD, or {})",
                r.resource(),
                r.name.to_ascii_uppercase(),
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

/// Whether an argument is a secret reference (`@cred:NAME`).
pub fn is_ref(arg: &str) -> bool {
    arg.starts_with("@cred:")
}
