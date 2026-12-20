use crate::parser::{Expr, FileCmpOp, FileOp, IntOp, IntSide, StrEqOp, StrLenOp, fd_value};
use crate::upstream::test::int_cmp;
use gvnix_applet_api::prelude::*;
use std::cmp::Ordering;
use std::path::Path;

// upstream: src/uu/test/src/test.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`test`,
// `is_file`… and the file branches): the exit statuses (0 true, 1 false, 2 syntax
// error) and the shape of each test, adapted to read through `ctx.fs()` (the core's
// policy and audit, 04 §6) instead of `std::fs`, and to GNU 9.4's operator set.
pub fn run(
    a: &crate::args::TestArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // A lone `--help`/`--version`: POSIX and GNU print nothing and exit 0 (a one-word
    // string is true). G12 round 1 (S1) decided GNU's silence; G11 is waived for `test`
    // (NOTES.md). The help text stays in `args::help_text()` for the `[` applet, which
    // GNU does honour the option on.
    if a.display.is_some() {
        return Ok(Status::code(0));
    }

    // The syntax error of the parse, if any. GNU's `test_syntax_error` is
    // `fprintf(stderr, "%s: %s\n", program_name, msg)` + exit 2: the prefix is the
    // name the applet was invoked as (`a.prog`, from `ParseCtx::prog`), so `[` prints
    // `[: …` once it is registered (G12 round 1 nit). The message never goes through
    // the core's UsageError wording (card §7 pitfall 6).
    let expr = match &a.parsed {
        Ok(e) => e,
        Err(e) => {
            let _ = io.err().bytes(format!("{}: {}\n", a.prog, e.0).as_bytes());
            return Ok(Status::code(2));
        }
    };

    let value = evaluate(expr, a, ctx, io)?;
    // GNU's `test_main_return`: 0 for true, 1 for false. The stage prints nothing on
    // either answer, so the core adds no prefix.
    Ok(Status::code(if value { 0 } else { 1 }))
}

/// GNU's expression walk, now over the parsed tree. A policy refusal is a `Denied`
/// error (the plan's refusal, card §7 pitfall 5); a real errno from a file test is the
/// answer (`false`), never an error, as in GNU.
fn evaluate(
    e: &Expr,
    a: &crate::args::TestArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<bool, RunError> {
    Ok(match e {
        Expr::Lit(b) => *b,
        Expr::Not(x) => !evaluate(x, a, ctx, io)?,
        // GNU's `&=`/`|=` evaluate every operand (no short-circuit).
        Expr::All(v) => {
            let mut r = true;
            for t in v {
                r &= evaluate(t, a, ctx, io)?;
            }
            r
        }
        Expr::Any(v) => {
            let mut r = false;
            for t in v {
                r |= evaluate(t, a, ctx, io)?;
            }
            r
        }
        Expr::StrEq { op, l, r } => {
            let (x, y) = (
                a.operands[*l].as_encoded_bytes(),
                a.operands[*r].as_encoded_bytes(),
            );
            match op {
                StrEqOp::Eq => x == y,
                StrEqOp::Ne => x != y,
            }
        }
        Expr::IntCmp { op, l, r } => {
            let (x, y) = (side_bytes(&a.operands, *l), side_bytes(&a.operands, *r));
            match op {
                IntOp::Eq => int_cmp(&x, &y) == Ordering::Equal,
                IntOp::Ne => int_cmp(&x, &y) != Ordering::Equal,
                IntOp::Lt => int_cmp(&x, &y) == Ordering::Less,
                IntOp::Le => int_cmp(&x, &y) != Ordering::Greater,
                IntOp::Gt => int_cmp(&x, &y) == Ordering::Greater,
                IntOp::Ge => int_cmp(&x, &y) != Ordering::Less,
            }
        }
        Expr::StrLen { op, arg } => {
            let empty = a.operands[*arg].as_encoded_bytes().is_empty();
            match op {
                StrLenOp::NonEmpty => !empty,
                StrLenOp::Empty => empty,
            }
        }
        Expr::FileTest { op, path } => file_test(*op, &a.operands[*path], ctx)?,
        Expr::FileCmp { op, l, r } => file_cmp(*op, &a.operands[*l], &a.operands[*r], ctx)?,
        // `-t FD`. fd 1 answers from the wiring the runner gave the stage
        // (`Output::is_terminal`, api-0.78: eager on a terminal); fd 0 from
        // `ParseCtx::stdin_tty`, carried into the args at parse time (the `tty`
        // applet's rule). fd 2 has no public hook yet: `test -t 2` answers false on
        // gvnix (NOTES.md, "Known differences"). GNU answers `isatty(FD)`.
        Expr::Fd(i) => match fd_value(a.operands[*i].as_encoded_bytes()) {
            Some(0) => a.stdin_tty,
            Some(1) => io.out().is_terminal(),
            _ => false,
        },
    })
}

/// One integer-comparison side: a `-l` operand contributes its decimal length (GNU's
/// `umaxtostr(strlen(...))`), everything else its own bytes.
fn side_bytes(ops: &[OsString], side: IntSide) -> Vec<u8> {
    if side.is_len {
        ops[side.idx].len().to_string().into_bytes()
    } else {
        ops[side.idx].as_encoded_bytes().to_vec()
    }
}

/// GNU's unary file tests, reached through `ctx.fs()`: `-r`/`-w`/`-x` ask `access(2)`
/// directly (GNU's `euidaccess`), everything else stats. Every answer GNU gives from a
/// failed `stat` is `false`; a policy refusal is the stage's error (card §7 pitfall 5).
fn file_test(op: FileOp, p: &OsString, ctx: &mut RunCtx) -> Result<bool, RunError> {
    if let Some(mode) = match op {
        FileOp::Readable => Some(Access::Read),
        FileOp::Writable => Some(Access::Write),
        FileOp::Executable => Some(Access::Exec),
        _ => None,
    } {
        return match ctx.fs().check_access(path_of(p), mode) {
            Ok(()) => Ok(true),
            // A real errno (`EACCES`, `ENOENT`, `ELOOP`, …) is the answer GNU's
            // `euidaccess` gives: `false`. Only a policy refusal (no raw errno, the
            // core's `denied`) is the stage's error (card §7 pitfall 5).
            Err(e) if e.raw_os_error().is_none() => Err(RunError::Denied(e.to_string())),
            Err(_) => Ok(false),
        };
    }
    // `-h`/`-L` do not dereference (help text: "Except for -h and -L, all FILE-related
    // tests dereference symbolic links").
    let follow = !matches!(op, FileOp::Symlink);
    let meta = match ctx.fs().metadata(path_of(p), follow) {
        Ok(m) => m,
        // A real errno is GNU's `false`; only a policy refusal (no raw errno) errors.
        Err(e) if e.raw_os_error().is_some() => return Ok(false),
        Err(e) => return Err(RunError::Denied(e.to_string())),
    };
    let ids = ctx.process_ids().ok();
    Ok(match op {
        FileOp::Exists => true,
        FileOp::File => meta.kind == FileKind::File,
        FileOp::Dir => meta.kind == FileKind::Dir,
        FileOp::Symlink => meta.kind == FileKind::Symlink,
        FileOp::Sized => meta.size > 0,
        FileOp::Socket => meta.kind == FileKind::Socket,
        FileOp::Block => meta.kind == FileKind::Block,
        FileOp::Char => meta.kind == FileKind::Char,
        FileOp::Fifo => meta.kind == FileKind::Fifo,
        // Card §6: Windows has no mode bits; `mode` is `None` there, so these answer
        // false, like `-p -S -b -c` below (a FIFO/socket/block/char `kind` never
        // appears there).
        FileOp::Setuid => meta.mode.is_some_and(|m| m & 0o4000 != 0),
        FileOp::Setgid => meta.mode.is_some_and(|m| m & 0o2000 != 0),
        FileOp::Sticky => meta.mode.is_some_and(|m| m & 0o1000 != 0),
        FileOp::ModifiedSinceRead => match (meta.mtime, meta.atime) {
            (Some(mt), Some(at)) => mt > at,
            _ => false,
        },
        FileOp::OwnedByUid => ids.is_some_and(|ids| meta.uid.is_some_and(|u| u == ids.euid)),
        FileOp::OwnedByGid => ids.is_some_and(|ids| meta.gid.is_some_and(|g| g == ids.egid)),
        // The access answers were given above.
        FileOp::Readable | FileOp::Writable | FileOp::Executable => false,
    })
}

/// GNU's `FILE1 -nt/-ot/-ef FILE2`: both files stat first; a failed stat makes the
/// comparison false, never an error.
fn file_cmp(op: FileCmpOp, l: &OsString, r: &OsString, ctx: &mut RunCtx) -> Result<bool, RunError> {
    // GNU, src/test.c: `-nt` is `le && (!re || lt > rt)` and `-ot` is
    // `re && (!le || lt < rt)` — a missing FILE1 makes `-ot` true and a missing
    // FILE2 makes `-nt` true (measured: `f -nt nope` exits 0). `-ef` needs both.
    // // gvnix: the upstream `Integer`-style helpers had no such branches.
    let lm = stat_opt(l, ctx)?;
    let rm = stat_opt(r, ctx)?;
    Ok(match op {
        FileCmpOp::Newer => lm.is_some() && (rm.is_none() || newer_than(&lm, &rm)),
        FileCmpOp::Older => rm.is_some() && (lm.is_none() || older_than(&lm, &rm)),
        FileCmpOp::SameFile => match (
            lm.as_ref().and_then(FileMeta::identity),
            rm.as_ref().and_then(FileMeta::identity),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
    })
}

/// GNU's `timespec_cmp (lt, rt) > 0` for the two sides that both stat successfully;
/// a side whose mtime the file system does not report compares as neither newer nor
/// older, so `-nt`/`-ot` fall back to the existence answers above.
fn newer_than(l: &Option<FileMeta>, r: &Option<FileMeta>) -> bool {
    mtime_cmp(l, r).is_some_and(|o| o == Ordering::Greater)
}

fn older_than(l: &Option<FileMeta>, r: &Option<FileMeta>) -> bool {
    mtime_cmp(l, r).is_some_and(|o| o == Ordering::Less)
}

fn mtime_cmp(l: &Option<FileMeta>, r: &Option<FileMeta>) -> Option<Ordering> {
    let (Some(l), Some(r)) = (l, r) else {
        return None;
    };
    Some(match (l.mtime, r.mtime) {
        (Some(lt), Some(rt)) => lt.cmp(&rt),
        _ => return None,
    })
}

fn stat_opt(p: &OsString, ctx: &mut RunCtx) -> Result<Option<FileMeta>, RunError> {
    match ctx.fs().metadata(path_of(p), true) {
        Ok(m) => Ok(Some(m)),
        // A real errno makes the comparison false; only a policy refusal errors.
        Err(e) if e.raw_os_error().is_some() => Ok(None),
        Err(e) => Err(RunError::Denied(e.to_string())),
    }
}

/// The operand as the path GNU would pass to `stat`: an operand is data, and an empty
/// one is `ENOENT` (which the file tests answer `false` for).
fn path_of(p: &OsString) -> &Path {
    Path::new(p)
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run;

    /// An in-process run (04 testing harness). Every expectation below was checked
    /// with `cargo xtask gnu-run test -- <args>` (GNU coreutils 9.4).
    fn r(args: &[&str]) -> u8 {
        run::<crate::Test>(args, b"").code
    }

    /// The three GNU answers: true 0, false 1, syntax error 2, and nothing on stdout
    /// (card §7 pitfall 6: only stderr carries the syntax error).
    #[test]
    fn the_three_answers() {
        assert_eq!(r(&["1", "-eq", "1"]), 0);
        assert_eq!(r(&["1", "-ne", "1"]), 1);
        assert_eq!(r(&["1", "-qq", "1"]), 2);
        assert_eq!(r(&[]), 1); // no expression is false
    }

    /// The string, integer and length families, each family both ways.
    #[test]
    fn string_integer_length_families() {
        assert_eq!(r(&["a", "=", "a"]), 0);
        assert_eq!(r(&["a", "==", "a"]), 0);
        assert_eq!(r(&["a", "!=", "a"]), 1);
        assert_eq!(r(&["-n", "x"]), 0);
        assert_eq!(r(&["-z", ""]), 0);
        assert_eq!(
            r(&["99999999999999999999", "-eq", "99999999999999999999"]),
            0
        );
        assert_eq!(r(&[" 42 ", "-eq", "42"]), 0);
        assert_eq!(r(&["-l", "abc", "-eq", "3"]), 0);
        assert_eq!(r(&["-l", "abc", "-ne", "3"]), 1);
        // precedence: ! > -a > -o; every operand is evaluated (no short-circuit)
        assert_eq!(r(&["!", "b", "=", "b", "-o", "c"]), 0);
        assert_eq!(r(&["0", "-a", "1", "-o", "1"]), 0);
        assert_eq!(r(&["(", "1", "-eq", "1", ")"]), 0);
    }

    /// The file tests read through the core's file system. The working directory of
    /// in-process runs always exists (`.` is a directory); a name that does not exist
    /// is the false answer, never an error (GNU, measured).
    #[test]
    fn file_tests() {
        assert_eq!(r(&["-e", "."]), 0);
        assert_eq!(r(&["-d", "."]), 0);
        assert_eq!(r(&["-f", "."]), 1);
        assert_eq!(r(&["-f", "gvnix-no-such-path-42"]), 1);
        assert_eq!(r(&["-s", "gvnix-no-such-path-42"]), 1);
        assert_eq!(r(&["-e", "gvnix-no-such-path-42"]), 1);
        assert_eq!(r(&["!", "-e", "gvnix-no-such-path-42"]), 0);
        // FILE1 -nt FILE2 / -ot / -ef with the same path: GNU answers are 0, 1, 0
        assert_eq!(r(&[".", "-nt", "."]), 1);
        assert_eq!(r(&[".", "-ot", "."]), 1);
        assert_eq!(r(&[".", "-ef", "."]), 0);
        assert_eq!(r(&[".", "-ef", "gvnix-no-such-path-42"]), 1);
    }

    /// `-t FD`: fd 1 is not a terminal in the harness, fd 0 is not either; a non-number
    /// fd is the syntax error (GNU: `invalid integer`).
    #[test]
    fn fd_tests() {
        assert_eq!(r(&["-t", "1"]), 1);
        assert_eq!(r(&["-t", "0"]), 1);
        assert_eq!(r(&["-t", "x"]), 2);
    }

    /// A lone `--help`/`--version` prints nothing and exits 0 (GNU/POSIX silence;
    /// G12 round 1 S1), and is not an expression.
    #[test]
    fn display_kinds() {
        let out = run::<crate::Test>(&["--help"], b"");
        assert_eq!(out.code, 0);
        assert!(
            out.stdout.is_empty(),
            "POSIX silence, got: {:?}",
            out.stdout
        );
        assert!(out.stderr.is_empty());
        let out = run::<crate::Test>(&["--version"], b"");
        assert_eq!(out.code, 0);
        assert!(
            out.stdout.is_empty(),
            "POSIX silence, got: {:?}",
            out.stdout
        );
        assert!(out.stderr.is_empty());
        // with another word, the words are operands: a syntax error (GNU, measured)
        assert_eq!(r(&["--help", "x"]), 2);
    }

    /// S2 (G12 round 1): a 100,000-level nesting is the clean cap error, exit 2, no
    /// crash — the same contract as the golden `test-edge-deep-nesting` case, in process.
    #[test]
    fn deep_nesting_exits_2_without_crashing() {
        let mut args: Vec<&str> = Vec::with_capacity(200_002);
        args.extend(std::iter::repeat_n("(", 100_000));
        args.push("x");
        args.extend(std::iter::repeat_n(")", 100_000));
        let out = run::<crate::Test>(&args, b"");
        assert_eq!(
            out.code,
            2,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("test: expression nested"),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
