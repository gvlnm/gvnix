use crate::args::{Command, Mode, RetryArgs};
use crate::sched::{State, Tracker, fmt_dur, plan_lines, wait_sleep};
use crate::schema::RETRY;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{Captured, Waited};
use std::time::{Duration, Instant};

/// Statuses of a command that cannot run (card §7 pitfall 1): `retry` stops at once.
const CANNOT_INVOKE: u8 = 126;
const NOT_FOUND: u8 = 127;

/// One attempt's result.
struct Attempt {
    n: u64,
    /// nanoseconds since the epoch (`ctx.wall_clock()`, pinned by `GVNIX_TEST_NOW`)
    started: Timestamp,
    elapsed: Duration,
    slept: Duration,
    status: Option<u8>,
    error: Option<String>,
    ended: Timestamp,
    /// `None` without `--capture`; `Some(None)` with it, for a row that ran nothing
    output: Option<Option<Captured>>,
}

impl Attempt {
    fn ok(&self) -> bool {
        self.status == Some(0)
    }
}

/// When an attempt ran, for the decision after it.
struct When {
    /// its start
    t0: Instant,
    /// `--max-time`'s end
    deadline: Option<Instant>,
    /// watch: it started in the start period, so a failure does not count
    grace: bool,
}

/// What the loop does after an attempt.
enum Next {
    Sleep(Duration),
    End(Status),
}

/// `retry` (spec card): run the command until it succeeds, or every D (`--every`).
pub fn run(a: &RetryArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.plan {
        let mut text = plan_lines(a).join("\n");
        text.push('\n');
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    // SIGINT and SIGTERM end the loop, not the process: the last row goes out and the ports
    // close politely, so a pod deleted in a rolling update leaves no MQTT will (F34)
    ctx.catch_stop_signals()?;
    let start = ctx.monotonic();
    let deadline = a.max_time.map(|d| start + d);
    let mut tracker = Tracker::new(&a.mode);
    let rng = ctx.rng();
    let jitter = || {
        a.jitter.map_or(Duration::ZERO, |j| {
            let ns = u64::try_from(j.as_nanos()).unwrap_or(u64::MAX);
            Duration::from_nanos(rng.below(ns.saturating_add(1)))
        })
    };
    // a random start: 10k pods started together then check at different moments
    let mut slept = jitter();
    if !slept.is_zero() && ctx.sleep(slept) == Flow::Stop {
        return Ok(stopped(a, ctx, io, &mut tracker, 0));
    }
    let mut n = 0u64;
    loop {
        n = n.saturating_add(1);
        if ctx.cancelled() {
            return Ok(stopped(a, ctx, io, &mut tracker, n - 1));
        }
        let t0 = ctx.monotonic();
        let Some(at) = attempt(a, ctx, io, n, t0, deadline, slept)? else {
            return Ok(stopped(a, ctx, io, &mut tracker, n));
        };
        if ctx.cancelled() {
            // a Ctrl-C reaches the child too; its status is not a result
            return Ok(stopped(a, ctx, io, &mut tracker, n));
        }
        let grace = match &a.mode {
            Mode::Watch { start_period, .. } => t0.duration_since(start) < *start_period,
            Mode::Wait { .. } => false,
        };
        let when = When {
            t0,
            deadline,
            grace,
        };
        let next = after(a, ctx, io, &mut tracker, at, &when);
        match next {
            Next::End(st) => return Ok(Status::worst(io.status(), st)),
            Next::Sleep(d) => {
                let d = match &a.mode {
                    Mode::Wait { .. } => d + jitter(),
                    Mode::Watch { .. } => d,
                };
                if ctx.sleep(d) == Flow::Stop {
                    return Ok(stopped(a, ctx, io, &mut tracker, n));
                }
                slept = d;
            }
        }
    }
}

/// The stage was cancelled (a caught SIGINT or SIGTERM, or the pipeline's Ctrl-C): a last
/// row, state `stopped`, then 128 + the signal, the status a shell shows for a process the
/// signal ended.
fn stopped(a: &RetryArgs, ctx: &RunCtx, io: &mut StageIo, tracker: &mut Tracker, n: u64) -> Status {
    // signal numbers as POSIX fixes them; elsewhere nothing is caught
    let sig = ctx.stop_signal();
    let why = match sig {
        Some(15) => "SIGTERM",
        Some(2) => "SIGINT",
        _ => "cancelled",
    };
    let (state, changed) = tracker.stop();
    let row = Attempt {
        n,
        started: ctx.wall_clock(),
        elapsed: Duration::ZERO,
        slept: Duration::ZERO,
        status: None,
        error: Some(why.into()),
        ended: ctx.wall_clock(),
        output: a.capture.map(|_| None),
    };
    let _ = emit(io, &row, state, changed);
    match sig.and_then(|s| u8::try_from(s).ok()) {
        Some(s) if s < 128 => Status::code(128 + s),
        _ => Status::cancelled(),
    }
}

/// Decides, reports (`-v`) and emits the row of one finished attempt.
fn after(
    a: &RetryArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    tracker: &mut Tracker,
    mut at: Attempt,
    when: &When,
) -> Next {
    let When {
        t0,
        deadline,
        grace,
    } = *when;
    let out_of_tries = a.tries.is_some_and(|t| at.n >= t);
    if let Some(s @ (CANNOT_INVOKE | NOT_FOUND)) = at.status {
        // retrying cannot help (card §7 pitfall 1); the command's own message says why, on
        // stderr when -v shows it
        let (state, changed) = tracker.give_up();
        verbose(a, io, &at, None);
        if emit(io, &at, state, changed) == Flow::Stop {
            return Next::End(Status::code(s));
        }
        if !matches!(a.command, Command::External(_)) || at.error.is_none() {
            let hint = if a.verbose { "" } else { "; -v shows why" };
            io.err()
                .line(format!("retry: the command cannot run (exit {s}{hint})").as_bytes());
        }
        return Next::End(Status::code(s));
    }
    let now = ctx.monotonic();
    match &a.mode {
        Mode::Wait { .. } => {
            if at.ok() {
                let (state, changed) = tracker.record(true, false);
                verbose(a, io, &at, None);
                emit(io, &at, state, changed);
                return Next::End(Status::OK);
            }
            // an attempt stopped by a time limit has no status: it gave no answer, so it is
            // never a final one
            if let Some(s) = at.status.filter(|&s| a.final_failure.ends(s)) {
                let (state, changed) = tracker.fail();
                verbose(a, io, &at, None);
                emit(io, &at, state, changed);
                return Next::End(Status::code(s));
            }
            tracker.record(false, false);
            let next = wait_sleep(&a.mode, at.n);
            let out_of_time = deadline.is_some_and(|dl| now + next >= dl);
            if out_of_tries || out_of_time {
                if out_of_time && !out_of_tries && at.error.is_none() {
                    at.error = Some("out of time".into());
                }
                let (state, changed) = tracker.give_up();
                verbose(a, io, &at, None);
                emit(io, &at, state, changed);
                return Next::End(Status::code(a.final_failure.gave_up_status()));
            }
            verbose(a, io, &at, Some(next));
            if emit(io, &at, State::Starting, false) == Flow::Stop {
                return Next::End(Status::OK);
            }
            Next::Sleep(next)
        }
        Mode::Watch {
            every,
            every_attempt,
            ..
        } => {
            let (state, changed) = tracker.record(at.ok(), grace);
            let next_start = t0 + *every;
            let last = out_of_tries || deadline.is_some_and(|dl| next_start >= dl);
            let next = next_start.saturating_duration_since(now);
            verbose(a, io, &at, (!last).then_some(next));
            let flow = if changed || *every_attempt {
                emit(io, &at, state, changed)
            } else {
                Flow::Continue
            };
            let end = Status::code(if state == State::Healthy { 0 } else { 1 });
            if flow == Flow::Stop {
                return Next::End(end);
            }
            if last {
                // the watch is over: say so, so a retained "healthy" is not left behind
                let (state, changed) = tracker.stop();
                let row = Attempt {
                    n: at.n,
                    started: ctx.wall_clock(),
                    elapsed: Duration::ZERO,
                    slept: Duration::ZERO,
                    status: None,
                    error: Some(
                        if out_of_tries {
                            "out of tries"
                        } else {
                            "out of time"
                        }
                        .into(),
                    ),
                    ended: ctx.wall_clock(),
                    output: a.capture.map(|_| None),
                };
                emit(io, &row, state, changed);
                return Next::End(end);
            }
            Next::Sleep(next)
        }
    }
}

/// Runs attempt `n`; `None` when the stage was cancelled during it.
fn attempt(
    a: &RetryArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    n: u64,
    t0: Instant,
    deadline: Option<Instant>,
    slept: Duration,
) -> Result<Option<Attempt>, RunError> {
    let started = ctx.wall_clock();
    let left = deadline.map(|dl| dl.saturating_duration_since(t0));
    let limit = match (a.attempt_timeout, left) {
        (Some(t), Some(l)) => Some(t.min(l)),
        (t, l) => t.or(l),
    };
    let quiet = !a.verbose;
    let gvnix = |args: &[OsString]| match a.capture {
        Some(_) => ctx.spawn_gvnix_captured(args),
        None => ctx.spawn_gvnix(args, quiet),
    };
    let child = match &a.command {
        Command::Pipeline(p) => gvnix(&["run".into(), p.clone()]),
        Command::Applet(argv) => gvnix(argv),
        Command::External(argv) => match a.capture {
            Some(_) => ctx.spawn_external_captured(&argv[0], &argv[1..]),
            None => ctx.spawn_external_quiet(&argv[0], &argv[1..], quiet),
        },
    };
    let done = |status, error| Attempt {
        n,
        started,
        elapsed: t0.elapsed(),
        slept,
        status: Some(status),
        error,
        ended: ctx.wall_clock(),
        output: a.capture.map(|_| None),
    };
    let child = match child {
        Ok(c) => c,
        Err(RunError::Io(e)) => {
            // the program cannot be started (card §7 pitfall 1), reported as `env` does
            let not_found = e.kind() == std::io::ErrorKind::NotFound;
            let name = match &a.command {
                Command::External(argv) => quote_name(&argv[0], QuoteStyle::Locale),
                _ => "gvnix".to_string(),
            };
            io.err_record(ErrRecord::new(
                crate::Retry::META.name,
                format!("{name}: {}", error_text(&e)),
            ));
            let code = if not_found { NOT_FOUND } else { CANNOT_INVOKE };
            return Ok(Some(done(code, Some(error_text(&e)))));
        }
        Err(e) => return Err(e),
    };
    let (waited, output) = match a.capture {
        None => (child.wait_for(ctx, limit)?, None),
        Some(max) => {
            let (w, o) = child.wait_captured(ctx, limit, max)?;
            (w, Some(Some(o)))
        }
    };
    if let (true, Some(Some(o))) = (a.verbose, &output) {
        // -v shows the command's stderr, captured or not
        let _ = io.err().bytes(&o.stderr.bytes);
    }
    let (status, error) = match waited {
        Waited::Exited(s) => (Some(s.as_u8()), None),
        Waited::Cancelled => return Ok(None),
        Waited::TimedOut => {
            let by_budget = match (a.attempt_timeout, left) {
                (Some(t), Some(l)) => l < t,
                (None, Some(_)) => true,
                _ => false,
            };
            let why = if by_budget {
                "out of time".to_string()
            } else {
                format!(
                    "timed out after {}",
                    fmt_dur(a.attempt_timeout.unwrap_or_default())
                )
            };
            (None, Some(why))
        }
    };
    Ok(Some(Attempt {
        status,
        error,
        output,
        ..done(0, None)
    }))
}

/// `-v` (card §2): `retry: attempt 3/8 failed (exit 7), next in 4s`.
fn verbose(a: &RetryArgs, io: &mut StageIo, at: &Attempt, next: Option<Duration>) {
    if !a.verbose {
        return;
    }
    let of = a.tries.map(|t| format!("/{t}")).unwrap_or_default();
    let what = match (&at.error, at.status) {
        (Some(e), _) => format!("failed ({e})"),
        (None, Some(0)) => "succeeded".to_string(),
        (None, Some(s)) => format!("failed (exit {s})"),
        (None, None) => "failed".to_string(),
    };
    let next = next
        .map(|d| format!(", next in {}", fmt_dur(d)))
        .unwrap_or_default();
    io.err()
        .line(format!("retry: attempt {}{of} {what}{next}", at.n).as_bytes());
}

/// The attempt's row (card §4), flushed at once: a watcher's line or alarm goes out when it
/// happens, not when `retry` ends (a pipe would hold it, and a signal lose it). `Flow::Stop`:
/// the reader is gone.
fn emit(io: &mut StageIo, at: &Attempt, state: State, changed: bool) -> Flow {
    if row(io, at, state, changed) == Flow::Stop {
        return Flow::Stop;
    }
    io.out().flush()
}

fn row(io: &mut StageIo, at: &Attempt, state: State, changed: bool) -> Flow {
    let ms = |d: Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    let row = io
        .out()
        .row()
        .set(
            RETRY::ATTEMPT,
            Value::I64(i64::try_from(at.n).unwrap_or(i64::MAX)),
        )
        .set(RETRY::STARTED, Value::Time(at.started))
        .set(RETRY::ELAPSED_MS, Value::I64(ms(at.elapsed)))
        .set(RETRY::SLEPT_MS, Value::I64(ms(at.slept)))
        .set(
            RETRY::STATUS,
            at.status.map_or(Value::Null, |s| Value::I64(i64::from(s))),
        )
        .set(RETRY::OK, Value::Bool(at.ok()))
        .set(RETRY::STATE, Value::from(state.name()))
        .set(RETRY::CHANGED, Value::Bool(changed))
        .set(
            RETRY::ERROR,
            at.error.as_deref().map_or(Value::Null, Value::from),
        )
        .set(RETRY::ENDED, Value::Time(at.ended));
    // the captured fields exist only with --capture (`schema::schema`)
    let Some(output) = &at.output else {
        return row.emit();
    };
    let output = output.as_ref();
    let text = |t: fn(&Captured) -> &[u8]| output.map_or(Value::Null, |o| Value::from_bytes(t(o)));
    row.set(RETRY::STDOUT, text(|o| &o.stdout.bytes))
        .set(RETRY::STDERR, text(|o| &o.stderr.bytes))
        .set(
            RETRY::TRUNCATED,
            output.map_or(Value::Null, |o| Value::Bool(o.stdout.cut || o.stderr.cut)),
        )
        .emit()
}
