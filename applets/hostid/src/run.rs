use crate::args::{Display, HostidArgs};
use gvnix_applet_api::prelude::*;

/// `hostid`: print the host's numeric identifier in hexadecimal (spec card §1).
///
/// upstream: `vendor/uutils-coreutils/src/uu/hostid/src/hostid.rs`@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`uumain`'s tail: mask to 32 bits, `writeln!(stdout(), "{result:0>8x}")`), adapted: the
/// number comes from `RunCtx::host_id()` (api-0.122) via `src/upstream/hostid.rs`, the write
/// goes through `StageIo` so a closed downstream is `Flow::Stop` rather than an error (04
/// §4), and `--help`/`--version` print from here because glibc does it inside the option
/// loop and exits (`nproc`, `uname`, `dirname` are the pattern).
pub fn run(a: &HostidArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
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
    let text = crate::upstream::hostid::line(ctx)?;
    // one row: the identifier as text, `\n` added (`line_with` emits the row in structured
    // mode, so `--emit jsonl` gets `{ line: "007f0101" }` without any code here knowing
    // about it).
    if io.out().line_with(text.as_bytes(), b'\n') == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use crate::testutil::{call, out};

    #[test]
    fn default_prints_the_hooks_identifier() {
        assert_eq!(out(&[], &[]), "007f0101\n");
    }

    #[test]
    fn zero_prints_eight_zeros() {
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "0")]), "00000000\n");
    }

    #[test]
    fn the_full_width_prints_without_padding() {
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "ffffffff")]), "ffffffff\n");
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "80000000")]), "80000000\n");
    }

    #[test]
    fn one_digit_is_left_padded() {
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "f")]), "0000000f\n");
    }

    #[test]
    fn leading_zeros_in_the_hook_are_the_number() {
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "007f0101")]), "007f0101\n");
        assert_eq!(out(&[], &[("GVNIX_TEST_HOSTID", "0000")]), "00000000\n");
    }

    #[test]
    fn usage_errors_are_gnu_worded_and_exit_1() {
        for (args, want) in [
            (vec!["x"], "hostid: extra operand ‘x’\n"),
            (
                vec!["--definitely-invalid"],
                "hostid: unrecognized option '--definitely-invalid'\n",
            ),
            (vec!["-x"], "hostid: invalid option -- 'x'\n"),
        ] {
            let o = call(&args, &[]);
            assert_eq!(o.code, 1, "{args:?}");
            assert!(o.stdout.is_empty(), "{args:?}");
            let e = String::from_utf8_lossy(&o.stderr).into_owned(); // lint: allow(lossy) test text
            assert!(e.starts_with(want), "{args:?}: got {e:?}, want {want:?}");
        }
    }

    #[test]
    fn help_and_version_print_to_stdout_and_succeed() {
        let o = call(&["--help"], &[]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .contains("Print the numeric identifier (in hexadecimal)"), // lint: allow(lossy) test text
            "{o:?}"
        );
        assert!(o.stderr.is_empty());
        let o = call(&["--version"], &[]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("hostid (gvnix, GNU coreutils compatible) 9.4\n"), // lint: allow(lossy) test text
            "{o:?}"
        );
    }

    #[test]
    fn a_malformed_hook_is_reported_and_exits_1() {
        // The core refuses a hook it cannot parse rather than reading the real system, so a
        // mistyped case never prints a machine's identifier (api-0.122).
        for bad in ["", "z", "123456789", "0x10", "-1", "  7f0101"] {
            let o = call(&[], &[("GVNIX_TEST_HOSTID", bad)]);
            assert_eq!(o.code, 1, "{bad:?}: {o:?}");
            assert!(o.stdout.is_empty(), "{bad:?}");
            let e = String::from_utf8_lossy(&o.stderr).into_owned(); // lint: allow(lossy) test text
            assert!(
                e.starts_with("hostid: GVNIX_TEST_HOSTID: want 1-8 hex digits"),
                "{bad:?}: {e}"
            );
        }
    }
}
