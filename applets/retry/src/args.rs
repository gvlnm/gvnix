use gvnix_applet_api::gnu::parse_gnu_size;
use gvnix_applet_api::prelude::*;
use std::time::Duration;

// In-scope flags: spec card §2 (docs/applets/retry.md), the 0.1 subset of 02 §14.1.
// Options stop at the first operand (`trailing_var_arg`, as GNU `env`/`timeout`), so
// `retry --tries 3 curl -fsS URL` needs no `--`. One operand is a gvnix pipeline; two or
// more are `PROGRAM ARG…`.

/// Out of scope (card §3): listed in `--help`, refused by `parse`.
// `--seed` is the core's option (02 §5.2, 04 §8): it seeds `--jitter` through `ctx.rng()`.
const UNSUPPORTED: [&str; 2] = ["until", "until-all"];

/// Watch mode's defaults, as Kubernetes probes and Docker's HEALTHCHECK (card §2, F34):
/// three failures in a row make it unhealthy, one success makes it healthy again.
pub const DEFAULT_FAIL_AFTER: u64 = 3;
pub const DEFAULT_RECOVER_AFTER: u64 = 1;

/// `--capture-max`'s default and its limit (both streams are held in memory).
pub const DEFAULT_CAPTURE: usize = 64 * 1024;
pub const MAX_CAPTURE: usize = 16 * 1024 * 1024;

/// How long to sleep after a failed attempt (wait mode, card §2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Policy {
    Fixed,
    Exponential,
}

/// The schedule: *wait* (stop at the first success) or *watch* (`--every`).
#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Wait {
        policy: Policy,
        min_sleep: Duration,
        max_sleep: Duration,
        factor: f64,
    },
    Watch {
        every: Duration,
        fail_after: u64,
        recover_after: u64,
        every_attempt: bool,
        /// Failures in the first `start_period` do not count; the first success ends it
        /// (Docker's `--start-period`). Zero: none.
        start_period: Duration,
    },
}

/// What each attempt runs (card §2).
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// One operand: a gvnix pipeline, run as `gvnix run PIPELINE`.
    Pipeline(OsString),
    /// `PROGRAM ARG…` naming a gvnix applet: run as `gvnix PROGRAM ARG…`.
    Applet(Vec<OsString>),
    /// `PROGRAM ARG…` naming anything else: an external program.
    External(Vec<OsString>),
}

/// A set of exit statuses (1-255), from `--retry-on`/`--stop-on`: `7`, `7,28`, `64-78`.
#[derive(Clone, Debug, PartialEq)]
pub struct Statuses(Vec<(u8, u8)>);

impl Statuses {
    fn parse(s: &str) -> Option<Statuses> {
        // digits only: `u8::from_str` would also take a sign
        let n = |v: &str| -> Option<u8> {
            (v.bytes().all(|b| b.is_ascii_digit()))
                .then(|| v.parse::<u8>().ok())
                .flatten()
                .filter(|&n| n > 0)
        };
        s.split(',')
            .map(|p| {
                let (a, b) = p.split_once('-').unwrap_or((p, p));
                let (a, b) = (n(a)?, n(b)?);
                (a <= b).then_some((a, b))
            })
            .collect::<Option<Vec<_>>>()
            .map(Statuses)
    }

    pub fn has(&self, s: u8) -> bool {
        self.0.iter().any(|&(a, b)| (a..=b).contains(&s))
    }
}

/// Wait mode: which failures are "not yet" and which are the answer (card §7 pitfall 8).
#[derive(Clone, Debug, PartialEq)]
pub enum Final {
    /// Neither option: every failure is tried again.
    Never,
    /// `--retry-on`: a status outside the set is final.
    Except(Statuses),
    /// `--stop-on`: a status in the set is final.
    On(Statuses),
}

impl Final {
    /// Whether a failure with this status ends the wait.
    pub fn ends(&self, status: u8) -> bool {
        match self {
            Final::Never => false,
            Final::Except(s) => !s.has(status),
            Final::On(s) => s.has(status),
        }
    }

    /// `retry`'s own status when the tries or the time run out: told apart from a final
    /// failure's when there can be one (124, as `timeout`'s), else 1.
    pub fn gave_up_status(&self) -> u8 {
        if *self == Final::Never { 1 } else { 124 }
    }
}

#[derive(Clone, Debug)]
pub struct RetryArgs {
    pub command: Command,
    pub tries: Option<u64>,
    pub max_time: Option<Duration>,
    pub attempt_timeout: Option<Duration>,
    pub mode: Mode,
    pub final_failure: Final,
    /// A random delay in [0, jitter] before the first attempt, and added to each sleep of the
    /// wait mode (seeded by the core's `--seed`).
    pub jitter: Option<Duration>,
    /// `--capture`: keep this many bytes of each attempt's stdout and stderr for its row.
    pub capture: Option<usize>,
    pub verbose: bool,
    pub plan: bool,
}

mod o {
    pub const TRIES: &str = "tries";
    pub const MAX_TIME: &str = "max-time";
    pub const ATTEMPT_TIMEOUT: &str = "attempt-timeout";
    pub const POLICY: &str = "policy";
    pub const MIN_SLEEP: &str = "min-sleep";
    pub const MAX_SLEEP: &str = "max-sleep";
    pub const FACTOR: &str = "factor";
    pub const EVERY: &str = "every";
    pub const FAIL_AFTER: &str = "fail-after";
    pub const RECOVER_AFTER: &str = "recover-after";
    pub const EVERY_ATTEMPT: &str = "every-attempt";
    pub const START_PERIOD: &str = "start-period";
    pub const JITTER: &str = "jitter";
    pub const RETRY_ON: &str = "retry-on";
    pub const STOP_ON: &str = "stop-on";
    pub const CAPTURE: &str = "capture";
    pub const CAPTURE_MAX: &str = "capture-max";
    pub const VERBOSE: &str = "verbose";
    pub const PLAN: &str = "plan";
    pub const OPERANDS: &str = "operands";
}

fn valued(id: &'static str, name: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .long(id)
        .value_name(name)
        .action(ArgAction::Set)
        .value_parser(value_parser!(String))
        .help(help)
}

fn flag(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
}

pub fn command() -> clap::Command {
    let mut c = clap::Command::new("retry")
        .about("Run a command until it succeeds, or every D for ever (--every)")
        .override_usage(
            "retry [OPTION]... 'PIPELINE'\n       retry [OPTION]... [--] PROGRAM [ARG]...",
        )
        .after_help(
            "One operand is a gvnix pipeline, run as `gvnix run PIPELINE` (no shell); two or\n\
             more are a program and its arguments: a gvnix applet when PROGRAM names one,\n\
             otherwise an external program found through PATH. Durations: 500ms, 1.5s, 2m,\n\
             1h, 1d (a bare number is seconds). LIST: exit statuses, 7,28 or 64-78. Exit: 0\n\
             at the first success; 1 when the tries or the time run out (124 with --retry-on\n\
             or --stop-on, which end a final failure with its own status); 125 for retry's own errors; 126/127 when the command\n\
             cannot run. Rows (--emit jsonl, --sql): one per attempt, gvnix.retry@1.",
        )
        .infer_long_args(true)
        .trailing_var_arg(true)
        .arg(valued(o::TRIES, "N", "at most N attempts in all (default: no limit)"))
        .arg(valued(o::MAX_TIME, "D", "give up after D in all, stopping a running attempt"))
        .arg(valued(
            o::ATTEMPT_TIMEOUT,
            "D",
            "stop an attempt that runs longer than D (it failed)",
        ))
        .arg(
            Arg::new(o::POLICY)
                .long(o::POLICY)
                .value_name("P")
                .action(ArgAction::Set)
                .value_parser(["fixed", "exponential", "decorrelated"])
                .help("sleep after a failure: fixed (default) or exponential; decorrelated is not in 0.1"),
        )
        .arg(valued(o::MIN_SLEEP, "D", "the sleep after a failure (default 1s)"))
        .arg(valued(o::MAX_SLEEP, "D", "exponential: the longest sleep (default 30s)"))
        .arg(valued(o::FACTOR, "F", "exponential: each sleep is F times the last (default 2)"))
        .arg(valued(
            o::EVERY,
            "D",
            "watch: an attempt every D, not stopping at a success",
        ))
        .arg(valued(
            o::FAIL_AFTER,
            "N",
            "watch: N failures in a row make it unhealthy (default 3)",
        ))
        .arg(valued(
            o::RECOVER_AFTER,
            "N",
            "watch: N successes in a row make it healthy again (default 1)",
        ))
        .arg(flag(
            o::EVERY_ATTEMPT,
            "watch: a row for every attempt, not only when the state changes",
        ))
        .arg(valued(
            o::START_PERIOD,
            "D",
            "watch: failures in the first D do not count; the first success ends it",
        ))
        .arg(valued(
            o::JITTER,
            "D",
            "a random delay up to D before the first attempt (and each wait-mode sleep)",
        ))
        .arg(valued(
            o::RETRY_ON,
            "LIST",
            "only these exit statuses mean \"not yet\"; any other failure is final",
        ))
        .arg(valued(
            o::STOP_ON,
            "LIST",
            "these exit statuses are final; any other failure is tried again",
        ))
        .arg(flag(
            o::CAPTURE,
            "put each attempt's stdout and stderr in its row (they may hold secrets)",
        ))
        .arg(valued(
            o::CAPTURE_MAX,
            "SIZE",
            "--capture: the last SIZE bytes of each, 1 to 16M (default 64K)",
        ))
        .arg(
            Arg::new(o::VERBOSE)
                .short('v')
                .long(o::VERBOSE)
                .action(ArgAction::SetTrue)
                .help("a line per attempt on stderr, and the command's stderr"),
        )
        .arg(flag(o::PLAN, "print when each attempt would start; run nothing"));
    for u in UNSUPPORTED {
        let a = Arg::new(u).long(u).help("not in 0.1");
        c = c.arg(if u == "until-all" {
            a.action(ArgAction::SetTrue)
        } else {
            a.value_name("X")
                .action(ArgAction::Set)
                .value_parser(value_parser!(String))
        });
    }
    c.arg(
        Arg::new(o::OPERANDS)
            .value_name("COMMAND")
            .num_args(0..)
            .allow_hyphen_values(true)
            .value_parser(value_parser!(OsString)),
    )
}

/// A duration as card §2 reads it: a decimal number and an optional unit `ms`, `s` (the
/// default), `m`, `h`, `d`. No sign, no exponent, no `inf`/`nan`.
pub fn duration(s: &str) -> Option<Duration> {
    let (num, unit_ms) = [
        ("ms", 1.0),
        ("s", 1e3),
        ("m", 60e3),
        ("h", 3600e3),
        ("d", 86400e3),
    ]
    .iter()
    .find_map(|(u, ms)| s.strip_suffix(u).map(|n| (n, *ms)))
    .unwrap_or((s, 1e3));
    let ok = !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && num.bytes().filter(|&b| b == b'.').count() <= 1
        && num != ".";
    if !ok {
        return None;
    }
    let ms = num.parse::<f64>().ok()? * unit_ms;
    // a century is more than any schedule needs, and keeps the arithmetic finite
    (ms <= 3.2e12).then(|| Duration::from_micros((ms * 1000.0).round() as u64))
}

fn bad(what: &str, v: &str) -> UsageError {
    UsageError::new(format!("invalid {what}: '{v}'"))
}

fn dur_opt(m: &clap::ArgMatches, id: &str, positive: bool) -> Result<Option<Duration>, UsageError> {
    let Some(v) = m.get_one::<String>(id) else {
        return Ok(None);
    };
    match duration(v) {
        Some(d) if !positive || !d.is_zero() => Ok(Some(d)),
        _ => Err(bad(&format!("duration for --{id}"), v)),
    }
}

fn count_opt(m: &clap::ArgMatches, id: &str) -> Result<Option<u64>, UsageError> {
    let Some(v) = m.get_one::<String>(id) else {
        return Ok(None);
    };
    match v.parse::<u64>() {
        Ok(n) if n >= 1 && v.bytes().all(|b| b.is_ascii_digit()) => Ok(Some(n)),
        _ => Err(bad(&format!("number for --{id}"), v)),
    }
}

fn capture(m: &clap::ArgMatches) -> Result<Option<usize>, UsageError> {
    let max = match m.get_one::<String>(o::CAPTURE_MAX) {
        None => DEFAULT_CAPTURE,
        Some(_) if !m.get_flag(o::CAPTURE) => {
            return Err(UsageError::new("--capture-max needs --capture"));
        }
        Some(v) => parse_gnu_size(v)
            .ok()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=MAX_CAPTURE).contains(n))
            .ok_or_else(|| bad("size for --capture-max", v))?,
    };
    Ok(m.get_flag(o::CAPTURE).then_some(max))
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<RetryArgs, UsageError> {
    let given = |id: &str| m.value_source(id) == Some(clap::parser::ValueSource::CommandLine);
    for u in UNSUPPORTED {
        if given(u) {
            return Err(UsageError::unsupported(&format!("--{u}")));
        }
    }
    if m.get_one::<String>(o::POLICY).map(String::as_str) == Some("decorrelated") {
        return Err(UsageError::unsupported("--policy=decorrelated"));
    }
    let every = dur_opt(m, o::EVERY, true)?;
    let statuses = |id: &str| -> Result<Option<Statuses>, UsageError> {
        let Some(v) = m.get_one::<String>(id) else {
            return Ok(None);
        };
        Statuses::parse(v)
            .map(Some)
            .ok_or_else(|| bad(&format!("exit status list for --{id}"), v))
    };
    let final_failure = match (statuses(o::RETRY_ON)?, statuses(o::STOP_ON)?) {
        (Some(_), Some(_)) => {
            return Err(UsageError::new(
                "--retry-on and --stop-on cannot be used together",
            ));
        }
        (Some(s), None) => Final::Except(s),
        (None, Some(s)) => Final::On(s),
        (None, None) => Final::Never,
    };
    let mode = if let Some(every) = every {
        if let Some(x) = [
            o::POLICY,
            o::MIN_SLEEP,
            o::MAX_SLEEP,
            o::FACTOR,
            o::RETRY_ON,
            o::STOP_ON,
        ]
        .into_iter()
        .find(|id| given(id))
        {
            return Err(UsageError::new(format!(
                "--{x} is for the wait mode; --every sets the schedule"
            )));
        }
        Mode::Watch {
            every,
            fail_after: count_opt(m, o::FAIL_AFTER)?.unwrap_or(DEFAULT_FAIL_AFTER),
            recover_after: count_opt(m, o::RECOVER_AFTER)?.unwrap_or(DEFAULT_RECOVER_AFTER),
            every_attempt: m.get_flag(o::EVERY_ATTEMPT),
            start_period: dur_opt(m, o::START_PERIOD, false)?.unwrap_or_default(),
        }
    } else {
        if let Some(x) = [
            o::FAIL_AFTER,
            o::RECOVER_AFTER,
            o::EVERY_ATTEMPT,
            o::START_PERIOD,
        ]
        .into_iter()
        .find(|id| given(id))
        {
            return Err(UsageError::new(format!("--{x} needs --every")));
        }
        let min_sleep = dur_opt(m, o::MIN_SLEEP, false)?.unwrap_or(Duration::from_secs(1));
        let max_sleep = dur_opt(m, o::MAX_SLEEP, false)?.unwrap_or(Duration::from_secs(30));
        if max_sleep < min_sleep {
            return Err(UsageError::new("--max-sleep is shorter than --min-sleep"));
        }
        let factor = match m.get_one::<String>(o::FACTOR) {
            None => 2.0,
            Some(v) => match v.parse::<f64>() {
                Ok(f)
                    if f.is_finite()
                        && f >= 1.0
                        && v.bytes().all(|b| b.is_ascii_digit() || b == b'.') =>
                {
                    f
                }
                _ => return Err(bad("factor", v)),
            },
        };
        let policy = match m.get_one::<String>(o::POLICY).map(String::as_str) {
            Some("exponential") => Policy::Exponential,
            _ => Policy::Fixed,
        };
        Mode::Wait {
            policy,
            min_sleep,
            max_sleep,
            factor,
        }
    };
    let ops: Vec<OsString> = m
        .get_many::<OsString>(o::OPERANDS)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    let command = match ops.len() {
        0 => return Err(UsageError::new("missing command")),
        // gvnix's pipeline parser reads UTF-8: a pipeline that is not could never run, and
        // retrying it would never end (card §7 pitfall 1)
        1 if ops[0].to_str().is_none() => {
            return Err(UsageError::new(format!(
                "the pipeline is not valid UTF-8: {}",
                quote_name(&ops[0], QuoteStyle::Locale)
            )));
        }
        1 => Command::Pipeline(ops[0].clone()),
        _ if crate::applet_named(&ops[0]).is_some() => Command::Applet(ops),
        _ => Command::External(ops),
    };
    // watch mode: an attempt may take at most the period, as Docker's default timeout
    // equals its interval; a hung check would otherwise stop the watching for ever
    let attempt_timeout = match (&mode, dur_opt(m, o::ATTEMPT_TIMEOUT, true)?) {
        (_, Some(t)) => Some(t),
        (Mode::Watch { every, .. }, None) => Some(*every),
        (Mode::Wait { .. }, None) => None,
    };
    Ok(RetryArgs {
        command,
        tries: count_opt(m, o::TRIES)?,
        max_time: dur_opt(m, o::MAX_TIME, true)?,
        attempt_timeout,
        mode,
        final_failure,
        capture: capture(m)?,
        jitter: dur_opt(m, o::JITTER, false)?.filter(|d| !d.is_zero()),
        verbose: m.get_flag(o::VERBOSE),
        plan: m.get_flag(o::PLAN),
    })
}

#[cfg(test)]
pub fn matches_for(args: &[&str]) -> clap::ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("retry").chain(args.iter().copied()))
        .expect("clap")
}

#[cfg(test)]
pub fn parse_args(args: &[&str]) -> Result<RetryArgs, UsageError> {
    parse(&matches_for(args), &ParseCtx::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Option<Duration> {
        Some(Duration::from_millis(n))
    }

    #[test]
    fn durations_take_a_unit_and_default_to_seconds() {
        assert_eq!(duration("500ms"), ms(500));
        assert_eq!(duration("1.5s"), ms(1500));
        assert_eq!(duration("2"), ms(2000));
        assert_eq!(duration("2m"), ms(120_000));
        assert_eq!(duration("1h"), ms(3_600_000));
        assert_eq!(duration("1d"), ms(86_400_000));
        assert_eq!(duration("0"), ms(0));
        assert_eq!(duration(".5"), ms(500));
        for b in [
            "",
            "s",
            "-1",
            "+1",
            "1e3",
            "inf",
            "nan",
            "1.2.3",
            ".",
            "1 s",
            "1x",
            "99999999999d",
        ] {
            assert_eq!(duration(b), None, "{b:?}");
        }
    }

    #[test]
    fn one_operand_is_a_pipeline_and_more_are_a_program() {
        let a = parse_args(&["curl -fsS http://h/ | from json"]).unwrap();
        assert_eq!(
            a.command,
            Command::Pipeline("curl -fsS http://h/ | from json".into())
        );
        // the unit tests' registry holds `retry` alone; the goldens use the full binary
        let a = parse_args(&["--tries", "2", "retry", "--plan", "x"]).unwrap();
        assert_eq!(
            a.command,
            Command::Applet(vec!["retry".into(), "--plan".into(), "x".into()])
        );
        assert_eq!(a.tries, Some(2));
        let a = parse_args(&["--", "no-such-program-xyz", "-a"]).unwrap();
        assert!(matches!(a.command, Command::External(_)));
        let a = parse_args(&["/bin/true", "x"]).unwrap();
        assert!(
            matches!(a.command, Command::External(_)),
            "a path is no applet"
        );
        assert!(parse_args(&[]).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let bad = OsStr::from_bytes(b"cat \xff");
            let m = command()
                .try_get_matches_from([OsStr::new("retry"), bad])
                .unwrap();
            assert!(parse(&m, &ParseCtx::default()).is_err(), "not UTF-8");
        }
    }

    #[test]
    fn options_stop_at_the_command() {
        let a = parse_args(&["/bin/false", "--tries", "3"]).unwrap();
        assert_eq!(a.tries, None);
        assert_eq!(
            a.command,
            Command::External(vec!["/bin/false".into(), "--tries".into(), "3".into()])
        );
    }

    #[test]
    fn wait_defaults_and_watch_options() {
        let a = parse_args(&["true"]).unwrap();
        assert_eq!(
            a.mode,
            Mode::Wait {
                policy: Policy::Fixed,
                min_sleep: Duration::from_secs(1),
                max_sleep: Duration::from_secs(30),
                factor: 2.0
            }
        );
        let a = parse_args(&["--every", "5s", "--fail-after", "2", "true"]).unwrap();
        assert_eq!(
            a.mode,
            Mode::Watch {
                every: Duration::from_secs(5),
                fail_after: 2,
                recover_after: 1,
                every_attempt: false,
                start_period: Duration::ZERO,
            }
        );
        assert_eq!(
            a.attempt_timeout,
            Some(Duration::from_secs(5)),
            "watch: the period"
        );
        assert_eq!(a.jitter, None);
    }

    #[test]
    fn watch_defaults_follow_kubernetes_and_docker() {
        let a = parse_args(&["--every", "10s", "true"]).unwrap();
        let Mode::Watch {
            fail_after,
            recover_after,
            ..
        } = a.mode
        else {
            panic!()
        };
        assert_eq!((fail_after, recover_after), (3, 1));
        let a = parse_args(&["--every", "10s", "--attempt-timeout", "1s", "true"]).unwrap();
        assert_eq!(a.attempt_timeout, Some(Duration::from_secs(1)));
        // wait mode keeps no limit unless asked
        assert_eq!(parse_args(&["true"]).unwrap().attempt_timeout, None);
    }

    #[test]
    fn start_period_and_jitter() {
        let a = parse_args(&[
            "--every",
            "10s",
            "--start-period",
            "1m",
            "--jitter",
            "2s",
            "true",
        ])
        .unwrap();
        let Mode::Watch { start_period, .. } = a.mode else {
            panic!()
        };
        assert_eq!(start_period, Duration::from_secs(60));
        assert_eq!(a.jitter, Some(Duration::from_secs(2)));
        // zero jitter is no jitter; jitter works in wait mode too
        assert_eq!(parse_args(&["--jitter", "0", "true"]).unwrap().jitter, None);
        assert_eq!(
            parse_args(&["--jitter", "500ms", "true"]).unwrap().jitter,
            Some(Duration::from_millis(500))
        );
    }

    #[test]
    fn wrong_values_and_mixed_modes_are_usage_errors() {
        for bad in [
            &["--every", "0", "true"][..],
            &["--attempt-timeout", "0", "true"],
            &["--max-time", "0", "true"],
            &["--min-sleep", "-1", "true"],
            &["--min-sleep", "2s", "--max-sleep", "1s", "true"],
            &["--factor", "0.5", "true"],
            &["--factor", "inf", "true"],
            &["--factor", "+3", "true"],
            &["--tries", "0", "true"],
            &["--tries", "+3", "true"],
            &["--every", "1s", "--policy", "fixed", "true"],
            &["--every", "1s", "--min-sleep", "1s", "true"],
            &["--fail-after", "2", "true"],
            &["--every-attempt", "true"],
            &["--start-period", "1s", "true"],
            &["--every", "1s", "--start-period", "-1", "true"],
            &["--jitter", "x", "true"],
            &["--retry-on", "", "true"],
            &["--retry-on", "0", "true"],
            &["--retry-on", "256", "true"],
            &["--retry-on", "7,", "true"],
            &["--retry-on", "+7", "true"],
            &["--retry-on", "9-7", "true"],
            &["--stop-on", "a", "true"],
            &["--capture-max", "1K", "true"],
            &["--capture", "--capture-max", "0", "true"],
            &["--capture", "--capture-max", "17M", "true"],
            &["--capture", "--capture-max", "x", "true"],
            &["--retry-on", "3", "--stop-on", "1", "true"],
            &["--every", "1s", "--retry-on", "3", "true"],
            &["--every", "1s", "--stop-on", "1", "true"],
        ] {
            assert!(parse_args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn status_lists_say_which_failures_are_final() {
        let f = |a: &[&str]| parse_args(a).unwrap().final_failure;
        let never = f(&["true"]);
        assert!(!never.ends(1) && !never.ends(255));
        assert_eq!(never.gave_up_status(), 1);
        let on = f(&["--retry-on", "3,64-78", "true"]);
        assert!(!on.ends(3) && !on.ends(64) && !on.ends(78));
        assert!(on.ends(1) && on.ends(63) && on.ends(79));
        assert_eq!(on.gave_up_status(), 124);
        let stop = f(&["--stop-on", "22", "true"]);
        assert!(stop.ends(22) && !stop.ends(7));
        assert_eq!(stop.gave_up_status(), 124);
    }

    #[test]
    fn capture_keeps_64k_unless_told() {
        let c = |a: &[&str]| parse_args(a).unwrap().capture;
        assert_eq!(c(&["true"]), None);
        assert_eq!(c(&["--capture", "true"]), Some(65536));
        assert_eq!(c(&["--capture", "--capture-max", "1K", "true"]), Some(1024));
        assert_eq!(
            c(&["--capture", "--capture-max", "16M", "true"]),
            Some(MAX_CAPTURE)
        );
    }

    #[test]
    fn the_later_options_are_refused_as_unsupported() {
        for a in [
            &["--until", "x = 1", "true"][..],
            &["--until-all", "true"],
            &["--policy", "decorrelated", "true"],
        ] {
            let e = parse_args(a).unwrap_err();
            assert!(e.to_string().contains("not supported"), "{a:?}: {e}");
        }
    }
}
