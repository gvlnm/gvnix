//! GNU's text for the rows of `coreutils.comm@1` (04 §9): the column indentation, the line,
//! and the line terminator — and for the `--total` side row, the summary line.
//!
//! There is one implementation of both writers, in `crate::upstream::comm::Columns`: the
//! formatter calls it with the `TextWriter`, and the text fast path of `run` calls it with a
//! byte batch (04 §9.1). That is what keeps the two byte-identical, which G4 and G7 check by
//! running every case twice (`GVNIX_TEST_FORCE_ROWS=1`).

use crate::schema::{COMM, TOTAL};
use crate::upstream::comm::Columns;
use gvnix_applet_api::prelude::*;
use std::io;

pub struct CommText {
    cols: Columns,
    term: u8,
}

impl CommText {
    pub fn new(a: &crate::args::CommArgs) -> CommText {
        CommText {
            cols: columns(a),
            term: term(a),
        }
    }
}

/// The column indentation of the run, from the arguments (also what `run`'s fast path
/// writes with).
pub fn columns(a: &crate::args::CommArgs) -> Columns {
    Columns::new(a.suppress, &a.delim)
}

/// The line terminator of the run: NUL with `-z`, a newline otherwise.
pub fn term(a: &crate::args::CommArgs) -> u8 {
    if a.zero { 0 } else { b'\n' }
}

impl TextFormatter for CommText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if r.schema().id == TOTAL.id {
            // The `--total` summary: three counts, the separator, the word `total`
            // (spec card §7.2). A count the row does not carry is 0.
            let n = |id: FieldId| {
                r.values()
                    .get(id as usize)
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            };
            return self.cols.write_total(
                w,
                [n(TOTAL::UNIQUE1), n(TOTAL::UNIQUE2), n(TOTAL::SHARED)],
                self.term,
            );
        }
        // A line as it was read; `-1`/`-2`/`-3` mean such rows are never emitted, so the
        // columns seen here are the printed ones. A row with no line (a projection the core
        // rendered) still ends its line.
        let line = r.get(COMM::LINE).as_bytes().unwrap_or_default();
        let column = r
            .get(COMM::COLUMN)
            .as_u64()
            .filter(|n| (1..=3).contains(n))
            .unwrap_or(1) as u8;
        self.cols.write(w, column, line, self.term)
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing;

    /// Both inputs are the stage input: its lines go to the two sides in turn, exactly as the
    /// reference's two `stdin` handles do, which is enough to put a line in each column. Such a
    /// run ends with the reference's second `fclose (stdin)` (`src/comm.c:388-391`), so it exits
    /// 1 and prints no `--total` line; that behaviour is `run::tests` and the
    /// `comm-dash-dash-*` goldens' business. What is under test here is the formatter's bytes.
    fn two(argv: &[&str], input: &[u8]) -> testing::RunOutput {
        let mut args = argv.to_vec();
        args.push("-");
        args.push("-");
        testing::run::<crate::Comm>(&args, input)
    }

    /// Two operand files instead, for a run that reaches its own end: the directory is removed
    /// with the fixture.
    struct Files {
        dir: std::path::PathBuf,
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Files {
        fn new(a: &[u8], b: &[u8]) -> (Vec<String>, Files) {
            static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("gvnix-comm-text-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("mkdir");
            let mut names = Vec::new();
            for (name, bytes) in [("x", a), ("y", b)] {
                std::fs::write(dir.join(name), bytes).expect("write");
                names.push(dir.join(name).to_string_lossy().into_owned());
            }
            (names, Files { dir })
        }
    }

    /// The formatter's bytes for the three columns: nothing, one separator, two.
    #[test]
    fn the_three_columns_are_indented_by_column() {
        let o = two(&[], b"a\nb\n");
        assert_eq!(
            o.stdout,
            b"a\n\tb\n",
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(o.stderr, b"comm: -: Bad file descriptor\n");
        assert_eq!(o.code, 1);
    }

    /// The formatter and the text fast path are the same code (`Columns`), so a run of this
    /// applet writes exactly what its `TextFormatter` writes for its rows. G4 and G7 check
    /// that on every case; `tests/rows.rs` does it here, where the once-per-process hook can
    /// be set before anything reads it.
    #[test]
    fn the_summary_row_is_written_like_gnus() {
        let (args, _f) = Files::new(b"a\n", b"b\n");
        let mut argv = vec!["--total"];
        argv.extend(args.iter().map(String::as_str));
        let o = testing::run::<crate::Comm>(&argv, b"");
        assert_eq!(o.stdout, b"a\n\tb\n1\t1\t0\ttotal\n");
        assert_eq!(o.code, 0);
    }
}
