use crate::args::{ArchArgs, Display};
use gvnix_applet_api::prelude::*;

// upstream: src/uu/arch/src/arch.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted: the two writes (`machine`, then the newline) are kept; the value comes from
// `ctx.uname()` instead of `PlatformInfo::new()` (spec card §1 — the same call the
// `uname` template makes, honouring `GVNIX_TEST_UNAME`), written through `StageIo` instead
// of process stdout, and upstream's `trim_ascii()` is dropped: GNU prints the `uname(2)`
// machine field as it is (spec card §7 pitfall 3: byte-identical to `uname -m`).
/// `arch`: print the machine hardware name — the same bytes as `uname -m` (spec card §1).
pub fn run(a: &ArchArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // GNU prints `--help`/`--version` from inside the option loop and exits; nothing else
    // happens (04 §2 keeps the order, `parse()` records which one was asked for).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // GNU 9.4: `error (EXIT_FAILURE, errno, "cannot get system name")` when `uname(2)`
    // fails; the core reports a `RunError` as `<prog>: <message>` with exit 1. On Linux
    // this call cannot fail outside a test fake that is malformed, which the core rejects.
    let u = ctx
        .uname()
        .map_err(|e| RunError::Other(format!("cannot get system name: {}", error_text(&e))))?;
    let mut out = u.machine;
    out.push(b'\n');
    // `arch` writes one line and is done; a closed downstream is not an error (04 §4).
    if io.out().bytes(&out) == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run, run_env};

    /// The core's test fake (api-0.12): five words, `uname -srvm` order with the node name
    /// second. `arch` prints only the last one, but the whole fake must parse.
    const FAKE: &str = "Linux host.example 6.8.0-1-generic #1 SMP test aarch64";

    /// An in-process invocation of the whole chain — the core's option check, `parse`,
    /// `describe`, `run` (04 §9.1) — on the real system.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Arch>(args, b"")
    }

    /// The same with the core's `GVNIX_TEST_UNAME` fake, so the bytes are known.
    fn rf(args: &[&str]) -> String {
        let out = run_env::<crate::Arch>(args, b"", &[("GVNIX_TEST_UNAME", FAKE)]);
        assert_eq!(
            out.code,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8")
    }

    /// Spec card §7 pitfall 1: the machine and a newline, exit 0.
    #[test]
    fn prints_the_machine_and_a_newline() {
        assert_eq!(rf(&[]), "aarch64\n");
        assert_eq!(
            rf(&["--"]),
            "aarch64\n",
            "`--` ends options; there are none"
        );
    }

    /// Spec card §7 pitfall 3: byte-identical to `uname -m`. Both applets read the machine
    /// from the one `ctx.uname()` call, so through the hook this is the fake's last word —
    /// and on the real system the check is against this host's own `uname -m` shape.
    #[test]
    fn output_is_the_uname_m_machine() {
        // through the hook: the machine word of the fake, exactly
        let machine = FAKE.rsplit(' ').next().expect("the fake has a machine");
        assert_eq!(rf(&[]), format!("{machine}\n"));
        // on the real system: one non-empty line, no blanks inside
        let out = r(&[]);
        assert_eq!(out.code, 0, "stderr: {:?}", out.stderr);
        let text = String::from_utf8(out.stdout).expect("utf-8");
        let line = text
            .strip_suffix('\n')
            .expect("one line, newline-terminated");
        assert!(!line.is_empty() && !line.contains(' '), "{text:?}");
    }

    /// `arch` reads no input: bytes on stdin change nothing (spec card: `Input: None`).
    #[test]
    fn stdin_is_ignored() {
        let out = run_env::<crate::Arch>(&[], b"ignored\n", &[("GVNIX_TEST_UNAME", FAKE)]);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"aarch64\n");
    }

    /// GNU: usage errors are exit 1 with its own wording, and print nothing on stdout.
    #[test]
    fn usage_errors_match_gnu() {
        for (args, want) in [
            (vec!["x"], "arch: extra operand ‘x’\n"),
            (vec!["-x"], "arch: invalid option -- 'x'\n"),
            (vec!["-h"], "arch: invalid option -- 'h'\n"),
            (vec!["-V"], "arch: invalid option -- 'V'\n"),
            (
                vec!["--definitely-invalid"],
                "arch: unrecognized option '--definitely-invalid'\n",
            ),
            (
                vec!["--help=x"],
                "arch: option '--help' doesn't allow an argument\n",
            ),
            (vec!["--", "x"], "arch: extra operand ‘x’\n"),
            (vec!["one", "two"], "arch: extra operand ‘one’\n"),
            (vec!["-"], "arch: extra operand ‘-’\n"),
            (vec!["a b"], "arch: extra operand ‘a b’\n"),
        ] {
            let out = r(&args);
            assert_eq!(out.code, 1, "{args:?}");
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(err.starts_with(want), "{args:?}\n got: {err}\nwant: {want}");
            assert!(
                err.contains("Try 'arch --help' for more information."),
                "{args:?}: {err}"
            );
            assert!(out.stdout.is_empty(), "{args:?} printed to stdout");
        }
    }

    /// `--help`/`--version` go to stdout with exit 0, and end option processing.
    #[test]
    fn help_and_version_print_and_succeed() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "stderr: {:?}", h.stderr);
        let text = String::from_utf8(h.stdout.clone()).expect("utf-8");
        assert!(text.contains("Usage: arch"), "{text}");
        assert!(text.contains("machine architecture"), "{text}");
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("utf-8")
                .starts_with(&String::from("arch (gvnix, GNU coreutils compatible) 9.4"))
        );
        // glibc prints and exits at the option: nothing after it is looked at
        assert_eq!(r(&["x", "--help"]).code, 0);
        assert_eq!(r(&["--help", "-x"]).code, 0);
    }
}
