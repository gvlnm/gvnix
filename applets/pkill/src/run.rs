//! `pkill`: one snapshot, `pgrep`'s matcher, and for every target it selects the pin, the
//! match run again on the pinned process, and only then the signal
//! (docs/applets/pkill.md §1).
//!
//! The order is what makes it safe. The snapshot says who matched a moment ago; a pid can
//! name a different process by the time `kill` would run. [`RunCtx::open_process`] pins the
//! pid (a pidfd on Linux, api-0.82) and reads it again, so `ProcHandle::info` describes the
//! process the pid still names; matching that, and sending through the handle, cannot reach
//! a stranger that reused the number (§7.7, `cargo xtask proc-race`).
//!
//! The exit status is procps' `return !kill_count;` (pgrep.c:1163): 0 when at least one
//! signal went, 1 when none did — including "nothing matched at all".

use applet_pgrep::matcher::{self, Matcher, OwnIds};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ProcInfo, Signalled, Want, errno_name};

use crate::args::{Display, PkillArgs};
use crate::schema::PKILL;
use crate::upstream::pkill::{kill_failed, long_name_warning};

/// What came of one target (the `result` of spec card §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Result_ {
    /// The signal went (or, for `0`, the check said it could).
    Sent,
    /// It was there in the snapshot and is not any more: exited, or its pid was taken by a
    /// process that does not match.
    Gone,
    /// The policy refused it, or the send failed (`EPERM`).
    Denied,
}

impl Result_ {
    /// The `Str` of §4.
    pub fn as_str(self) -> &'static str {
        match self {
            Result_::Sent => "sent",
            Result_::Gone => "gone",
            Result_::Denied => "denied",
        }
    }
}

pub fn run(a: &PkillArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // procps prints these from inside its option loop and exits 0 there (pgrep.c:
        // 1082-1084): no criteria check, no snapshot, no pattern, and above all no signal.
        let text = match d {
            Display::Help => crate::args::USAGE_TEXT.to_string(),
            Display::Version => crate::args::version_text(),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    if let Some(msg) = &a.signal_error {
        // An unknown `--signal` value: pgrep.c:922-924 writes the message with a plain
        // `fprintf`, not `xerrx`, so it carries no `pkill: ` prefix, and the usage that follows
        // it (`usage ('?')`, exit 2) starts on the next line — the newline is USAGE_TEXT's own
        // leading one. The core renders a `UsageError` as `pkill: <message>` plus the hint with
        // a blank line between (04 §5), so the text is written here instead, before the process
        // table is read and before anything is signalled (pkill's CONTRACT_REQUEST.md §1,
        // pgrep's review 0.1.1 finding 4). Measured: `cargo xtask gnu-run pkill -- --signal foo
        // nosuchprocess`.
        let _ = io
            .err()
            .bytes(format!("{msg}{}", crate::args::USAGE_TEXT).as_bytes());
        return Ok(Status::code(2));
    }
    let snap = ctx.processes(Want::default()).map_err(|e| {
        if e.kind() == std::io::ErrorKind::Unsupported {
            // spec card §6: no process table is pkill's `EXIT_FATAL` (3), which the core
            // reports as `pkill: <message>`.
            RunError::Other(e.to_string())
        } else {
            RunError::Io(e)
        }
    })?;
    let own = ctx.own_pid();
    // `-g 0` and `-s 0` mean our own group and session (pgrep.c:419, 431), as in pgrep.
    let own_ids = own
        .and_then(|me| snap.procs.iter().find(|p| p.pid == me))
        .map(|p| OwnIds {
            pgid: i64::from(p.pgid),
            sid: i64::from(p.sid),
        });
    // The account names of `-u`, `-U` and `-G`, resolved exactly where pgrep resolves them
    // (`conv_uid`/`conv_gid` in the option loop): a name it cannot find is its message and
    // exit 2, before any process is touched.
    let sel = match matcher::resolve(&a.query, own_ids, &mut |kind, word| match kind {
        matcher::NameKind::Group => ctx
            .group_by_name(word)
            .ok()
            .flatten()
            .map(|g| i64::from(g.gid)),
        _ => ctx
            .passwd_by_name(word)
            .ok()
            .flatten()
            .map(|u| i64::from(u.uid)),
    }) {
        Ok(s) => s,
        Err(msg) => {
            let _ = io.err().bytes(format!("pkill: {msg}\n").as_bytes());
            return Ok(Status::code(2));
        }
    };
    // Compiled once in `parse()` for the error ordering, dropped with the parse, so again
    // here; `Err` is unreachable (the same pattern compiled there).
    let re = a
        .query
        .compile()
        .map_err(|e| RunError::Other(format!("regex error: {e}")))?;
    let m = Matcher::new(a.query.clone(), Some(re), sel);
    let refs: Vec<&ProcInfo> = snap.procs.iter().collect();
    // procps' `select_procs`: the criteria, the pattern, `-n`/`-o` reduced to one, ourselves
    // left out (`Matcher::passes`, pgrep.c:692-693 — spec card §7.5).
    let targets = m.rows(&refs, own);

    // pgrep.c:808-812, at the end of `select_procs` and so before anything is sent: a plain
    // pattern longer than the kernel's 15-byte name can only match the whole command line.
    // The same words as pgrep's, with pkill's name in the second line, because the option it
    // suggests belongs to the program that is answering.
    if targets.is_empty() && a.query.warns_long_pattern() {
        let _ = io
            .err()
            .bytes(format!("pkill: {}\n", long_name_warning("pkill")).as_bytes());
    }

    let present = io.out().schema().present.clone();
    let signal = a.signal_label();
    let mut sent = 0u64;
    for p in targets {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let (comm, outcome, why) = send_one(ctx, &m, own, p, a.signal);
        if outcome == Result_::Sent {
            sent += 1;
        }
        // procps' `xwarn(_("killing pid %ld failed"))` (pgrep.c:1160), which prints
        // `pkill: killing pid N failed: <strerror>`. It is a plain line, not an error
        // record: the core would take a worst status of 1 from a record, and procps leaves
        // the status to `!kill_count` — one target refused does not fail a run whose other
        // signals went (spec card §7.1, §7.2).
        if let Some(why) = why {
            let _ = io
                .err()
                .bytes(format!("pkill: {}\n", kill_failed(p.pid, &why)).as_bytes());
        }
        let mut row = io.out().row();
        if present[PKILL::PID as usize] {
            row = row.set(PKILL::PID, u64::from(p.pid));
        }
        if present[PKILL::COMM as usize] {
            row = row.set(PKILL::COMM, comm);
        }
        if present[PKILL::SIGNAL as usize] {
            row = row.set(PKILL::SIGNAL, signal.clone());
        }
        if present[PKILL::RESULT as usize] {
            row = row.set(PKILL::RESULT, outcome.as_str());
        }
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    if sent == 0 {
        // `return !kill_count` (pgrep.c:1163): nothing matched, or nothing could be
        // signalled.
        return Ok(Status::code(1));
    }
    Ok(io.status())
}

/// One target: pin it, match it again, send. Returns the name to report (the pinned
/// process's own, when there is one — that is the process the row is about), the outcome,
/// and procps' reason text when the send failed.
///
/// A pin that is not the snapshot's process is `Gone` and is never signalled: `open_process`
/// read whoever holds the pid now, and if that one does not match, it must not feel the
/// signal (api-0.82, §1).
fn send_one(
    ctx: &RunCtx,
    m: &Matcher,
    own: Option<u32>,
    p: &ProcInfo,
    sig: i32,
) -> (String, Result_, Option<String>) {
    let h = match ctx.open_process(p.pid, Want::default()) {
        Ok(Some(h)) => h,
        // already exited: procps' `if (errno == ESRCH) continue;` ("gone now, which is OK",
        // pgrep.c:1157-1159), which is §4's `gone` and prints nothing
        Ok(None) => return (p.comm.clone(), Result_::Gone, None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (p.comm.clone(), Result_::Gone, None);
        }
        // A pin that could not be made for any other reason (not the process's fault, and
        // not something to retry blindly): the row says `gone` — nothing was signalled — and
        // the reason goes out as procps' failure line. procps has no counterpart for a
        // pidfd it cannot open; stopping the whole run over one target would not be like it.
        Err(e) => return (p.comm.clone(), Result_::Gone, Some(error_text(&e))),
    };
    let info = h.info();
    // The match run again, on the pinned process, with the same matcher and the same
    // self-exclusion (`Matcher::passes`, pgrep.c:712-780). §4: a pid reused by a process
    // that does not match is `gone`.
    if !m.passes(info, own) {
        return (info.comm.clone(), Result_::Gone, None);
    }
    match ctx.signal(&h, sig) {
        Ok(Signalled::Sent) => (info.comm.clone(), Result_::Sent, None),
        // exited between the pin and the send: through the pin no other process is reached,
        // and procps calls ESRCH nothing at all
        Ok(Signalled::Gone) => (info.comm.clone(), Result_::Gone, None),
        // the policy refused this pid (`ctx.signal` asked for `Admin` on it, §5)
        Err(RunError::Denied(why)) => (info.comm.clone(), Result_::Denied, Some(why)),
        Err(RunError::Io(e)) if errno_name(&e) == Some("ESRCH") => {
            (info.comm.clone(), Result_::Gone, None)
        }
        // `EPERM` and everything else §7.2: `denied`, its `strerror`, and the others go on
        // being signalled.
        Err(RunError::Io(e)) => (info.comm.clone(), Result_::Denied, Some(error_text(&e))),
        // no process table (already taken above) or a pattern that cannot compile: fatal
        Err(e) => (info.comm.clone(), Result_::Gone, Some(reason_of(&e))),
    }
}

/// The text of a `RunError` that is not an I/O error, for the failure line.
fn reason_of(e: &RunError) -> String {
    match e {
        RunError::Denied(why) => why.clone(),
        RunError::Other(why) => why.clone(),
        RunError::Unsupported { feature, os } => format!("{feature} is not supported on {os}"),
        RunError::Io(e) => error_text(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_results_are_the_cards_fourth_field() {
        assert_eq!(Result_::Sent.as_str(), "sent");
        assert_eq!(Result_::Gone.as_str(), "gone");
        assert_eq!(Result_::Denied.as_str(), "denied");
    }
}
