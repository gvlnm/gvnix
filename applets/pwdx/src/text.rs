//! The text output (spec card §7): one line per pid that was found, `<operand>: <cwd>\n`,
//! the operand exactly as the command line typed it (`/proc/77` with its prefix — procps
//! writes `argv[i]` back, not the parsed number), in the order the operands
//! came. The pids that were not found go to stderr as their own lines ([`crate::run`]), never
//! into the rows.
//!
//! The pairing between rows and operands is by process id: the operands the run did not find
//! produce no row (they print on stderr instead), so the row for process *k* belongs to the
//! next operand that names pid *k*. Duplicates work the same way (`pwdx 1 1` matches its two
//! operands in order), and an operand whose pid another operand also names is only skipped
//! past when the row's pid does not fit it. The pid an operand names is
//! [`crate::args::resolvable_pid`] — the same one rule [`crate::run`] uses — so an operand
//! refused for its spelling (`077`, `+77`, ` 77`) names no pid and can never bind the row of
//! another spelling of the same pid (G12 round 2).

use std::io;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::render_value;

pub struct PxText {
    /// The operands as they were typed, with the pid each names (if any).
    operands: Vec<(Vec<u8>, Option<u64>)>,
    /// The next unconsumed operand.
    next: usize,
}

impl PxText {
    pub fn new(operands: &[OsString]) -> PxText {
        PxText {
            operands: operands
                .iter()
                .map(|o| {
                    (
                        OsStr::as_encoded_bytes(o.as_os_str()).to_vec(),
                        crate::args::resolvable_pid(o.as_os_str()),
                    )
                })
                .collect(),
            next: 0,
        }
    }
}

impl TextFormatter for PxText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // The row's pid names the operand this line prints: skip the operands the run did
        // not find (they printed on stderr and made no row).
        let pid = r.get_named("pid").and_then(|v| match v {
            Value::U64(n) => Some(*n),
            _ => None,
        });
        while self.next < self.operands.len() && self.operands[self.next].1 != pid {
            self.next += 1;
        }
        let op = self
            .operands
            .get(self.next)
            .map_or(&[][..], |o| o.0.as_slice());
        self.next += 1;
        // pwdx.c: `printf("%s: %s\n", pid_str, buf)` — the operand as typed, `: `, then the
        // directory, then its own newline: every row is one line, found or not.
        w.write_all(op)?;
        w.write_all(b": ")?;
        if let Some(v) = r.get_named("cwd") {
            let mut buf = Vec::new();
            render_value(v, &mut buf);
            w.write_all(&buf)?;
        }
        w.write_all(b"\n")
    }

    fn footer(&mut self, _: &mut TextWriter<'_>) -> io::Result<()> {
        // Nothing follows the rows: the newline is the last row's own.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_carry_their_operand_as_typed() {
        let t = PxText::new(&[OsString::from("77"), OsString::from("/proc/1")]);
        assert_eq!(
            t.operands,
            [(b"77".to_vec(), Some(77)), (b"/proc/1".to_vec(), Some(1))],
            "the operands are kept as bytes, with the pid each names"
        );
        assert_eq!(t.next, 0);
    }

    #[test]
    fn a_refused_spelling_names_no_pid_and_binds_no_row() {
        // G12 round 2: `077` and `+77` are pids to `check_pid` but not to procfs, and the
        // run gives them no row — the formatter must agree, or they take the next row of
        // the same pid (measured: `pwdx 077 77` printed `077: <cwd>`).
        let t = PxText::new(&[
            OsString::from("077"),
            OsString::from("77"),
            OsString::from("+77"),
            OsString::from("/proc/77"),
        ]);
        assert_eq!(
            t.operands,
            [
                (b"077".to_vec(), None),
                (b"77".to_vec(), Some(77)),
                (b"+77".to_vec(), None),
                (b"/proc/77".to_vec(), Some(77)),
            ]
        );
    }
}
