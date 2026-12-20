use crate::sched::utc;
use crate::schema::RETRY;
use gvnix_applet_api::prelude::*;
use std::io;

/// `retry`'s text (spec card §4): nothing in wait mode (a start-up wait is silent), and in
/// watch mode one line per row it emits:
/// `2026-12-08T10:00:05Z attempt 7: unhealthy (exit 7)`.
pub struct RetryText {
    pub watch: bool,
}

/// One watch-mode line, from a row.
pub fn line(r: &RowRef<'_>) -> String {
    let started = match r.get(RETRY::STARTED) {
        Value::Time(ns) => utc(ns.div_euclid(1_000_000_000)),
        _ => String::new(),
    };
    let n = match r.get(RETRY::ATTEMPT) {
        Value::I64(n) => *n,
        _ => 0,
    };
    let state = match r.get(RETRY::STATE) {
        Value::Str(s) => s.to_string(),
        _ => String::new(),
    };
    let why = match (r.get(RETRY::ERROR), r.get(RETRY::STATUS)) {
        (Value::Str(e), _) => e.to_string(),
        (_, Value::I64(s)) => format!("exit {s}"),
        _ => String::new(),
    };
    format!("{started} attempt {n}: {state} ({why})\n")
}

impl TextFormatter for RetryText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter) -> io::Result<()> {
        if self.watch {
            w.write_all(line(r).as_bytes())?;
        }
        Ok(())
    }
}
