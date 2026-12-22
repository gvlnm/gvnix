//! Auth hooks (02 §9). The dispatcher runs, in this order and never inside applets:
//!
//! ```text
//! authenticate(credential) → Principal
//! for each stage: actions(args) (+ port and secret actions, M4/M6)
//! PolicyStore::check(all actions) → Allow | Deny | AllowWith(Constraints)
//! AuditSink::record(…)
//! run — only if every check passed; a pipeline is never refused halfway through
//! ```
//!
//! The pilot ships `NoAuth`, `AllowAll`, `Noop`, and `NoopConfinement`, plus `DenyAll` for
//! tests (`GVNIX_TEST_POLICY=deny`). Enforcement backends are F1/F2.

use gvnix_core::{Action, ActionClass, Resource};

mod audit;
mod policy_file;
pub use audit::{JsonlAudit, RefuseAll, redact_command};
pub use policy_file::{AllOf, FilePolicy, Loaded, Rule, glob, load_dir, parse as parse_policy};
use std::path::{Path, PathBuf};

/// Who is running the command.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Principal {
    pub id: String,
    pub kind: PrincipalKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum PrincipalKind {
    /// No authentication configured (the pilot).
    Anonymous,
    User,
    Service,
}

impl Principal {
    pub fn anonymous() -> Principal {
        Principal {
            id: "anonymous".into(),
            kind: PrincipalKind::Anonymous,
        }
    }
}

/// Restrictions attached to an `AllowWith` decision, injected into the plan (F1).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Constraints {
    /// Paths outside these prefixes are refused at run time (`authorize_path`).
    pub path_scope: Option<Vec<PathBuf>>,
    pub column_mask: Vec<String>,
    pub row_filter: Option<String>,
}

impl Constraints {
    pub fn is_empty(&self) -> bool {
        *self == Constraints::default()
    }
}

/// A policy decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// `reason` names the refused action and resource.
    Deny {
        reason: String,
    },
    AllowWith(Constraints),
}

/// `mode` in `config.yml`: `off | audit | enforce`. In the pilot `off` still computes actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    /// Check and record, but never refuse.
    Audit,
    Enforce,
}

#[derive(Debug)]
pub struct AuthError(pub String);

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AuthError {}

/// What the caller presented (an API key, a token, nothing).
#[derive(Clone, Debug, Default)]
pub enum Credential {
    #[default]
    None,
    ApiKey(String),
    Bearer(String),
}

pub trait Authenticator: Send + Sync {
    fn authenticate(&self, c: &Credential) -> Result<Principal, AuthError>;
}

pub trait PolicyStore: Send + Sync {
    fn check(&self, who: &Principal, actions: &[Action]) -> Decision;
    /// A runtime-discovered path (`find`, `ls -R`, `cp -r`), as the action `action` (api-0.148:
    /// the stage's planned action of that class, e.g. `rm.delete` for a file `rm -r` found
    /// below its operand; else `APPLET.CLASS`), so rules naming `applets` or `actions`
    /// apply below the operands as on them.
    fn check_path(&self, who: &Principal, p: &Path, class: ActionClass, action: &str) -> Decision;
    /// Whether [`PolicyStore::check_path`] can refuse anything: when not, a walk need not
    /// build a path per entry (a deep tree's paths are O(depth²) memory).
    fn checks_paths(&self) -> bool {
        true
    }
}

/// One audit event.
#[derive(Clone, Debug)]
pub struct AuditEvent<'a> {
    pub principal: &'a Principal,
    pub command: &'a str,
    pub actions: &'a [Action],
    pub decision: &'a Decision,
}

pub trait AuditSink: Send + Sync {
    fn record(&self, e: &AuditEvent<'_>);
}

/// Process confinement (Landlock/seccomp on Linux, F1). Applied after the checks, before run.
pub trait Confinement: Send + Sync {
    fn apply(&self, actions: &[Action]) -> Result<(), AuthError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoAuth;

impl Authenticator for NoAuth {
    fn authenticate(&self, _c: &Credential) -> Result<Principal, AuthError> {
        Ok(Principal::anonymous())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AllowAll;

impl PolicyStore for AllowAll {
    fn check(&self, _w: &Principal, _a: &[Action]) -> Decision {
        Decision::Allow
    }
    fn check_path(&self, _w: &Principal, _p: &Path, _c: ActionClass, _a: &str) -> Decision {
        Decision::Allow
    }
    fn checks_paths(&self) -> bool {
        false
    }
}

/// Refuses `net.connect` to the address classes listed, allows everything else: the test
/// policy behind `GVNIX_TEST_POLICY=deny-net:CLASS[,CLASS…]` (api-0.118; restrict-only, like
/// `deny`), so network tests can show a refusal without a policy file.
#[derive(Clone, Debug)]
pub struct DenyNet(pub Vec<gvnix_core::AddrClass>);

impl PolicyStore for DenyNet {
    fn check(&self, _w: &Principal, actions: &[Action]) -> Decision {
        for a in actions {
            for r in &a.resources {
                if let Resource::Net(t) = r
                    && self.0.contains(&t.class)
                {
                    return Decision::Deny {
                        reason: format!("permission denied by policy: {} address", t.class),
                    };
                }
            }
        }
        Decision::Allow
    }
    fn check_path(&self, _w: &Principal, _p: &Path, _c: ActionClass, _a: &str) -> Decision {
        Decision::Allow
    }
    fn checks_paths(&self) -> bool {
        false
    }
}

/// Refuses everything: the test policy behind `GVNIX_TEST_POLICY=deny` (05 G8.5).
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyAll;

fn describe(a: &Action) -> String {
    let res: Vec<String> = a
        .resources
        .iter()
        .map(|r| match r {
            Resource::Path(p) => p.display().to_string(),
            Resource::Pid(p) => format!("pid {p}"),
            Resource::Host(h) => h.clone(),
            Resource::Clock => "the clock".into(),
            Resource::User(u) => format!("user {u}"),
            Resource::Secret(s) => format!("secret {s}"),
            Resource::Net(t) => t.to_string(),
            Resource::None => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect();
    if res.is_empty() {
        a.name.to_string()
    } else {
        format!("{} on {}", a.name, res.join(", "))
    }
}

impl PolicyStore for DenyAll {
    fn check(&self, _w: &Principal, actions: &[Action]) -> Decision {
        let what = actions
            .first()
            .map_or_else(|| "running".to_string(), describe);
        Decision::Deny {
            reason: format!("permission denied by policy: {what}"),
        }
    }
    fn check_path(&self, _w: &Principal, p: &Path, c: ActionClass, _a: &str) -> Decision {
        Decision::Deny {
            reason: format!("permission denied by policy: {c:?} {}", p.display()),
        }
    }
}

/// Every sink records each event (a system audit file and the user's own).
pub struct AllAudits(pub Vec<Box<dyn AuditSink>>);

impl AuditSink for AllAudits {
    fn record(&self, e: &AuditEvent<'_>) {
        for a in &self.0 {
            a.record(e);
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Noop;

impl AuditSink for Noop {
    fn record(&self, _e: &AuditEvent<'_>) {}
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopConfinement;

impl Confinement for NoopConfinement {
    fn apply(&self, _a: &[Action]) -> Result<(), AuthError> {
        Ok(())
    }
}

/// `APPLET.CLASS` (`rm.delete`, `ls.read`): the name a path found at run time is checked as
/// when the stage planned no action of that class (api-0.148).
pub fn class_action(applet: &str, class: ActionClass) -> String {
    format!("{applet}.{}", format!("{class:?}").to_lowercase())
}

/// The configured hooks.
pub struct Hooks {
    pub mode: Mode,
    pub authn: Box<dyn Authenticator>,
    pub policy: Box<dyn PolicyStore>,
    pub audit: Box<dyn AuditSink>,
    pub confine: Box<dyn Confinement>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks").field("mode", &self.mode).finish()
    }
}

impl Hooks {
    /// The pilot defaults: `NoAuth`, `AllowAll`, `Noop`, `NoopConfinement`.
    pub fn pilot(mode: Mode) -> Hooks {
        Hooks {
            mode,
            authn: Box::new(NoAuth),
            policy: Box::new(AllowAll),
            audit: Box::new(Noop),
            confine: Box::new(NoopConfinement),
        }
    }

    /// `GVNIX_TEST_POLICY=deny`: a `DenyAll` policy in `enforce` mode. (A test hook that can
    /// only *restrict*, so it is honoured in every build.)
    pub fn deny_all() -> Hooks {
        Hooks {
            policy: Box::new(DenyAll),
            ..Hooks::pilot(Mode::Enforce)
        }
    }

    /// `GVNIX_TEST_POLICY=deny-net:private,link-local`: [`DenyNet`] in `enforce` mode. `None`
    /// when a class name is unknown (the caller refuses the run rather than allow more).
    pub fn deny_net(classes: &str) -> Option<Hooks> {
        let mut v = Vec::new();
        for c in classes.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            v.push(match c {
                "loopback" => gvnix_core::AddrClass::Loopback,
                "private" => gvnix_core::AddrClass::Private,
                "link-local" => gvnix_core::AddrClass::LinkLocal,
                "cgnat" => gvnix_core::AddrClass::Cgnat,
                "multicast" => gvnix_core::AddrClass::Multicast,
                "reserved" => gvnix_core::AddrClass::Reserved,
                "public" => gvnix_core::AddrClass::Public,
                _ => return None,
            });
        }
        Some(Hooks {
            policy: Box::new(DenyNet(v)),
            ..Hooks::pilot(Mode::Enforce)
        })
    }

    /// The 0.1 configuration (02 §9.4a): `deny_net` classes from `config.yml`, the policy
    /// files' stores, and the audit sinks (all of them record). Any restriction turns `off`
    /// into `enforce`; `audit` mode stays (refusals logged, not enforced). `Err` names an
    /// unknown class.
    pub fn configured(
        mode: Mode,
        deny_net: &[String],
        policies: Vec<Box<dyn PolicyStore>>,
        audits: Vec<Box<dyn AuditSink>>,
    ) -> Result<Hooks, String> {
        let mut h = Hooks::pilot(mode);
        let mut stores = policies;
        if !deny_net.is_empty() {
            let joined = deny_net.join(",");
            stores.push(Hooks::deny_net(&joined)
                .ok_or_else(|| format!("policy.deny_net: unknown address class in [{joined}] (known: loopback, private, link-local, cgnat, multicast, reserved, public)"))?
                .policy);
        }
        if !stores.is_empty() {
            h.policy = Box::new(AllOf(stores));
            if h.mode == Mode::Off {
                h.mode = Mode::Enforce;
            }
        }
        if !audits.is_empty() {
            h.audit = Box::new(AllAudits(audits));
        }
        Ok(h)
    }

    /// Every action refused with `reason` (a configuration gvnix cannot honour, such as an
    /// audit file it cannot open: fail closed).
    pub fn refuse_all(reason: String) -> Hooks {
        Hooks {
            policy: Box::new(RefuseAll(reason)),
            ..Hooks::pilot(Mode::Enforce)
        }
    }

    /// Runs the checks in order: authenticate → check → audit → confine. `Ok` carries the
    /// principal and constraints for `RunCtx`; `Err` is the refusal message (exit 126).
    pub fn authorize(
        &self,
        cred: &Credential,
        command: &str,
        actions: &[Action],
    ) -> Result<Grant, String> {
        let principal = self
            .authn
            .authenticate(cred)
            .map_err(|e| format!("authentication failed: {e}"))?;
        let decision = self.policy.check(&principal, actions);
        self.audit.record(&AuditEvent {
            principal: &principal,
            command,
            actions,
            decision: &decision,
        });
        let constraints = match decision {
            Decision::Allow => Constraints::default(),
            Decision::AllowWith(c) => c,
            Decision::Deny { reason } => {
                if self.mode == Mode::Enforce {
                    return Err(reason);
                }
                Constraints::default()
            }
        };
        self.confine.apply(actions).map_err(|e| e.to_string())?;
        Ok(Grant {
            principal,
            constraints,
        })
    }

    /// A runtime process check (`ctx.authorize_pid`, M5.5): the policy is asked about an
    /// action `pid` of `class` on `Resource::Pid(pid)`. Honours `mode` like
    /// [`Hooks::authorize`].
    pub fn check_pid(&self, who: &Principal, pid: u32, class: ActionClass) -> Result<(), String> {
        let a = Action {
            class: Some(class),
            ..Action::new("pid").resource(Resource::Pid(pid))
        };
        match self.policy.check(who, std::slice::from_ref(&a)) {
            Decision::Deny { reason } if self.mode == Mode::Enforce => Err(reason),
            _ => Ok(()),
        }
    }

    /// A network connection to one resolved address (`ctx.net_connect`, api-0.118,
    /// docs/13-curl.md §3): the action `net.connect` (class `Net`) on `Resource::Net`.
    /// Unlike the path and pid checks it is **audited every time**, allowed or not: the
    /// rules (owner, later) are written from what connections actually happen. Honours
    /// `mode` like [`Hooks::authorize`].
    pub fn check_net(
        &self,
        who: &Principal,
        command: &str,
        target: &gvnix_core::NetTarget,
    ) -> Result<(), String> {
        let a = Action {
            class: Some(ActionClass::Net),
            ..Action::new("net.connect").resource(Resource::Net(target.clone()))
        };
        let actions = std::slice::from_ref(&a);
        let decision = self.policy.check(who, actions);
        self.audit.record(&AuditEvent {
            principal: who,
            command,
            actions,
            decision: &decision,
        });
        match decision {
            Decision::Deny { reason } if self.mode == Mode::Enforce => Err(reason),
            _ => Ok(()),
        }
    }

    /// A runtime path check (`ctx.authorize_path`): honours `mode` like [`Hooks::authorize`].
    /// `actions`: the names the path is checked as (api-0.148), the first refusal wins;
    /// none: `gvnix.CLASS`.
    pub fn check_path(
        &self,
        who: &Principal,
        p: &Path,
        class: ActionClass,
        actions: &[&str],
    ) -> Result<(), String> {
        if self.mode != Mode::Enforce {
            return Ok(());
        }
        let fallback = [class_action("gvnix", class)];
        let names: Vec<&str> = if actions.is_empty() {
            fallback.iter().map(String::as_str).collect()
        } else {
            actions.to_vec()
        };
        for a in names {
            if let Decision::Deny { reason } = self.policy.check_path(who, p, class, a) {
                return Err(reason);
            }
        }
        Ok(())
    }
}

/// The outcome of a successful [`Hooks::authorize`].
#[derive(Clone, Debug)]
pub struct Grant {
    pub principal: Principal,
    pub constraints: Constraints,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<String>>>;

    struct MockAuthn(Log);
    impl Authenticator for MockAuthn {
        fn authenticate(&self, _c: &Credential) -> Result<Principal, AuthError> {
            self.0.lock().unwrap().push("authenticate".into());
            Ok(Principal::anonymous())
        }
    }
    struct MockPolicy(Log, bool);
    impl PolicyStore for MockPolicy {
        fn check(&self, _w: &Principal, a: &[Action]) -> Decision {
            self.0.lock().unwrap().push(format!("check {}", a.len()));
            if self.1 {
                Decision::Allow
            } else {
                Decision::Deny {
                    reason: "no".into(),
                }
            }
        }
        fn check_path(&self, _w: &Principal, _p: &Path, _c: ActionClass, _a: &str) -> Decision {
            Decision::Allow
        }
    }
    struct MockAudit(Log);
    impl AuditSink for MockAudit {
        fn record(&self, e: &AuditEvent<'_>) {
            self.0.lock().unwrap().push(format!("audit {}", e.command));
        }
    }
    struct MockConfine(Log);
    impl Confinement for MockConfine {
        fn apply(&self, _a: &[Action]) -> Result<(), AuthError> {
            self.0.lock().unwrap().push("confine".into());
            Ok(())
        }
    }

    fn hooks(mode: Mode, allow: bool) -> (Hooks, Log) {
        let log: Log = Arc::default();
        let h = Hooks {
            mode,
            authn: Box::new(MockAuthn(log.clone())),
            policy: Box::new(MockPolicy(log.clone(), allow)),
            audit: Box::new(MockAudit(log.clone())),
            confine: Box::new(MockConfine(log.clone())),
        };
        (h, log)
    }

    /// `net.connect` is audited whether allowed or denied; `audit` mode never refuses;
    /// `deny-net` refuses only its classes and an unknown class name is no policy at all.
    #[test]
    fn net_checks_are_always_audited() {
        let t = gvnix_core::NetTarget {
            scheme: "https".into(),
            host: "x".into(),
            addr: "10.1.1.1".parse().unwrap(),
            port: 443,
            class: gvnix_core::AddrClass::Private,
            via_proxy: false,
        };
        let who = Principal::anonymous();
        for (mode, allow, ok) in [
            (Mode::Enforce, true, true),
            (Mode::Enforce, false, false),
            (Mode::Audit, false, true),
        ] {
            let (h, log) = hooks(mode, allow);
            assert_eq!(h.check_net(&who, "curl net.connect", &t).is_ok(), ok);
            assert!(
                log.lock()
                    .unwrap()
                    .contains(&"audit curl net.connect".to_string()),
                "{mode:?} {allow}"
            );
        }
        let h = Hooks::deny_net("private,link-local").unwrap();
        assert!(
            h.check_net(&who, "c", &t)
                .unwrap_err()
                .contains("private address")
        );
        let public = gvnix_core::NetTarget {
            addr: "1.1.1.1".parse().unwrap(),
            class: gvnix_core::AddrClass::Public,
            ..t
        };
        assert!(h.check_net(&who, "c", &public).is_ok());
        assert!(Hooks::deny_net("private,nonsense").is_none());
    }

    #[test]
    fn hooks_run_in_order() {
        let (h, log) = hooks(Mode::Enforce, true);
        let acts = [Action::new("cat.read"), Action::new("cat.read")];
        assert!(h.authorize(&Credential::None, "cat a b", &acts).is_ok());
        assert_eq!(
            *log.lock().unwrap(),
            vec!["authenticate", "check 2", "audit cat a b", "confine"]
        );
    }

    #[test]
    fn deny_is_audited_and_stops_before_confinement() {
        let (h, log) = hooks(Mode::Enforce, false);
        assert_eq!(h.authorize(&Credential::None, "x", &[]).unwrap_err(), "no");
        assert_eq!(
            *log.lock().unwrap(),
            vec!["authenticate", "check 0", "audit x"]
        );
    }

    #[test]
    fn audit_and_off_modes_never_refuse() {
        for m in [Mode::Off, Mode::Audit] {
            let (h, _) = hooks(m, false);
            assert!(h.authorize(&Credential::None, "x", &[]).is_ok());
        }
    }

    #[test]
    fn deny_all_names_the_action() {
        let a = Action::new("cat.read").resource(Resource::Path("a.txt".into()));
        let e = Hooks::deny_all()
            .authorize(&Credential::None, "cat a.txt", &[a])
            .unwrap_err();
        assert_eq!(e, "permission denied by policy: cat.read on a.txt");
        assert!(
            Hooks::deny_all()
                .check_path(
                    &Principal::anonymous(),
                    Path::new("x"),
                    ActionClass::Read,
                    &[]
                )
                .is_err()
        );
    }

    #[test]
    fn pilot_allows_everything() {
        let h = Hooks::pilot(Mode::Enforce);
        let g = h.authorize(&Credential::None, "x", &[]).unwrap();
        assert_eq!(g.principal, Principal::anonymous());
        assert!(g.constraints.is_empty());
    }
}
