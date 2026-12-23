use std::path::Path;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{SetTime, WriteHandle};

use crate::args::TouchArgs;

// This is GNU's per-file work, `touch.c:120-208`, not upstream's structure (see
// UPSTREAM.md): the reference opens the operand `O_WRONLY|O_CREAT|O_NONBLOCK|O_NOCTTY`
// through `fd_reopen` (`lib/fd-reopen.c:31-44`), then sets the times through that
// descriptor when there is one and by path when there is not, and the two errnos
// together decide which of its two diagnostics is printed.

/// The errno numbers of the branch at `touch.c:177-201`, as the reference's system has
/// them (asm-generic/errno.h on Linux).
const ENOENT: i32 = 2;
const EBADF: i32 = 9;
const EISDIR: i32 = 21;
const EINVAL: i32 = 22;

/// `CH_ATIME`/`CH_MTIME` (`touch.c:27-28`), as `args::parse` left them.
const CH_ATIME: u8 = 1;
const CH_MTIME: u8 = 2;

pub fn run(a: &TouchArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // The run's zone, as the core reads it (api-0.92): `TZ` the way glibc does — a zone
    // file under `TZDIR`, a POSIX string with rules, `/etc/localtime` when `TZ` is unset.
    // GNU's `mktime`/`localtime` see the same thing (`get_date`'s zone and posixtime's
    // `mktime` both go through libc).
    let tz = ctx.tz();
    // The clock of the run is the one reading `parse()` took (`TouchArgs::now`,
    // api-0.95), not a second reading here. The reference reads its clock once for the same
    // questions this run answers: in the `main` that ran the option loop — where `-t`'s
    // `posixtime` took the current year from the clock, `touch.c:310-314`,
    // `lib/posixtm.c:71-79` — the `-d` branch takes
    // `struct timespec now = current_timespec ()` and uses that one value as the base a
    // relative date is read against (`touch.c:366-368`) and as the value a result is
    // compared against to recognise `-d now` (`:369-386`), before the operand is counted
    // (`:428-431`). Reading it twice would let a run that crossed a second's edge between
    // the two answer one instant in the loop and write another.
    let now = a.now;
    // `touch.c:455-458`: no `-a` and no `-m` means both.
    let change = if a.change == 0 {
        CH_ATIME | CH_MTIME
    } else {
        a.change
    };

    // The two times handed to every operand, and the operands left to touch: the
    // reference works all of this out before the first file (`touch.c:441-549`), and a
    // diagnostic there -- a failed `-r` stat, an unparseable `-d`, an impossible `-t` --
    // stops the run before any file is touched.
    let (at, mt, operands) = match run_times(a, ctx, io, tz, now, change) {
        None => return Ok(io.status()),
        Some(t) => t,
    };

    for op in operands {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        touch_one(a, ctx, io, at, mt, Path::new(&op));
    }
    Ok(io.status())
}

/// `run_times`: the two `SetTime`s `run()` asks for on every operand, and the operand
/// list as it stands after the obsolete first-operand form may have taken one. `None`
/// means a diagnostic was reported and the run stops with that status.
///
/// The three parts are the reference's, in its order: the time source
/// (`touch.c:441-524`), the obsolete `MMDDhhmm[YY]` operand (`:531-549`) and the
/// `-a`/`-m` mask (`:138-148`, `:421-426`). Taking them apart is what makes the pair
/// testable: the difference between `SetTime::Now` and an explicit instant shows in
/// an exit status only for a file the caller may write but does not own, and the harness
/// cannot run the applet as uid 65534 (a golden runs as the calling user). The measured
/// outcomes of that case are recorded in NOTES.md.
fn run_times(
    a: &TouchArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    tz: Tz,
    now: gnu::Timestamp,
    change: u8,
) -> Option<(SetTime, SetTime, Vec<OsString>)> {
    let src = resolve_times(a, ctx, io, tz, now, change)?;
    let mut at_val = src.at;
    let mut mt_val = src.mt;
    // GNU's `date_set` (`touch.c:262`): whether a time source was given. It decides
    // whether the obsolete first operand is considered (`:392-393`), and `-d now` with
    // the refinement in `resolve_times` clears it — measured: `_POSIX2_VERSION=199209
    // touch -d now 01011200 f` takes the obsolete form and prints its warning.
    let dated = src.dated;

    // The obsolete `MMDDhhmm[YY]` first operand (`touch.c:531-549`): only with no time
    // source, two or more operands, and `posix2_version () < 200112`.
    let mut operands = a.operands.to_vec();
    if !dated && operands.len() >= 2 && posix2_version(ctx) < 200112 {
        let first = Path::new(&operands[0]);
        match obsolete_time(first, tz, now) {
            None => {}
            Some(ts) => {
                at_val = Val::At(ts);
                mt_val = Val::At(ts);
                // GNU's `date_set = true` (`touch.c:400`) has no further reader here:
                // what its `if (!date_set)` at `:420-426` would have changed — asking for
                // "now" instead — is carried in `Val::Now` by `resolve_times`, and these
                // two values say otherwise.
                if ctx.env("POSIXLY_CORRECT").is_none() {
                    // `touch.c:535-545`: the warning names the operand and the `-t`
                    // spelling of the same instant. GNU's `warning` fails nothing —
                    // measured in the reference container: `_POSIX2_VERSION=199209 touch
                    // 01011200 f` prints it and exits 0 — so this is *not* `err_record`,
                    // whose status would be 1: the line goes to the err port directly,
                    // as chown's warning does (`applets/chown/src/run.rs:708-717`).
                    let line = format!(
                        "{name}: {msg}",
                        name = crate::Touch::META.name,
                        msg = obsolete_warning(&operands[0], ts, tz),
                    );
                    let _ = io.err().line(line.as_bytes());
                }
                operands.remove(0);
            }
        }
    }

    // `touch.c:138-148` and `:421-426`: only the times `-a`/`-m` asked for; the other is
    // `UTIME_OMIT` (`SetTime::Keep`), and the one asked for is `UTIME_NOW` when the run
    // has no time source. `SetTime` is what `AuthFs::set_times_to` takes (api-0.91).
    let at = if change & CH_ATIME != 0 {
        set_time(at_val)
    } else {
        SetTime::Keep
    };
    let mt = if change & CH_MTIME != 0 {
        set_time(mt_val)
    } else {
        SetTime::Keep
    };
    Some((at, mt, operands))
}

/// One of the run's two times before the `-a`/`-m` mask: GNU's `newtime[i]`, together
/// with its `amtime_now` flag (`touch.c:67`) spelled out as a variant. `Now` is the
/// *system's* clock, which is what GNU asks for by passing NULL (`touch.c:150-155`) or
/// `UTIME_NOW` (`touch.c:425`); an explicit instant, even `ctx.now()`, is refused on a
/// file the caller may write but does not own (spec card §7 pitfall 1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Val {
    /// `amtime_now` / `UTIME_NOW`: the system's current time.
    Now,
    /// An instant, from `-t`, `-r` or `-d`. Seconds and nanoseconds, as GNU's `struct
    /// timespec` is: reducing through i64 nanoseconds would stop in 2262, and the
    /// reference reaches any year `time_t` holds (measured `-t 999912312359`: exit 0).
    At(gnu::Timestamp),
}

/// `Times`: the two values and GNU's `date_set` (`touch.c:262`), which the obsolete
/// first-operand form reads (`:392-393`).
struct Times {
    at: Val,
    mt: Val,
    dated: bool,
}

/// The `SetTime` for one of the values, as `AuthFs::set_times_to` wants it (api-0.91).
fn set_time(v: Val) -> SetTime {
    match v {
        Val::Now => SetTime::Now,
        Val::At(ts) => SetTime::At {
            secs: ts.secs,
            nanos: ts.nanos,
        },
    }
}

// ---------------------------------------------------------------------------------------
// The times of the run (`touch.c:441-524`)
// ---------------------------------------------------------------------------------------

/// The times GNU would pass as `newtime`, before the mask. `None` means a diagnostic
/// was reported and the run stops with its status -- the reference's `error
/// (EXIT_FAILURE, …)` at `touch.c:446` (failed reference stat) or `touch.c:112-114`
/// (an unparseable `-d` string).
fn resolve_times(
    a: &TouchArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    tz: Tz,
    now: gnu::Timestamp,
    change: u8,
) -> Option<Times> {
    // `-t` (`touch.c:309-318`): both times are the instant the stamp denotes. The grammar
    // and the calendar, the year from the clock included, were refused by `parse()` inside
    // the option loop; the instant is built here, from the same clock reading (`now`).
    if let Some(stamp) = &a.stamp {
        match stamp.resolve(now, tz) {
            None => {
                io.err_record(ErrRecord::new(
                    crate::Touch::META.name,
                    crate::args::invalid_date_msg(&stamp.word()),
                ));
                return None;
            }
            Some(ts) => {
                return Some(Times {
                    at: Val::At(ts),
                    mt: Val::At(ts),
                    dated: true,
                });
            }
        }
    }

    // `-r` (`touch.c:445-452`): the reference is stat'ed before anything else is read
    // for; with `-h` the link itself (`lstat`, `touch.c:447`).
    if let Some(r) = &a.reference {
        let m = match ctx.fs().metadata(Path::new(r), !a.no_deref) {
            Err(e) => {
                // `error (EXIT_FAILURE, errno, "failed to get attributes of %s", quoteaf …)`.
                report(io, "failed to get attributes of", Path::new(r), &e);
                return None;
            }
            Ok(m) => m,
        };
        let at0 = gnu::Timestamp::from_nanos(m.atime.unwrap_or(now.secs * 1_000_000_000));
        let mt0 = gnu::Timestamp::from_nanos(m.mtime.unwrap_or(now.secs * 1_000_000_000));
        // `-d` with `-r` (`touch.c:455-463`): each of the two is re-read *against the
        // reference's own value*, which is what makes `-d '+5 days' -r ref` mean five days
        // after the reference.
        if let Some(d) = &a.date {
            let at1 = match date_ts(d, at0, tz) {
                Some(ts) => ts,
                None => {
                    io.err_record(ErrRecord::new(
                        crate::Touch::META.name,
                        crate::args::invalid_date_msg(d),
                    ));
                    return None;
                }
            };
            let mt1 = match date_ts(d, mt0, tz) {
                Some(ts) => ts,
                None => {
                    io.err_record(ErrRecord::new(
                        crate::Touch::META.name,
                        crate::args::invalid_date_msg(d),
                    ));
                    return None;
                }
            };
            return Some(Times {
                at: Val::At(at1),
                mt: Val::At(mt1),
                dated: true,
            });
        }
        return Some(Times {
            at: Val::At(at0),
            mt: Val::At(mt0),
            dated: true,
        });
    }

    // `-d` alone (`touch.c:363-386`): both times are the date, read against the run's
    // clock — the reading `parse()` made (`TouchArgs::now`), which is what lets the `-d now`
    // comparison below agree with the check the loop already did. With no `-a`/`-m`, `-d now` is treated as if `-d` were absent
    // (`touch.c:370-386`, quoted in full below), which is what makes `touch -d now`
    // succeed on a file the caller may write but does not own.
    if let Some(d) = &a.date {
        match date_ts(d, now, tz) {
            None => {
                io.err_record(ErrRecord::new(
                    crate::Touch::META.name,
                    crate::args::invalid_date_msg(d),
                ));
                return None;
            }
            Some(ts) => {
                // `touch.c:369-386`: "If neither -a nor -m is specified, treat \"-d now\"
                // as if it were absent; this lets \"touch\" succeed more often in the
                // presence of restrictive permissions." The reference compares the parsed
                // value with the clock it passed as the base, and re-parses against a
                // base one second away to be sure the string really is "now" and not a
                // date that happens to name this instant. `change` is already the
                // default of `touch.c:333-334`, so `change == BOTH` is its test.
                if change == (CH_ATIME | CH_MTIME) && ts == now {
                    let notnow = gnu::Timestamp {
                        secs: now.secs ^ 1,
                        nanos: now.nanos,
                    };
                    if date_ts(d, notnow, tz) == Some(notnow) {
                        return Some(Times {
                            at: Val::Now,
                            mt: Val::Now,
                            dated: false,
                        });
                    }
                }
                return Some(Times {
                    at: Val::At(ts),
                    mt: Val::At(ts),
                    dated: true,
                });
            }
        }
    }

    // Spec card section 7, pitfall 1 (`touch.c:421-426` with no time source): "now" is
    // the system's, not the run's clock. With both times to change the reference sets
    // `amtime_now` and passes NULL to `futimens` (`touch.c:150-155`), which needs only
    // write permission on a file of another owner; with `-a` or `-m` alone it passes
    // `UTIME_NOW` for that one and `UTIME_OMIT` for the other, which the kernel still
    // refuses there (measured as uid 65534: `touch -a w` on a root-owned file of mode
    // 666 gives `Operation not permitted`). The run's clock (`TouchArgs::now`) stays the
    // clock for the times the applet *computes* (`-d '+1 day'`, a `-t` with no year, the reference's own
    // times); the two differ only where the caller is not the owner — measured in the
    // reference container: as uid 65534 `touch w` on a root-owned file of mode 666
    // succeeds and sets both times to the system's, while an explicit instant is
    // `Operation not permitted`.
    Some(Times {
        at: Val::Now,
        mt: Val::Now,
        dated: false,
    })
}

/// `_POSIX2_VERSION` as `lib/posixver.c:35-46` reads it: a number when the variable
/// holds one, else the build's default. The default of the pinned reference build is
/// at least 200112 -- measured: `touch 01011200 f` touches **both** files -- so the
/// obsolete form is inert there, and is reachable only through the environment
/// (`_POSIX2_VERSION=199209`, which the upstream tests and the port set).
fn posix2_version(ctx: &RunCtx) -> i64 {
    match ctx.env("_POSIX2_VERSION") {
        None => 200809,
        Some(v) => match v.to_str() {
            None => 200809,
            Some(s) => {
                if s.is_empty() || !s.as_bytes().iter().all(|c| c.is_ascii_digit()) {
                    return 200809;
                }
                s.parse().unwrap_or(200809)
            }
        },
    }
}

// ---------------------------------------------------------------------------------------
// One operand: `touch.c:120-208`
// ---------------------------------------------------------------------------------------

/// Touches one file the way `touch (FILE)` does, and reports what it reports. The
/// return value is only whether this operand succeeded: the run's status is the
/// `StageIo`'s (`err_record` sets it, 04 section 4), and GNU continues with the next
/// operand after an error (`touch.c:547`, `ok &= touch (argv[optind])`).
fn touch_one(a: &TouchArgs, ctx: &RunCtx, io: &mut StageIo, at: SetTime, mt: SetTime, file: &Path) {
    // `touch.c:127-136`: with `-c` or `-h` there is no open, and an operand of `-` is
    // standard output rather than a file called `-`.
    if is_stdout(file) {
        touch_stdout(a, ctx, io, at, mt, file);
        return;
    }
    // `touch.c:129-136`: with `-c` or `-h` there is no open at all. The open is the
    // reference's `fd_reopen (STDIN_FILENO, file, O_WRONLY | O_CREAT | O_NONBLOCK
    // | O_NOCTTY, MODE_RW_UGO)`; the core's `AuthFs::open_write` has no `O_NONBLOCK`
    // (04 section 4), so a FIFO or a socket is not opened at all -- see
    // `opens_without_blocking`.
    let mut opened: Option<WriteHandle> = None;
    let mut open_err: Option<std::io::Error> = None;
    if !a.no_create && !a.no_deref && opens_without_blocking(ctx, file) {
        match ctx.fs().open_write(
            file,
            WriteOpts {
                create: true,
                append: false,
                truncate: false,
                exclusive: false,
                mode: None,
            },
        ) {
            Ok(h) => opened = Some(h),
            Err(e) => open_err = Some(e),
        }
    }

    // `touch.c:157-160`: the times go to the descriptor the open produced when there is
    // one (api-0.79's `WriteHandle::set_times_to`, the `futimens` of the open file, which
    // is the file that was created), and otherwise by path (`utimensat`, with
    // `AT_SYMLINK_NOFOLLOW` for `-h`: `touch.c:158`).
    let ut: Option<std::io::Error> = match opened {
        Some(h) => error_of(h.set_times_to(at, mt)),
        None => error_of(ctx.fs().set_times_to(file, at, mt, !a.no_deref)),
    };

    match ut {
        None => {}
        Some(err) => {
            // `touch.c:184-188`: an open error is reported instead, except when it is `EISDIR`
            // or an `EINVAL` for a directory (the reference's comment about Solaris `fts`).
            if let Some(oe) = &open_err {
                // `touch.c:184-188`: an open error is reported instead, except when it is
                // `EISDIR`, or an `EINVAL` for a name that is a directory.
                if !is_eisdir(oe) && !is_einval_directory(ctx, oe, file) {
                    report(io, "cannot touch", file, oe);
                    return;
                }
            }
            if a.no_create && is_enoent(&err) {
                // `touch.c:198`: `-c` with a file that is not there is silence, not an error
                // (spec card section 7, pitfall 3).
                return;
            }
            report(io, "setting times of", file, &err);
        }
    }
}

/// The operand `-` means the file associated with standard output (`touch.c:127-128`,
/// `:157`, `:170-175`). The core has no `futimens` on a stage's output port -- see
/// CONTRACT_REQUEST.md, section 1 -- so:
///
/// * when the stage's output **is** an OS file (`Output::target_meta`, 04 section 4),
///   its platform path is set through `AuthFs::set_times_to`, which is what upstream's
///   `pathbuf_from_stdout` does (`src/uu/touch/src/touch.rs:82-88`);
/// * when it is a pipe or a gvnix port, GNU's `futimens` succeeds and nothing is
///   observable -- measured: `touch -` with stdout a pipe exits 0 -- so nothing is done.
fn touch_stdout(
    a: &TouchArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    at: SetTime,
    mt: SetTime,
    file: &Path,
) {
    if io.out().target_meta().is_some() {
        match crate::platform::stdout_path() {
            None => {
                io.err_record(ErrRecord::new(
                    crate::Touch::META.name,
                    crate::platform::no_stdout_msg(),
                ));
            }
            Some(p) => {
                match error_of(ctx.fs().set_times_to(&p, at, mt, true)) {
                    None => {}
                    Some(e) => {
                        // `touch.c:172-174`: `touch -c - >&-` is not diagnosed.
                        if a.no_create && is_ebadf(&e) {
                            return;
                        }
                        report(io, "setting times of", file, &e);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// The obsolete `MMDDhhmm[YY]` operand (`touch.c:531-549`)
// ---------------------------------------------------------------------------------------

/// The instant the first operand denotes in the obsolete form, when it does:
/// `PDS_TRAILING_YEAR | PDS_PRE_2000` (`lib/posixtm.c:83-161` with those bits) reads
/// `MMDDhhmm`, or `MMDDhhmmYY` with `YY` in 69..99 (`:59-66` refuses anything lower
/// once `PDS_PRE_2000` is set), and no year means the run's current one (`:69-78`).
/// The 8- and 10-digit spellings are turned into the leading-year spelling the same
/// function then reads.
fn obsolete_time(file: &Path, tz: Tz, now: gnu::Timestamp) -> Option<gnu::Timestamp> {
    let b = file.as_os_str().as_encoded_bytes();
    if b.contains(&b'.') || (b.len() != 8 && b.len() != 10) {
        return None;
    }
    let year: i64 = if b.len() == 8 {
        current_year(now, tz)
    } else {
        let yy = (b[8] - b'0') * 10 + (b[9] - b'0');
        if yy < 69 {
            return None;
        }
        1900 + i64::from(yy)
    };
    let digits = String::from_utf8_lossy(&b[..8]).into_owned(); // lint: allow(lossy) ASCII digits
    let text = format!("{year:04}{digits}");
    match crate::args::parse_stamp(text.as_bytes()) {
        None => None,
        Some(s) => s.resolve(now, tz),
    }
}

/// `warning: 'touch %s' is obsolete; use 'touch -t %04ld%02d%02d%02d%02d.%02d'`
/// (`touch.c:535-545`): the operand as typed, and the same instant in the `-t` spelling,
/// broken down in the run's zone as `localtime` does.
fn obsolete_warning(operand: &OsString, ts: gnu::Timestamp, tz: Tz) -> String {
    format!(
        "warning: 'touch {op}' is obsolete; use 'touch -t {stamp}'",
        op = operand.to_string_lossy(), // lint: allow(lossy) the operand, in a warning
        stamp = gnu::format_gnu_time_ts("%Y%m%d%H%M.%S", ts, tz),
    )
}

// ---------------------------------------------------------------------------------------
// The rest: reporting, and the small predicates of the reference's branches
// ---------------------------------------------------------------------------------------

/// GNU's `error (0, errno, _(fmt), quoteaf (file))` (`touch.c:194`, `:200`,
/// `:446`): a file name quoted as `quoteaf` always-quotes it (measured:
/// `touch: setting times of 'dl': No such file or directory`), and the system's
/// strerror. The record carries the path and the errno (`ErrRecordExt::io`, 04
/// section 8), so `--err_<Port>` can route on `errno = 'ENOENT'` (G8).
fn report(io: &mut StageIo, what: &str, file: &Path, e: &std::io::Error) {
    io.err_record(
        ErrRecord::new(
            crate::Touch::META.name,
            format!(
                "{what} {name}: {why}",
                name = quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways),
                why = error_text(e),
            ),
        )
        .path(file)
        .io(e),
    );
}

/// The os error of `e`, as one of the numbers the reference compares (`touch.c:186-198`).
fn errno_of(e: &std::io::Error) -> Option<i32> {
    e.raw_os_error()
}

fn is_eisdir(e: &std::io::Error) -> bool {
    errno_of(e) == Some(EISDIR)
}

fn is_enoent(e: &std::io::Error) -> bool {
    errno_of(e) == Some(ENOENT)
}

fn is_ebadf(e: &std::io::Error) -> bool {
    errno_of(e) == Some(EBADF)
}

/// `touch.c:186-188`: an `EINVAL` from the open is only real when the name is not a
/// directory ("on Solaris 10 ... opening a directory like `.` fails with EINVAL").
fn is_einval_directory(ctx: &RunCtx, e: &std::io::Error, file: &Path) -> bool {
    if errno_of(e) != Some(EINVAL) {
        return false;
    }
    match ctx.fs().metadata(file, true) {
        Ok(m) => m.kind == FileKind::Dir,
        Err(_) => false,
    }
}

/// `error_of (r)`: the error of a failed call, when there is one.
fn error_of(r: Result<(), std::io::Error>) -> Option<std::io::Error> {
    r.err()
}

/// Whether opening the operand can block. The reference asks for `O_NONBLOCK`
/// (`touch.c:132-133`), which a FIFO with no reader answers with `ENXIO`; the core's
/// `AuthFs::open_write` (04 section 4) has no such flag, so a FIFO or a socket is set
/// by path instead -- `utimensat` never opens the file and so never blocks, which is
/// upstream's documented reason too (`src/uu/touch/src/touch.rs:141-146`).
fn opens_without_blocking(ctx: &RunCtx, file: &Path) -> bool {
    match ctx.fs().metadata(file, true) {
        // Not there: the create-open is what makes the file (spec card section 1).
        Err(_) => true,
        Ok(m) => !matches!(m.kind, FileKind::Fifo | FileKind::Socket),
    }
}

/// `-d STRING` against a base instant: the core's gnulib port (04 section 4). Bytes that
/// are not text are refused, as the reference's parser is: measured
/// `touch -d "$(printf 'a\377b')" f` → `invalid date format ‘a\377b’`.
///
/// `parse_gnu_date_zoned` is the full parser (api-0.92): it takes the run's zone for a
/// date written without one, a zone named inside the string (`TZ="Asia/Kolkata" 2026-01-02
/// 09:00`), and the local zone's own abbreviations (`2026-11-01 01:30 EST` in New York
/// picks the *second* 01:30), and it refuses a time in a DST gap — all of which GNU's
/// `date_relative` does through the same gnulib code. `parse_gnu_date_ts` is not enough:
/// it refuses a `TZ="…"` prefix (its own test pins that).
///
/// The result stays a second-and-nanosecond pair. `date_relative` hands back a `struct
/// timespec` (`touch.c:108-115`), and the far forms only work if nothing between here
/// and `set_times_to` squeezes it through i64 nanoseconds: measured
/// `touch -d @999999999999999999 f` and `touch -d '@9223372036854775807' f` both exit 0
/// in the reference container, the file system clamping them (NOTES.md).
fn date_ts(d: &[u8], base: gnu::Timestamp, tz: Tz) -> Option<gnu::Timestamp> {
    let text = std::str::from_utf8(d).ok()?;
    // Any refusal the core reports — its `Invalid`, an arithmetic `Overflow`, a time in a
    // DST gap — is the same refusal in the reference (`touch.c:112-114`).
    gnu::parse_gnu_date_zoned(text, base, tz).ok()
}

/// The current local year, as `year ()` takes it from `localtime` (`lib/posixtm.c:69-78`).
fn current_year(now: gnu::Timestamp, tz: Tz) -> i64 {
    gnu::format_gnu_time_ts("%Y", now, tz)
        .parse()
        .ok()
        .unwrap_or(1970)
}

/// `touch.c:127`: the operand `-` is the file associated with standard output, not a
/// file named `-` (the card's section 5 leaves it out of the path resources for this
/// reason; see `touch_stdout` below).
fn is_stdout(file: &Path) -> bool {
    file.as_os_str().eq("-")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gvnix_applet_api::Registration;
    use gvnix_applet_api::getopt::OptTable;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    // The reference's bytes are asserted here in the same shape the goldens use:
    // `<prog>: <message>: <strerror>\n`, with the file name quoted as `quoteaf` always
    // quotes it (`touch.c:194`, `:200`, `:446`); every one of them is measured with
    // `cargo xtask gnu-run touch -- …` and is identical to tests/golden/{text,errors}.yaml.

    /// The clock the tests pin, as the golden harness does (`exec.TEST_NOW`, 2026-01-01
    /// T00:00:00Z): `run()` must never read the wall clock (04 §7), and spec card §7
    /// pitfall 1 says the time `touch` writes with no option comes from `ctx.now()`.
    pub(crate) const NOW_NS: i64 = 1_767_225_600_000_000_000;

    /// `2020-01-02 15:30:00 UTC`: the instant `-t 202001021530` denotes, and what
    /// `cargo xtask gnu-run touch -- -t 202001021530.45 g` reports in the reference
    /// container (1577979045 — the container is in UTC, see NOTES.md).
    const STAMP_NS: i64 = 1_577_979_000_000_000_000;
    /// An old time to pin a file with, for the `-a`/`-m`/`-r` cases: 2000-01-01.
    const OLD_NS: i64 = 946_684_800_000_000_000;
    /// `-t 01021530` against the clock above: the year comes from the run
    /// (`lib/posixtm.c:69-78`) and the zone is UTC, because an in-process test names no
    /// `TZ` and the core gives such a test UTC, never the host's zone (api-0.92).
    const FROM_CLOCK_NS: i64 = 1_767_367_800_000_000_000;
    /// `2026-01-01 12:00:00 UTC`: the obsolete first operand `01011200` of
    /// `touch.c:531-549` read against the same clock.
    const OBSOLETE_NS: i64 = 1_767_268_800_000_000_000;
    const DAY_NS: i64 = 86_400_000_000_000;

    /// A scratch tree named with the process id and taken down by `Drop` whatever the
    /// test does (08 §4 step 9.8: the gate prints `note: tests left N entries in TMPDIR`,
    /// and `touch` must not be named there). The shape is copied from
    /// `applets/rm/src/run.rs:1128-1170`, including the chmod first: a test below makes a
    /// `0o500` directory, which `remove_dir_all` cannot walk through.
    pub(crate) struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            chmod_r(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Opens up a scratch tree before it is taken down, parents first.
    fn chmod_r(d: &Path) {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(e.path());
                    } else {
                        let _ =
                            std::fs::set_permissions(e.path(), PermissionsExt::from_mode(0o700));
                    }
                }
            }
        }
    }

    pub(crate) fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!(
            "gvnix-touch-run-{pid}-{name}",
            pid = std::process::id(),
            name = name
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        Scratch(d)
    }

    /// The clock a test that calls `args::parse` **directly** gives it, as an instant the
    /// stage environment can name: `NOW_NS`. Outside a dispatcher run `ParseCtx::now()`
    /// reads `GVNIX_TEST_NOW` (api-0.95), so this is how such a test pins it. A test that
    /// goes through `applet.main` needs nothing of the kind: `main` wraps the parse half in
    /// `ClockScope::set(ctx.now())` (`registry.rs:472-487`), which is what makes the two
    /// halves of a real run share one clock — see
    /// `one_clock_reading_for_the_check_and_the_store`, which asks them apart on purpose.
    const TEST_NOW: &str = "2026-01-01T00:00:00Z";

    /// A stage context whose working directory is `d`, the way the dispatcher builds one
    /// (`testing::run` calls the same constructor with `"."`, api-0.6). The second argument
    /// is the stage environment, which is how `TZ`, `_POSIX2_VERSION` and
    /// `POSIXLY_CORRECT` are reached: `run()` reads all three through `ctx.env` (04 §3).
    fn ctx_at(d: impl AsRef<Path>) -> RunCtx {
        ctx_with(d.as_ref().to_path_buf(), Vec::new())
    }

    fn ctx_with(d: PathBuf, env: Vec<(&str, &str)>) -> RunCtx {
        // The codeset of the run decides how a name is quoted in a message (04 §8, api-0.71).
        // `testing::run` gives a stage `LC_ALL=C.UTF-8` when the test sets no locale, and so
        // does the golden harness; these runs ask for the same, so the bytes asserted below
        // are the bytes the goldens recorded from GNU. The clock needs nothing here: these
        // runs go through `applet.main`, which pins the parse half to `ctx.now()` (see
        // `TEST_NOW`).
        let mut full: Vec<(&str, &str)> = [("LC_ALL", "C.UTF-8")].to_vec();
        full.extend(env);
        RunCtx::new(
            d,
            full.iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect(),
            NOW_NS,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    /// The same with the stage already cancelled (G7.5: `run()` asks once per operand).
    fn ctx_cancelled(d: impl AsRef<Path>) -> RunCtx {
        RunCtx::new(
            d.as_ref().to_path_buf(),
            std::collections::BTreeMap::new(),
            NOW_NS,
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
        )
    }

    /// A shared byte sink, like the one `gvnix_applet_api::testing` builds (a stage's
    /// output must be `'static`, so a local `Vec` cannot be borrowed into it).
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("not poisoned").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Runs the applet in `d` exactly as the dispatcher does — the same `main` a stage
    /// gets (04 §2: `main` parses, describes and runs, and turns a `UsageError` into the
    /// text and the exit code) — and returns the exit status and both streams as text.
    /// The arguments are bytes: `testing::run` takes `&str` and runs in the process's own
    /// directory, and half of what `touch` has to get right is names that are not text
    /// (08 §4 step 9.3).
    pub(crate) fn run_in(
        d: impl AsRef<Path>,
        argv: Vec<OsString>,
        env: Vec<(&str, &str)>,
    ) -> (u8, String, String) {
        let applet = Registration::new::<crate::Touch>().applet();
        let mut full: Vec<OsString> = vec![OsString::from("touch")];
        full.extend(argv.iter().cloned());
        let out = Buf(Arc::new(std::sync::Mutex::new(Vec::new())));
        let err = Buf(Arc::new(std::sync::Mutex::new(Vec::new())));
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = ctx_with(d.as_ref().to_path_buf(), env);
        let code = applet.main(full, &mut ctx, &mut io);
        drop(io);
        let take = |b: &Buf| -> String {
            String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned()
        };
        (code, take(&out), take(&err))
    }

    /// [`run_in`] with text arguments, which is how most of the cases below read.
    fn in_dir(d: impl AsRef<Path>, argv: Vec<&str>) -> (u8, String, String) {
        run_in(&d, argv.iter().map(OsString::from).collect(), Vec::new())
    }

    /// The times of a regular file, as nanoseconds since the epoch (`FileMeta.atime`/
    /// `mtime` are ns, `gvnix-sys/src/lib.rs:84`): what the ported upstream tests compare
    /// (`lib/sys-stat-name2.c:86-87` gives the same two fields).
    fn times(ctx: &RunCtx, d: impl AsRef<Path>, name: &str) -> Vec<i64> {
        let p = d.as_ref().join(name);
        let m = ctx.fs().metadata(&p, true).expect("stat");
        vec![m.atime.unwrap(), m.mtime.unwrap()]
    }

    /// The same for a symlink itself, not what it points at (`follow = false` is
    /// `AT_SYMLINK_NOFOLLOW`, 04 §9: "a link is touched as a link").
    fn ltimes(ctx: &RunCtx, d: impl AsRef<Path>, name: &str) -> Vec<i64> {
        let p = d.as_ref().join(name);
        let m = ctx.fs().metadata(&p, false).expect("stat");
        vec![m.atime.unwrap(), m.mtime.unwrap()]
    }

    /// Puts a known pair of times on a file before a run, through the same authorized
    /// call `run()` makes (`AuthFs::set_times`), so a test never depends on the clock
    /// of the machine it runs on.
    fn pin(d: impl AsRef<Path>, name: &str, ns: i64) {
        let p = d.as_ref().join(name);
        std::fs::write(&p, b"").expect("create");
        ctx_at(&d)
            .fs()
            .set_times(&p, Some(ns), Some(ns), true)
            .expect("pin times");
    }

    /// The two times of a path, as the applet would have to report them.
    pub(crate) fn times_of(d: impl AsRef<Path>, name: &str) -> Vec<i64> {
        let ctx = ctx_at(&d);
        times(&ctx, &d, name)
    }

    /// The system clock in ns. Where GNU asks for "now" the applet does not name an
    /// instant (`SetTime::Now`, api-0.91 — spec card §7 pitfall 1), so what a test can
    /// pin is that the time written is the *system's*; `NOW_NS` is a year from the real
    /// clock, so a run that wrongly passed `ctx.now()` cannot pass these.
    fn sys_now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0)
    }

    /// Reads the clock before and after `f`, then checks that the times of `name` named
    /// by `want` fall in that window — with slack, because the kernel's "now" is the
    /// tick-grained coarse clock (`fs/open.c`'s `current_time` →
    /// `ktime_get_coarse_real_ts64`), which can lag a fine `clock_gettime` read: measured
    /// 1.3 ms here. 5 s of slack is still a year away from `NOW_NS`, which is what these
    /// tests tell apart.
    pub(crate) fn is_now(d: impl AsRef<Path>, name: &str, want: &[usize], f: impl FnOnce()) {
        const SLACK: i64 = 5_000_000_000;
        let lo = sys_now();
        f();
        let hi = sys_now();
        let t = times_of(&d, name);
        for i in want {
            assert!(
                lo - SLACK <= t[*i] && t[*i] <= hi,
                "{name}: time {i} = {} is not the system's now ({lo}..={hi})",
                t[*i]
            );
        }
    }

    // ---------------------------------------------------------------- what `run()` asks for

    /// The pair `run()` hands to `AuthFs::set_times_to` / `WriteHandle::set_times_to`
    /// for these arguments, mask included (`run_times`).
    ///
    /// The rule these cases pin — "now" is the system's, an explicit instant is the
    /// run's — is invisible to a test that owns every file it makes (both succeed), and
    /// shows in an exit status only for another user's file. The harness cannot run the
    /// applet as uid 65534: a golden runs as the calling user, and `xtask` has no
    /// `setpriv` in the case format. So the outcome side is pinned by measurement in
    /// the reference container (NOTES.md, "permissions of another owner") and the request
    /// side here.
    fn asked(d: impl AsRef<Path>, argv: Vec<&str>) -> (SetTime, SetTime) {
        asked_at(&d, argv, &[("GVNIX_TEST_NOW", TEST_NOW)])
    }

    /// The same with the clock the *parse* half reads named explicitly — the argument
    /// `one_clock_reading_for_the_check_and_the_store` uses to make the two halves see
    /// different clocks (`RunCtx::now()` stays `NOW_NS` whatever is written here).
    fn asked_at(d: impl AsRef<Path>, argv: Vec<&str>, env: &[(&str, &str)]) -> (SetTime, SetTime) {
        let a = parse_at(&argv, env);
        let ctx = ctx_at(&d);
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(Buf::default()),
            Box::new(Buf::default()),
        );
        let tz = ctx.tz();
        let now = a.now;
        let change = if a.change == 0 {
            CH_ATIME | CH_MTIME
        } else {
            a.change
        };
        let (at, mt, _) = run_times(&a, &ctx, &mut io, tz, now, change).expect("no diagnostic");
        (at, mt)
    }

    /// `args::parse` on these arguments with the stage environment named: the same two-step
    /// `parse()` needs — clap for the shape, then the replay over the arguments as typed
    /// (`applets/touch/src/args.rs:766-786`) — that `applet.main` does in one call. That
    /// environment decides the clock such a `parse()` reads (`ParseCtx::now()`, api-0.95),
    /// which is what a test asking the two halves of a run apart needs.
    fn parse_at(argv: &[&str], env: &[(&str, &str)]) -> TouchArgs {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let cmd = crate::args::command();
        let (args, cut) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(
                std::iter::once(OsString::from("touch")).chain(args.iter().cloned()),
            )
            .expect("clap");
        crate::args::parse(
            &m,
            &ParseCtx {
                prog: "touch".into(),
                args,
                options_cut: cut,
                env: env
                    .iter()
                    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                    .collect(),
                ..Default::default()
            },
        )
        .expect("parse")
    }

    /// `run()` on arguments already parsed, through the stage context `ctx_at` builds — so a
    /// test can give the two halves of one run different clocks on purpose.
    fn run_args(d: impl AsRef<Path>, a: &TouchArgs) -> u8 {
        let mut ctx = ctx_at(&d);
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(Buf::default()),
            Box::new(Buf::default()),
        );
        crate::run::run(a, &mut ctx, &mut io)
            .map(|s| s.as_u8())
            .unwrap_or(2)
    }

    /// No time source is GNU's `amtime_now`: both times are the system's (`touch.c:421-426`
    /// reaching `:150-155`, where NULL stands for both). With `-a` or `-m` alone it passes
    /// `UTIME_NOW` for the one and `UTIME_OMIT` for the other (`:424-425`). A time source
    /// spells the instant out instead — and that is what the reference's permission branch
    /// turns on: measured as uid 65534 on a root-owned file of mode 666, `touch w` exits 0
    /// with both times set to the system's now, while `touch -d 2000-01-01 w` is
    /// `Operation not permitted`.
    #[test]
    fn the_times_asked_for_name_the_system_for_now() {
        let d = dir("asked");
        pin(&d, "ref", OLD_NS);
        assert_eq!(asked(&d, vec!["f"]), (SetTime::Now, SetTime::Now));
        // `-d now` is the same pair, through `touch.c:369-386`.
        assert_eq!(
            asked(&d, vec!["-d", "now", "f"]),
            (SetTime::Now, SetTime::Now)
        );
        assert_eq!(asked(&d, vec!["-a", "f"]), (SetTime::Now, SetTime::Keep));
        assert_eq!(asked(&d, vec!["-m", "f"]), (SetTime::Keep, SetTime::Now));
        // With a mask `-d now` is not the no-source case: the instant is spelled out, read
        // from the run's clock (`TouchArgs::now`, which these runs pin to `NOW_NS`), which
        // is what the reference cannot do on another owner's writable file.
        assert_eq!(
            asked(&d, vec!["-a", "-d", "now", "f"]),
            (SetTime::at_nanos(NOW_NS), SetTime::Keep)
        );
        // A stamp, a reference and an ordinary date are explicit in both times.
        assert_eq!(
            asked(&d, vec!["-t", "202001021530", "f"]),
            (SetTime::at_nanos(STAMP_NS), SetTime::at_nanos(STAMP_NS))
        );
        assert_eq!(
            asked(&d, vec!["-r", "ref", "f"]),
            (SetTime::at_nanos(OLD_NS), SetTime::at_nanos(OLD_NS))
        );
        // A date that only *happens* to name this instant stays explicit: the reference
        // re-reads it against a base one second away to tell it from `now` (`:378-384`).
        assert_eq!(
            asked(&d, vec!["-d", "@1767225600", "f"]),
            (SetTime::at_nanos(NOW_NS), SetTime::at_nanos(NOW_NS))
        );
    }

    // ---------------------------------------------------------------- one clock per run

    /// One reading of the clock for the whole run, which is what the reference has. Its
    /// option loop validates `-t` — the current year of a year-less stamp included, from the
    /// same call (`lib/posixtm.c:71-79`, `touch.c:310-314`) — and the `-d` branch of the same
    /// `main` then reads the clock once, `struct timespec now = current_timespec ()`, using
    /// that one value as the base of `date_relative` and as the value a result is compared
    /// against to recognise `-d now` (`touch.c:366-386`), before the operand is counted
    /// (`:428-431`). The applet carries the reading in `TouchArgs::now` (`args::parse`), and
    /// `run()` takes it from there, so the check of a value and the instant stored from it
    /// cannot straddle a second's edge.
    ///
    /// These two halves *do* get different clocks: `parse_at` builds a `ParseCtx` whose
    /// environment names `GVNIX_TEST_NOW` five years before the `RunCtx` this test runs with
    /// (`ctx_at`, whose `ctx.now()` stays `NOW_NS`). Going through `applet.main` could not
    /// show anything, since it pins both halves to one clock (see `TEST_NOW`). Everything
    /// below lands at the instant `parse()` read.
    #[test]
    fn one_clock_reading_for_the_check_and_the_store() {
        let d = dir("one-clock");
        // 2020-01-02 15:30 UTC, whose instant is `STAMP_NS` — reached through the clock, not
        // through a word that names it.
        let clock = [("GVNIX_TEST_NOW", "2020-01-02T15:30:00Z")];
        // A year-less stamp takes its year from the clock (`lib/posixtm.c:69-78`), which the
        // loop resolves. Had `run()` asked a clock of its own, the year would be 2026 and the
        // answer `FROM_CLOCK_NS`.
        let a = parse_at(&["-t", "01021530", "a"], &clock);
        assert_eq!(run_args(&d, &a), 0);
        assert_eq!(
            times_of(&d, "a"),
            vec![STAMP_NS, STAMP_NS],
            "2020, the year of the clock `parse()` read"
        );
        // A relative item is read against that same base: `+5 days` of the instant it read.
        // (The arithmetic is pinned against the reference at the run's own clock by
        // `a_date_sets_the_times_or_refuses`; five days from a base five years earlier is
        // the same five days.) Were the date asked at `ctx.now()`, the file would land in
        // 2026.
        let a = parse_at(&["-d", "+5 days", "b"], &clock);
        assert_eq!(run_args(&d, &a), 0);
        assert_eq!(
            times_of(&d, "b"),
            vec![STAMP_NS + 5 * DAY_NS, STAMP_NS + 5 * DAY_NS]
        );
        // `-d now` is the third thing the reading decides: the reference recognises it by
        // comparing the result with that same base (`touch.c:369-386`). Here `now` names the
        // parse side's instant, which is not the run's, so it is spelled out as that
        // instant: the atime below is 2020, and `ctx.now()` would have made it 2026.
        pin(&d, "c", OLD_NS);
        let a = parse_at(&["-a", "-d", "now", "c"], &clock);
        assert_eq!(run_args(&d, &a), 0);
        assert_eq!(times_of(&d, "c"), vec![STAMP_NS, OLD_NS]);
    }

    // ---------------------------------------------------------------- create, and `ctx.now()`

    /// With no time option the file is created empty and both times are the *system's*
    /// now: `SetTime::Now`, as GNU passes NULL (`touch.c:421-426` and its `amtime_now`;
    /// spec card §7 pitfall 1). The create itself sets them, and the applet asks for
    /// "now" rather than naming `ctx.now()`. An existing file keeps its bytes: the
    /// create-open is `O_WRONLY|O_CREAT`, never `O_TRUNC` (`touch.c:132`).
    #[test]
    fn a_missing_file_is_created_with_the_systems_now() {
        let d = dir("create");
        is_now(&d, "f", &[0, 1], || {
            let (c, o, e) = in_dir(&d, vec!["f"]);
            assert_eq!(c, 0, "stderr: {e}");
            assert_eq!(o, "");
            assert_eq!(e, "");
            assert!(
                d.join("f").is_file(),
                "the operand is created empty (card §1)"
            );
        });
        std::fs::write(d.join("f"), b"keep").expect("write");
        assert_eq!(in_dir(&d, vec!["f"]).0, 0);
        assert_eq!(
            std::fs::read(d.join("f")).expect("read"),
            b"keep".to_vec(),
            "not truncated"
        );
    }

    // ---------------------------------------------------------------- -c (card §7 pitfall 3)

    /// `-c` with a name that is not there is silence and exit 0, and nothing is created
    /// (`touch.c:198`, card §7 pitfall 3). With `-c` there is no open at all
    /// (`touch.c:129`), which is also why `-c` through a missing directory says nothing.
    #[test]
    fn c_does_not_create_and_stays_silent() {
        let d = dir("no-create");
        for (args, name) in [
            (vec!["-c", "nope"], "nope"),
            (vec!["-c", "sub/nope"], "sub/nope"),
        ] {
            let (c, _o, e) = in_dir(&d, args);
            assert_eq!(c, 0, "{name}");
            assert_eq!(e, "", "{name}");
            assert!(!d.join(name).exists(), "{name} created something");
        }
        // `-c` on an existing file: it is touched, not created (golden `touch-c-on-existing`).
        std::fs::write(d.join("f"), b"keep").expect("write");
        is_now(&d, "f", &[0, 1], || {
            let (c, _, e) = in_dir(&d, vec!["-c", "f"]);
            assert_eq!(c, 0, "stderr: {e}");
            assert_eq!(e, "");
        });
        assert_eq!(std::fs::read(d.join("f")).expect("read"), b"keep".to_vec());
        // Without `-c` the same name is GNU's "cannot touch" (the open's ENOENT,
        // `touch.c:184-188`): golden `touch-missing-parent`.
        let (c, _, e) = in_dir(&d, vec!["sub/nope"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: cannot touch 'sub/nope': No such file or directory\n"
        );
    }

    // ---------------------------------------------------------------- -a, -m, --time

    /// Only the times the flags ask for are set; the other is `UTIME_OMIT`
    /// (`touch.c:138-148` → a `None` for `ctx.fs().set_times`, 04 §9), and the mask ORs
    /// (spec card §7 pitfall 1).
    #[test]
    fn only_the_times_asked_for_are_changed() {
        let d = dir("at-or-mt");
        pin(&d, "f", OLD_NS);
        assert_eq!(times_of(&d, "f"), vec![OLD_NS, OLD_NS], "the pinned pair");
        // `-a` alone: the access time moves, the modification time does not.
        let (c, _, e) = in_dir(&d, vec!["-a", "-t", "202001021530", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(times_of(&d, "f"), vec![STAMP_NS, OLD_NS], "-a only");
        // `-m` alone: the modification time moves, the access time stays where `-a` left it.
        let (c, _, e) = in_dir(&d, vec!["-m", "-t", "202001021530", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(times_of(&d, "f"), vec![STAMP_NS, STAMP_NS], "-m only");
        // `--time=access` is the same as `-a` (the `argmatch` table, `touch.c:95-104`).
        pin(&d, "f", OLD_NS);
        is_now(&d, "f", &[0], || {
            in_dir(&d, vec!["--time=access", "f"]);
        });
        let t = times_of(&d, "f");
        assert_eq!(t[1], OLD_NS, "--time=access: atime only");
        // Both flags: one bit each, ORed (`touch.c:280`, `:300`).
        pin(&d, "f", OLD_NS);
        in_dir(&d, vec!["-a", "-m", "-t", "202001021530", "f"]);
        assert_eq!(times_of(&d, "f"), vec![STAMP_NS, STAMP_NS], "-a -m: both");
    }

    // ---------------------------------------------------------------- -t (card §7 pitfall 2)

    /// The stamp becomes both times: the 8-, 10- and 12-digit spellings, `[.ss]`, the
    /// leap second, and the two-digit year rule (card §7 pitfall 2).
    #[test]
    fn a_stamp_sets_the_times() {
        let d = dir("stamp");
        for (word, want) in [
            ("202001021530", STAMP_NS),
            ("202001021530.45", STAMP_NS + 45_000_000_000),
            ("2001021530", STAMP_NS),
            ("202001021530.60", STAMP_NS + 60_000_000_000),
            ("01021530", FROM_CLOCK_NS),
        ] {
            let (c, _, e) = in_dir(&d, vec!["-t", word, "f"]);
            assert_eq!(c, 0, "-t {word}: stderr: {e}");
            assert_eq!(times_of(&d, "f"), vec![want, want], "-t {word}");
        }
        // A two-digit year 69 is 1969 (`lib/posixtm.c:48-66`), 68 is 2068.
        let (c, _, e) = in_dir(&d, vec!["-t", "6901010000", "y"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "y"),
            vec![-31_536_000_000_000_000, -31_536_000_000_000_000],
            "1969-01-01 00:00 UTC"
        );
        let (c, _, e) = in_dir(&d, vec!["-t", "6801010000", "z"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "z"),
            vec![3_092_601_600_000_000_000, 3_092_601_600_000_000_000],
            "2068-01-01 00:00 UTC"
        );
    }

    /// A date the *calendar* refuses is not the grammar's business. `posixtime` runs
    /// `mktime` and compares the fields back in the option loop, clock and year included
    /// (`lib/posixtm.c:71-79`, `:168-208`), so `parse()` refuses both the stamps that name
    /// their whole year and the year-less ones — `args.rs`'s
    /// `a_stamp_the_calendar_refuses_is_refused_in_the_loop`. Either way the user sees one
    /// error record with the reference's wording, exit 1, and nothing is touched — golden
    /// `touch-err-stamp-out-of-range`, and for the year-less spellings
    /// `touch-err-stamp-short-no-operand`.
    #[test]
    fn a_stamp_the_calendar_refuses_is_an_error_record() {
        for word in ["202602300000", "202009310000", "201902290000"] {
            let d = dir(&format!("stamp-bad-{word}", word = word));
            let (c, o, e) = in_dir(&d, vec!["-t", word, "f"]);
            assert_eq!(c, 1, "-t {word}");
            assert_eq!(
                e,
                format!("touch: invalid date format ‘{word}’\n", word = word),
                "-t {word}"
            );
            assert!(!d.join("f").exists(), "-t {word} touched a file");
            assert_eq!(o, "");
        }
        // The same for the year-less spellings: the year, and with it the calendar, comes
        // from the stage's clock — 2026 (`NOW_NS`, `GVNIX_TEST_NOW`), which is not a leap
        // year.
        for word in ["02291200", "02301200"] {
            let d = dir(&format!("stamp-bad-short-{word}", word = word));
            let (c, o, e) = in_dir(&d, vec!["-t", word, "f"]);
            assert_eq!(c, 1, "-t {word}");
            assert_eq!(
                e,
                format!("touch: invalid date format ‘{word}’\n", word = word),
                "-t {word}"
            );
            assert!(!d.join("f").exists(), "-t {word} touched a file");
            assert_eq!(o, "");
        }
        // The leap second is accepted and becomes the second after the 59th, and 2020-02-29
        // is a real day (`lib/posixtm.c:196-205`).
        let d = dir("stamp-leap");
        let (c, _, e) = in_dir(&d, vec!["-t", "202002291200.60", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "f"),
            vec![1_582_977_660_000_000_000, 1_582_977_660_000_000_000]
        );
    }

    // ---------------------------------------------------------------- -d

    /// `-d` is the instant the core's gnulib port parses, read against the run's clock
    /// (`touch.c:465-470` through `date_relative`, `touch.c:108-115`); a string it rejects
    /// is the reference's message, exit 1, nothing touched (golden `touch-bad-date`).
    #[test]
    fn a_date_sets_the_times_or_refuses() {
        let d = dir("date");
        for (text, want) in [
            ("@0", 0),
            ("@-1", -1_000_000_000),
            ("2020-01-02T15:30:00", STAMP_NS),
            ("2020-01-02 15:30 +0000", STAMP_NS),
        ] {
            let (c, _, e) = in_dir(&d, vec!["-d", text, "f"]);
            assert_eq!(c, 0, "-d {text}: stderr: {e}");
            assert_eq!(times_of(&d, "f"), vec![want, want], "-d {text}");
        }
        // A relative item is read against the clock: `+5 days` from the pinned `ctx.now()`.
        let (c, _, e) = in_dir(&d, vec!["-d", "+5 days", "g"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "g"),
            vec![NOW_NS + 5 * DAY_NS, NOW_NS + 5 * DAY_NS]
        );
        // docs/etc/cve1.md (Zellic): months are calendar months. Two before the pinned
        // 2026-01-01 is 2025-11-01, 61 days (golden `zellic-touch-two-months-ago`).
        let (c, _, e) = in_dir(&d, vec!["-d", "2 months ago", "m"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "m"),
            vec![NOW_NS - 61 * DAY_NS, NOW_NS - 61 * DAY_NS]
        );
        // `-d now` asks for the system's now, as if `-d` were absent (`touch.c:369-386`):
        // measured as uid 65534, `touch -d now w` on a root-owned file of mode 666 exits
        // 0 where `touch -d 2000-01-01 w` is `Operation not permitted`.
        is_now(&d, "h", &[0, 1], || {
            let (c, _, e) = in_dir(&d, vec!["-d", "now", "h"]);
            assert_eq!(c, 0, "stderr: {e}");
        });
        // With `-a` the same string is a spelled-out instant, taken from the run's clock:
        // only the access time moves, and it lands on `NOW_NS`, a year from the system's.
        let (c, _, e) = in_dir(&d, vec!["-a", "-d", "now", "h"]);
        assert_eq!(c, 0, "stderr: {e}");
        let t = times_of(&d, "h");
        assert_eq!(t[0], NOW_NS, "-a -d now: the run's clock, not the system's");
        // A named zone is the core's `TZ` reading, not the applet's (`ctx.tz()`,
        // api-0.92); the pinned zone files are `TZDIR` (vendor/tzdata/2026f).
        let d2 = dir("date-tz");
        let (c, _, e) = run_in(
            &d2,
            vec![
                OsString::from("-d"),
                OsString::from("2020-01-02 15:30"),
                OsString::from("f"),
            ],
            vec![("TZ", "UTC+01")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        // The POSIX sign is inverted (`TZ=UTC+01` names a zone one hour *behind* UTC, as
        // glibc reads it), so 15:30 there is 16:30 UTC.
        assert_eq!(
            times_of(&d2, "f"),
            vec![STAMP_NS + 3_600_000_000_000, STAMP_NS + 3_600_000_000_000]
        );
        // The reference's refusal (status 1, no Try line, no file).
        let (c, _, e) = in_dir(&d, vec!["-d", "2005-43-21", "no-date"]);
        assert_eq!(c, 1);
        assert_eq!(e, "touch: invalid date format ‘2005-43-21’\n");
        assert!(!d.join("no-date").exists());
    }

    /// `-d` together with `-r` reads the date *against the reference's own times*
    /// (`touch.c:455-463`), which is what makes `-d '+5 days' -r ref` mean five days
    /// after the reference; and the reference's stat comes first, so its failure is what
    /// the user hears (card §5 row 2, golden `touch-d-reference-times`).
    #[test]
    fn a_date_is_read_against_the_reference() {
        let d = dir("date-ref");
        pin(&d, "ref", OLD_NS);
        let (c, _, e) = in_dir(&d, vec!["-d", "+5 days", "-r", "ref", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "f"),
            vec![OLD_NS + 5 * DAY_NS, OLD_NS + 5 * DAY_NS]
        );
        // A bad `-d` with a missing reference: the reference first (`touch.c:445-452`).
        let (c, _, e) = in_dir(&d, vec!["-d", "2005-43-21", "-r", "nosuch", "f"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: failed to get attributes of 'nosuch': No such file or directory\n"
        );
        // With the reference present, the date's own refusal comes next.
        let (c, _, e) = in_dir(&d, vec!["-d", "2005-43-21", "-r", "ref", "f"]);
        assert_eq!(c, 1);
        assert_eq!(e, "touch: invalid date format ‘2005-43-21’\n");
        // A form outside the pilot subset is the applet's own refusal, and it does not wait
        // for the reference: the verdict comes from the lexer, whatever the base
        // (`args::date_scope_error`, spec card §3). The reference has nothing to compare it
        // with — GNU parses that spelling happily (measured: `-d 'Thu Jan 01 12:34:00 2015' g`
        // exits 0) — so the order on this line is the pilot's own, and it is the same with a
        // reference that cannot be stat'ed.
        for other in ["ref", "nosuch"] {
            let (c, _, e) = in_dir(&d, vec!["-d", "Jan 2", "-r", other, "f"]);
            assert_eq!(c, 1, "-r {other}");
            assert_eq!(
                e,
                "touch: option '-d Jan 2' is not supported by gvnix yet\n\
                 Try 'touch --help' for more information.\n",
                "-r {other}"
            );
        }
    }

    // ---------------------------------------------------------------- far dates

    /// Puts one instant on a fresh file by `utimensat` alone — `AuthFs::set_times_to` is
    /// that call and nothing else (`gvnix-sys/src/unix.rs:790-801`, 04 §9), with none of
    /// `run()` in the way; an applet may not depend on `libc` to say it plainer (04 §1),
    /// and `std`'s own setter cannot reach these years. It is the control for the far rows
    /// below: what a file system keeps of an out-of-range instant is the file system's own
    /// business — ext4 stores an inode's seconds in 32 bits and clamps to
    /// 1901-12-13 20:45:52 and 2446-05-10 22:38:55, while tmpfs, xfs and btrfs keep
    /// `time_t` much further — so a test on any of them compares against this file and
    /// names no number (docs/12 §2 rule 5).
    fn set_instant(d: impl AsRef<Path>, name: &str, at: SetTime) {
        let p = d.as_ref().join(name);
        std::fs::write(&p, b"").expect("create");
        ctx_at(&d)
            .fs()
            .set_times_to(&p, at, at, true)
            .expect("utimensat");
    }

    /// The two times of a path in whole seconds. Past the year 2262, where i64
    /// nanoseconds end, the core's `FileMeta` saturates (`gvnix-sys/src/unix.rs:19-21`,
    /// `saturating_mul`), so a far date can only be read back in the unit the file system
    /// clamps in — which is also the unit GNU passes to `utimensat`.
    pub(crate) fn secs_of(d: impl AsRef<Path>, name: &str) -> Vec<i64> {
        let m = std::fs::metadata(d.as_ref().join(name)).expect("stat");
        vec![m.atime(), m.mtime()]
    }

    /// A date outside 1677–2262 is not refused: the reference keeps `time_t` seconds as
    /// far as its parser goes and lets the file system clamp the store, so nothing between
    /// the parser and `set_times_to` may squeeze the instant through nanoseconds.
    ///
    /// Every row names the instant its word means, in the seconds and nanoseconds
    /// `utimensat` takes — the same numbers GNU 9.4's `date -u -d` gives here, and what
    /// the pinned reference stores in the container (NOTES.md, "Dates the file system
    /// clamps") — and asks two things of it:
    ///
    /// * the request: `run()` passes exactly that instant (`asked`, the request half of the
    ///   split the review accepts). It has to be asked here: on a file system that clamps,
    ///   an instant off by a second stores exactly what the right one does, so the
    ///   measurement below cannot see such a mistake.
    /// * the outcome: the file the applet wrote and a control file set to that same
    ///   instant by `utimensat` alone hold the same times — on ext4, on tmpfs, on xfs, on
    ///   whatever a machine's `TMPDIR` is. No expectation below names a file system.
    ///
    /// The exits for the forms the reference's *parser* refuses are pinned by golden cases.
    #[test]
    fn a_date_the_file_system_clamps_is_written_as_the_clamp() {
        let d = dir("far");
        for (opt, word, secs, nanos) in [
            // 9999-12-31 23:59 UTC; `date -u -d '9999-12-31 23:59' +%s`.
            ("-t", "999912312359", 253_402_300_740, 0),
            // Its 60th second, the `SS` field of the stamp: 10000-01-01 00:00.
            ("-t", "999912312359.60", 253_402_300_800, 0),
            // The year 0: `date -u -d '0000-01-01' +%s`.
            ("-t", "000001010000", -62_167_219_200, 0),
            ("-d", "3000-01-01", 32_503_680_000, 0),
            // The last date its grammar reads.
            ("-d", "275760-09-13", 8_640_000_000_000, 0),
            ("-d", "0001-01-01", -62_135_596_800, 0),
            ("-d", "@999999999999999999", 999_999_999_999_999_999, 0),
            ("-d", "@-999999999999999999", -999_999_999_999_999_999, 0),
            // i64::MAX as seconds.
            ("-d", "@9223372036854775807", i64::MAX, 0),
            // i64::MIN as seconds: the one `@` the core's lexer used to refuse, before it
            // accumulated a signed number towards its own sign (api-0.94).
            ("-d", "@-9223372036854775808", i64::MIN, 0),
        ] {
            let at = SetTime::At { secs, nanos };
            assert_eq!(asked(&d, vec![opt, word, "f"]), (at, at), "{opt} {word}");
            let (c, _, e) = in_dir(&d, vec![opt, word, "f"]);
            assert_eq!(c, 0, "{opt} {word}: stderr: {e}");
            set_instant(&d, "ctl", at);
            assert_eq!(secs_of(&d, "f"), secs_of(&d, "ctl"), "{opt} {word}");
        }
        // The furthest instant i64 nanoseconds can still hold is written exactly: neither
        // clamped nor refused (`touch.c:455-463` passes it straight to `utimensat`).
        let (c, _, e) = in_dir(&d, vec!["-d", "2262-04-11 23:47:16.854775807", "g"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "g"),
            vec![i64::MAX, i64::MAX],
            "measured: the reference stores 2262-04-11 23:47:16.854775807"
        );
        // The forms the reference's *parser* refuses stay refusals, with its message: a
        // 5-digit year in a stamp, an `@` beyond i64 in either sign, a relative item
        // whose arithmetic overflows.
        for (opt, word) in [
            ("-t", "1999912312359"),
            ("-d", "@99999999999999999999"),
            ("-d", "@-99999999999999999999"),
            ("-d", "99999999999999999999999 days"),
        ] {
            let (c, _, e) = in_dir(&d, vec![opt, word, "h"]);
            assert_eq!(c, 1, "{opt} {word}");
            assert_eq!(
                e,
                format!("touch: invalid date format ‘{word}’\n"),
                "{opt} {word}"
            );
        }
        // A relative item is read against the stage's clock on both sides of the run:
        // `parse()` asks `ParseCtx::now()` (api-0.95) and `run()` the instant `ctx.now()`
        // reports, which the dispatcher gives as the same one. This item only overflows
        // against a 21st-century clock, which is where the reference refuses it too — and
        // `parse()` is the side that answers, before any file is named
        // (`args::tests::a_date_refusal_comes_before_the_operand_check`).
        let (c, _, e) = in_dir(&d, vec!["-d", "9223372036854775807 seconds", "i"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: invalid date format ‘9223372036854775807 seconds’\n"
        );
    }

    // ---------------------------------------------------------------- the run's zone

    /// The pinned zone files — the same directory `TZDIR` names in the golden and
    /// differential runs (`xtask/src/exec.rs:127-137`) and the one the reference container
    /// is given (api-0.92).
    const ZONEDIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");

    /// The zone is the core's reading of `TZ` (`ctx.tz()`), and `resolve()` goes through
    /// `Tz::local_to_utc` — posixtime's `mktime` and its comparison of the fields back
    /// (`lib/posixtm.c:168-208`) — while `-d` goes through the full parser, which knows a
    /// zone named inside the string. Every number and every refusal below is `stat -c %Y`
    /// of the pinned reference with the same `TZDIR` (NOTES.md, "The run's zone").
    #[test]
    fn the_run_s_zone_reads_the_stamp_and_the_date() {
        let d = dir("zones");
        let mut n = 0;
        for (zone, opt, word, want) in [
            // The offset comes from the zone file and is per instant: July is EDT (-4),
            // January is EST (-5), on the same wall clock.
            ("America/New_York", "-t", "202607011200", 1_782_921_600),
            ("America/New_York", "-t", "202601151200", 1_768_496_400),
            ("America/New_York", "-t", "202607011200.30", 1_782_921_630),
            // 01:30 on the day the clocks go back occurs twice; `tm_isdst = -1` takes the
            // first occurrence, the daylight one — glibc's `mktime` rule, and GNU's.
            ("America/New_York", "-t", "202611010130", 1_793_511_000),
            // The other half of that day, named: `EST` and `EDT` are this zone's own
            // abbreviations, so they pick which of the two 01:30s is meant.
            (
                "America/New_York",
                "-d",
                "2026-11-01 01:30 EST",
                1_793_514_600,
            ),
            (
                "America/New_York",
                "-d",
                "2026-11-01 01:30 EDT",
                1_793_511_000,
            ),
            // A written offset and a written zone beat the run's zone.
            (
                "America/New_York",
                "-d",
                "2026-07-01 12:00 -0500",
                1_782_925_200,
            ),
            (
                "America/New_York",
                "-d",
                "2026-07-01 12:00 UTC",
                1_782_907_200,
            ),
            // A zone inside the date, with no `TZ` in the environment, and a half-hour
            // zone, and one the files do not have (glibc's fallback: UTC).
            (
                "",
                "-d",
                "TZ=\"Asia/Kolkata\" 2026-01-02 09:00",
                1_767_324_600,
            ),
            (
                "",
                "-d",
                "TZ=\"America/New_York\" 2026-07-01 12:00",
                1_782_921_600,
            ),
            (
                "",
                "-d",
                "TZ=\"Nowhere/Nope\" 2026-01-02 09:00",
                1_767_344_400,
            ),
            // A zone with no DST rule anywhere: +05:30 all year.
            ("Asia/Kolkata", "-t", "202607011200", 1_782_887_400),
            ("Asia/Kolkata", "-t", "202601151200", 1_768_458_600),
            ("Asia/Kolkata", "-d", "2026-01-02 09:00", 1_767_324_600),
            // glibc's fallbacks, which the core ports: a zone name with no file is UTC,
            // and a DST name without rules takes the `posixrules` file's dates.
            ("Asia/Nowhere", "-t", "202607011200", 1_782_907_200),
            ("EST5EDT", "-t", "202607011200", 1_782_921_600),
        ] {
            let mut env = vec![("TZDIR", ZONEDIR)];
            if !zone.is_empty() {
                env.push(("TZ", zone));
            }
            n += 1;
            let name = format!("f{n}");
            let (c, _, e) = run_in(
                &d,
                vec![
                    OsString::from(opt),
                    OsString::from(word),
                    OsString::from(&name),
                ],
                env,
            );
            assert_eq!(c, 0, "{zone} {opt} {word}: stderr: {e}");
            assert_eq!(secs_of(&d, &name), vec![want, want], "{zone} {opt} {word}");
        }
        // A local time that does not exist — the hour the clocks jump over — is refused,
        // through a stamp and through a date, and with the reference's own message.
        for (opt, word) in [
            ("-t", "202603080230"), // 02:30 on the spring-forward day
            ("-t", "202602301200"), // February 30th
            ("-d", "2026-03-08 02:30"),
            ("-d", "2026-11-01 01:30 EDTT"), // not one of this zone's abbreviations
        ] {
            n += 1;
            let name = format!("f{n}");
            let (c, _, e) = run_in(
                &d,
                vec![
                    OsString::from(opt),
                    OsString::from(word),
                    OsString::from(&name),
                ],
                vec![("TZDIR", ZONEDIR), ("TZ", "America/New_York")],
            );
            assert_eq!(c, 1, "America/New_York {opt} {word}");
            assert_eq!(
                e,
                format!("touch: invalid date format ‘{word}’\n"),
                "{opt} {word}"
            );
            assert!(!d.join(&name).exists(), "{opt} {word} creates nothing");
        }
    }

    // ---------------------------------------------------------------- -r

    /// The reference's times are copied; `-a -r` takes only the access time from it; a
    /// missing reference is `failed to get attributes of`, exit 1, before any operand.
    #[test]
    fn the_times_of_a_reference_are_copied() {
        let d = dir("reference");
        pin(&d, "ref", OLD_NS);
        let (c, _, e) = in_dir(&d, vec!["-r", "ref", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "f"),
            vec![OLD_NS, OLD_NS],
            "-r copies both times"
        );
        // The reference is only read: its own times did not move (card §5 row 2).
        assert_eq!(times_of(&d, "ref"), vec![OLD_NS, OLD_NS]);
        // `-a -r` takes only the access time (the mask, `touch.c:138-148`).
        std::fs::write(d.join("g"), b"x").expect("write");
        ctx_at(&d)
            .fs()
            .set_times(&d.join("g"), Some(STAMP_NS), Some(STAMP_NS), true)
            .expect("pin g");
        let (c, _, e) = in_dir(&d, vec!["-a", "-r", "ref", "g"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "g"),
            vec![OLD_NS, STAMP_NS],
            "-a -r: atime only"
        );
        // A reference that is not there: golden `touch-err-missing-file`.
        let (c, _, e) = in_dir(&d, vec!["-r", "nosuch", "never-created"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: failed to get attributes of 'nosuch': No such file or directory\n"
        );
        assert!(
            !d.join("never-created").exists(),
            "the run stops before any operand"
        );
    }

    /// `-h` affects a symbolic link itself (`touch.c:158`'s `AT_SYMLINK_NOFOLLOW`): the
    /// link's times move and the target's do not; without `-h` the open follows the link;
    /// `-h -r` stats the link itself too (`touch.c:447` is `lstat`); `-h` on a name that
    /// is not there is `setting times of …` — `-c`'s silence does not apply (card §5).
    #[test]
    fn the_link_itself_is_touched_with_h() {
        let d = dir("no-dereference");
        pin(&d, "target", OLD_NS);
        symlink(d.join("target"), d.join("link")).expect("symlink");
        ctx_at(&d)
            .fs()
            .set_times(&d.join("link"), Some(OLD_NS), Some(OLD_NS), false)
            .expect("pin link");
        let (c, _, e) = in_dir(&d, vec!["-h", "-t", "202001021530", "link"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            ltimes(&ctx_at(&d), &d, "link"),
            vec![STAMP_NS, STAMP_NS],
            "the link moved"
        );
        assert_eq!(
            times_of(&d, "target"),
            vec![OLD_NS, OLD_NS],
            "the target did not"
        );
        // Without `-h` the create-open follows the link, so the target is what is touched
        // (`touch.c:130`).
        let (c, _, e) = in_dir(&d, vec!["-t", "202001021530", "link"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            times_of(&d, "target"),
            vec![STAMP_NS, STAMP_NS],
            "following the link"
        );
        // `-h` with no file at all (golden `touch-h-missing`).
        let (c, _, e) = in_dir(&d, vec!["-h", "not-a-file"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: setting times of 'not-a-file': No such file or directory\n"
        );
        // `-h -r` on a dangling link: upstream's `test_touch_no_dereference_ref_dangling`.
        let (c, _, e) = in_dir(&d, vec!["-h", "-r", "dangling", "x"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: failed to get attributes of 'dangling': No such file or directory\n"
        );
    }

    /// `-` is the file associated with standard output, never a file named `-`
    /// (`touch.c:127-128`, `:157`): in a stage the output is a port, so GNU's
    /// `futimens (STDOUT_FILENO)` has no observable effect (`Output::target_meta()` is
    /// `None`, 04 §4 — CONTRACT_REQUEST.md §1), and nothing named `-` is created.
    #[test]
    fn dash_is_stdout_and_creates_no_file() {
        let d = dir("dash");
        for args in [
            vec!["-"],
            vec!["-c", "-"],
            vec!["-h", "-"],
            vec!["-t", "202001021530", "-"],
            vec!["-d", "@0", "-"],
        ] {
            let (c, o, e) = in_dir(&d, args.to_vec());
            assert_eq!(c, 0, "{args:?}");
            assert_eq!(o, "", "{args:?}");
            assert_eq!(e, "", "{args:?}");
        }
        assert!(
            !d.join("-").exists(),
            "no file named '-' (measured: `touch -` in a pipe, exit 0)"
        );
    }

    /// Every failing operand is diagnosed on its own, in the order given, and the run
    /// continues (`touch.c:547`, `ok &= touch (argv[optind])`); the status is 1. An empty
    /// operand is ENOENT as well (04 §3, api-0.63) — goldens
    /// `touch-multi-operand-then-missing`, `touch-empty-operand`.
    #[test]
    fn every_failing_operand_is_reported_in_order() {
        let d = dir("many");
        let (c, o, e) = in_dir(&d, vec!["s1/nope1", "f", "s2/nope2"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: cannot touch 's1/nope1': No such file or directory\ntouch: cannot touch 's2/nope2': No such file or directory\n"
        );
        assert!(
            d.join("f").is_file(),
            "the operand in between is still touched"
        );
        assert_eq!(o, "");
        let (c, _, e) = in_dir(&d, vec![""]);
        assert_eq!(c, 1);
        assert_eq!(e, "touch: cannot touch '': No such file or directory\n");
    }

    /// A directory operand: the create-open fails with `EISDIR`, which the reference
    /// deliberately does not diagnose (`touch.c:184-188`, its comment on Solaris `fts`),
    /// and the times are set by path; a trailing slash on a name that is not there is
    /// `ENOENT` and the reference's word for it is "setting times of" (measured;
    /// goldens `touch-existing-dir`, `touch-trailing-slash`).
    #[test]
    fn a_directory_is_touched_without_a_message() {
        let d = dir("directory");
        std::fs::create_dir(d.join("dir")).expect("mkdir");
        ctx_at(&d)
            .fs()
            .set_times(&d.join("dir"), Some(OLD_NS), Some(OLD_NS), true)
            .expect("pin");
        is_now(&d, "dir", &[0, 1], || {
            let (c, _o, e) = in_dir(&d, vec!["dir"]);
            assert_eq!(c, 0, "stderr: {e}");
            assert_eq!(e, "");
        });
        let (c, _, e) = in_dir(&d, vec!["no-file/"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: setting times of 'no-file/': No such file or directory\n"
        );
    }

    /// A name the run may not write: the open's errno is the message (card §8
    /// `touch-err-permission`); a file that exists but has mode 000 is touched by path
    /// without a word, since the run owns it (golden `touch-unwritable-file`).
    #[test]
    fn an_unwritable_parent_names_the_errno() {
        let d = dir("permission");
        std::fs::create_dir(d.join("d")).expect("mkdir");
        std::fs::set_permissions(d.join("d"), PermissionsExt::from_mode(0o500)).expect("chmod");
        let (c, o, e) = in_dir(&d, vec!["d/f"]);
        assert_eq!(c, 1);
        assert_eq!(e, "touch: cannot touch 'd/f': Permission denied\n");
        assert!(!d.join("d/f").exists());
        assert_eq!(o, "");
        let d2 = dir("unwritable-file");
        std::fs::write(d2.join("f"), b"x").expect("write");
        std::fs::set_permissions(d2.join("f"), PermissionsExt::from_mode(0o000)).expect("chmod");
        is_now(&d2, "f", &[0, 1], || {
            let (c, _, e) = in_dir(&d2, vec!["f"]);
            assert_eq!(c, 0, "stderr: {e}");
            assert_eq!(e, "");
        });
    }

    // ---------------------------------------------------------------- the obsolete operand

    /// The obsolete `MMDDhhmm[YY]` first operand (`touch.c:531-549`): only with no other
    /// time source, two or more operands, and `_POSIX2_VERSION` below 200112
    /// (`lib/posixver.c:35-46`). It is inert at the build's default — measured: both files
    /// are touched — and when it is live the operand is consumed as the date and the
    /// warning names the `-t` spelling of the same instant. `PDS_PRE_2000` *is* set for
    /// the operand, so a 10-digit spelling needs `YY` ≥ 69 (`lib/posixtm.c:59-66`).
    #[test]
    fn the_obsolete_operand_form_warns_only_below_200112() {
        // The build's default: inert, both names are files, nothing is said.
        let d = dir("obsolete-default");
        let (c, _, e) = in_dir(&d, vec!["01011200", "f"]);
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(e, "", "the pinned build's `_POSIX2_VERSION` is 200809");
        assert!(d.join("01011200").is_file() && d.join("f").is_file());

        let d = dir("obsolete-199209");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("01011200"), OsString::from("f")],
            vec![("_POSIX2_VERSION", "199209")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            e,
            "touch: warning: 'touch 01011200' is obsolete; use 'touch -t 202601011200.00'\n"
        );
        assert!(
            !d.join("01011200").exists(),
            "the first operand was taken as the date"
        );
        assert_eq!(times_of(&d, "f"), vec![OBSOLETE_NS, OBSOLETE_NS]);

        // `_POSIX2_VERSION` that is not a number falls back to the build default.
        let d = dir("obsolete-bad-version");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("01011200"), OsString::from("f")],
            vec![("_POSIX2_VERSION", "not-a-number")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(e, "");
        assert!(d.join("01011200").is_file());

        // `POSIXLY_CORRECT` silences the warning (`touch.c:535-545`), the effect stays.
        let d = dir("obsolete-posix-correct");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("01011200"), OsString::from("f")],
            vec![("_POSIX2_VERSION", "199209"), ("POSIXLY_CORRECT", "1")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(e, "", "POSIXLY_CORRECT removes the warning");
        assert_eq!(times_of(&d, "f"), vec![OBSOLETE_NS, OBSOLETE_NS]);

        // The 10-digit obsolete spelling: `YY` = 99 is 1999; `YY` = 68 is a plain name.
        let d = dir("obsolete-year-99");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("0101120099"), OsString::from("f")],
            vec![("_POSIX2_VERSION", "199209")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            e,
            "touch: warning: 'touch 0101120099' is obsolete; use 'touch -t 199901011200.00'\n"
        );
        let d = dir("obsolete-year-68");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("0101120068"), OsString::from("f")],
            vec![("_POSIX2_VERSION", "199209")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(
            e, "",
            "YY=68 is refused by `PDS_PRE_2000`, so it is an ordinary name"
        );
        assert!(d.join("0101120068").is_file());
        // One operand only, or a time source given: never the obsolete form.
        let d = dir("obsolete-one");
        let (c, _, e) = run_in(
            &d,
            vec![OsString::from("01011200")],
            vec![("_POSIX2_VERSION", "199209")],
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert!(d.join("01011200").is_file());
    }

    /// Cancellation is honoured at the first operand (04 §7, G7.5): the stage returns
    /// `Status::cancelled()` and touches nothing.
    #[test]
    fn a_cancelled_run_stops_at_the_first_operand() {
        let d = dir("cancel");
        std::fs::write(d.join("first"), b"x").expect("write");
        let m = crate::args::command()
            .try_get_matches_from(vec![
                OsString::from("touch"),
                OsString::from("first"),
                OsString::from("second"),
            ])
            .expect("clap");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        let mut ctx = ctx_cancelled(&d);
        let (o, e) = (Buf::default(), Buf::default());
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(o.clone()),
            Box::new(e.clone()),
        );
        let st = run(&a, &mut ctx, &mut io).expect("run");
        assert_eq!(st.as_u8(), 130, "Status::cancelled");
        assert!(
            d.join("first").exists() && !d.join("second").exists(),
            "no operand is touched"
        );
    }

    /// Names are bytes end to end (08 §4 step 9.3, and the G5 corpus): an invalid-UTF-8
    /// name, a name with a space and one with a newline all work, and an error for such a
    /// name is escaped by the core's quoting (04 §8, api-0.71) as `quoteaf` does.
    #[test]
    fn names_are_bytes() {
        let d = dir("bytes");
        let raw: OsString =
            unsafe { OsString::from_encoded_bytes_unchecked(b"we\xffird".to_vec()) };
        let (c, o, e) = run_in(
            &d,
            vec![
                raw.clone(),
                OsString::from("with space"),
                OsString::from("with\nnewline"),
            ],
            Vec::new(),
        );
        assert_eq!(c, 0, "stderr: {e}");
        assert_eq!(o, "");
        assert_eq!(e, "");
        assert!(d.join(&raw).exists(), "the byte name is created");
        assert!(d.join("with space").exists());
        assert!(d.join("with\nnewline").exists());
        // The escaping is the core's `quote_name` under the run's codeset (04 §8, api-0.71),
        // byte-identical to the reference's for the same name: measured with
        // `docker run --env LC_ALL=C.UTF-8 gvnix-gnu-ref:… touch "sub/x$(printf '\377')y"`.
        let (c, _, e) = run_in(
            &d,
            vec![unsafe { OsString::from_encoded_bytes_unchecked(b"sub/x\xffy".to_vec()) }],
            Vec::new(),
        );
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "touch: cannot touch 'sub/x'$'\\377''y': No such file or directory\n"
        );
    }
}
