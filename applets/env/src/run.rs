use crate::args::{Display, EnvArgs};
use gvnix_applet_api::prelude::*;

/// The two statuses of `exitfail.h` a failed `exec` answers with (spec card §7.2). env's
/// own failures — a usage error (`USAGE_EXIT`), a bad `-C` directory, a failed write
/// (`FAILURE_EXIT`) — are 125, which is `env.c:762`'s `initialize_exit_failure`.
const CANNOT_INVOKE: u8 = 126;
const NOT_FOUND: u8 = 127;

/// `env`: print the resulting environment, or run `COMMAND` in it.
///
/// The process environment is never touched (spec card §7.1): the changes of this
/// invocation become an [`EnvDelta`] for the child, and the printed list is computed here
/// with the reference's own rules — `putenv` replaces an entry where it stands and appends
/// a new one, `unsetenv` removes one — so `env -i A=1 A=2` prints `A=2` and `env -i A=1
/// Z=2 B=3` keeps the order it was given in ([`env_entries`]).
///
/// `COMMAND` is a gvnix applet when one has that name (spec card §2): it then runs in this
/// stage through `RunCtx::run_applet`, so its actions are authorized and its rows stay
/// rows. Everything else is an external process through `RunCtx::spawn_external`, and its
/// exit status is `env`'s.
pub fn run(a: &EnvArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc prints from inside the option loop and exits, so nothing
    // else is looked at. The text is ours (`args::help_text`, NOTES.md).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    let delta = EnvDelta {
        clear: a.ignore_env,
        unset: a.unset.clone(),
        set: a.sets.clone(),
    };

    let Some((name, rest)) = a.command.split_first() else {
        return print_env(a, ctx, io);
    };

    // `-C DIR` is a `chdir` before the exec, and its own failure is `env`'s.
    if let Some(dir) = &a.chdir
        && prepare_dir(dir, ctx, io).is_err()
    {
        return Ok(Status::code(crate::Env::FAILURE_EXIT));
    }

    // The context the command runs in. api-0.62's `RunCtx::with_cwd` is "as after
    // `chdir(dir)`" and checks nothing, so one context serves both kinds of command, which
    // is what GNU's single `chdir` before the `exec` does (CONTRACT_REQUEST.md §1).
    let moved_ctx;
    let ctx = match &a.chdir {
        Some(d) => {
            moved_ctx = ctx.with_cwd(Path::new(d));
            &moved_ctx
        }
        None => &*ctx,
    };

    if let Some(applet) = crate::applet_named(name) {
        return ctx.run_applet(applet, rest, &delta, io);
    }

    // Spawn first, then hand the ports over: only a spawn failure is GNU's `exec` failure,
    // with its 126/127 (an error after the child started is the core's to report).
    // api-0.62 gives the child the stage's own stdin/stdout when they are OS files with
    // nothing buffered, runs a file the kernel cannot execute as `/bin/sh FILE ARG…`, and
    // ends with the child rather than with the stage's input (NOTES.md, "What the core runs
    // for a command").
    let child = match ctx.spawn_external(name.as_os_str(), rest, &delta, io) {
        Ok(c) => c,
        Err(e) => return exec_failed(io, name, &e),
    };
    child.run_with(io, ctx)
}

/// `<prog>: ‘COMMAND’: <strerror>` and the status the reference answers with (spec card
/// §7.2): 127 when the command was not found, 126 when it was found but could not be
/// invoked (`EACCES`, a directory). Not `ENOEXEC`: api-0.62 runs a file the kernel cannot
/// execute as `/bin/sh FILE ARG…`, which is what `execvp` does, so it is not a failure here
/// (`env-noshebang`; measured at 364b3f1, where it was `‘./nos’: Exec format error`, 126).
///
/// The 127 case carries GNU's second line when the name holds white space — measured for a
/// space, a tab, a newline, `\v`, `\f` and `\r`; not printed for `Permission denied`.
fn exec_failed(io: &mut StageIo, name: &OsStr, e: &RunError) -> Result<Status, RunError> {
    let io_err = match e {
        RunError::Io(e) => e,
        // a sandbox refusal or a denied action is the core's to report
        other => return Err(RunError::Other(other.to_string())),
    };
    let not_found = io_err.kind() == std::io::ErrorKind::NotFound;
    let code = if not_found { NOT_FOUND } else { CANNOT_INVOKE };
    io.err_record(
        ErrRecord::new(
            crate::Env::META.name,
            format!(
                "{}: {}",
                quote_name(name, QuoteStyle::Locale),
                error_text(io_err)
            ),
        )
        .path(Path::new(name))
        .io(io_err),
    );
    if not_found && name_has_space(name) {
        io.err_record(ErrRecord::new(
            crate::Env::META.name,
            "use -[v]S to pass options in shebang lines",
        ));
    }
    Ok(Status::code(code))
}

/// Whether `COMMAND` holds white space, which is what makes the reference add its
/// `use -[v]S` hint. C's `isspace`, not Rust's `is_ascii_whitespace`: the reference counts a
/// vertical tab too (measured: `env -i $'a\vb'` prints the hint).
fn name_has_space(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .iter()
        .any(|b| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | b'\x0c' | b'\r'))
}

/// `-C DIR`, checked before the command runs so its failure is reported as `env` reports it
/// (api-0.62's `with_cwd` checks nothing, as `env.c:877-884`'s `chdir` result is checked
/// there).
///
/// GNU's wording puts the directory in plain `'…'` quotes, unlike its other messages, and
/// names `ENOTDIR` for a file (measured against a directory and against `/etc/passwd`).
/// `chdir` asks one thing `stat` never asks and `open` does not either — search permission
/// on the directory itself — so a mode 0600 directory is answered by `access(X_OK)` (`Access::Exec`), the
/// same test the kernel makes (measured: `env -C no-x true` where `no-x` is mode 0600 →
/// `cannot change directory to 'no-x': Permission denied`, exit 125, not the 126 of a
/// command that could not be invoked; `ls no-x` on that same directory succeeds, because
/// `open` of the final component asks only for its read bit).
fn prepare_dir(dir: &OsStr, ctx: &RunCtx, io: &mut StageIo) -> Result<(), ()> {
    let p = Path::new(dir);
    // The bytes of a directory name go into the message as they are; `ErrRecord`'s message
    // is text, so this is the one place a name can read differently from the reference.
    let shown = String::from_utf8_lossy(dir.as_encoded_bytes()).into_owned(); // lint: allow(lossy) message text
    let why = match ctx.fs().metadata(p, true) {
        Ok(m) if m.kind != FileKind::Dir => Some("Not a directory".to_string()),
        Ok(_) if ctx.fs().access(p, Access::Exec) => None,
        Ok(_) => Some("Permission denied".to_string()),
        Err(e) => Some(error_text(&e)),
    };
    let Some(why) = why else {
        return Ok(());
    };
    io.err_record(ErrRecord::new(
        crate::Env::META.name,
        format!("cannot change directory to '{shown}': {why}"),
    ));
    Err(())
}

/// No `COMMAND`: print the environment this invocation builds. Spec card §4.1: `line` is
/// the field, and `-0` changes only what separates the entries.
fn print_env(a: &EnvArgs, ctx: &RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let term = if a.null { 0u8 } else { b'\n' };
    for (name, value) in env_entries(a, ctx) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut line = name;
        line.push(b'=');
        line.extend(value);
        if io.out().line_with(&line, term) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

/// The entries `env` prints, as `(NAME, VALUE)` bytes, in the order glibc's `environ` would
/// hold them after this invocation's changes (spec card §7.4).
///
/// glibc's rules, which is what the reference's `putenv`/`unsetenv` leave in `environ`:
/// `-i` starts from nothing, `-u` removes an entry wherever it stands, and `NAME=VALUE`
/// replaces the value of a name that is already there **in place** or appends a new entry at
/// the end (measured: `env -i A=1 A=2` prints `A=2`; `env -i A=1 Z=2 B=3` prints `A`, `Z`,
/// `B` — the order given, not a sorted one).
///
/// The starting point is the stage's own environment in the order `ctx` gives it, which is
/// sorted by name; the reference's is the order its parent passed it (NOTES.md, "The order
/// of the printed environment").
pub(crate) fn env_entries(a: &EnvArgs, ctx: &RunCtx) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut v: Vec<(Vec<u8>, Vec<u8>)> = if a.ignore_env {
        Vec::new()
    } else {
        ctx.env_all()
            .map(|(k, val)| {
                (
                    k.as_encoded_bytes().to_vec(),
                    val.as_encoded_bytes().to_vec(),
                )
            })
            .collect()
    };
    // Options first, as `env.c` answers them in its option loop…
    for name in &a.unset {
        let b = name.as_encoded_bytes();
        v.retain(|(k, _)| k != b);
    }
    // …then the operands, in the order they were given.
    for (name, value) in &a.sets {
        let (k, val) = (name.as_encoded_bytes(), value.as_encoded_bytes());
        match v.iter_mut().find(|(entry, _)| entry == k) {
            Some(entry) => entry.1 = val.to_vec(),
            None => v.push((k.to_vec(), val.to_vec())),
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    /// A context whose environment is `A=1 B=2 C=3`, in the order `ctx` gives it (sorted).
    fn ctx() -> RunCtx {
        let mut env: BTreeMap<OsString, OsString> = BTreeMap::new();
        for (k, v) in [("A", "1"), ("B", "2"), ("C", "3")] {
            env.insert(k.into(), v.into());
        }
        RunCtx::new(
            ".".into(),
            env,
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    fn args(argv: &[&str]) -> EnvArgs {
        crate::args::parse_of(argv).expect("parse")
    }

    fn printed(argv: &[&str]) -> Vec<String> {
        env_entries(&args(argv), &ctx())
            .into_iter()
            .map(|(k, v)| {
                format!(
                    "{}={}",
                    String::from_utf8_lossy(&k), // lint: allow(lossy) the test's own names
                    String::from_utf8_lossy(&v)
                )
            })
            .collect()
    }

    /// Spec card §7.4: with nothing to change, the stage's environment is printed as it is.
    #[test]
    fn with_no_arguments_the_stage_environment_is_printed() {
        assert_eq!(printed(&["env"]), ["A=1", "B=2", "C=3"]);
    }

    /// `-i` starts from nothing, `-u` removes, `NAME=VALUE` adds — in that order, which is
    /// the order `env.c` reaches them (its option loop, then its operands).
    #[test]
    fn the_changes_apply_in_the_reference_order() {
        assert_eq!(printed(&["env", "-i"]), Vec::<String>::new());
        assert_eq!(printed(&["env", "-"]), Vec::<String>::new());
        assert_eq!(printed(&["env", "-i", "A=1", "B=2"]), ["A=1", "B=2"]);
        assert_eq!(printed(&["env", "-u", "B"]), ["A=1", "C=3"]);
        assert_eq!(printed(&["env", "-u", "B", "-u", "A"]), ["C=3"]);
        // `-u` is answered before the assignments, so a name both unset and set survives —
        // and `unsetenv` has removed the entry, so the new one goes to the end (measured:
        // `env -u LC_ALL LC_ALL=x` answers with `LC_ALL=x` last, while `env COLUMNS=99`
        // keeps `COLUMNS` where it stood)
        assert_eq!(printed(&["env", "-u", "A", "A=9"]), ["B=2", "C=3", "A=9"]);
        assert_eq!(printed(&["env", "-i", "-u", "A", "A=9"]), ["A=9"]);
        // an unset of a name nothing has changes nothing: measured `env -u NOPE` prints the
        // environment and exits 0. A name `unsetenv` *refuses* is a different answer — see
        // `args`' `an_invalid_unset_name_is_fatal_and_-i_skips_the_unsets`.
        assert_eq!(
            printed(&["env", "-u", "NOPE", "-u", "ALSO-NOPE"]),
            ["A=1", "B=2", "C=3"]
        );
    }

    /// `putenv` replaces an entry where it stands and appends a new one at the end: the
    /// order the names were given, not a sorted one (measured).
    #[test]
    fn an_assignment_replaces_in_place_and_appends_new_names() {
        assert_eq!(printed(&["env", "-i", "A=1", "A=2"]), ["A=2"]);
        assert_eq!(
            printed(&["env", "-i", "A=1", "Z=2", "B=3"]),
            ["A=1", "Z=2", "B=3"]
        );
        assert_eq!(
            printed(&["env", "B=9", "Z=0"]),
            ["A=1", "B=9", "C=3", "Z=0"]
        );
        // an empty name and an empty value are entries like any other (measured: `env -i =a`)
        assert_eq!(printed(&["env", "-i", "=a"]), ["=a"]);
        assert_eq!(printed(&["env", "-i", "A="]), ["A="]);
    }

    /// `-0` changes the separator only, which `print_env` applies to this same list.
    #[test]
    fn the_null_separator_selects_the_same_entries() {
        assert_eq!(printed(&["env", "-0"]), printed(&["env"]));
    }

    /// GNU's hint line belongs to `ENOENT` and to a name with white space in it (spec card
    /// §7 pitfall 2); `exec_failed` reads the same condition on the name's bytes.
    #[test]
    fn the_shebang_hint_follows_the_references_condition() {
        // every one of these is a name the reference reported the hint for (measured)
        for name in ["a b", "a\tb", "a\nb", "a\u{b}b", "a\u{c}b", "a\rb"] {
            assert!(name_has_space(OsStr::new(name)), "{name:?}");
        }
        for name in ["ab", "", "a-b", "\u{a0}"] {
            assert!(!name_has_space(OsStr::new(name)), "{name:?}");
        }
    }

    // A command killed by a signal reaches us as `128 + signal` now: api-0.62's `run_with`
    // maps it, as the reference's `exec` would. The core proves that
    // (`run_with_ends_with_the_child_and_reports_signals`); the golden case `env-signal`
    // shows it through `env`.
}
