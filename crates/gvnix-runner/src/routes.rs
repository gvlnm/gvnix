//! `--routes @FILE` / `--routes @NAME` (C4.2, 02 §6): routing rules and port bindings kept in
//! a YAML file, so a long routing setup is not retyped on every command.
//!
//! ```yaml
//! version: 1                      # optional; 1 is the only version
//! rules:                          # in order, like --out_*/--err_* on the command line
//!   - out: Big                    # --out_Big='size > 1M'
//!     when: size > 1M
//!   - out: Logs                   # --out_Logs+="name LIKE '%.log'"
//!     when: name LIKE '%.log'
//!     copy: true
//!   - err: Perm                   # --err_Perm="errno = 'EACCES'"
//!     when: errno = 'EACCES'
//! ports:                          # --port NAME=URI (URIs or @scheme/name profiles)
//!   Big: big.txt
//!   Logs: file:logs.txt?append=true
//!   Perm: null:
//! ```
//!
//! `@NAME` (no `/`, no `.yml`/`.yaml` suffix) is `routes/NAME.yml` (or `.yaml`) on the search
//! path (`./.gvnix`, `$GVNIX_HOME`, `/etc/gvnix`); anything else is a file path (the `@` is
//! optional). The file's rules come **before** the command line's `--out_*`/`--err_*`
//! rules (first match wins, so the command line can add to the file but not pre-empt it); a
//! `--port` on the command line replaces the file's binding of the same name.

use crate::split::GvnixOpts;
use gvnix_plan::RouteCond;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: Option<u32>,
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    ports: BTreeMap<String, String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    out: Option<String>,
    err: Option<String>,
    when: String,
    #[serde(default)]
    copy: bool,
}

fn port_name_ok(p: &str) -> bool {
    !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Finds the file `--routes` names.
pub fn locate(
    arg: &str,
    cwd: &Path,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, String> {
    let name = arg.strip_prefix('@').unwrap_or(arg);
    if name.is_empty() {
        return Err("--routes: missing a file or name".into());
    }
    if name.contains('/')
        || name.ends_with(".yml")
        || name.ends_with(".yaml")
        || !arg.starts_with('@')
    {
        return Ok(gvnix_sys::absolutize(cwd, Path::new(name)));
    }
    let dirs = crate::config::search_path(cwd, env);
    for d in &dirs {
        for ext in ["yml", "yaml"] {
            let p = d.join("routes").join(format!("{name}.{ext}"));
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    let searched: Vec<String> = dirs
        .iter()
        .map(|d| d.join("routes").display().to_string())
        .collect();
    Err(format!(
        "--routes '@{name}': no {name}.yml in {}",
        searched.join(", ")
    ))
}

/// `--out_*` rules, `--err_*` rules, `(port, uri)` bindings.
type Parsed = (Vec<RouteCond>, Vec<RouteCond>, Vec<(String, String)>);

/// Parses a routes file into rules and bindings.
fn parse(text: &str) -> Result<Parsed, String> {
    let f: File = serde_norway::from_str(text).map_err(|e| e.to_string())?;
    if let Some(v) = f.version
        && v != 1
    {
        return Err(format!("version {v} is not supported (only 1)"));
    }
    let (mut outs, mut errs) = (Vec::new(), Vec::new());
    for (i, r) in f.rules.into_iter().enumerate() {
        let n = i + 1;
        let (port, to_err) = match (r.out, r.err) {
            (Some(p), None) => (p, false),
            (None, Some(p)) => (p, true),
            _ => return Err(format!("rule {n}: give exactly one of 'out' and 'err'")),
        };
        if !port_name_ok(&port) {
            return Err(format!("rule {n}: invalid port name '{port}'"));
        }
        if r.when.trim().is_empty() {
            return Err(format!("rule {n}: 'when' is empty"));
        }
        let rule = RouteCond {
            port,
            cond: r.when,
            copy: r.copy,
        };
        if to_err {
            errs.push(rule);
        } else {
            outs.push(rule);
        }
    }
    let mut ports = Vec::new();
    for (p, uri) in f.ports {
        if !port_name_ok(&p) {
            return Err(format!("ports: invalid port name '{p}'"));
        }
        ports.push((p, uri));
    }
    Ok((outs, errs, ports))
}

/// Merges the file `o.routes` names into `o` (and clears `o.routes`); returns the file read.
pub fn expand(
    o: &mut GvnixOpts,
    cwd: &Path,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Option<PathBuf>, String> {
    let Some(arg) = o.routes.take() else {
        return Ok(None);
    };
    let path = locate(&arg, cwd, env)?;
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "--routes: {}: {}",
            path.display(),
            gvnix_sys::error_text(&e)
        )
    })?;
    let (outs, errs, ports) =
        parse(&text).map_err(|m| format!("--routes: {}: {m}", path.display()))?;
    o.out_rules.splice(0..0, outs);
    o.err_rules.splice(0..0, errs);
    for (p, uri) in ports {
        if !o.ports.iter().any(|(q, _)| *q == p) {
            o.ports.push((p, uri));
        }
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(p: &str, c: &str, copy: bool) -> RouteCond {
        RouteCond {
            port: p.into(),
            cond: c.into(),
            copy,
        }
    }

    #[test]
    fn parses_rules_and_ports() {
        let (o, e, p) = parse(
            "version: 1\nrules:\n  - out: Big\n    when: size > 1M\n  - err: Perm\n    when: errno = 'EACCES'\n  - out: L\n    when: TRUE\n    copy: true\nports:\n  Big: big.txt\n  Perm: 'null:'\n",
        )
        .unwrap();
        assert_eq!(o, vec![r("Big", "size > 1M", false), r("L", "TRUE", true)]);
        assert_eq!(e, vec![r("Perm", "errno = 'EACCES'", false)]);
        assert_eq!(
            p,
            vec![
                ("Big".into(), "big.txt".into()),
                ("Perm".into(), "null:".into())
            ]
        );
    }

    #[test]
    fn rejects_mistakes() {
        for (text, want) in [
            (
                "rules:\n  - out: A\n    err: B\n    when: x\n",
                "exactly one",
            ),
            ("rules:\n  - when: x\n", "exactly one"),
            ("rules:\n  - out: A-b\n    when: x\n", "invalid port name"),
            ("rules:\n  - out: A\n    when: ' '\n", "empty"),
            ("rules:\n  - out: A\n    wen: x\n", "unknown field"),
            ("rule:\n  - out: A\n", "unknown field"),
            ("version: 2\n", "version 2"),
            ("ports:\n  'a b': x\n", "invalid port name"),
        ] {
            let e = parse(text).err().unwrap_or_default();
            assert!(e.contains(want), "{text:?}: {e}");
        }
    }

    #[test]
    fn file_rules_first_command_line_ports_win() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".gvnix/routes")).unwrap();
        std::fs::write(
            d.path().join(".gvnix/routes/r.yml"),
            "rules:\n  - out: A\n    when: n > 1\nports:\n  A: a.txt\n  B: b.txt\n",
        )
        .unwrap();
        let mut o = GvnixOpts {
            routes: Some("@r".into()),
            out_rules: vec![r("B", "TRUE", false)],
            ports: vec![("A".into(), "fd:3".into())],
            ..Default::default()
        };
        let none = |_: &str| None;
        let p = expand(&mut o, d.path(), &none).unwrap().unwrap();
        assert!(p.ends_with(".gvnix/routes/r.yml"));
        assert_eq!(o.routes, None);
        assert_eq!(
            o.out_rules,
            vec![r("A", "n > 1", false), r("B", "TRUE", false)]
        );
        assert_eq!(
            o.ports,
            vec![("A".into(), "fd:3".into()), ("B".into(), "b.txt".into())]
        );
        // a path, with or without '@'
        for a in ["@.gvnix/routes/r.yml", ".gvnix/routes/r.yml"] {
            assert_eq!(locate(a, d.path(), &none).unwrap(), p);
        }
        let e = locate("@nope", d.path(), &none).unwrap_err();
        assert!(e.contains("no nope.yml"), "{e}");
    }
}
