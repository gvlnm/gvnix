//! `kill`: send a signal to processes by pid, and list signal names (01 M5.5 stretch).
//!
//! Spec card: `docs/applets/kill.md`. Contract: `docs/04-linkage-contract.md`.
//!
//! The whole program is three parts: [args] (procps' `main`, whose option loop and signal-word
//! scan are its own and not any option table's), [run] (the `kill(2)` loop and the four
//! options that print and leave) and [text] (nothing, which is what procps' stdout holds for a
//! run that signals).

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod text;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct Kill;

impl AppletImpl for Kill {
    type Args = args::KillArgs;

    const META: AppletMeta = AppletMeta {
        name: "kill",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "procps-ng 4.0.4",
        upstream: "fresh",
        kind: AppletKind::Effect,
        input: InputKind::None,
        platforms: PlatformSet(1 | 2 | 4),
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    // Every usage error ends procps with 1 (kill.c:117,146 `exit(EXIT_FAILURE)` after
    // `print_usage(stderr)`), and so does one operand that could not be signalled (kill.c:163).
    const USAGE_EXIT: u8 = 1;
    const FAILURE_EXIT: u8 = 1;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    /// procps' own block, which is what follows a usage error — not the core's
    /// `Try 'kill --help' for more information.` line (kill.c:101,109,117,146,153).
    fn usage_hint() -> Option<String> {
        Some(args::USAGE_TEXT.to_string())
    }

    fn manifest() -> &'static [ActionDef] {
        actions::MANIFEST
    }

    fn actions(a: &Self::Args, c: &PlanCtx) -> Vec<Action> {
        actions::actions(a, c)
    }

    fn describe(
        a: &Self::Args,
        i: &[Arc<Schema>],
        r: &Requirements,
        c: &PlanCtx,
    ) -> Result<Described, PlanError> {
        plan::describe(a, i, r, c)
    }

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }

    /// procps' text for a run that signals: nothing at all. The rows are still there for
    /// `--emit`, `--sql` and the routes (§4); `-l`/`-L`/`-h`/`-V` are bytes, not rows, and
    /// [crate::run] writes them itself.
    fn text_formatter(a: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        (!crate::plan::displays(a)).then(|| Box::new(text::KillText) as Box<dyn TextFormatter>)
    }
}

register_applet!(Kill);

/// The fixture tree, in a directory of its own: `<dir>/signals` is appended to by every
/// signal (docs/04 api-0.82), so a test that ran over `tests/fixtures/proc` itself would
/// leave its marks in the repository.
#[cfg(test)]
mod testenv {
    use std::path::{Path, PathBuf};

    /// What one in-process run of the applet left behind.
    pub(crate) struct Out {
        pub code: u8,
        pub stdout: String,
        pub stderr: String,
        /// The lines of the fixture's `signals` file: `PID START SIG` per signal sent.
        pub sent: Vec<String>,
    }

    impl Out {
        pub(crate) fn signals(&self) -> Vec<String> {
            self.sent.clone()
        }
    }

    /// One run over a fresh copy of the fixture.
    pub(crate) fn run(args: &[&str]) -> Out {
        run_env(&[], args)
    }

    /// [`run`] with extra stage environment, such as `GVNIX_TEST_POLICY=deny`.
    pub(crate) fn run_env(extra: &[&str], args: &[&str]) -> Out {
        let dir = scratch();
        let env = stage_env(&dir, extra);
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let out = gvnix_applet_api::testing::run_env::<crate::Kill>(args, b"", &env);
        let sent = std::fs::read_to_string(dir.join("signals"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        Out {
            code: out.code,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            sent,
        }
    }

    /// The variables a process-applet golden sets (docs/applets/kill.md §9, and the ps and
    /// pkill cards before it): the fixture tree, and the clock the fixture's ages are read at.
    fn stage_env(dir: &Path, extra: &[&str]) -> Vec<(String, String)> {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let mut v = vec![
            (
                "GVNIX_TEST_PROC".to_string(),
                dir.to_string_lossy().into_owned(), // lint: allow(lossy) a temp path
            ),
            (
                "GVNIX_TEST_NOW".to_string(),
                "2026-01-02T00:01:40Z".to_string(),
            ),
            (
                "GVNIX_TEST_PASSWD".to_string(),
                format!("{fixtures}/passwd"),
            ),
            ("GVNIX_TEST_GROUP".to_string(), format!("{fixtures}/group")),
            (
                "GVNIX_TEST_IDS".to_string(),
                "1000 1000 1000 1000".to_string(),
            ),
            ("TZ".to_string(), "UTC".to_string()),
        ];
        for e in extra {
            let (k, val) = e.split_once('=').unwrap_or((e, ""));
            v.push((k.to_string(), val.to_string()));
        }
        v
    }

    /// `tests/fixtures/proc` copied to a fresh directory under the temporary one.
    fn scratch() -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        // one directory per call, so the tests running in parallel never read each other's
        // `signals` file
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gvnix-kill-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc")),
            &dir,
        );
        dir
    }

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("create scratch");
        for e in std::fs::read_dir(from).expect("read fixture dir") {
            let e = e.expect("entry");
            let target = to.join(e.file_name());
            if e.file_type().expect("file type").is_dir() {
                copy(&e.path(), &target);
            } else if e.file_type().expect("file type").is_symlink() {
                let link = std::fs::read_link(e.path()).expect("read link");
                std::os::unix::fs::symlink(&link, &target).expect("symlink");
            } else {
                std::fs::copy(e.path(), target).expect("copy");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Kill::manifest() {
            assert!(d.name.starts_with("kill."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for w in [vec!["80"], vec!["-l"]] {
            let a = args::parse_words(&w);
            for act in Kill::actions(&a, &PlanCtx::default()) {
                assert!(
                    Kill::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for w in [vec!["80"], vec!["-l"], vec!["-L"], vec!["-h"], vec!["-V"]] {
            let a = args::parse_words(&w);
            assert!(
                Kill::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok(),
                "{w:?}"
            );
        }
    }

    /// The core's `--help`/`--version` path is not the applet's, but `kill` owns the `-h`/`-V`
    /// spellings; check the in-process run of a display option reaches `run` at all.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Kill>(&["-l"], b"");
        assert_eq!(out.code, 0);
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("HUP INT"));
    }
}
