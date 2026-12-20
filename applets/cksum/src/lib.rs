//! `cksum`: print or check checksums — by default the POSIX 32-bit CRC with the size
//! (`CRC SIZE FILE`), with `-a` any of GNU's digests, tagged by default.
//!
//! Spec card: `docs/applets/cksum.md`. Contract: `docs/04-linkage-contract.md`.
//!
//! api-0.110: the work is the core's `gvnix_applet_api::checksum` (the family's one
//! implementation, shared with `sha256sum` and `b2sum`); this crate is `cksum`'s `Program`
//! (name, `Family::Cksum`, GNU's texts), its schema, actions and plan, and the tests of the
//! lines and messages this program of the family prints.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;

use gvnix_applet_api::prelude::*;

pub struct Cksum;

impl AppletImpl for Cksum {
    type Args = args::CksumArgs;

    const META: AppletMeta = AppletMeta {
        name: "cksum",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's usage errors are `usage (EXIT_FAILURE)` — status 1, both for the getopt errors
    /// the core reports and for the checks after the option loop (`src/digest.c:1520`-1591,
    /// `cksum`'s `--algorithm` argmatch). Measured: `cargo xtask gnu-run cksum -- -x` and
    /// `… -- -a bogus` both exit 1.
    const USAGE_EXIT: u8 = 1;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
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

    /// The rows are a checksum, a digest or a verdict about a file; GNU's line for each of
    /// them is `SUM SIZE NAME`, `<hex> <marker><name>`, `MD5 (<name>) = <hex>`, or
    /// `<name>: OK`, none of which is what the default row rendering would write (04 §9).
    /// The core's `ChecksumText` holds all of them, chosen from the arguments.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        gvnix_applet_api::checksum::ChecksumText::new(a)
            .map(|f| Box::new(f) as Box<dyn TextFormatter>)
    }
}

register_applet!(Cksum);

/// An in-process run with a directory of its own, for the unit tests.
///
/// `testing::run` has no cwd argument (it runs in the test process's directory), and this
/// applet's whole subject is files: a checksum is of a named file, and `-c` reads names out
/// of one. So this is `testing::run`'s body with `RunCtx::new` given a scratch directory
/// (`sha256sum`'s harness, `chmod`'s tests build their context the same way), plus the
/// `Authz` argument `testing::run` cannot take — which is how the G8.6 case denies one path.
#[cfg(test)]
pub(crate) mod harness {
    use gvnix_applet_api::prelude::*;
    use gvnix_applet_api::{Authz, Registration, RunCtx, StageIo};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Sink {
        fn take(&self) -> Vec<u8> {
            self.0.lock().expect("sink").clone()
        }
    }

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("sink").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What a run produced.
    #[derive(Debug)]
    pub struct Out {
        pub code: u8,
        pub stdout: Vec<u8>,
        pub stderr: Vec<u8>,
    }

    impl Out {
        pub fn out(&self) -> String {
            String::from_utf8_lossy(&self.stdout).into_owned()
        }
        pub fn err(&self) -> String {
            String::from_utf8_lossy(&self.stderr).into_owned()
        }
    }

    /// A scratch directory, removed with the test that made it (08 §2 step 9.8): `Drop` runs
    /// whether the test passed or failed.
    pub struct Dir(pub PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh scratch directory for this test, under the temp directory.
    pub fn dir(name: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("gvnix-cksum-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Dir(d)
    }

    impl Dir {
        pub fn path(&self) -> &Path {
            &self.0
        }
        /// Write `name` (which may hold bytes that are not UTF-8) with `data`.
        pub fn write_bytes(&self, name: &[u8], data: &[u8]) -> PathBuf {
            let p = self.0.join(crate::platform::os_from_bytes(name));
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&p, data).expect("write");
            p
        }
        pub fn write(&self, name: &str, data: &str) -> PathBuf {
            self.write_bytes(name.as_bytes(), data.as_bytes())
        }
        pub fn mkdir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).expect("mkdir");
            p
        }
    }

    /// A run of `cksum` in `cwd`, with `stdin` as its input.
    pub fn run<A: AsRef<OsStr>>(args: &[A], cwd: &Path, stdin: &[u8]) -> Out {
        run_authz(args, cwd, stdin, Authz::allow_all())
    }

    /// The same under a chosen authorization state: the paths a `-c` list names are found
    /// while the run goes on, and this is how a test denies one of them.
    pub fn run_authz<A: AsRef<OsStr>>(args: &[A], cwd: &Path, stdin: &[u8], authz: Authz) -> Out {
        let applet = Registration::new::<crate::Cksum>().applet();
        let mut argv: Vec<OsString> = vec!["cksum".into()];
        argv.extend(args.iter().map(|a| a.as_ref().to_os_string()));
        let out = Sink::default();
        let err = Sink::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(stdin.to_vec())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        )
        .with_authz(Arc::new(authz));
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        Out {
            code,
            stdout: out.take(),
            stderr: err.take(),
        }
    }

    /// The CRC of `abc`, its size, and the three checksums' answers for the same bytes —
    /// every one of them measured with `cargo xtask gnu-run cksum` (spec card §7).
    pub const CRC_ABC: &str = "1219131554";
    pub const SYSV_ABC: &str = "294";
    pub const BSD_ABC: &str = "16556";
    /// The CRC of nothing: GNU prints `4294967295 0`, the CRC register's initial value.
    pub const CRC_EMPTY: &str = "4294967295";
    /// The MD5 of `abc`.
    pub const MD5_ABC: &str = "900150983cd24fb0d6963f7d28e17f72";
    /// The SHA-256 of `abc`.
    pub const SHA256_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    /// The SM3 of `abc`.
    pub const SM3_ABC: &str = "66c7f0f462eeedd9d1f2d46bdc10e4e24167c4875cf2f7a2297da02b8f4ba8e0";
    /// The BLAKE2b-256 of `abc`.
    pub const B2_256_ABC: &str = "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319";
    /// The SHA-256 of `abc` in base64 (`--base64`).
    pub const SHA256_ABC_B64: &str = "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=";
}

#[cfg(test)]
mod tests {
    use super::harness::{CRC_ABC, CRC_EMPTY, dir, run};
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Cksum::manifest() {
            assert!(d.name.starts_with("cksum."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [
            vec![],
            vec!["-c"],
            vec!["-a", "md5", "f1", "f2"],
            vec!["--untagged", "-b", "-z", "a"],
            vec!["-c", "--status", "l"],
            vec!["--help"],
        ] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            for act in Cksum::actions(&a, &PlanCtx::default()) {
                assert!(
                    Cksum::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [
            vec![],
            vec!["-c"],
            vec!["-a", "md5", "f"],
            vec!["--untagged", "-b", "-z"],
            vec!["-a", "blake2b", "-l", "256", "f"],
        ] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            assert!(
                Cksum::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok()
            );
        }
    }

    /// The meta the spec card's header table gives.
    #[test]
    fn meta_matches_the_spec_card() {
        let m = Cksum::META;
        assert_eq!(m.name, "cksum");
        assert_eq!(m.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert!(m.upstream.starts_with("uutils/coreutils@"));
        assert_eq!(m.kind, AppletKind::Transform);
        assert_eq!(m.input, InputKind::Either);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert!(m.bounded_memory);
        assert_eq!(m.inputs.len(), 1);
        assert_eq!(m.outputs.len(), 2);
    }

    /// The checksum constants are GNU's answers (spec card §7 pitfalls 1-2): `cksum f` on a
    /// file holding `abc`, `cksum -a sysv f`, and an empty stage input.
    #[test]
    fn the_crc_constants_are_gnu_s() {
        let d = dir("constants");
        d.write("abc", "abc");
        assert_eq!(
            run(&["abc"], d.path(), b"").out(),
            format!("{CRC_ABC} 3 abc\n")
        );
        assert_eq!(
            run::<&str>(&[], d.path(), b"").out(),
            format!("{CRC_EMPTY} 0\n")
        );
        assert_eq!(
            run(&["-"], d.path(), b"").out(),
            format!("{CRC_EMPTY} 0 -\n")
        );
    }

    /// A directory operand: GNU reads it as a file (`EISDIR` at the first read) and reports
    /// it, and the run ends 1.
    #[test]
    fn directory_operand_is_reported() {
        let d = dir("dir-operand");
        d.mkdir("adir");
        let out = run(&["adir"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert!(
            out.err().contains("adir: Is a directory"),
            "stderr: {}",
            out.err()
        );
    }

    /// An in-process run of the default: the CRC of the stage input, named `-`.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Cksum>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // no operands: the CRC of the stage input, with no name after the size (spec card §4)
        assert_eq!(out.stdout, b"4294967295 0\n");
    }
}
