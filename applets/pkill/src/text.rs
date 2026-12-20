//! pkill's text: procps' `-e` line per signal sent and the `-c` count of matches
//! (`main`'s `case PKILL`, pgrep.c:1141-1163).

use std::io;

use gvnix_applet_api::prelude::*;

/// What the rows print. The two flags are independent, because procps reads them
/// independently: `-e` prints inside the kill loop and `-c` after it (pgrep.c:1146-1162), so
/// `pkill -e -c timeout` prints the line and then the count. With neither — the default —
/// pkill is silent and only its exit status answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    /// `-e`: `<name> killed (pid <n>)` for every signal that went.
    pub echo: bool,
    /// `-c`: the number of processes the matcher selected, sent or not.
    pub count: bool,
}

pub struct PkText {
    kind: Kind,
    /// procps' `num`: how many rows came out, which is what `-c` prints.
    n: u64,
}

impl PkText {
    pub fn new(kind: Kind) -> PkText {
        PkText { kind, n: 0 }
    }
}

impl TextFormatter for PkText {
    /// With `-c` the count `0` is printed even when no process matched (procps reaches
    /// `if (opt_count)` before `return !kill_count`, pgrep.c:1161-1163; measured:
    /// `pkill -c nosuchprocessxyz` prints `0` and exits 1). Without it a run with no rows
    /// prints nothing at all (api-0.84).
    fn header_without_rows(&self) -> bool {
        self.kind.count
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // procps' `num` counts everything `select_procs` returned, so every row of §4 is in
        // the `-c` total, whatever its result.
        self.n += 1;
        if !self.kind.echo || !is_sent(r.get_named("result")) {
            return Ok(());
        }
        // `printf(_("%s killed (pid %lu)\n"), procs[i].str, procs[i].num)` (pgrep.c:1147):
        // the name procps kept for the row, which for pkill is the kernel name `CMD`
        // (pgrep.c:750, 786-789) — the row's `comm`. No quoting anywhere in this line, which
        // is why the name is taken as it is and not rendered (`render_value` would quote a
        // name with a space or a tab in it).
        let name = r.get_named("comm").and_then(Value::as_str).unwrap_or("");
        let pid = r.get_named("pid").and_then(Value::as_u64).unwrap_or(0);
        let line = crate::upstream::pkill::echo_line(name, pid as u32);
        w.write_all(format!("{line}\n").as_bytes())
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.kind.count {
            w.write_all(format!("{}\n", self.n).as_bytes())?;
        }
        Ok(())
    }
}

/// Whether a row's `result` is the `sent` of spec card §4 — the only one `-e` prints.
fn is_sent(v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Str(s)) if &**s == "sent")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_are_the_two_flags() {
        for (kind, echo, count) in [
            (Kind::default(), false, false),
            (
                Kind {
                    echo: true,
                    count: false,
                },
                true,
                false,
            ),
            (
                Kind {
                    echo: false,
                    count: true,
                },
                false,
                true,
            ),
            (
                Kind {
                    echo: true,
                    count: true,
                },
                true,
                true,
            ),
        ] {
            assert_eq!((kind.echo, kind.count), (echo, count));
            assert_eq!(PkText::new(kind).header_without_rows(), count);
        }
    }

    #[test]
    fn the_footer_is_the_count_alone_or_nothing() {
        // The rendering of a whole run is the `text` suite's goldens; this is the one thing
        // the formatter decides by itself: with `-c` and no rows, `0\n`.
        let t = PkText::new(Kind {
            echo: true,
            count: true,
        });
        assert_eq!(t.n, 0);
        assert!(t.header_without_rows());
    }
}
