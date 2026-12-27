//! The row schema (docs/applets/kill.md §4).
//!
//! §4: "`{pid, signal, result}` as pkill's". The four fields of `proc.kill@1` are defined by
//! docs/applets/pkill.md §4 — this applet's rows are the same record, and §4.1 activates
//! three of them by default. The fourth, `comm`, join 0.1.1 (job 326): the row never carried
//! it, so `--select pid,comm` printed an empty column; now a run whose query names `comm`
//! reads it from the pinned process, as `ps`/`pgrep` do, and leaves it empty for a pid that
//! is gone. `kill` is given pids, so a run no query touches still learns no name.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub KILL = "proc.kill" @ 1 {
        pid    : U64 [Free] "the target (docs/applets/kill.md §4)" ; platforms = LINUX | MACOS | WINDOWS,
        comm   : Str [Free] "its name; `kill` names no field it did not read, so this one stays unlisted" ; platforms = LINUX | MACOS | WINDOWS,
        signal : Str [Free] "signal name, `0` for the check" ; platforms = LINUX | MACOS | WINDOWS,
        result : Str [Free] "`sent`, `gone` (no such process), `denied` (policy or EPERM), `failed` (the signal number is not one)" ; platforms = LINUX | MACOS | WINDOWS,
    }
}

/// The schema of kill's rows: §4's three fields always, and `comm` only when the query
/// names it (`asks_comm`; job 326).
pub fn row(asks_comm: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if asks_comm {
        &["pid", "comm", "signal", "result"]
    } else {
        &["pid", "signal", "result"]
    };
    Ok(Arc::new(
        KILL::schema().with_present(names).map_err(PlanError::new)?,
    ))
}

/// The values of `result` (§4, plus `failed` for a signal number the kernel refuses).
pub const SENT: &str = "sent";
pub const GONE: &str = "gone";
pub const DENIED: &str = "denied";
pub const FAILED: &str = "failed";

/// `signal` as §4 describes it: the signal's name, and `0` for the check that only asks
/// whether a process could be signalled. procps has no name for 0 (local/signals.c's table
/// starts at 1), so the number stands in.
pub fn signal_text(sig: i32) -> String {
    match gvnix_applet_api::signal_name(sig) {
        Some(n) if sig != 0 => n.to_string(),
        _ => sig.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_fields_of_the_card_are_present_and_in_its_order() {
        let s = row(false).unwrap();
        assert_eq!(s.id.to_string(), "proc.kill@1");
        assert_eq!(s.present_names(), ["pid", "signal", "result"]);
        // `comm` is the fourth field of the schema pkill shares (§4 "as pkill's"), declared
        // and activated only when a query names it.
        assert_eq!(
            s.fields.iter().map(|f| &*f.path).collect::<Vec<_>>(),
            ["pid", "comm", "signal", "result"]
        );
        let q = row(true).unwrap();
        assert_eq!(q.present_names(), ["pid", "comm", "signal", "result"]);
    }

    #[test]
    fn the_signal_is_named_and_zero_is_the_check() {
        assert_eq!(signal_text(15), "TERM");
        assert_eq!(signal_text(1), "HUP");
        assert_eq!(signal_text(0), "0");
        // procps' table has no name above 31; `signal_name` answers with the number's text.
        assert_eq!(signal_text(64), "64");
    }
}
