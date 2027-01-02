//! The authorization state a stage runs under: the configured hooks plus the grant the
//! dispatcher obtained before running anything (02 §9.1).

pub use gvnix_auth::{Constraints, Principal};
use gvnix_auth::{Grant, Hooks, Mode};
use gvnix_core::{Action, ActionClass};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Hooks + grant, shared by every stage of a pipeline.
pub struct Authz {
    hooks: Arc<Hooks>,
    grant: Grant,
    /// The applet this view checks paths for ([`Authz::for_applet`], api-0.148): a path found
    /// at run time is checked as this applet's planned action of its class.
    applet: &'static str,
    /// Every action the run authorized ([`Authz::note_planned`]): name and class, shared by
    /// all views of one run.
    planned: Arc<Mutex<Vec<(&'static str, ActionClass)>>>,
    /// The in-process test sandbox ([`Authz::confined_to`]): Write, Delete and Admin are
    /// refused outside this directory, and Exec/Net are refused everywhere.
    confine: Option<PathBuf>,
}

impl std::fmt::Debug for Authz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authz")
            .field("mode", &self.hooks.mode)
            .field("principal", &self.grant.principal)
            .finish()
    }
}

impl Authz {
    /// Built by the dispatcher after `Hooks::authorize` succeeded.
    #[doc(hidden)]
    pub fn new(hooks: Hooks, grant: Grant) -> Authz {
        Authz {
            hooks: Arc::new(hooks),
            grant,
            applet: "gvnix",
            planned: Arc::default(),
            confine: None,
        }
    }

    /// The pilot hooks, anonymous principal, no constraints (tests, the in-process harness).
    pub fn allow_all() -> Authz {
        Authz {
            hooks: Arc::new(Hooks::pilot(Mode::Off)),
            applet: "gvnix",
            planned: Arc::default(),
            grant: Grant {
                principal: Principal::anonymous(),
                constraints: Constraints::default(),
            },
            confine: None,
        }
    }

    /// The fuzz sandbox (`testing::run` under `GVNIX_TEST_CWD`): a stage may read anything,
    /// but may write, delete or administer only under `root`, and may not start external
    /// commands. A fuzzed `rm` reaches `-r --no-p /` by mutation, and a fuzzed `find`
    /// reaches `-exec`. Paths are resolved through `..` and symbolic links before the
    /// test (see [`scope_path`]), so links a fuzzed `ln` makes do not lead out. It is
    /// still a check, not an OS sandbox: a race between the check and the call, or a
    /// hard link to a file outside, is not contained.
    #[doc(hidden)]
    pub fn confined_to(mut self, root: PathBuf) -> Authz {
        self.confine = Some(root);
        self
    }

    /// Whether this is the fuzz sandbox (`RunCtx::spawn_external*` refuse to run).
    pub fn is_confined(&self) -> bool {
        self.confine.is_some()
    }

    /// Denies `net.connect` to one address class, allows the rest (tests, api-0.118).
    pub fn deny_net_class_for_test(c: gvnix_core::AddrClass) -> Authz {
        Authz {
            hooks: Arc::new(Hooks::deny_net(c.name()).unwrap_or_else(Hooks::deny_all)),
            applet: "gvnix",
            planned: Arc::default(),
            grant: Grant {
                principal: Principal::anonymous(),
                constraints: Constraints::default(),
            },
            confine: None,
        }
    }

    /// Denies every runtime check (tests).
    pub fn deny_all() -> Authz {
        Authz {
            hooks: Arc::new(Hooks::deny_all()),
            applet: "gvnix",
            planned: Arc::default(),
            grant: Grant {
                principal: Principal::anonymous(),
                constraints: Constraints::default(),
            },
            confine: None,
        }
    }

    /// This authorization as seen by `applet` (api-0.148; `RunCtx::fork` makes one per
    /// applet): the same hooks, grant and planned actions, and paths found at run time are
    /// checked as `applet`'s actions.
    pub fn for_applet(&self, applet: &'static str) -> Authz {
        Authz {
            hooks: self.hooks.clone(),
            grant: self.grant.clone(),
            applet,
            planned: self.planned.clone(),
            confine: self.confine.clone(),
        }
    }

    /// The applet whose actions paths are checked as (`gvnix` when none was given).
    pub fn applet(&self) -> &'static str {
        self.applet
    }

    /// Records actions the run authorized (api-0.148; the dispatcher, and a nested applet
    /// run): a path found at run time is checked as the planned action of its applet and
    /// class, so `{"actions": ["rm.delete"], "paths": [...]}` applies below `rm -r`'s
    /// operand as on it.
    pub fn note_planned(&self, actions: &[Action]) {
        let mut v = self.planned.lock().unwrap_or_else(|e| e.into_inner());
        for a in actions {
            if let Some(c) = a.class
                && !v.contains(&(a.name, c))
            {
                v.push((a.name, c));
            }
        }
    }

    /// The names a path of `class` is checked as: this applet's planned actions of that
    /// class, or `APPLET.CLASS` when it planned none.
    fn path_actions(&self, class: ActionClass) -> Vec<String> {
        let prefix = format!("{}.", self.applet);
        let v = self.planned.lock().unwrap_or_else(|e| e.into_inner());
        let mut names: Vec<String> = v
            .iter()
            .filter(|(n, c)| *c == class && n.starts_with(&prefix))
            .map(|(n, _)| (*n).to_string())
            .collect();
        if names.is_empty() {
            names.push(gvnix_auth::class_action(self.applet, class));
        }
        names
    }

    pub fn hooks(&self) -> &Hooks {
        &self.hooks
    }

    pub fn principal(&self) -> &Principal {
        &self.grant.principal
    }

    pub fn constraints(&self) -> &Constraints {
        &self.grant.constraints
    }

    /// A runtime-discovered path: the policy, then the grant's path scope.
    /// Whether [`Authz::check_path`] can refuse anything (api-0.68): the hooks enforce,
    /// or a test confinement or a path scope is set. When it cannot, a caller need not
    /// build the path: a walk by handle builds it only then, since a full path per level
    /// is O(depth²) memory in a deep tree.
    pub fn checks_paths(&self) -> bool {
        (self.hooks.mode == Mode::Enforce && self.hooks.policy.checks_paths())
            || self.confine.is_some()
            || self.grant.constraints.path_scope.is_some()
    }

    /// A process found at run time (`pkill`'s targets, M5.5): the policy, and the fuzz
    /// sandbox, which signals nothing.
    pub fn check_pid(&self, pid: u32, class: ActionClass) -> Result<(), String> {
        if self.confine.is_some() && class != ActionClass::Read {
            return Err(format!(
                "permission denied by the test sandbox: {class:?} on pid {pid}"
            ));
        }
        self.hooks.check_pid(&self.grant.principal, pid, class)
    }

    /// One resolved address of a connection (api-0.118, `net.connect`): the policy (audited
    /// every time), and the fuzz sandbox, which connects nowhere.
    pub fn check_net(&self, command: &str, t: &gvnix_core::NetTarget) -> Result<(), String> {
        if self.confine.is_some() {
            return Err(format!(
                "permission denied by the test sandbox: net.connect {t}"
            ));
        }
        self.hooks.check_net(&self.grant.principal, command, t)
    }

    /// An object found at run time (api-0.171, `--port in=s3://…/*.gz`): the policy, audited
    /// like a planned action.
    pub fn check_object(
        &self,
        command: &str,
        action: &'static str,
        uri: &str,
    ) -> Result<(), String> {
        let a = gvnix_core::Action::new(action)
            .class(ActionClass::Read)
            .resource(gvnix_core::Resource::Host(uri.to_string()));
        self.hooks
            .authorize(&gvnix_auth::Credential::None, command, &[a])
            .map(|_| ())
    }

    /// `secret.read` on `resource` (api-0.119, `RunCtx::cred`): the policy, audited like
    /// a planned action; the fuzz sandbox reads no secret.
    pub fn check_secret(&self, command: &str, resource: &str) -> Result<(), String> {
        if self.confine.is_some() {
            return Err(format!(
                "permission denied by the test sandbox: secret.read {resource}"
            ));
        }
        let a = gvnix_core::Action::new("secret.read")
            .class(ActionClass::Read)
            .resource(gvnix_core::Resource::Secret(resource.to_string()));
        self.hooks
            .authorize(&gvnix_auth::Credential::None, command, &[a])
            .map(|_| ())
    }

    /// An external program about to start (api-0.133, owner 2026-12-08): a `gvnix.exec`
    /// action on the files it starts ([`gvnix_sys::program_paths`]: the absolute path found
    /// through `PATH`, and the path with its links resolved), audited like a planned action.
    /// So an `exec` rule with `paths` matches the program that runs, whatever name started
    /// it, and `{"actions": ["gvnix.exec"]}` covers `env` and `find -exec` as the shell.
    pub fn check_exec(&self, command: &str, files: &[PathBuf]) -> Result<(), String> {
        let mut a = gvnix_core::Action::new("gvnix.exec").class(ActionClass::Exec);
        for f in files {
            a = a.resource(gvnix_core::Resource::Path(f.clone()));
        }
        self.hooks
            .authorize(&gvnix_auth::Credential::None, command, &[a])
            .map(|_| ())
    }

    pub fn check_path(&self, p: &Path, class: ActionClass) -> Result<(), String> {
        self.check_scoped(p, class, || scope_path(p, class != ActionClass::Delete))
    }

    /// [`Authz::check_path`] for a path that is already where the operation lands
    /// (api-0.69): absolute, without `.`, `..` or a symbolic link the operation would
    /// follow. A walk by handle knows this of its own directories: the root was
    /// canonicalized when it was opened, and each level below was entered without
    /// following a link. So the prefix tests compare `p` as it is, without
    /// [`scope_path`]'s resolution. Past `PATH_MAX` that resolution tried `canonicalize`
    /// once per level, so a scoped walk cost O(depth) per entry.
    pub(crate) fn check_resolved_path(&self, p: &Path, class: ActionClass) -> Result<(), String> {
        self.check_scoped(p, class, || Some(p.to_path_buf()))
    }

    fn check_scoped(
        &self,
        p: &Path,
        class: ActionClass,
        resolve: impl FnOnce() -> Option<PathBuf>,
    ) -> Result<(), String> {
        if self.hooks.mode == Mode::Enforce && self.hooks.policy.checks_paths() {
            let names = self.path_actions(class);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.hooks
                .check_path(&self.grant.principal, p, class, &names)?;
        }
        let confine = self.confine.as_ref().filter(|_| class != ActionClass::Read);
        let scope = self.grant.constraints.path_scope.as_ref();
        if confine.is_none() && scope.is_none() {
            return Ok(());
        }
        // resolved once, for both tests
        let q = resolve();
        if let Some(root) = confine
            && !q.as_ref().is_some_and(|q| q.starts_with(root))
        {
            return Err(format!(
                "permission denied by the test sandbox: {} is outside {}",
                p.display(),
                root.display()
            ));
        }
        if let Some(scope) = scope
            && !q
                .as_ref()
                .is_some_and(|q| scope.iter().any(|s| q.starts_with(s)))
        {
            return Err(format!(
                "permission denied by policy: {} is outside the allowed paths",
                p.display()
            ));
        }
        Ok(())
    }
}

/// How many times [`scope_path`] resolved a path through the file system (tests: a
/// scoped walk by handle must not resolve every entry).
static SCOPE_RESOLUTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn scope_resolutions() -> u64 {
    SCOPE_RESOLUTIONS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The path a prefix test may compare: where an operation on `p` really lands.
///
/// Every directory above the last component is resolved through the file system (its
/// deepest existing ancestor canonicalized, the rest appended), so neither `..` nor a
/// symbolic link inside the allowed tree leads out of it: `/allowed/../etc/x` and
/// `/allowed/l/x` with `l -> /etc` both compare as `/etc/x` (api-0.54; before it, only a
/// path with `..` was resolved, and a fuzzed `ln` escaped the sandbox through links it had
/// made). When `follow_last` is true and the last component is a symbolic link, the
/// link's target is judged instead, also when it dangles, because opening a dangling
/// link with `O_CREAT` creates its target; `follow_last` is false for Delete, which
/// removes the link itself. `None`, which means "refuse", when no ancestor resolves,
/// when `..` remains in the part that does not exist yet, or after 40 links.
pub(crate) fn scope_path(p: &Path, follow_last: bool) -> Option<PathBuf> {
    SCOPE_RESOLUTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut p = p.to_path_buf();
    for _ in 0..40 {
        let Some(Component::Normal(name)) = p.components().next_back() else {
            // `/`, or a path ending in `..`: resolve all of it
            return resolve_ancestors(&p);
        };
        let name = name.to_owned();
        let parent = match p.parent() {
            Some(q) if !q.as_os_str().is_empty() => q,
            _ => Path::new("."),
        };
        let full = resolve_ancestors(parent)?.join(&name);
        let is_link = std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink());
        if !(follow_last && is_link) {
            return Some(full);
        }
        let target = std::fs::read_link(&full).ok()?;
        p = match full.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    None
}

/// `p` with its deepest existing ancestor canonicalized and the rest appended; `None`
/// when nothing resolves or `..` remains in the part that does not exist.
fn resolve_ancestors(p: &Path) -> Option<PathBuf> {
    let mut base = p;
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if let Ok(c) = std::fs::canonicalize(base) {
            if rest.iter().any(|r| *r == "..") {
                return None;
            }
            let mut out = c;
            out.extend(rest.iter().rev());
            return Some(out);
        }
        rest.push(base.file_name().unwrap_or(std::ffi::OsStr::new("..")));
        base = base.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-auth-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("in")).expect("scratch");
        std::fs::canonicalize(&d).expect("canonical")
    }

    #[test]
    fn the_sandbox_confines_mutation_but_not_reads() {
        let d = scratch("confine");
        let a = Authz::allow_all().confined_to(d.join("in"));
        assert!(a.check_path(&d.join("in/x"), ActionClass::Delete).is_ok());
        assert!(
            a.check_path(&d.join("in/new/x"), ActionClass::Write)
                .is_ok()
        );
        for bad in ["/", "/home", "in/../x", "in/../../etc"] {
            let p = if bad.starts_with('/') {
                PathBuf::from(bad)
            } else {
                d.join(bad)
            };
            assert!(
                a.check_path(&p, ActionClass::Delete).is_err(),
                "{}",
                p.display()
            );
            assert!(
                a.check_path(&p, ActionClass::Write).is_err(),
                "{}",
                p.display()
            );
        }
        assert!(a.check_path(Path::new("/"), ActionClass::Admin).is_err());
        assert!(a.check_path(Path::new("/etc"), ActionClass::Read).is_ok());
        assert!(a.is_confined() && !Authz::allow_all().is_confined());
        std::fs::remove_dir_all(&d).expect("cleanup");
    }

    /// The fuzzed `ln` escape of 2026-11-16: links made inside the root that point out.
    #[cfg(unix)]
    #[test]
    fn the_sandbox_is_not_escaped_through_a_symbolic_link() {
        use std::os::unix::fs::symlink;
        let d = scratch("links");
        let a = Authz::allow_all().confined_to(d.join("in"));
        std::fs::write(d.join("outside"), b"keep").expect("outside file");
        symlink(&d, d.join("in/up")).expect("dir link"); // in/up -> the parent of the root
        symlink("../outside", d.join("in/f")).expect("file link"); // relative, to a file
        symlink(d.join("new"), d.join("in/dang")).expect("dangling link"); // creates d/new
        symlink("loop", d.join("in/loop")).expect("loop link");
        symlink("sub", d.join("in/inner")).expect("inner link");
        for (p, class) in [
            ("in/up/x", ActionClass::Write),
            ("in/up/outside", ActionClass::Delete), // an ancestor is a link out
            ("in/up/in/../outside", ActionClass::Write),
            ("in/f", ActionClass::Write), // writing through the link writes `outside`
            ("in/dang", ActionClass::Write), // O_CREAT through a dangling link
            ("in/loop", ActionClass::Write),
            ("in/up", ActionClass::Admin),
        ] {
            assert!(a.check_path(&d.join(p), class).is_err(), "{p} {class:?}");
        }
        for (p, class) in [
            ("in/f", ActionClass::Delete), // unlinking the link leaves `outside` alone
            ("in/up", ActionClass::Delete),
            ("in/dang", ActionClass::Delete),
            ("in/inner/x", ActionClass::Write), // a link that stays inside
            ("in/up/in/x", ActionClass::Write), // out and back in: lands inside
            ("in/up/x", ActionClass::Read),
        ] {
            assert!(a.check_path(&d.join(p), class).is_ok(), "{p} {class:?}");
        }
        // the grant's path scope resolves the same way
        let s = Authz::new(
            Hooks::pilot(Mode::Off),
            Grant {
                principal: Principal::anonymous(),
                constraints: Constraints {
                    path_scope: Some(vec![d.join("in")]),
                    ..Default::default()
                },
            },
        );
        assert!(
            s.check_path(&d.join("in/up/outside"), ActionClass::Read)
                .is_err()
        );
        assert!(s.check_path(&d.join("in/f"), ActionClass::Read).is_err());
        assert!(s.check_path(&d.join("in/f"), ActionClass::Delete).is_ok());
        std::fs::remove_dir_all(&d).expect("cleanup");
    }

    #[test]
    fn a_path_scope_is_not_escaped_with_dot_dot() {
        let d = scratch("scope");
        let a = Authz::new(
            Hooks::pilot(Mode::Off),
            Grant {
                principal: Principal::anonymous(),
                constraints: Constraints {
                    path_scope: Some(vec![d.join("in")]),
                    ..Default::default()
                },
            },
        );
        assert!(a.check_path(&d.join("in/f"), ActionClass::Read).is_ok());
        assert!(a.check_path(&d.join("in/./f"), ActionClass::Read).is_ok());
        assert!(a.check_path(&d.join("in/../f"), ActionClass::Read).is_err());
        assert!(
            a.check_path(&d.join("in/nope/../../f"), ActionClass::Read)
                .is_err()
        );
        assert!(
            a.check_path(&d.join("in/sub/../f"), ActionClass::Read)
                .is_err()
        );
        std::fs::create_dir(d.join("in/sub")).expect("sub");
        assert!(
            a.check_path(&d.join("in/sub/../f"), ActionClass::Read)
                .is_ok()
        );
        std::fs::remove_dir_all(&d).expect("cleanup");
    }
}
