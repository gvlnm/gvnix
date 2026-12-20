//! `-h`/`--si` sizes as printed by `ls -l`, `du`, `df` (gnulib `human_readable` with
//! `human_autoscale | human_SI | human_ceiling`).

/// Formats `n` bytes the way `ls -lh` / `du -h` print it (`si = false`, powers of 1024,
/// suffixes `K M G T P E`) or `ls --si` / `du --si` (`si = true`, powers of 1000, suffixes
/// `k M G T P E`).
///
/// Values below the base are printed as plain integers (`1023`). Larger values are scaled and
/// rounded *up* (GNU's ceiling rounding): one decimal while the scaled value is below 10
/// (`1025` → `1.1K`), an integer otherwise (`10241` → `11K`); a value that rounds up to the
/// base moves to the next unit (`1048575` → `1.0M`). No `B` suffix is appended.
pub fn human_size(n: u64, si: bool) -> String {
    const SUFFIXES: [u8; 9] = *b"KMGTPEZYR";
    let base: u64 = if si { 1000 } else { 1024 };
    let mut amt = n;
    let mut tenths: u64 = 0;
    // 0: exact, 1: less than half, 2: exactly half, 3: more than half (of a tenth)
    let mut rounding: u64 = 0;
    let mut exponent: usize = 0;
    let mut decimal: Option<u64> = None;
    if amt >= base {
        loop {
            let r10 = (amt % base) * 10 + tenths;
            let r2 = (r10 % base) * 2 + (rounding >> 1);
            amt /= base;
            tenths = r10 / base;
            rounding = if r2 < base {
                u64::from(r2 + rounding != 0)
            } else {
                2 + u64::from(base < r2 + rounding)
            };
            exponent += 1;
            if amt < base || exponent >= SUFFIXES.len() {
                break;
            }
        }
        if amt < 10 {
            if rounding > 0 {
                tenths += 1;
                rounding = 0;
                if tenths == 10 {
                    amt += 1;
                    tenths = 0;
                }
            }
            if amt < 10 {
                decimal = Some(tenths);
                tenths = 0;
                rounding = 0;
            }
        }
    }
    if tenths + rounding > 0 {
        amt += 1;
        if amt == base && exponent > 0 && exponent < SUFFIXES.len() {
            exponent += 1;
            amt = 1;
            decimal = Some(0);
        }
    }
    let mut s = amt.to_string();
    if let Some(t) = decimal {
        s.push('.');
        s.push(char::from(b'0' + t as u8));
    }
    if exponent > 0 {
        let c = SUFFIXES[exponent - 1];
        s.push(if si && c == b'K' { 'k' } else { char::from(c) });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // `truncate -s N f; ls -lh f; ls -l --si f; du -h --apparent-size f; du --si --apparent-size f`
    // (GNU 9.4). Columns: n, -h, --si.
    #[test]
    fn matches_ls_and_du() {
        let rows: &[(u64, &str, &str)] = &[
            (0, "0", "0"),
            (1, "1", "1"),
            (999, "999", "999"),
            (1000, "1000", "1.0k"),
            (1001, "1001", "1.1k"),
            (1023, "1023", "1.1k"),
            (1024, "1.0K", "1.1k"),
            (1025, "1.1K", "1.1k"),
            (1076, "1.1K", "1.1k"),
            (1077, "1.1K", "1.1k"),
            (1126, "1.1K", "1.2k"),
            (1127, "1.2K", "1.2k"),
            (1536, "1.5K", "1.6k"),
            (9216, "9.0K", "9.3k"),
            (10188, "10K", "11k"),
            (10189, "10K", "11k"),
            (10239, "10K", "11k"),
            (10240, "10K", "11k"),
            (10241, "11K", "11k"),
            (10752, "11K", "11k"),
            (102_400, "100K", "103k"),
            (999_499, "977K", "1.0M"),
            (999_500, "977K", "1.0M"),
            (999_999, "977K", "1.0M"),
            (1_000_000, "977K", "1.0M"),
            (1_000_001, "977K", "1.1M"),
            (1_047_552, "1023K", "1.1M"),
            (1_047_553, "1.0M", "1.1M"),
            (1_048_575, "1.0M", "1.1M"),
            (1_048_576, "1.0M", "1.1M"),
            (1_048_577, "1.1M", "1.1M"),
            (9_950_000, "9.5M", "10M"),
            (9_999_999, "9.6M", "10M"),
            (10_485_760, "10M", "11M"),
            (99_999_999, "96M", "100M"),
            (1_073_741_823, "1.0G", "1.1G"),
            (1_073_741_824, "1.0G", "1.1G"),
            (1_099_511_627_776, "1.0T", "1.1T"),
        ];
        for &(n, h, si) in rows {
            assert_eq!(human_size(n, false), h, "-h {n}");
            assert_eq!(human_size(n, true), si, "--si {n}");
        }
    }

    // Beyond what a test file can be truncated to; `numfmt --to=iec/si` agrees for these.
    #[test]
    fn large_values() {
        assert_eq!(human_size(1 << 50, false), "1.0P");
        assert_eq!(human_size(1 << 60, false), "1.0E");
        assert_eq!(human_size(u64::MAX, false), "16E");
        assert_eq!(human_size(u64::MAX, true), "19E");
        assert_eq!(human_size(1_152_921_504_606_846_975, false), "1.0E");
        assert_eq!(human_size(1_152_921_504_606_846_975, true), "1.2E");
        assert_eq!(human_size(999_999_999_999_999_999, true), "1.0E");
    }
}
