//! Policy files (02 §9.4a, owner 2026-12-07): `/etc/gvnix/policies/*.policy.json`, owned by
//! root and loaded on every run, plus the user's own `$GVNIX_HOME/policies/`. They only add
//! refusals. A file that cannot be trusted or read refuses everything (the caller turns the
//! `Err` into [`crate::Hooks::refuse_all`]): a broken policy must not become no policy.

use crate::{Decision, PolicyStore, Principal};
use gvnix_core::{Action, ActionClass, AddrClass, Resource};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSpec {
    version: u32,
    #[serde(default)]
    audit: Option<AuditSpec>,
    #[serde(default)]
    deny: Vec<RuleSpec>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditSpec {
    file: PathBuf,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RuleSpec {
    applets: Vec<String>,
    actions: Vec<String>,
    except_actions: Vec<String>,
    class: Option<String>,
    paths: Vec<String>,
    net: Vec<String>,
    except_uid: Vec<u32>,
}

/// One deny rule: it refuses an action when every field it has matches.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub applets: Vec<String>,
    pub actions: Vec<String>,
    /// Actions the rule leaves alone (api-0.163), as globs over their names.
    pub except_actions: Vec<String>,
    pub class: Option<ActionClass>,
    pub paths: Vec<String>,
    pub net: Vec<AddrClass>,
    pub except_uid: Vec<u32>,
    /// The file it came from, for the refusal message.
    pub source: PathBuf,
}

/// What the policy files say: their rules and the audit files they require.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub rules: Vec<Rule>,
    pub audit_files: Vec<PathBuf>,
}

fn class_of(s: &str) -> Option<ActionClass> {
    Some(match s {
        "read" => ActionClass::Read,
        "write" => ActionClass::Write,
        "delete" => ActionClass::Delete,
        "exec" => ActionClass::Exec,
        "net" => ActionClass::Net,
        "admin" => ActionClass::Admin,
        _ => return None,
    })
}

fn addr_class(s: &str) -> Option<AddrClass> {
    Some(match s {
        "loopback" => AddrClass::Loopback,
        "private" => AddrClass::Private,
        "link-local" => AddrClass::LinkLocal,
        "cgnat" => AddrClass::Cgnat,
        "multicast" => AddrClass::Multicast,
        "reserved" => AddrClass::Reserved,
        "public" => AddrClass::Public,
        _ => return None,
    })
}

/// Parses one policy file's text. `source` names it in messages and rules.
pub fn parse(text: &str, source: &Path) -> Result<Loaded, String> {
    let at = |e: String| format!("policy {}: {e}", source.display());
    let f: FileSpec = serde_json::from_str(text).map_err(|e| at(e.to_string()))?;
    if f.version != 1 {
        return Err(at(format!(
            "version {} (this gvnix reads version 1)",
            f.version
        )));
    }
    let mut out = Loaded::default();
    if let Some(a) = f.audit {
        if !a.file.is_absolute() {
            return Err(at(format!(
                "audit.file {} is not absolute",
                a.file.display()
            )));
        }
        out.audit_files.push(a.file);
    }
    for (i, r) in f.deny.into_iter().enumerate() {
        let at = |e: String| at(format!("deny[{i}]: {e}"));
        if r.applets.is_empty()
            && r.actions.is_empty()
            && r.class.is_none()
            && r.paths.is_empty()
            && r.net.is_empty()
        {
            return Err(at(
                "a rule needs at least one of applets, actions, class, paths, net".into(),
            ));
        }
        let class = match r.class.as_deref() {
            None => None,
            Some(c) => Some(class_of(c).ok_or_else(|| {
                at(format!(
                    "class {c:?} (known: read, write, delete, exec, net, admin)"
                ))
            })?),
        };
        let net = r
            .net
            .iter()
            .map(|c| {
                addr_class(c).ok_or_else(|| {
                    at(format!("net class {c:?} (known: loopback, private, link-local, cgnat, multicast, reserved, public)"))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(p) = r.paths.iter().find(|p| !p.starts_with('/')) {
            return Err(at(format!("path {p:?} is not absolute")));
        }
        out.rules.push(Rule {
            applets: r.applets,
            actions: r.actions,
            except_actions: r.except_actions,
            class,
            paths: r.paths,
            net,
            except_uid: r.except_uid,
            source: source.to_path_buf(),
        });
    }
    Ok(out)
}

/// Loads every `*.policy.json` in `dir`, in name order. `owner`: the uid that must own the
/// directory and each file (root for the system's, the user for their own); neither may
/// be writable by group or others, and a file must be a regular file (not a link). A
/// missing directory is no policy.
pub fn load_dir(dir: &Path, owner: Option<u32>) -> Result<Loaded, String> {
    let mut out = Loaded::default();
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        // a user's own directory under a home they cannot search (a container's `HOME=/root`
        // for uid 1000) holds nothing they put there; their refusals are their own to add
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && owner != Some(0) => {
            return Ok(out);
        }
        Err(e) => return Err(format!("policy directory {}: {e}", dir.display())),
    };
    trusted(dir, &meta, owner)?;
    // the system's: whoever can write a directory above could move the policies away
    if owner == Some(0) {
        for a in dir
            .ancestors()
            .skip(1)
            .filter(|a| !a.as_os_str().is_empty())
        {
            let m = std::fs::symlink_metadata(a)
                .map_err(|e| format!("policy directory {}: {e}", a.display()))?;
            trusted(a, &m, owner)?;
        }
    }
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("policy directory {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".policy.json"))
        })
        .collect();
    names.sort();
    for p in names {
        let m =
            std::fs::symlink_metadata(&p).map_err(|e| format!("policy {}: {e}", p.display()))?;
        if !m.file_type().is_file() {
            return Err(format!("policy {}: not a regular file", p.display()));
        }
        trusted(&p, &m, owner)?;
        let text =
            std::fs::read_to_string(&p).map_err(|e| format!("policy {}: {e}", p.display()))?;
        let l = parse(&text, &p)?;
        out.rules.extend(l.rules);
        out.audit_files.extend(l.audit_files);
    }
    Ok(out)
}

#[cfg(unix)]
fn trusted(p: &Path, m: &std::fs::Metadata, owner: Option<u32>) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    if let Some(o) = owner
        && m.uid() != o
    {
        return Err(format!(
            "policy {}: owned by uid {}, not {o}; refusing to trust it",
            p.display(),
            m.uid()
        ));
    }
    if m.mode() & 0o022 != 0 {
        return Err(format!(
            "policy {}: writable by group or others (mode {:o}); refusing to trust it",
            p.display(),
            m.mode() & 0o7777
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn trusted(_p: &Path, _m: &std::fs::Metadata, _owner: Option<u32>) -> Result<(), String> {
    Ok(())
}

/// The rules as a [`PolicyStore`]: any matching rule refuses.
#[derive(Clone, Debug)]
pub struct FilePolicy {
    rules: Vec<Rule>,
    uid: Option<u32>,
    cwd: PathBuf,
}

impl FilePolicy {
    /// `uid`: the effective user (for `except_uid`); `cwd`: what relative paths are under.
    pub fn new(rules: Vec<Rule>, uid: Option<u32>, cwd: PathBuf) -> FilePolicy {
        FilePolicy { rules, uid, cwd }
    }

    fn exempt(&self, r: &Rule) -> bool {
        self.uid.is_some_and(|u| r.except_uid.contains(&u))
    }

    fn path_matches(&self, r: &Rule, p: &Path) -> bool {
        let abs = absolute(&self.cwd, p);
        let s = abs.to_string_lossy(); // lint: allow(lossy) matched against the rule's text
        r.paths.iter().any(|g| glob(g, &s))
    }

    fn matches(&self, r: &Rule, a: &Action) -> bool {
        self.matches_parts(r, a.name, a.class, &a.resources)
    }

    /// [`FilePolicy::matches`] on an action's parts: a planned action, or a path found at
    /// run time checked under an action name (api-0.148).
    fn matches_parts(
        &self,
        r: &Rule,
        name: &str,
        class: Option<ActionClass>,
        resources: &[Resource],
    ) -> bool {
        if self.exempt(r) {
            return false;
        }
        let app = name.split('.').next().unwrap_or(name);
        if !r.applets.is_empty() && !r.applets.iter().any(|x| x == app) {
            return false;
        }
        if !r.actions.is_empty() && !r.actions.iter().any(|g| glob(g, name)) {
            return false;
        }
        if r.except_actions.iter().any(|g| glob(g, name)) {
            return false;
        }
        if let Some(c) = r.class
            && class != Some(c)
        {
            return false;
        }
        if !r.paths.is_empty()
            && !resources.iter().any(|res| match res {
                Resource::Path(p) => self.path_matches(r, p),
                _ => false,
            })
        {
            return false;
        }
        if !r.net.is_empty()
            && !resources.iter().any(|res| match res {
                Resource::Net(t) => r.net.contains(&t.class),
                _ => false,
            })
        {
            return false;
        }
        true
    }
}

fn refusal(r: &Rule, what: String) -> Decision {
    Decision::Deny {
        reason: format!("permission denied by policy {}: {what}", r.source.display()),
    }
}

fn describe(a: &Action) -> String {
    let res: Vec<String> = a
        .resources
        .iter()
        .filter_map(|r| match r {
            Resource::Path(p) => Some(p.display().to_string()),
            Resource::Host(h) => Some(h.clone()),
            Resource::Net(t) => Some(t.to_string()),
            Resource::Pid(p) => Some(format!("pid {p}")),
            Resource::User(u) => Some(u.clone()),
            Resource::Secret(s) => Some(s.clone()),
            Resource::Clock | Resource::None => None,
        })
        .collect();
    if res.is_empty() {
        a.name.to_string()
    } else {
        format!("{} on {}", a.name, res.join(", "))
    }
}

impl FilePolicy {
    /// A rule [`PolicyStore::check_path`] applies: one with `paths` and no `net` (api-0.148:
    /// also with `applets` or `actions`, matched against the action name the path is
    /// checked as; before, such rules were skipped below the operands).
    fn path_rule(r: &Rule) -> bool {
        r.net.is_empty() && !r.paths.is_empty()
    }
}

impl PolicyStore for FilePolicy {
    fn checks_paths(&self) -> bool {
        self.rules.iter().any(FilePolicy::path_rule)
    }

    fn check(&self, _w: &Principal, actions: &[Action]) -> Decision {
        for a in actions {
            if let Some(r) = self.rules.iter().find(|r| self.matches(r, a)) {
                return refusal(r, describe(a));
            }
        }
        Decision::Allow
    }

    /// A path found while running, as the action `action` (api-0.148): every path rule
    /// (`paths`, no `net`) whose `applets`, `actions`, `class` and `paths` all match.
    fn check_path(&self, _w: &Principal, p: &Path, class: ActionClass, action: &str) -> Decision {
        let res = [Resource::Path(p.to_path_buf())];
        for r in &self.rules {
            if FilePolicy::path_rule(r) && self.matches_parts(r, action, Some(class), &res) {
                return refusal(r, format!("{action} on {}", p.display()));
            }
        }
        Decision::Allow
    }
}

/// Every store asked; the first refusal wins (restrict-only composition).
pub struct AllOf(pub Vec<Box<dyn PolicyStore>>);

impl PolicyStore for AllOf {
    fn checks_paths(&self) -> bool {
        self.0.iter().any(|p| p.checks_paths())
    }
    fn check(&self, w: &Principal, actions: &[Action]) -> Decision {
        for p in &self.0 {
            let d = p.check(w, actions);
            if matches!(d, Decision::Deny { .. }) {
                return d;
            }
        }
        Decision::Allow
    }
    fn check_path(&self, w: &Principal, path: &Path, c: ActionClass, a: &str) -> Decision {
        for p in &self.0 {
            let d = p.check_path(w, path, c, a);
            if matches!(d, Decision::Deny { .. }) {
                return d;
            }
        }
        Decision::Allow
    }
}

/// `p` absolute: under `cwd` when relative, symbolic links followed when it exists, else
/// `.` and `..` resolved by name.
fn absolute(cwd: &Path, p: &Path) -> PathBuf {
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    };
    if let Ok(c) = std::fs::canonicalize(&joined) {
        return c;
    }
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Shell-style match of a whole `text`: `**` any run (`/` too), `*` any run without `/`,
/// `?` one character but `/`. A pattern ending `/**` also matches the directory itself.
pub fn glob(pat: &str, text: &str) -> bool {
    if let Some(dir) = pat.strip_suffix("/**")
        && glob(dir, text)
    {
        return true;
    }
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') if p.get(1) == Some(&'*') => {
                let rest = &p[2..];
                (0..=t.len()).any(|i| go(rest, &t[i..]))
            }
            Some('*') => {
                let rest = &p[1..];
                let mut i = 0;
                loop {
                    if go(rest, &t[i..]) {
                        return true;
                    }
                    if i == t.len() || t[i] == '/' {
                        return false;
                    }
                    i += 1;
                }
            }
            Some('?') => t.first().is_some_and(|c| *c != '/') && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(&p, &t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("/proc/**", "/proc"));
        assert!(glob("/proc/**", "/proc/1/cmdline"));
        assert!(!glob("/proc/**", "/procx/1"));
        assert!(glob("/etc/*.conf", "/etc/a.conf"));
        assert!(!glob("/etc/*.conf", "/etc/x/a.conf"));
        assert!(glob("*.delete", "rm.delete"));
        assert!(glob("secret.read", "secret.read"));
        assert!(glob("/a/?", "/a/b"));
        assert!(!glob("/a/?", "/a/bc"));
    }

    fn policy(json: &str, uid: u32) -> FilePolicy {
        let l = parse(json, Path::new("/etc/gvnix/policies/t.policy.json")).unwrap();
        FilePolicy::new(l.rules, Some(uid), PathBuf::from("/"))
    }

    fn denied(p: &FilePolicy, a: Action) -> bool {
        matches!(
            p.check(&Principal::anonymous(), std::slice::from_ref(&a)),
            Decision::Deny { .. }
        )
    }

    #[test]
    fn rules_match_every_field_they_have() {
        let p = policy(
            r#"{"version":1,"deny":[
                {"applets":["ps","ss"],"except_uid":[0]},
                {"paths":["/proc/**"],"class":"read"},
                {"actions":["*.delete"],"paths":["/etc/**"]},
                {"net":["link-local"]}]}"#,
            1000,
        );
        assert!(denied(&p, Action::new("ps.read")));
        assert!(denied(&p, Action::new("ss.read")));
        assert!(!denied(&p, Action::new("ls.read")));
        let read = |path: &str| Action {
            class: Some(ActionClass::Read),
            ..Action::new("cat.read").resource(Resource::Path(path.into()))
        };
        assert!(denied(&p, read("/proc/1/cmdline")));
        assert!(!denied(&p, read("/etc/hosts")));
        assert!(denied(
            &p,
            Action::new("rm.delete").resource(Resource::Path("/etc/x".into()))
        ));
        assert!(!denied(
            &p,
            Action::new("rm.delete").resource(Resource::Path("/tmp/x".into()))
        ));
        let msg = match p.check(&Principal::anonymous(), &[Action::new("ps.read")]) {
            Decision::Deny { reason } => reason,
            _ => unreachable!(),
        };
        assert_eq!(
            msg,
            "permission denied by policy /etc/gvnix/policies/t.policy.json: ps.read"
        );
        // runtime paths: the path rules, under the action name they are checked as
        let at = |path: &str, class, action| {
            p.check_path(&Principal::anonymous(), Path::new(path), class, action)
        };
        assert!(matches!(
            at("/proc/self/status", ActionClass::Read, "cat.read"),
            Decision::Deny { .. }
        ));
        assert!(matches!(
            at("/proc/self/status", ActionClass::Write, "cat.write"),
            Decision::Allow
        ));
        // api-0.148: an `actions` + `paths` rule applies below the operands too (0.1.0
        // skipped it, so `rm -r /` deleted under /etc despite `*.delete` on /etc/**)
        match at("/etc/ssl/x", ActionClass::Delete, "rm.delete") {
            Decision::Deny { reason } => assert_eq!(
                reason,
                "permission denied by policy /etc/gvnix/policies/t.policy.json: rm.delete on /etc/ssl/x"
            ),
            d => panic!("{d:?}"),
        }
        assert!(matches!(
            at("/tmp/x", ActionClass::Delete, "rm.delete"),
            Decision::Allow
        ));
        assert!(matches!(
            at("/etc/ssl/x", ActionClass::Read, "ls.read"),
            Decision::Allow
        ));
        // an `applets` + `paths` rule likewise, for that applet only
        let ap = policy(
            r#"{"version":1,"deny":[{"applets":["find"],"paths":["/srv/**"]}]}"#,
            1000,
        );
        let chk = |path: &str, action| {
            ap.check_path(
                &Principal::anonymous(),
                Path::new(path),
                ActionClass::Read,
                action,
            )
        };
        assert!(matches!(
            chk("/srv/a/b", "find.read"),
            Decision::Deny { .. }
        ));
        assert!(matches!(chk("/srv/a/b", "ls.read"), Decision::Allow));
        // a `net` rule never matches a path
        assert!(matches!(
            at("/etc/x", ActionClass::Read, "net.connect"),
            Decision::Allow
        ));
        // root is exempt from the applet rule only
        let root = policy(
            r#"{"version":1,"deny":[{"applets":["ps"],"except_uid":[0]}]}"#,
            0,
        );
        assert!(!denied(&root, Action::new("ps.read")));
    }

    #[test]
    fn except_actions_leaves_only_those_alone() {
        let p = policy(
            r#"{"version":1,"deny":[{"class":"write","except_actions":["gvnix.snapshot.write"]}]}"#,
            1,
        );
        let write = |n| Action::new(n).class(ActionClass::Write);
        assert!(!denied(&p, write("gvnix.snapshot.write")));
        assert!(denied(&p, write("find.write")));
        assert!(denied(&p, write("gvnix.snapshot.writer")));
        // alone it says nothing to refuse
        let e = parse(
            r#"{"version":1,"deny":[{"except_actions":["a"]}]}"#,
            Path::new("t"),
        );
        assert!(e.unwrap_err().contains("at least one of"));
    }

    #[test]
    fn relative_paths_and_dot_dot_are_resolved() {
        let l = parse(
            r#"{"version":1,"deny":[{"paths":["/proc/**"]}]}"#,
            Path::new("t"),
        )
        .unwrap();
        let p = FilePolicy::new(l.rules, None, PathBuf::from("/nonexistent/dir"));
        let a = Action::new("cat.read").resource(Resource::Path("../../proc/1/x".into()));
        assert!(denied(&p, a));
    }

    /// The files shipped in docs/examples/policies parse (the image installs them).
    #[test]
    fn shipped_examples_parse() {
        let d = parse(
            include_str!("../../../docs/examples/policies/default.policy.json"),
            Path::new("default"),
        )
        .unwrap();
        assert!(d.rules.is_empty() && d.audit_files.is_empty());
        let r = parse(
            include_str!("../../../docs/examples/policies/restricted.policy.json"),
            Path::new("restricted"),
        )
        .unwrap();
        assert_eq!(r.rules.len(), 6);
    }

    #[test]
    fn bad_files_are_errors() {
        let t = Path::new("t");
        assert!(
            parse(r#"{"version":1,"deny":[{"except_uid":[0]}]}"#, t)
                .unwrap_err()
                .contains("at least one of")
        );
        assert!(
            parse(r#"{"version":1,"deny":[{"applet":["ps"]}]}"#, t)
                .unwrap_err()
                .contains("unknown field")
        );
        assert!(
            parse(r#"{"version":2}"#, t)
                .unwrap_err()
                .contains("version 2")
        );
        assert!(
            parse(r#"{"version":1,"deny":[{"net":["intranet"]}]}"#, t)
                .unwrap_err()
                .contains("net class")
        );
        assert!(
            parse(r#"{"version":1,"deny":[{"paths":["proc/**"]}]}"#, t)
                .unwrap_err()
                .contains("not absolute")
        );
        assert_eq!(
            parse(r#"{"version":1,"audit":{"file":"/var/log/a.jsonl"}}"#, t)
                .unwrap()
                .audit_files,
            vec![PathBuf::from("/var/log/a.jsonl")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn untrusted_files_refuse() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = std::env::temp_dir().join(format!("gvnix-pol-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        let f = d.join("a.policy.json");
        std::fs::write(&f, r#"{"version":1,"deny":[{"applets":["ps"]}]}"#).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let me = std::fs::metadata(&d).map(|m| {
            use std::os::unix::fs::MetadataExt as _;
            m.uid()
        });
        let me = me.unwrap();
        assert_eq!(load_dir(&d, Some(me)).unwrap().rules.len(), 1);
        // the system's files must be root's: a user's own file is refused there
        if me != 0 {
            assert!(load_dir(&d, Some(0)).unwrap_err().contains("owned by uid"));
        }
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(
            load_dir(&d, Some(me))
                .unwrap_err()
                .contains("writable by group or others")
        );
        assert_eq!(
            load_dir(&d.join("none"), Some(0)).unwrap(),
            Loaded::default()
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
