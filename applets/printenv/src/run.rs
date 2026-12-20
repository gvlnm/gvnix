use crate::args::{Display, PrintenvArgs};
use crate::schema::{PRINTENV, value_of};
use gvnix_applet_api::prelude::*;

/// `printenv`: print the values of the named variables, or `NAME=value` for every variable of
/// this stage's environment (spec card §1).
///
/// The whole decision — which entries, in which order, and whether the run fails — is
/// upstream's, and lives in `crate::upstream::printenv::collect`; this function turns the
/// entries it selects into rows of `coreutils.printenv@1` and reports the status. The bytes
/// GNU would write are those rows rendered by `crate::text::PrintenvText` (04 §9.1: one place
/// decides what an entry looks like, so the row path and the text path cannot disagree).
pub fn run(a: &PrintenvArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // GNU answers `--help`/`--version` inside its option loop and exits there, before it looks
    // at an operand or at the environment (measured: `printenv -0 --version` is the version
    // text, not a NUL-separated environment). The bytes are the applet's own, so they go out as
    // text, the way `uname`'s do.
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
    let report = entries(a, ctx);
    // GNU: `exit_status = EXIT_FAILURE` for one unset name, or for an operand that is no name,
    // after everything it did find has been printed (measured: `printenv HOME NOPE HOME`
    // prints the value twice and exits 1). Nothing goes to stderr: 9.4's `printenv` has no
    // diagnostic for either.
    if report.failed {
        io.set_failed(1);
    }
    // One row per printed entry, in the order `collect` chose: the environment's own order
    // with no operand, the operands' order with them (spec card §7 pitfall 1). A closed
    // downstream is not an error (04 §4).
    // The settled mask (04 §2.2): `printenv`'s own mask is constant (spec card §4.1), so both
    // fields are there, but the rows are filled from the schema the core announced.
    let schema = io.out().schema().clone();
    let present = crate::schema::present_of(&schema);
    for (name, value) in &report.entries {
        let mut row = io.out().row();
        for f in &present {
            row = row.set(
                f.id,
                value_of(if f.id == PRINTENV::NAME { name } else { value }),
            );
        }
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

/// The entries this invocation prints — `run()` and the unit tests both come through here, so
/// a test exercises what the applet really prints (08 §4 step 9).
///
/// The environment is the *stage's* (`ctx.env_all()`), never the process's (04 §7), and it is
/// taken in the order the core lists it: `BTreeMap` key order, the names' byte order. GNU
/// prints `environ`, which is that order only where nothing was replaced — spec card §7
/// pitfall 5, and NOTES.md, "The order is gvnix's, not `environ`'s".
pub fn entries<'a>(a: &'a PrintenvArgs, ctx: &'a RunCtx) -> crate::upstream::printenv::Report<'a> {
    crate::upstream::printenv::collect(&a.names, ctx.env_all(), |name| {
        crate::platform::env_entry(ctx.env_all(), name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{Feed, RunOutput, run_env, run_rows};

    /// The environment every in-process run below is pinned to — the names GNU's own tests
    /// use, so `tests/uutils.rs` and these assertions say the same thing (04 §9.2). `LC_ALL`
    /// is what the harness pins a stage's locale with (`testing::stage_ctx`), named here so
    /// the listings below are the whole environment and not a surprise entry in it.
    const ENV: &[(&str, &str)] = &[
        ("FOO", "BAR"),
        ("HOME", "FOO"),
        ("KEY", "VALUE"),
        ("LC_ALL", "C.UTF-8"),
    ];

    /// An in-process invocation of the whole chain — the core's option check, `parse`,
    /// `run`, the rows and the text formatter (04 §9.1) — on a pinned environment.
    fn r(args: &[&str]) -> RunOutput {
        run_env::<crate::Printenv>(args, b"", ENV)
    }

    /// `r`, with stdout as text and the exit code checked against `code`.
    fn out(args: &[&str], code: u8) -> String {
        let o = r(args);
        assert_eq!(
            o.code,
            code,
            "{args:?}: exit {}, stderr {:?}",
            o.code,
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap_or_else(|e| panic!("{args:?}: stdout is not utf-8: {e}"))
    }

    /// The same, without the UTF-8 assumption (a NUL-separated run).
    fn bytes(args: &[&str], code: u8) -> Vec<u8> {
        let o = r(args);
        assert_eq!(
            o.code,
            code,
            "{args:?}: exit {}, stderr {:?}",
            o.code,
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    /// §8 `printenv-abbrev`: with no operand every variable is printed, `NAME=value`, in the
    /// session's order (spec card §7 pitfall 5: the environment is a sorted map).
    #[test]
    fn with_no_names_it_prints_every_entry() {
        assert_eq!(
            out(&[], 0),
            "FOO=BAR\nHOME=FOO\nKEY=VALUE\nLC_ALL=C.UTF-8\n",
        );
        assert!(
            r(&[]).stderr.is_empty(),
            "GNU writes nothing to stderr here"
        );
    }

    /// §1: the value alone, with no `NAME=`, and the name printed as often as it was given
    /// (§7 pitfall 1).
    #[test]
    fn a_named_variable_prints_its_value_once_per_name() {
        assert_eq!(out(&["KEY"], 0), "VALUE\n");
        assert_eq!(out(&["KEY", "KEY"], 0), "VALUE\nVALUE\n");
        assert_eq!(
            out(&["FOO", "HOME", "KEY"], 0),
            "BAR\nFOO\nVALUE\n",
            "the operands' order, not the environment's"
        );
    }

    /// §1, §7 pitfall 6: a variable set to nothing prints the empty line, not nothing.
    #[test]
    fn a_variable_set_to_nothing_prints_an_empty_line() {
        let o =
            run_env::<crate::Printenv>(&["EMPTY"], b"", &[("EMPTY", ""), ("LC_ALL", "C.UTF-8")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"\n", "the value, which is nothing, and the LF");
    }

    /// §1: an unset name prints nothing — not even the separator — and the run exits 1.
    #[test]
    fn an_unset_name_is_silent_and_fails_the_run() {
        assert_eq!(bytes(&["NOPE"], 1), b"", "no bytes at all (measured)");
        assert!(
            r(&["NOPE"]).stderr.is_empty(),
            "9.4 has no diagnostic (measured)"
        );
        assert_eq!(out(&["KEY", "NOPE", "KEY"], 1), "VALUE\nVALUE\n");
        assert_eq!(out(&["KEY", "NOPE"], 1), "VALUE\n");
    }

    /// §7 pitfall 2: an operand with an `=` in it is no name, even when an entry of that very
    /// name exists; nothing is split and nothing is assigned.
    #[test]
    fn an_assignment_operand_is_silent_and_fails_the_run() {
        for name in ["KEY=x", "a=b", "a=b=c", "=", "HOME=x", ""] {
            let o = r(&[name]);
            assert_eq!(o.code, 1, "{name:?}");
            assert!(
                o.stdout.is_empty(),
                "{name:?} printed {:?}",
                String::from_utf8_lossy(&o.stdout)
            );
            assert!(o.stderr.is_empty(), "{name:?}");
        }
        // the entries around it are still printed, in operand order
        assert_eq!(out(&["KEY", "a=b", "FOO"], 1), "VALUE\nBAR\n");
    }

    /// §7 pitfall 2: an operand that looks like an option is still looked up as a name — `-`,
    /// the empty operand, `NAME=value`, and any option spelling *after* the first operand
    /// (measured: `printenv HOME --null` prints the value and exits 1).
    #[test]
    fn a_name_of_any_shape_is_looked_up() {
        for name in ["-", "", "a=b", "HOME=x", "=", "a"] {
            assert_eq!(bytes(&[name], 1), b"", "{name:?} is no variable here");
        }
        for opt in ["--null", "-0", "--help", "--version", "--"] {
            let o = r(&["KEY", opt]);
            assert_eq!(o.code, 1, "{opt:?} after an operand is a name: {o:?}");
            assert_eq!(o.stdout, b"VALUE\n", "{opt:?} after an operand is a name");
        }
        // `--` alone ends the options and names nothing, which is the whole-environment form
        // (measured on GNU: `printenv --` lists everything and exits 0)
        assert_eq!(out(&["--"], 0), out(&[], 0));
        assert_eq!(
            out(&["--", "KEY"], 0),
            "VALUE\n",
            "after `--`, a name is a name"
        );
        // a name that *is* set prints, whatever it looks like
        let o = run_env::<crate::Printenv>(&["-"], b"", &[("-", "dash")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"dash\n");
    }

    /// §2, §8 `printenv-zero`: `-0` ends every printed entry with NUL, and only the ending
    /// changes.
    #[test]
    fn the_zero_flag_ends_each_entry_with_a_nul() {
        assert_eq!(bytes(&["-0", "KEY", "FOO"], 0), b"VALUE\0BAR\0");
        assert_eq!(
            bytes(&["-0"], 0),
            b"FOO=BAR\0HOME=FOO\0KEY=VALUE\0LC_ALL=C.UTF-8\0",
            "the same entries, in the same order, with the other ending"
        );
        assert_eq!(bytes(&["--null", "KEY"], 0), b"VALUE\0");
        // an unset name still prints nothing, separator included (measured)
        assert_eq!(bytes(&["-0", "NOPE"], 1), b"");
        // a value that holds an LF is untouched by the flag (measured on GNU)
        assert_eq!(
            run_env::<crate::Printenv>(&["-0", "MULTI"], b"", &[("MULTI", "a\nb")]).stdout,
            b"a\nb\0"
        );
    }

    /// §2: `--help` and `--version` print their text to stdout and exit 0 — from inside the
    /// option loop, whatever else the arguments say (measured).
    #[test]
    fn help_and_version_print_their_text_and_exit_zero() {
        let h = r(&["--help"]);
        assert_eq!(h.code, 0, "{}", String::from_utf8_lossy(&h.stderr));
        assert!(h.stderr.is_empty());
        assert!(
            String::from_utf8_lossy(&h.stdout)
                .contains("Usage: printenv [OPTION]... [VARIABLE]..."),
            "{}",
            String::from_utf8_lossy(&h.stdout)
        );
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert_eq!(
            String::from_utf8_lossy(&v.stdout)
                .lines()
                .next()
                .unwrap_or_default(),
            String::from("printenv (gvnix, GNU coreutils compatible) 9.4"),
            "{}",
            String::from_utf8_lossy(&v.stdout)
        );
        // before the operands they win; after one they are names (measured)
        assert_eq!(out(&["--help", "KEY"], 0), out(&["--help"], 0));
        assert_eq!(out(&["-0", "--version"], 0), out(&["--version"], 0));
        assert_eq!(out(&["KEY", "--help"], 1), "VALUE\n");
        assert_eq!(out(&["KEY", "--version"], 1), "VALUE\n");
        assert_eq!(out(&["KEY", "-0"], 1), "VALUE\n");
        assert_eq!(out(&["KEY", "--null"], 1), "VALUE\n");
        // GNU's abbreviations reach them too
        assert_eq!(out(&["--hel"], 0), out(&["--help"], 0));
    }

    /// A bad option is the core's usage error (04 §2): glibc's message, the Try line, and
    /// printenv's `USAGE_EXIT` of 2 — GNU's `usage (2)` (measured: `--bogus`, `-Z`, `-/`,
    /// `-h`, `-V`, `--=x`).
    #[test]
    fn an_unknown_option_is_a_usage_error_with_exit_two() {
        for args in [
            &["--bogus"][..],
            &["-Z"][..],
            &["-/"][..],
            &["-h"][..],
            &["-V"][..],
            &["--=x"][..],
        ] {
            let o = r(args);
            assert_eq!(o.code, 2, "{args:?}");
            let e = String::from_utf8_lossy(&o.stderr);
            assert!(
                e.contains("Try 'printenv --help' for more information."),
                "{args:?}: {e}"
            );
            assert!(o.stdout.is_empty(), "{args:?} printed something");
        }
    }

    /// The rows behind the text (04 §9): `coreutils.printenv@1`, both fields in the schema's
    /// order, one row per printed entry, in the order the run prints them.
    #[test]
    fn the_rows_hold_name_and_value_in_the_print_order() {
        let o = run_rows::<crate::Printenv>(&["FOO", "NOPE", "KEY"], Feed::Bytes(b""), ENV, None);
        assert_eq!(o.run.code, 1, "{}", String::from_utf8_lossy(&o.run.stderr));
        assert!(o.bytes.is_empty(), "a rows consumer gets rows, not text");
        assert_eq!(o.schemas[0].id.to_string(), "coreutils.printenv@1");
        assert_eq!(o.schemas[0].present_names(), vec!["name", "value"]);
        assert_eq!(rows(&o.rows), vec![("FOO", "BAR"), ("KEY", "VALUE")]);
    }

    /// The environment's own order with no operand — and the same rows whatever the ending of
    /// the text is (`-0` belongs to `text.rs`, not to the rows).
    #[test]
    fn the_rows_of_a_full_listing_are_in_environment_order() {
        for argv in [&[][..], &["-0"][..]] {
            let o = run_rows::<crate::Printenv>(argv, Feed::Bytes(b""), ENV, None);
            assert_eq!(o.run.code, 0, "{argv:?}");
            assert_eq!(
                rows(&o.rows),
                vec![
                    ("FOO", "BAR"),
                    ("HOME", "FOO"),
                    ("KEY", "VALUE"),
                    ("LC_ALL", "C.UTF-8"),
                ],
                "{argv:?}"
            );
        }
    }

    /// The values of rows as text, for the assertions above.
    fn text(v: &Value) -> &str {
        match v {
            Value::Str(s) => s,
            other => panic!("{other:?} is not text"),
        }
    }

    fn rows(r: &[(Arc<Schema>, Vec<Value>)]) -> Vec<(&str, &str)> {
        r.iter().map(|(_, v)| (text(&v[0]), text(&v[1]))).collect()
    }

    /// A name or a value that is not UTF-8 is looked up by its bytes and kept as bytes in the
    /// row (04 §7, spec card §7 pitfall 3). `testing::run_env` can only express a UTF-8
    /// environment; the end-to-end version of this is `test_non_utf8_value` in
    /// `tests/uutils.rs`, which runs the real binary with a byte in the environment.
    #[test]
    fn an_entry_that_is_not_utf8_is_kept_as_bytes() {
        // A name or a value that is not UTF-8 can only be built with unix's `OsStringExt`, and
        // 04 §6 keeps platform `#[cfg]`s inside `src/platform/`, so the case runs where it can
        // be written. `tests/uutils.rs::test_non_utf8_value` is its end-to-end twin.
        #[cfg(unix)]
        {
            use std::collections::BTreeMap;
            use std::os::unix::ffi::OsStringExt;
            use std::sync::atomic::AtomicBool;
            let mut env = BTreeMap::new();
            for (k, v) in [
                (&b"LD_PRELOAD"[..], &b"/tmp/lib.so\xff"[..]),
                (&b"RAW\x80NAME"[..], &b"v"[..]),
                (&b"KEY"[..], &b"VALUE"[..]),
            ] {
                env.insert(
                    OsString::from_vec(k.to_vec()),
                    OsString::from_vec(v.to_vec()),
                );
            }
            let ctx = RunCtx::new("/".into(), env, 0, Arc::new(AtomicBool::new(false)));
            // the operands are bytes too, and a name with a byte in it is found by those bytes
            let argv: Vec<OsString> = ["LD_PRELOAD", "KEY"]
                .iter()
                .map(OsString::from)
                .chain(std::iter::once(OsString::from_vec(b"RAW\x80NAME".to_vec())))
                .collect();
            let m = crate::args::command()
                .try_get_matches_from(
                    std::iter::once(OsString::from("printenv")).chain(argv.iter().cloned()),
                )
                .expect("three names");
            let a = crate::args::parse(
                &m,
                &ParseCtx {
                    prog: "printenv".into(),
                    ..Default::default()
                },
            )
            .expect("parse");
            let rep = entries(&a, &ctx);
            assert_eq!(rep.entries.len(), 3, "every name found, by its bytes");
            assert!(!rep.failed);
            let mut out = Vec::new();
            for (n, v) in &rep.entries {
                crate::text::entry(
                    n.as_encoded_bytes(),
                    v.as_encoded_bytes(),
                    a.named(),
                    a.separator(),
                    &mut out,
                );
            }
            assert_eq!(
                out, b"/tmp/lib.so\xff\nVALUE\nv\n",
                "in operand order, byte for byte"
            );
            assert_eq!(
                value_of(rep.entries[0].1),
                Value::Bytes(Arc::from(&b"/tmp/lib.so\xff"[..])),
                "the row keeps the bytes (spec card §4)"
            );
        }
    }

    /// §9: `printenv` never changes the environment it reads — the entries of two runs of the
    /// same invocation are the same, and no action of the manifest writes anything.
    #[test]
    fn it_reads_and_writes_nothing_of_the_environment() {
        for d in crate::Printenv::manifest() {
            assert_eq!(d.class, ActionClass::Read, "{}", d.name);
        }
        let before = out(&[], 0);
        assert_eq!(out(&["KEY"], 0), "VALUE\n");
        assert_eq!(out(&["NOPE"], 1), "");
        assert_eq!(out(&[], 0), before, "the environment is as it was");
    }

    /// A run that is cancelled before it starts prints nothing and reports the cancellation
    /// (04 §4, 08 §5.3): the environment is not read, no row is emitted.
    #[test]
    fn a_cancelled_run_prints_nothing() {
        use std::collections::BTreeMap;
        use std::sync::atomic::AtomicBool;
        let mut env = BTreeMap::new();
        env.insert(OsString::from("KEY"), OsString::from("VALUE"));
        let mut ctx = RunCtx::new("/".into(), env, 0, Arc::new(AtomicBool::new(true)));
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(Vec::new()),
            Box::new(Vec::new()),
        );
        let a = PrintenvArgs {
            null: false,
            names: Vec::new(),
            display: None,
        };
        assert_eq!(
            run(&a, &mut ctx, &mut io).unwrap().as_u8(),
            130,
            "Status::cancelled()"
        );
    }
}
