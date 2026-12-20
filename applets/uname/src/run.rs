use crate::args::{Display, UnameArgs, UnameOptions};
use crate::schema::Field;
use crate::upstream::uname::{Output, Values};
use gvnix_applet_api::prelude::*;

/// `uname`: read this system's information and print the selected fields as one row, in the
/// fixed field order (spec card §7 pitfall 1). The row is rendered as text by
/// `text::UnameText`, which is what makes `uname`'s bytes GNU's bytes.
pub fn run(a: &UnameArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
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
    let values = system_values(ctx)?;
    // One row of `coreutils.uname@1`: exactly the fields `describe()` announced as present
    // (the builder rejects any other) — the flags' fields, plus the ones a query named
    // (projection pushdown, spec card §4.3). They all come from the call above, so filling
    // them costs nothing.
    let fields = crate::schema::present_of(io.out().schema());
    let mut row = io.out().row();
    for (id, v) in row_values(&a.opts, &fields, &values) {
        row = row.set(id, v);
    }
    // `uname` writes one line and is done; a closed downstream is not an error (04 §4).
    if row.emit() == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

/// The eight values of this system: the five `uname(2)` fields through the core
/// (`ctx.uname()`, api-0.12 — it also honours the `GVNIX_TEST_UNAME` hook spec card §7
/// pitfall 3 asks for), plus the three fields GNU derives from the machine, which are
/// platform policy and therefore live in `src/platform/`.
fn system_values(ctx: &RunCtx) -> Result<Values, RunError> {
    let u = ctx.uname().map_err(|e| {
        // GNU 9.4: `error (EXIT_FAILURE, errno, "cannot get system name")`; the core
        // reports a `RunError` as `<prog>: <message>` with exit 1.
        RunError::Other(format!("cannot get system name: {}", error_text(&e)))
    })?;
    Ok(Values {
        kernel_name: u.sysname,
        nodename: u.nodename,
        kernel_release: u.release,
        kernel_version: u.version,
        machine: u.machine.clone(),
        processor: crate::platform::gnu_processor(&u.machine),
        hardware_platform: crate::platform::gnu_hardware_platform(&u.machine),
        operating_system: crate::platform::operating_system().to_vec(),
    })
}

/// The values of one row: `(field, value)` for every field of `fields` — the mask
/// `describe()` announced (spec card §4.1) — in the fixed print order. A field GNU leaves
/// out — the `-p`/`-i` of `-a` when they are `unknown` (spec card §7 pitfall 2) — is
/// `Value::Null`, which is what the formatter prints nothing for. Written once: `run()` and
/// the tests all go through here, so a test exercises the row the applet really emits
/// (08 §4 step 9).
pub fn row_values(
    opts: &UnameOptions,
    fields: &[&Field],
    values: &Values,
) -> Vec<(FieldId, Value)> {
    // upstream: `UNameOutput::new` — which fields, in which order.
    let out = Output::new(fields, opts, values);
    let mut row = Vec::with_capacity(fields.len());
    for f in fields {
        row.push((
            f.id,
            match out.get(f.id as usize) {
                Some(b) => Value::from_bytes(b),
                None => Value::Null,
            },
        ));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run, run_env};

    /// The core's test fake (api-0.12): five words, `uname -srvm` order with the node name
    /// second; only the version may contain blanks. `-p`, `-i` and `-o` are then derived by
    /// this applet from the machine, exactly as for a real system.
    const FAKE: &str = "Linux host.example 6.8.0-1-generic #1 SMP test x86_64";

    /// An in-process invocation of the whole chain — the core's option check, `parse`,
    /// `describe`, `run`, the row and the text formatter (04 §9.1) — on the real system.
    fn r(args: &[&str]) -> RunOutput {
        run::<crate::Uname>(args, b"")
    }

    /// The same with the core's `GVNIX_TEST_UNAME` fake, so the bytes are known.
    fn rf(args: &[&str]) -> String {
        let out = run_env::<crate::Uname>(args, b"", &[("GVNIX_TEST_UNAME", FAKE)]);
        assert_eq!(
            out.code,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8")
    }

    /// stdout of a successful run; a failed run is reported with its stderr.
    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(
            out.code,
            0,
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    /// The real system: values that cannot change on this host are pinned, the others are
    /// compared against what this system itself reports (spec card §7 pitfall 3).
    #[test]
    fn prints_the_real_system() {
        assert_eq!(so(&[]), b"Linux\n", "no option is -s");
        assert_eq!(so(&["-s"]), b"Linux\n");
        assert_eq!(so(&["-o"]), b"GNU/Linux\n");
        // the machine of this host, from the applet itself: nothing here assumes x86_64
        // beyond what `-m` prints
        let machine = String::from_utf8(so(&["-m"]))
            .expect("utf-8")
            .trim_end()
            .to_string();
        assert!(!machine.is_empty(), "-m printed nothing");
        let a = String::from_utf8(so(&["-a"])).expect("utf-8");
        assert_eq!(a.lines().count(), 1, "one line only: {a}");
        assert!(a.starts_with("Linux "), "{a}");
        assert!(a.ends_with(" GNU/Linux\n"), "{a}");
        // the reference GNU reports the machine for -p and -i too, and in the field order
        // machine, processor and hardware-platform are adjacent
        assert_eq!(
            a.matches(machine.as_str()).count(),
            3,
            "-a must carry the machine three times (m, p, i): {a}"
        );
        assert!(
            a.contains(&format!(" {machine} {machine} {machine} ")),
            "the three are adjacent: {a}"
        );
        // the fixed order: -m -r -s prints s, then r, then m
        let mrs = String::from_utf8(so(&["-m", "-r", "-s"])).expect("utf-8");
        let parts: Vec<&str> = mrs.trim_end().split(' ').collect();
        assert_eq!(parts.len(), 3, "{mrs}");
        assert_eq!(parts[0], "Linux");
        assert_eq!(parts[2], machine, "{mrs}");
    }

    /// Every field alone, with the fake, so the bytes are known.
    #[test]
    fn each_flag_prints_only_its_field() {
        for (flag, want) in [
            ("-s", "Linux\n"),
            ("-n", "host.example\n"),
            ("-r", "6.8.0-1-generic\n"),
            ("-v", "#1 SMP test\n"),
            ("-m", "x86_64\n"),
            ("-p", "x86_64\n"),
            ("-i", "x86_64\n"),
            ("-o", "GNU/Linux\n"),
        ] {
            assert_eq!(rf(&[flag]), want, "{flag}");
        }
    }

    #[test]
    fn all_prints_the_eight_fields_in_the_fixed_order() {
        assert_eq!(
            rf(&["-a"]),
            "Linux host.example 6.8.0-1-generic #1 SMP test x86_64 x86_64 x86_64 GNU/Linux\n"
        );
    }

    /// Spec card §7 pitfall 1: `-mrs` prints s, r, m — the field order, not the flag order.
    #[test]
    fn the_print_order_does_not_follow_the_flags() {
        assert_eq!(rf(&["-m", "-r", "-s"]), "Linux 6.8.0-1-generic x86_64\n");
        assert_eq!(rf(&["-o", "-n"]), "host.example GNU/Linux\n");
        assert_eq!(rf(&["-i", "-p", "-s"]), "Linux x86_64 x86_64\n");
        assert_eq!(rf(&["-snrvmpio"]), rf(&["-a"]), "a cluster is the same set");
    }

    /// The row the applet emits, as one value list — what `text.rs`'s tests render.
    #[test]
    fn row_values_lists_exactly_the_present_fields() {
        let v = system_values_of_fake();
        for (flags, want) in [
            (&[][..], vec![0usize]),
            (&["-mrs"][..], vec![0, 2, 4]),
            (&["-a"][..], (0..8).collect()),
            (&["-p", "-i"][..], vec![5, 6]),
        ] {
            let a = crate::args::parse(
                &crate::args::matches_for(flags),
                &crate::args::ctx_for(flags),
            )
            .expect("parse");
            let fields = crate::plan::present_fields(&a, &Requirements::default());
            let row = row_values(&a.opts, &fields, &v);
            let ids: Vec<usize> = row.iter().map(|(id, _)| *id as usize).collect();
            assert_eq!(ids, want, "{flags:?}");
            for (_, value) in &row {
                assert!(
                    matches!(value, Value::Str(_) | Value::Bytes(_)),
                    "{flags:?}: every present field carries a value"
                );
            }
        }
    }

    /// Spec card §4.3: a field a query asked for is in the row with its value, in schema
    /// order, and the flags' own fields are unchanged by it.
    #[test]
    fn row_values_fills_every_field_a_query_asked_for() {
        let v = system_values_of_fake();
        let req = |fields: &[&str]| Requirements {
            fields: Some(fields.iter().map(|f| f.to_string()).collect()),
            ..Default::default()
        };
        for (flags, asked, want) in [
            (&[][..], &["nodename", "machine"][..], vec![0, 1, 4]),
            (
                &["-mrs"][..],
                &["operating_system", "nodename"][..],
                vec![0, 1, 2, 4, 7],
            ),
            (&["-s"][..], &["nope"][..], vec![0]),
            (&["-a"][..], &["nodename"][..], (0..8).collect()),
        ] {
            let a = crate::args::parse(
                &crate::args::matches_for(flags),
                &crate::args::ctx_for(flags),
            )
            .expect("parse");
            let fields = crate::plan::present_fields(&a, &req(asked));
            let ids = |fs: &[&Field]| -> Vec<u32> { fs.iter().map(|f| f.id).collect() };
            // what `run()` sees is what `describe()` announced
            assert_eq!(
                ids(&crate::schema::present_of(
                    &crate::plan::describe(&a, &[], &req(asked), &PlanCtx::default())
                        .expect("describe")
                        .schema
                )),
                ids(&fields),
                "{flags:?} {asked:?}"
            );
            let row = row_values(&a.opts, &fields, &v);
            let ids: Vec<usize> = row.iter().map(|(id, _)| *id as usize).collect();
            assert_eq!(ids, want, "{flags:?} {asked:?}");
            for (_, value) in &row {
                assert!(
                    matches!(value, Value::Str(_) | Value::Bytes(_)),
                    "{flags:?} {asked:?}: every present field carries a value"
                );
            }
        }
    }

    fn system_values_of_fake() -> Values {
        // the same five words the core's fake would hand `ctx.uname()`
        Values {
            kernel_name: b"Linux".to_vec(),
            nodename: b"host.example".to_vec(),
            kernel_release: b"6.8.0-1-generic".to_vec(),
            kernel_version: b"#1 SMP test".to_vec(),
            machine: b"x86_64".to_vec(),
            processor: b"x86_64".to_vec(),
            hardware_platform: b"x86_64".to_vec(),
            operating_system: b"GNU/Linux".to_vec(),
        }
    }

    /// GNU: usage errors are exit 1 with its own wording, and print nothing on stdout.
    #[test]
    fn usage_errors_match_gnu() {
        for (args, want) in [
            (vec!["x"], "uname: extra operand ‘x’\n"),
            (vec!["-x"], "uname: invalid option -- 'x'\n"),
            (vec!["-h"], "uname: invalid option -- 'h'\n"),
            (vec!["-V"], "uname: invalid option -- 'V'\n"),
            (vec!["-A"], "uname: invalid option -- 'A'\n"),
            (
                vec!["--definitely-invalid"],
                "uname: unrecognized option '--definitely-invalid'\n",
            ),
            (
                vec!["--k"],
                "uname: option '--k' is ambiguous; possibilities: '--kernel-name' '--kernel-release' '--kernel-version'\n",
            ),
            (vec!["--i"], "uname: unrecognized option '--i'\n"),
            (
                vec!["--kernel-name=x"],
                "uname: option '--kernel-name' doesn't allow an argument\n",
            ),
        ] {
            let out = r(&args);
            assert_eq!(out.code, 1, "{args:?}");
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(err.starts_with(want), "{args:?}\n got: {err}\nwant: {want}");
            assert!(
                err.contains("Try 'uname --help' for more information."),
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
        assert!(text.contains("Usage: uname"), "{text}");
        assert!(text.contains("system information"), "{text}");
        let v = r(&["--version"]);
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("utf-8")
                .starts_with(&String::from("uname (gvnix, GNU coreutils compatible) 9.4"))
        );
        // glibc prints and exits at the option: nothing after it is looked at
        assert_eq!(r(&["x", "--help"]).code, 0);
        assert_eq!(r(&["--help", "-x"]).code, 0);
    }

    #[test]
    fn an_empty_argument_vector_still_prints_the_kernel_name() {
        assert_eq!(so(&["--"]), b"Linux\n");
    }
}
