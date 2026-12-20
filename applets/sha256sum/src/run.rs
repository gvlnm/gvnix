//! The run: the core's `gvnix_applet_api::checksum::run` with this program (api-0.110).
//!
//! Both runs (digest each operand, or check the lists the operands hold), their streaming,
//! their line-at-a-time handover, and every answer to a stopped or failed output were this
//! file's and are now the core's, moved with their unit tests. What stays here are the
//! tests that run the whole applet through `crate::harness`: they are the proof that the
//! move changed nothing this applet does.

use crate::args::{PROGRAM, Sha256sumArgs};
use gvnix_applet_api::prelude::*;

pub fn run(a: &Sha256sumArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    gvnix_applet_api::checksum::run(&PROGRAM, a, ctx, io)
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use super::*;

    /// A closed stdout ends the run the way the shell's `SIGPIPE` does: 141, silently,
    /// and the rest of the list is never read. At the tip 30be7a4 this was 0 and the
    /// whole list was read (`sha256sum -c big | true` is 141 for GNU 9.4, measured).
    #[test]
    fn a_closed_stdout_ends_a_check_run_with_141() {
        use crate::harness::{ABC, dir, run_closed};

        let d = dir("run-closed-pipe");
        d.write("a.txt", "abc");
        // A list of 20 000 verdicts: the run meets the closed stdout at the first
        // row it hands over (`hand_over`), so the rest of the list is never read —
        // at the round-2 tip it was read to the end, because the only failed write
        // was the end-of-run flush.
        let list = format!("{}  a.txt\n", ABC).repeat(20_000);
        d.write("l", &list);
        let r = run_closed(&["-c", "l"], d.path(), b"");
        assert_eq!(r.code, 141, "GNU dies of SIGPIPE at a closed stdout");
        assert_eq!(r.stderr, b"", "the death is silent: no message");
    }

    /// A run of the review's round-3 item 3a: a row reaches the reader before the
    /// next operand, or the next list line, is read. Its stdin records what had
    /// reached the sink each time it was read: in-process the run and its input share
    /// a thread, so the snapshot is what a reader at the other end of the pipe would
    /// have had when it waited — the inside view of the review's `live.py`, which
    /// does the same from outside with `select`. Without the handover in
    /// `emit_digest` the first snapshot is empty: the row is still in the port's
    /// 64 KiB buffer.
    #[test]
    fn a_digest_row_reaches_the_reader_before_the_next_operand_is_read() {
        use crate::harness::{ABC, Peeking, Tape, dir, run_tape};

        let d = dir("handover-digest");
        d.write("a", "abc");
        let t = Tape::open();
        // Two operands: the file `a`, then the stage input, which is read only after
        // `a` has been digested and its row written.
        let stdin = Peeking::over(b"x\n", t.clone());
        let r = run_tape(&["a", "-"], d.path(), Box::new(stdin.clone()), t);
        assert_eq!(r.code, 0, "stderr: {}", r.err());
        let seen = stdin.seen();
        assert!(!seen.is_empty(), "the stage input was never read");
        let row = format!("{ABC}  a\n");
        let first = text_of(&seen[0]);
        assert!(
            first.contains(&row),
            "the reader held [{}] when the stage input was read",
            first,
        );
        assert!(r.out().starts_with(&row), "stdout: {}", r.out());
    }

    /// The same for `-c`, the review's `-c, the list waits`: the verdict for a line
    /// is in the reader's hands before the next line of the list is read. Without
    /// the handover in `emit_verdict`, snapshot `k` holds none of the verdicts for
    /// the lines before it.
    #[test]
    fn a_check_verdict_reaches_the_reader_before_the_next_list_line_is_read() {
        use crate::harness::{ABC, Peeking, Tape, dir, run_tape};

        let d = dir("handover-check");
        let names = ["a", "b", "c", "d"];
        for n in names {
            d.write(n, "abc");
        }
        let list = format!("{ABC}  a\n{ABC}  b\n{ABC}  c\n{ABC}  d\n");
        let t = Tape::open();
        let stdin = Peeking::over(list.as_bytes(), t.clone());
        // The list is the stage input, and it arrives one line per read.
        let r = run_tape(&["-c", "-"], d.path(), Box::new(stdin.clone()), t);
        assert_eq!(r.code, 0, "stderr: {}", r.err());
        assert_eq!(r.out(), "a: OK\nb: OK\nc: OK\nd: OK\n");
        let seen = stdin.seen();
        assert!(
            seen.len() >= 4,
            "the list arrived in {} reads, not one per line",
            seen.len(),
        );
        for k in 1..4 {
            let at = text_of(&seen[k]);
            let name = format!("{}: OK\n", names[k - 1]);
            assert!(
                at.contains(&name),
                "reading line {} of the list began with [{}]",
                k,
                at,
            );
        }
    }

    /// Item 3b: a closed pipe after an earlier soft error still ends with 141, in
    /// both paths. Measured against GNU 9.4: `sha256sum nope a… | true` and
    /// `sha256sum -c nope l5.sum | true` are both 141 — the `nope` message sets
    /// the status to 1 on the way, and a `SIGPIPE` death replaces it. With
    /// `io.set_failed(141)` back in `run_end`, both of the assertions below read 1.
    #[test]
    fn a_closed_pipe_after_an_earlier_error_still_ends_with_141() {
        use crate::harness::{ABC, dir, run_closed};

        let d = dir("closed-after-error");
        d.write("a", "abc");
        d.write("l", &format!("{ABC}  a\n").repeat(200));
        // The digest path: an operand that is not there, then one that is.
        let r = run_closed(&["nope", "a"], d.path(), b"");
        assert!(
            r.err().contains("nope: No such file or directory"),
            "the message for an operand that is not there is still required: [{}]",
            r.err(),
        );
        assert_eq!(
            r.code,
            141,
            "an earlier failure must not decide this: [{}]",
            r.err()
        );
        // The check path: a list operand that is not there, then a real list.
        let r = run_closed(&["-c", "nope", "l"], d.path(), b"");
        assert!(
            r.err().contains("nope: No such file or directory"),
            "the message for a list that is not there is still required: [{}]",
            r.err(),
        );
        assert_eq!(
            r.code,
            141,
            "the list after it is closed too: [{}]",
            r.err()
        );
    }

    /// A closed stdout ends the whole run in the digest path: measured against
    /// GNU 9.4, `sha256sum a nope | true` is 141 with an empty stderr — the death
    /// is at the row for `a`, so the operand after it is never opened and no
    /// message for it is printed. If the run does not stop at the row, the `nope`
    /// message appears.
    #[test]
    fn a_closed_stdout_stops_a_digest_run_at_the_row() {
        use crate::harness::{dir, run_closed};

        let d = dir("closed-stop-digest");
        d.write("a", "abc");
        let r = run_closed(&["a", "nope"], d.path(), b"");
        assert_eq!(r.code, 141, "stderr: {}", r.err());
        assert_eq!(
            r.err(),
            "",
            "GNU never reaches `nope`: stderr is [{}]",
            r.err()
        );
    }

    /// A closed stdout ends the whole run at the two verdicts that write a line
    /// (`OK` and `FAILED open or read`), so the rest of the list is left unread.
    /// Measured against the host's GNU 9.4: `yes '<digest>  a' | sha256sum -c -
    /// | true` dies of `SIGPIPE` at the first line, and the same with a directory
    /// named. The list is bounded at a few MiB so a run that does not stop fails an
    /// assertion instead of reading forever.
    #[test]
    fn a_closed_stdout_stops_a_check_run_at_each_verdict() {
        use crate::harness::{ABC, Counted, Tape, dir, run_tape};

        let d = dir("closed-stop-check");
        d.write("a", "abc");
        d.mkdir("adir");
        let cases = [
            (["-c", "-"], format!("{ABC}  a\n"), "OK"),
            (["-c", "-"], format!("{ABC}  adir\n"), "FAILED open or read"),
        ];
        for (args, line, what) in cases {
            let list = line.repeat(40_000);
            let total = list.len();
            let stdin = Counted::over(list.as_bytes(), 4096);
            let r = run_tape(&args, d.path(), Box::new(stdin.clone()), Tape::gone());
            assert_eq!(r.code, 141, "{}: stderr: {}", what, r.err());
            let taken = stdin.taken();
            assert!(
                taken * 4 < total,
                "{}: the run read {} of {} bytes of the list after a closed stdout, and did not stop",
                what,
                taken,
                total,
            );
        }
    }

    /// The third verdict row, `missing`, is the exception: with `--ignore-missing`
    /// a missing file has no line at all (GNU's empty branch, `src/digest.c:1239
    /// -1241`), so no bytes ever reach a stdout and a closed pipe is never met.
    /// Measured against the host's GNU 9.4 (`sha256sum -c --ignore-missing l |
    /// true` prints `l: no file was verified` and exits 1, with the whole list read)
    /// the run must NOT stop here: the row is handed over for a consumer that reads
    /// rows, and a text run reads its list to the end.
    #[test]
    fn an_ignored_missing_line_does_not_stop_a_check_run() {
        use crate::harness::{ABC, Counted, Tape, dir, run_tape};

        let d = dir("closed-stop-missing");
        let list = format!("{ABC}  nope\n").repeat(4000);
        let stdin = Counted::over(list.as_bytes(), 4096);
        let r = run_tape(
            &["-c", "--ignore-missing", "-"],
            d.path(),
            Box::new(stdin.clone()),
            Tape::gone(),
        );
        assert_eq!(
            r.code,
            1,
            "the list ends with the tally's answer: {}",
            r.err()
        );
        assert!(
            r.err().contains("no file was verified"),
            "stderr: {}",
            r.err()
        );
        assert_eq!(
            stdin.taken(),
            list.len(),
            "a `missing` line writes nothing: no write can fail"
        );
    }

    /// Every write of a 2000-operand run is one whole row.
    /// line buffering, in its own words (`src/digest.c:1363-1365`): "to ensure
    /// lines are written atomically and immediately so that processes running in
    /// parallel do not intersperse their output" — which is what the review's
    /// `parallel.sh` measures (272 mixed lines in ten gvnix runs before this round,
    /// GNU's 0). The writer keeps the calls apart; with the handover out of
    /// `emit_digest` the port fills its 64 KiB buffer and hands over a piece that
    /// ends in the middle of a row.
    #[test]
    fn every_write_of_a_long_digest_run_is_one_whole_row() {
        use crate::harness::{Tape, dir, run_tape};

        let d = dir("whole-lines");
        d.write("a", "");
        let t = Tape::open();
        let r = run_tape(
            &["a"].repeat(2000),
            d.path(),
            Box::new(std::io::Cursor::new("".as_bytes())),
            t.clone(),
        );
        assert_eq!(r.code, 0, "stderr: {}", r.err());
        let calls = t.calls();
        assert_eq!(
            calls.len(),
            2000,
            "the port wrote {} times for 2000 rows",
            calls.len(),
        );
        for c in calls {
            assert!(
                c.ends_with(b"\n".as_slice()),
                "a write ended inside a row: [{}]",
                text_of(&c),
            );
        }
    }

    /// A recorded piece of the stdout, as text, for the assertions above.
    fn text_of(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }
}
