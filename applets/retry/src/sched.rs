//! The schedule and the state machine (spec card §2, §4): pure, no I/O, so every policy,
//! cap, budget and transition has a unit test (card §9).

use crate::args::{Mode, Policy, RetryArgs};
use std::time::Duration;

/// The state after an attempt (card §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Healthy,
    Unhealthy,
    GaveUp,
    /// The command answered "no" for good (`--retry-on`/`--stop-on`): not tried again.
    Failed,
    /// `retry` ended without giving up: a caught SIGINT/SIGTERM, or a watch that reached
    /// `--tries`/`--max-time`. Its row replaces a retained "healthy" (F34).
    Stopped,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Starting => "starting",
            State::Healthy => "healthy",
            State::Unhealthy => "unhealthy",
            State::GaveUp => "gave_up",
            State::Failed => "failed",
            State::Stopped => "stopped",
        }
    }
}

/// Follows the attempts' results. *Wait*: `starting` until a success (`healthy`). *Watch*
/// (Docker's health states): from `starting` the first success is `healthy`, and
/// `fail_after` failures in a row are `unhealthy` from any state; `unhealthy` turns
/// `healthy` after `recover_after` successes in a row.
#[derive(Clone, Debug)]
pub struct Tracker {
    pub state: State,
    fails: u64,
    oks: u64,
    fail_after: u64,
    recover_after: u64,
}

impl Tracker {
    pub fn new(mode: &Mode) -> Tracker {
        let (fail_after, recover_after) = match mode {
            Mode::Wait { .. } => (u64::MAX, 1),
            Mode::Watch {
                fail_after,
                recover_after,
                ..
            } => (*fail_after, *recover_after),
        };
        Tracker {
            state: State::Starting,
            fails: 0,
            oks: 0,
            fail_after,
            recover_after,
        }
    }

    /// Records one attempt; returns the new state and whether it changed. `grace`: the
    /// start period is running and nothing succeeded yet, so a failure does not count.
    pub fn record(&mut self, ok: bool, grace: bool) -> (State, bool) {
        let before = self.state;
        if !ok && grace && self.state == State::Starting {
            return (self.state, false);
        }
        if ok {
            self.oks += 1;
            self.fails = 0;
            if self.state == State::Starting
                || (self.state == State::Unhealthy && self.oks >= self.recover_after)
            {
                self.state = State::Healthy;
            }
        } else {
            self.fails += 1;
            self.oks = 0;
            if self.state != State::Unhealthy && self.fails >= self.fail_after {
                self.state = State::Unhealthy;
            }
        }
        (self.state, self.state != before)
    }

    /// Wait mode ran out of tries or time.
    pub fn give_up(&mut self) -> (State, bool) {
        let before = self.state;
        self.state = State::GaveUp;
        (self.state, self.state != before)
    }

    /// A final failure (`--retry-on`/`--stop-on`).
    pub fn fail(&mut self) -> (State, bool) {
        let before = self.state;
        self.state = State::Failed;
        (self.state, self.state != before)
    }

    /// `retry` stops (a caught signal, or a watch that reached its tries or time).
    pub fn stop(&mut self) -> (State, bool) {
        let before = self.state;
        self.state = State::Stopped;
        (self.state, self.state != before)
    }
}

/// Wait mode: the sleep after the `n`th failed attempt (n ≥ 1). `fixed`: `min`;
/// `exponential`: `min × factor^(n-1)`, capped at `max`.
pub fn wait_sleep(mode: &Mode, n: u64) -> Duration {
    match mode {
        Mode::Wait {
            policy: Policy::Fixed,
            min_sleep,
            ..
        } => *min_sleep,
        Mode::Wait {
            policy: Policy::Exponential,
            min_sleep,
            max_sleep,
            factor,
        } => {
            let mut s = min_sleep.as_secs_f64();
            let cap = max_sleep.as_secs_f64();
            for _ in 1..n {
                if s >= cap {
                    break;
                }
                s *= factor;
            }
            Duration::from_secs_f64(s.min(cap))
        }
        Mode::Watch { .. } => Duration::ZERO,
    }
}

/// A duration as the card's examples write it: `250ms`, `1s`, `1.5s`, `2m`, `1h`.
pub fn fmt_dur(d: Duration) -> String {
    let ms = d.as_millis();
    if ms == 0 && !d.is_zero() {
        return format!("{}us", d.as_micros());
    }
    if ms < 1000 {
        return format!("{ms}ms");
    }
    if ms % 3_600_000 == 0 {
        return format!("{}h", ms / 3_600_000);
    }
    if ms % 60_000 == 0 {
        return format!("{}m", ms / 60_000);
    }
    if ms % 1000 == 0 {
        return format!("{}s", ms / 1000);
    }
    let s = format!("{:.3}", ms as f64 / 1000.0);
    format!("{}s", s.trim_end_matches('0'))
}

/// The most attempts `--plan` lists (card §2): a schedule is read by people.
pub const PLAN_MAX: u64 = 100;

/// `--plan` (card §2): when each attempt would start, assuming attempts take no time.
pub fn plan_lines(a: &RetryArgs) -> Vec<String> {
    let limit = a.tries.unwrap_or(10).min(PLAN_MAX);
    let plus = a
        .jitter
        .map(|j| format!(" + up to {}", fmt_dur(j)))
        .unwrap_or_default();
    let first = match a.jitter {
        Some(j) => format!("attempt 1: after up to {} (--jitter)", fmt_dur(j)),
        None => "attempt 1: at once".to_string(),
    };
    let mut out = vec![first];
    let mut at = Duration::ZERO;
    for n in 2..=limit {
        let (step, line) = match &a.mode {
            Mode::Wait { .. } => {
                let s = wait_sleep(&a.mode, n - 1);
                (s, format!("attempt {n}: after {}{plus}", fmt_dur(s)))
            }
            Mode::Watch { every, .. } => {
                let t = at + *every;
                (*every, format!("attempt {n}: at {}{plus}", fmt_dur(t)))
            }
        };
        at += step;
        if a.max_time.is_some_and(|m| at >= m) {
            out.push(format!(
                "out of time at {}",
                fmt_dur(a.max_time.unwrap_or_default())
            ));
            return out;
        }
        out.push(line);
    }
    match a.tries {
        None => out.push("and so on (no --tries)".to_string()),
        Some(t) if t > limit => out.push(format!("and so on, to attempt {t}")),
        Some(_) => {}
    }
    out
}

/// `secs` since the epoch as `YYYY-MM-DDTHH:MM:SSZ` (UTC), for the watch mode's text.
pub fn utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_args;

    fn mode(args: &[&str]) -> Mode {
        let mut v = args.to_vec();
        v.push("true");
        parse_args(&v).unwrap().mode
    }

    fn secs(v: &[f64]) -> Vec<Duration> {
        v.iter().map(|s| Duration::from_secs_f64(*s)).collect()
    }

    #[test]
    fn fixed_sleeps_the_same_and_exponential_grows_to_the_cap() {
        let m = mode(&["--min-sleep", "2s"]);
        assert_eq!(
            (1..=4).map(|n| wait_sleep(&m, n)).collect::<Vec<_>>(),
            secs(&[2.0; 4])
        );
        let m = mode(&["--policy", "exponential", "--max-sleep", "8s"]);
        assert_eq!(
            (1..=7).map(|n| wait_sleep(&m, n)).collect::<Vec<_>>(),
            secs(&[1.0, 2.0, 4.0, 8.0, 8.0, 8.0, 8.0])
        );
        let m = mode(&[
            "--policy",
            "exponential",
            "--factor",
            "1.5",
            "--min-sleep",
            "100ms",
        ]);
        assert_eq!(wait_sleep(&m, 3), Duration::from_secs_f64(0.225));
        // a huge attempt number stays at the cap, quickly
        let m = mode(&["--policy", "exponential"]);
        assert_eq!(wait_sleep(&m, u64::MAX), Duration::from_secs(30));
        let m = mode(&[
            "--policy",
            "exponential",
            "--min-sleep",
            "0",
            "--max-sleep",
            "0",
        ]);
        assert_eq!(wait_sleep(&m, 5), Duration::ZERO);
    }

    #[test]
    fn wait_states() {
        let mut t = Tracker::new(&mode(&[]));
        assert_eq!(t.record(false, false), (State::Starting, false));
        assert_eq!(t.record(false, false), (State::Starting, false));
        assert_eq!(t.record(true, false), (State::Healthy, true));
        let mut t = Tracker::new(&mode(&[]));
        t.record(false, false);
        assert_eq!(t.give_up(), (State::GaveUp, true));
    }

    #[test]
    fn watch_states_follow_the_thresholds() {
        let mut t = Tracker::new(&mode(&[
            "--every",
            "1s",
            "--fail-after",
            "3",
            "--recover-after",
            "2",
        ]));
        let seq = [
            (false, State::Starting, false),
            (true, State::Healthy, true),
            (false, State::Healthy, false),
            (false, State::Healthy, false),
            (true, State::Healthy, false),
            (false, State::Healthy, false),
            (false, State::Healthy, false),
            (false, State::Unhealthy, true),
            (false, State::Unhealthy, false),
            (true, State::Unhealthy, false),
            (false, State::Unhealthy, false),
            (true, State::Unhealthy, false),
            (true, State::Healthy, true),
        ];
        for (i, (ok, s, c)) in seq.into_iter().enumerate() {
            assert_eq!(t.record(ok, false), (s, c), "attempt {}", i + 1);
        }
        // from starting, fail-after failures are unhealthy too
        let mut t = Tracker::new(&mode(&["--every", "1s", "--fail-after", "2"]));
        assert_eq!(t.record(false, false), (State::Starting, false));
        assert_eq!(t.record(false, false), (State::Unhealthy, true));
        // defaults (Kubernetes, Docker): three failures, one success
        let mut t = Tracker::new(&mode(&["--every", "1s"]));
        assert_eq!(t.record(true, false), (State::Healthy, true));
        assert_eq!(t.record(false, false), (State::Healthy, false));
        assert_eq!(t.record(false, false), (State::Healthy, false));
        assert_eq!(t.record(false, false), (State::Unhealthy, true));
        assert_eq!(t.record(true, false), (State::Healthy, true));
    }

    #[test]
    fn the_start_period_does_not_count_failures() {
        let mut t = Tracker::new(&mode(&["--every", "1s", "--fail-after", "2"]));
        for _ in 0..5 {
            assert_eq!(t.record(false, true), (State::Starting, false));
        }
        // the period is over: failures count from here
        assert_eq!(t.record(false, false), (State::Starting, false));
        assert_eq!(t.record(false, false), (State::Unhealthy, true));
        // a success during the period ends it
        let mut t = Tracker::new(&mode(&["--every", "1s", "--fail-after", "1"]));
        assert_eq!(t.record(true, true), (State::Healthy, true));
        assert_eq!(t.record(false, true), (State::Unhealthy, true));
    }

    #[test]
    fn stopping_is_a_change_once() {
        let mut t = Tracker::new(&mode(&["--every", "1s"]));
        t.record(true, false);
        assert_eq!(t.stop(), (State::Stopped, true));
        assert_eq!(t.stop(), (State::Stopped, false));
    }

    #[test]
    fn durations_print_as_written() {
        let d = Duration::from_millis;
        assert_eq!(fmt_dur(d(0)), "0ms");
        assert_eq!(fmt_dur(d(250)), "250ms");
        assert_eq!(fmt_dur(d(1000)), "1s");
        assert_eq!(fmt_dur(d(1500)), "1.5s");
        assert_eq!(fmt_dur(d(1234)), "1.234s");
        assert_eq!(fmt_dur(d(120_000)), "2m");
        assert_eq!(fmt_dur(d(90_000)), "90s");
        assert_eq!(fmt_dur(d(7_200_000)), "2h");
        assert_eq!(fmt_dur(Duration::from_micros(5)), "5us");
    }

    #[test]
    fn plans() {
        let p = |a: &[&str]| plan_lines(&parse_args(a).unwrap());
        assert_eq!(
            p(&[
                "--policy",
                "exponential",
                "--tries",
                "6",
                "--max-sleep",
                "8s",
                "true"
            ]),
            [
                "attempt 1: at once",
                "attempt 2: after 1s",
                "attempt 3: after 2s",
                "attempt 4: after 4s",
                "attempt 5: after 8s",
                "attempt 6: after 8s"
            ]
        );
        assert_eq!(
            p(&["--min-sleep", "10s", "--max-time", "25s", "true"]),
            [
                "attempt 1: at once",
                "attempt 2: after 10s",
                "attempt 3: after 10s",
                "out of time at 25s"
            ]
        );
        assert_eq!(p(&["--tries", "1", "true"]), ["attempt 1: at once"]);
        assert_eq!(
            p(&["--every", "5s", "--tries", "3", "true"]),
            [
                "attempt 1: at once",
                "attempt 2: at 5s",
                "attempt 3: at 10s"
            ]
        );
        assert_eq!(
            p(&["--every", "10s", "--jitter", "2s", "--tries", "2", "true"]),
            [
                "attempt 1: after up to 2s (--jitter)",
                "attempt 2: at 10s + up to 2s"
            ]
        );
        assert_eq!(
            p(&["--jitter", "500ms", "--tries", "2", "true"]),
            [
                "attempt 1: after up to 500ms (--jitter)",
                "attempt 2: after 1s + up to 500ms"
            ]
        );
        let l = p(&["--tries", "99999999999", "true"]);
        assert_eq!(l.len(), 101);
        assert_eq!(l[100], "and so on, to attempt 99999999999");
        let l = p(&["true"]);
        assert_eq!(l.len(), 11);
        assert_eq!(l[10], "and so on (no --tries)");
    }

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_796_700_098), "2026-12-08T03:21:38Z");
        assert_eq!(utc(951_825_600), "2000-02-29T12:00:00Z");
        assert_eq!(utc(-1), "1969-12-31T23:59:59Z");
    }
}
