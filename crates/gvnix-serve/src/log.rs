//! `gvnix serve --logs LEVEL` (owner 2026-12-12): what the server does, on stderr, one line
//! each: `2026-12-12T16:31:38Z WARN wrong password from 192.168.1.40`. Levels: error, warn
//! (the default), info (every run's start and end, cancels), debug (every request).

use std::io::Write as _;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
}

impl Level {
    /// From `Args::logs` (0 error … 3 debug).
    pub fn from_u8(n: u8) -> Level {
        match n {
            0 => Level::Error,
            1 => Level::Warn,
            2 => Level::Info,
            _ => Level::Debug,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }
}

static LEVEL: AtomicU8 = AtomicU8::new(Level::Warn as u8);

pub fn set(l: Level) {
    LEVEL.store(l as u8, Ordering::Relaxed);
}

pub fn on(l: Level) -> bool {
    l as u8 <= LEVEL.load(Ordering::Relaxed)
}

/// One line on stderr; a closed stderr is ignored (it must not stop the server).
pub fn line(l: Level, msg: &str) {
    if on(l) {
        let t = crate::crypto::iso_time(crate::crypto::now());
        let _ = writeln!(std::io::stderr(), "{t} {} {msg}", l.name());
    }
}

/// `log!(Info, "run {id} started")`
#[macro_export]
macro_rules! log {
    ($l:ident, $($t:tt)*) => {
        if $crate::log::on($crate::log::Level::$l) {
            $crate::log::line($crate::log::Level::$l, &format!($($t)*));
        }
    };
}
