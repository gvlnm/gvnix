use crate::args::FreeArgs;
use std::io;

use gvnix_applet_api::prelude::*;

/// free's print loop (procps-ng 4.0.4 `src/free.c:375-479`): the table — a header per
/// report, then one line per row, each a label right-aligned to 9 characters (`print_head_col`,
/// free.c:184) and `%11s` columns — or the single line of `-L`. The rows carry bytes; the
/// display unit is applied here (`scale_size`, free.c:109).
///
/// `-L` wins over every other flag (`--line` is checked first in the loop). Between
/// repeated reports procps prints a blank line (normal mode) with the `printf("\n")` of
/// free.c:469 — *after* flushing the report and *before* the `usleep`, unflushed — so
/// piped or killed output ends at the last complete report, with no dangling blank
/// (review round 2 #6, measured: `timeout 2.5 free -s 1 > f` ends `…report\n`, not
/// `…report\n\n`). The same byte stream is emitted here with the blank line written
/// *ahead of the next report*, so a run killed while repeating never carries it; the
/// run loop flushes after each report.
pub struct FreeText {
    a: FreeArgs,
    /// Reports started so far (a `Mem:` row begins one); the blank line goes ahead of
    /// every report but the first.
    reports: u64,
    /// The `Mem:` fields of the current report, kept until its `Swap:` row arrives: the
    /// `-L` line names values from both rows.
    mem_used: i64,
    mem_free: i64,
    cach_use: i64,
}

impl FreeText {
    pub fn new(a: &FreeArgs) -> FreeText {
        FreeText {
            a: FreeArgs {
                exponent: a.exponent,
                si: a.si,
                human: a.human,
                lohi: a.lohi,
                line: a.line,
                total: a.total,
                committed: a.committed,
                wide: a.wide,
                interval_us: a.interval_us,
                count: a.count,
                display: None,
            },
            reports: 0,
            mem_used: 0,
            mem_free: 0,
            cach_use: 0,
        }
    }

    /// `scale_size` (free.c:109-166): the row's bytes in the demanded unit. The value is
    /// procps's `long long`: the U64 columns arrive reinterpreted (`as i64`), so a huge
    /// or negative total prints the minus procps prints.
    fn scale(&self, bytes: i64) -> String {
        let base: i64 = if self.a.si { 1000 } else { 1024 };
        if !self.a.human {
            match self.a.exponent {
                // free.c:122-135: the default is `(long)(bytes / (long long)base)` — an
                // integer divide; `-b` prints `bytes` (`%lld`); every other unit divides
                // as a *double* (`bytes / power(base, exponent-1)`) and casts to `long`,
                // so 2^60 bytes with `--kilo` print …847, the double's rounding, not the
                // integer divide's …846 (review round 2 #5).
                0 => (bytes / base).to_string(),
                1 => bytes.to_string(),
                e => ((bytes as f64 / base.pow(e - 1) as f64) as i64).to_string(),
            }
        } else {
            scale_human(bytes, self.a.si)
        }
    }

    /// `print_head_col`: the label, then spaces up to 9 characters (the labels are ASCII
    /// here; `mbstowcs`/`wcswidth` only matter for translated ones).
    fn head(out: &mut Vec<u8>, label: &str) {
        let pad = 9usize.saturating_sub(label.chars().count());
        out.extend_from_slice(label.as_bytes());
        out.extend(std::iter::repeat_n(b' ', pad));
    }

    /// `printf("%11s", s)`: right-aligned in 11, never truncated.
    fn col(out: &mut Vec<u8>, s: &str) {
        let pad = 11usize.saturating_sub(s.len());
        out.extend(std::iter::repeat_n(b' ', pad));
        out.extend_from_slice(s.as_bytes());
    }
}

/// `scale_size`'s human-readable branch. Derived from procps-ng 4.0.4 src/free.c
/// (`scale_size`, free.c:141-166), GPL-2.0-or-later.
///
/// procps walks the units from B up and keeps the first text that fits the column
/// (`4 >=`/`5 >=` what `snprintf` returned, so ≤ 4 characters for the `B` form and for
/// `--si`, ≤ 5 without it — the minus sign counts toward the width): first the decimal
/// form (`%.1f` of the float, ties to even) then the integer form (`(long)` of the
/// *double* division truncated — not of the f32-rounded decimal). A small negative
/// value therefore climbs the ladder and prints `0Mi`/`0M`, never `-0Mi` (review round
/// 2 #1), and ~1 TB prints `999G`, not `1000G` (review round 2 #2).
fn scale_human(bytes: i64, si: bool) -> String {
    const UNITS: [char; 6] = ['B', 'K', 'M', 'G', 'T', 'P'];
    let base: f64 = if si { 1000.0 } else { 1024.0 };
    // free.c:141: `if (4 >= snprintf(buf, sizeof(buf), "%lld%c", bytes, up[0]))`
    let b = format!("{bytes}B");
    if b.len() <= 4 {
        return b;
    }
    let mut last = b;
    for (i, &unit) in UNITS.iter().enumerate().skip(1) {
        // `power(base, i)`: a double, exact for 1024^i and 1000^i at these sizes.
        let div = base.powi(i as i32);
        let i_suffix = if si { "" } else { "i" };
        let width = if si { 4 } else { 5 };
        // free.c:143-157: `%.1f%c` of the float, then `%ld%c` of `(long)(bytes / power(...))`.
        let dec = format!("{:.1}{unit}{i_suffix}", (bytes as f64 / div) as f32);
        if dec.len() <= width {
            return dec;
        }
        let int = format!("{}{unit}{i_suffix}", (bytes as f64 / div) as i64);
        if int.len() <= width {
            return int;
        }
        last = int;
    }
    // free.c:161-166: no unit fits — procps returns `buf`, the last `snprintf`'s text
    // (the P integer form), even though it overflows the column.
    last
}

/// One numeric column: the U64 columns reinterpreted as procps's `long long` (the bits
/// are what the C prints), the I64 columns as they are.
fn num_of(r: &RowRef<'_>, name: &str) -> i64 {
    match r.get_named(name) {
        Some(Value::U64(n)) => *n as i64,
        Some(Value::I64(n)) => *n,
        _ => 0,
    }
}

fn kind_of<'a>(r: &RowRef<'a>) -> &'a str {
    match r.get_named("kind") {
        Some(Value::Str(s)) => s,
        _ => "",
    }
}

impl TextFormatter for FreeText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let mut out: Vec<u8> = Vec::new();
        let kind = kind_of(r);
        if kind == "Mem" {
            self.reports += 1;
        }
        if kind == "Mem" && !self.a.line {
            // The blank line between reports (free.c:469) goes ahead of the next report,
            // not onto the last one: procps flushes the report and only then prints the
            // unflushed `"\n"` before its `usleep`, so output killed mid-run ends at the
            // last complete report (review round 2 #6).
            if self.reports > 1 {
                out.push(b'\n');
            }
            // The header, per report (it is printed inside the do-loop).
            let header: &[u8] = if self.a.wide {
                b"               total        used        free      shared     buffers       cache   available"
            } else {
                b"               total        used        free      shared  buff/cache   available"
            };
            out.extend_from_slice(header);
            out.push(b'\n');
        }
        match kind {
            "Mem" => {
                self.mem_used = num_of(r, "used");
                self.mem_free = num_of(r, "free");
                self.cach_use = num_of(r, "buff_cache");
                if self.a.line {
                    return Ok(());
                }
                Self::head(&mut out, "Mem:");
                Self::col(&mut out, &self.scale(num_of(r, "total")));
                out.push(b' ');
                Self::col(&mut out, &self.scale(self.mem_used));
                out.push(b' ');
                Self::col(&mut out, &self.scale(self.mem_free));
                out.push(b' ');
                Self::col(&mut out, &self.scale(num_of(r, "shared")));
                out.push(b' ');
                if self.a.wide {
                    Self::col(&mut out, &self.scale(num_of(r, "buffers")));
                    out.push(b' ');
                    Self::col(&mut out, &self.scale(num_of(r, "cache")));
                } else {
                    Self::col(&mut out, &self.scale(self.cach_use));
                }
                out.push(b' ');
                Self::col(&mut out, &self.scale(num_of(r, "available")));
                out.push(b'\n');
            }
            "Swap" => {
                if self.a.line {
                    // free.c:379-384: four columns, each `"%s %11s "`, and the newline;
                    // nothing between reports when repeating.
                    for (label, val) in [
                        ("SwapUse", self.scale(num_of(r, "used"))),
                        ("CachUse", self.scale(self.cach_use)),
                        (" MemUse", self.scale(self.mem_used)),
                        ("MemFree", self.scale(self.mem_free)),
                    ] {
                        out.extend_from_slice(label.as_bytes());
                        out.push(b' ');
                        Self::col(&mut out, &val);
                        out.push(b' ');
                    }
                    out.push(b'\n');
                } else {
                    Self::head(&mut out, "Swap:");
                    Self::col(&mut out, &self.scale(num_of(r, "total")));
                    out.push(b' ');
                    Self::col(&mut out, &self.scale(num_of(r, "used")));
                    out.push(b' ');
                    Self::col(&mut out, &self.scale(num_of(r, "free")));
                    out.push(b'\n');
                }
            }
            _ => {
                // Low:, High:, Total:, Comm: — label and three columns (the Comm row's
                // third is CommitLimit − Committed_AS).
                Self::head(&mut out, &format!("{kind}:"));
                Self::col(&mut out, &self.scale(num_of(r, "total")));
                out.push(b' ');
                Self::col(&mut out, &self.scale(num_of(r, "used")));
                out.push(b' ');
                Self::col(&mut out, &self.scale(num_of(r, "free")));
                out.push(b'\n');
            }
        }
        w.write_all(&out)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn human_units_match_procps() {
        // Measured from the reference: `free -h` of a 24604896 kB system prints `23Gi`,
        // `1.0Gi`, `1.2Mi`…; and the boundaries procps's column-fit rule sets.
        use super::scale_human;
        assert_eq!(scale_human(0, false), "0B");
        assert_eq!(scale_human(999, false), "999B");
        assert_eq!(scale_human(1000, false), "1.0Ki");
        assert_eq!(scale_human(1024, false), "1.0Ki");
        assert_eq!(scale_human(1024 * 187, false), "187Ki");
        assert_eq!(scale_human(1000, true), "1.0K");
        assert_eq!(scale_human(24604896 * 1024, false), "23Gi");
        assert_eq!(scale_human(1271 * 1024, false), "1.2Mi");
        // Review round 1 #3, measured against procps-ng 4.0.4: f32 ties-to-even, not
        // f64 round-half-up, and the width rule counts the minus.
        assert_eq!(scale_human(1310720 * 1024, false), "1.2Gi");
        assert_eq!(scale_human(2304 * 1024, false), "2.2Mi");
        assert_eq!(scale_human(4778151117 * 1024, false), "4.4Ti");
        assert_eq!(scale_human(9716797 * 1024, true), "9.9G");
        assert_eq!(scale_human(-4194304, false), "-4Mi");
        // Review round 2 #1, recorded from procps: a small negative column walks the
        // units up (the minus counts toward the width) and prints 0Mi/0M.
        assert_eq!(scale_human(-100 * 1024, false), "0Mi");
        assert_eq!(scale_human(-100 * 1024, true), "0M");
        assert_eq!(scale_human(-1000 * 1024, false), "0Mi");
        assert_eq!(scale_human(-102400 * 1024, false), "0Gi");
        // Review round 2 #2: the integer form is (long)(bytes / power(base, i)) — the
        // double division truncated, not the f32-rounded decimal.
        assert_eq!(scale_human(976562499 * 1024, true), "999G");
        assert_eq!(
            scale_human(9007199254740991i64.wrapping_mul(1024), false),
            "8191Pi"
        );
        assert_eq!(scale_human(8796093022207 * 1024, false), "8.0Pi");
    }
}
