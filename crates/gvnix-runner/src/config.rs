//! `config.yml` (02 §10.1): searched in `./.gvnix/`, then `$GVNIX_HOME/` (default `~/.gvnix`),
//! then `/etc/gvnix/`; the first file found wins. Unknown keys are errors (typos must not
//! be silently ignored).

use gvnix_auth::Mode;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuthConfig {
    pub mode: Mode,
}

/// `secrets:` (api-0.119, docs/13-curl.md decision 4).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SecretsConfig {
    /// Take secrets written out on a command line (a password in a URI, `curl -u user:pw`)
    /// without `--allow-inline-secrets` each time: for trying things out, or keeping
    /// curl's way. They are still never printed.
    pub allow_inline: bool,
}

/// `audit:` (02 §9.4a, release 0.1): a JSON line per audited check.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuditConfig {
    /// Absolute, or relative to the directory of the `config.yml` that names it.
    pub file: Option<PathBuf>,
}

/// `policy:` (02 §9.4a, release 0.1; F1 replaces it with the policy store).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PolicyConfig {
    /// Address classes `net.connect` may not reach (`private`, `link-local`, …).
    pub deny_net: Vec<String>,
}

/// `serve:` (`gvnix serve`, docs/ideas/web-local.md "The 0.1 playground"): what an address
/// other than loopback needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServeConfig {
    /// `pbkdf2-sha256$ROUNDS$SALT$HASH`, written by `gvnix serve --set-password`; never the
    /// password itself.
    pub password_hash: Option<String>,
    /// The certificate and key (PEM) for TLS; required for an address other than loopback
    /// unless `--insecure-http`.
    pub tls: Option<ServeTls>,
    /// Folders in which the page deletes nothing, besides the system's own, which are always
    /// protected. Full paths, or from `~/`.
    pub protected: Vec<String>,
}

/// `packages:` (`gvnix pkg`, 02 §13.3).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PackagesConfig {
    /// Where releases are downloaded from instead of GitHub: an address or a folder, with
    /// `{version}` for gvnix's version.
    pub from: Option<String>,
    /// The folder of the packages, when `/var/lib` cannot run programs: a full path. In
    /// `/etc/gvnix/config.yml` it is the system's, in a user's file the user's.
    pub dir: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServeTls {
    /// Absolute, or relative to the directory of the `config.yml` that names it.
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Profile format version.
    pub version: u32,
    pub auth: AuthConfig,
    /// Applets to run as a child process (`current_exe() --gvnix-legacy NAME`) instead of a
    /// thread.
    pub legacy: Vec<String>,
    /// `gvnix run` uses pipefail semantics by default.
    pub pipefail: bool,
    pub secrets: SecretsConfig,
    pub audit: AuditConfig,
    pub policy: PolicyConfig,
    pub serve: ServeConfig,
    pub packages: PackagesConfig,
}

/// The directories searched, in order.
pub fn search_path(cwd: &Path, env: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut v = vec![cwd.join(".gvnix")];
    v.extend(gvnix_sys::gvnix_home(env));
    v.extend(gvnix_sys::system_config_dir().map(Path::to_path_buf));
    v
}

/// Loads the first `config.yml` on the search path; defaults when there is none.
pub fn load(dirs: &[PathBuf]) -> Result<(Config, Option<PathBuf>), String> {
    for d in dirs {
        let p = d.join("config.yml");
        match std::fs::read_to_string(&p) {
            Ok(text) => {
                let mut c: Config = if text.trim().is_empty() {
                    Config::default()
                } else {
                    serde_norway::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?
                };
                // a typo in a deny rule must not quietly allow what it meant to refuse
                gvnix_auth::Hooks::configured(
                    c.auth.mode,
                    &c.policy.deny_net,
                    Vec::new(),
                    Vec::new(),
                )
                .map_err(|e| format!("{}: {e}", p.display()))?;
                if let Some(f) = c.packages.dir.as_ref().filter(|f| !f.is_absolute()) {
                    return Err(format!(
                        "{}: packages: dir: {}: want a full path",
                        p.display(),
                        f.display()
                    ));
                }
                if let Some(f) = c.audit.file.take() {
                    c.audit.file = Some(if f.is_absolute() { f } else { d.join(f) });
                }
                if let Some(t) = c.serve.tls.as_mut() {
                    for f in [&mut t.cert, &mut t.key] {
                        if !f.is_absolute() {
                            *f = d.join(&*f);
                        }
                    }
                }
                return Ok((c, Some(p)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => continue,
            // A directory on the way cannot be searched (`HOME=/root` for another user, as
            // under `setpriv` or `sudo -u`): whether a file is there cannot be known, so it
            // is not this user's config, and every command would otherwise print the error
            // where GNU's tool prints nothing. A config that is there but unreadable is
            // still an error: the file itself answers `stat`.
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    && std::fs::symlink_metadata(&p).is_err() =>
            {
                continue;
            }
            Err(e) => return Err(format!("{}: {}", p.display(), gvnix_sys::error_text(&e))),
        }
    }
    Ok((Config::default(), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_order() {
        let env = |k: &str| match k {
            "GVNIX_HOME" => Some(OsString::from("/u")),
            "HOME" => Some(OsString::from("/h")),
            _ => None,
        };
        assert_eq!(
            search_path(Path::new("/w"), &env),
            vec![
                PathBuf::from("/w/.gvnix"),
                PathBuf::from("/u"),
                PathBuf::from("/etc/gvnix")
            ]
        );
        let env = |k: &str| (k == "HOME").then(|| OsString::from("/h"));
        assert_eq!(
            search_path(Path::new("/w"), &env)[1],
            PathBuf::from("/h/.gvnix")
        );
    }

    #[test]
    fn first_file_wins_and_typos_are_errors() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(
            b.join("config.yml"),
            "auth: { mode: enforce }\nlegacy: [cat]\n",
        )
        .unwrap();
        let (c, p) = load(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(c.auth.mode, Mode::Enforce);
        assert_eq!(c.legacy, vec!["cat"]);
        assert_eq!(p, Some(b.join("config.yml")));
        std::fs::write(a.join("config.yml"), "legasy: [cat]\n").unwrap();
        assert!(load(&[a, b]).unwrap_err().contains("legasy"));
        assert_eq!(
            load(&[d.path().join("none")]).unwrap(),
            (Config::default(), None)
        );
    }

    #[test]
    fn audit_and_deny_net_keys() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("config.yml"),
            "audit: { file: log/a.jsonl }\npolicy: { deny_net: [private, link-local] }\n",
        )
        .unwrap();
        let (c, _) = load(&[d.path().to_path_buf()]).unwrap();
        assert_eq!(c.audit.file, Some(d.path().join("log/a.jsonl")));
        assert_eq!(c.policy.deny_net, vec!["private", "link-local"]);
        std::fs::write(
            d.path().join("config.yml"),
            "policy: { deny_net: [privat] }\n",
        )
        .unwrap();
        let e = load(&[d.path().to_path_buf()]).unwrap_err();
        assert!(e.contains("unknown address class"), "{e}");
    }

    #[test]
    fn packages_keys() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config.yml");
        let full = d.path().join("p");
        let text =
            |dir: &Path| format!("packages: {{ from: 'https://h/{{version}}', dir: {dir:?} }}\n");
        std::fs::write(&file, text(&full)).unwrap();
        let (c, _) = load(&[d.path().to_path_buf()]).unwrap();
        assert_eq!(c.packages.from.as_deref(), Some("https://h/{version}"));
        assert_eq!(c.packages.dir, Some(full));
        std::fs::write(&file, text(Path::new("p"))).unwrap();
        let e = load(&[d.path().to_path_buf()]).unwrap_err();
        assert!(e.contains("want a full path"), "{e}");
    }

    /// A directory that cannot be searched is passed over (`HOME=/root` for another user);
    /// a config file that is there but cannot be read is still an error.
    #[cfg(unix)]
    #[test]
    fn an_unsearchable_directory_is_no_config() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (shut, open, last) = (
            d.path().join("shut"),
            d.path().join("open"),
            d.path().join("last"),
        );
        for x in [&shut, &open, &last] {
            std::fs::create_dir_all(x).unwrap();
        }
        std::fs::write(shut.join("config.yml"), "legasy: [cat]\n").unwrap();
        std::fs::write(last.join("config.yml"), "legacy: [cat]\n").unwrap();
        let mode =
            |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        mode(&shut, 0o000);
        if std::fs::read(shut.join("config.yml")).is_ok() {
            mode(&shut, 0o755);
            eprintln!("skipped: running as root, permissions are not checked");
            return;
        }
        let r = load(&[shut.clone(), last.clone()]);
        mode(&shut, 0o755);
        assert_eq!(
            r.unwrap().1,
            Some(last.join("config.yml")),
            "the shut one is passed over"
        );
        std::fs::write(open.join("config.yml"), "").unwrap();
        mode(&open.join("config.yml"), 0o000);
        let e = load(&[open.clone(), last]).unwrap_err();
        mode(&open.join("config.yml"), 0o644);
        assert!(e.contains("Permission denied"), "{e}");
    }
}
