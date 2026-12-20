// upstream: vendor/uutils-coreutils/src/uu/nproc/src/nproc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// What is reused is `nproc.rs`'s counting: `uumain`'s body and `omp_num_threads`. The three
// sources of numbers upstream reads (`available_parallelism`, `cgroups2_quota`, `num_cpus_all`
// via `libc::sysconf`) are not copied: 04 §7 keeps those syscalls out of an applet, spec card
// §6 keeps the cgroup quota out, and `RunCtx::cpus()` (api-0.107) hands over the pair GNU
// uses. `applets/nproc/UPSTREAM.md` has the approach per item.

//! The counting, adapted from upstream `nproc` (see `applets/nproc/UPSTREAM.md`).
//!
//! upstream: `vendor/uutils-coreutils/src/uu/nproc/src/nproc.rs`@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! (`uumain`'s body, `omp_num_threads`). Three deliberate changes, each one measured against
//! the reference image (spec card §7):
//!
//! - the counts come from [`RunCtx::cpus`] (api-0.107) instead of upstream's own
//!   `sched_getaffinity` + `sysconf` + `cgroups2_quota` reading: GNU 9.4 ignores cgroup
//!   quotas, so upstream's quota term is dropped and the affinity/`_SC_NPROCESSORS_CONF`
//!   pair is the core's job (04 §7 forbids the syscalls and `std::env` here anyway);
//! - `OMP_THREAD_LIMIT` caps the count **before** `--ignore` is subtracted (upstream does
//!   `cores - ignore` and clamps the result to `[1, limit]`, which is a different number;
//!   measured both ways: `text.yaml: nproc-omp-limit-caps-before-ignore`);
//! - an OMP variable is read by GNU's own rule: the first `,` field, C whitespace trimmed,
//!   and then only ASCII digits. `+42`, `-1`, `42abc` and `1.5` are unset for GNU, while
//!   upstream's `usize::parse` after `trim` accepts `+42`.
//!
//! Out of scope here and left behind on purpose: upstream's `strip_errno` stdout-write error
//! (`StageIo` reports the write failure itself) and its `fluent` localization.

use gvnix_applet_api::prelude::*;

/// C `isspace`, the set GNU's number parsers skip in front of a value.
pub fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// `b` without its leading and trailing C whitespace.
pub fn trim_c_space(b: &[u8]) -> &[u8] {
    let start = b.iter().position(|&c| !is_c_space(c)).unwrap_or(b.len());
    let end = b
        .iter()
        .rposition(|&c| !is_c_space(c))
        .map_or(start, |p| p + 1);
    &b[start..end]
}

/// An unsigned number written as digits only, `None` when `b` is anything else. C whitespace
/// around it is skipped. A value too large for `u64` saturates to `u64::MAX`, which is what
/// GNU prints for `OMP_NUM_THREADS=99999999999999999999` (`18446744073709551615`).
///
/// upstream: `omp_num_threads`' `parse::<usize>()` + `PosOverflow => Some(usize::MAX)`,
/// adapted to GNU's stricter grammar (no sign, no `trim`-only whitespace handling: interior
/// whitespace and a trailing junk byte are rejected, as they are for GNU).
pub fn omp_number(b: &[u8]) -> Option<u64> {
    let b = trim_c_space(b);
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut n: u64 = 0;
    for &d in b {
        n = n.saturating_mul(10).saturating_add(u64::from(d - b'0'));
    }
    // GNU treats a zero `OMP_NUM_THREADS`/`OMP_THREAD_LIMIT` as unset (measured: both printed
    // the affinity count).
    (n > 0).then_some(n)
}

/// The first `,`-separated field of an OpenMP variable, as a number (upstream
/// `omp_num_threads`' `split_terminator(',').next()`; GNU 9.4 reads `OMP_THREAD_LIMIT` the
/// same way — measured: `OMP_THREAD_LIMIT=2,4` capped the count at 2).
///
/// `None`: the variable is unset, or holds something GNU ignores.
pub fn omp_var(ctx: &RunCtx, name: &str) -> Option<u64> {
    let value = ctx.env(name)?;
    let first = value.as_encoded_bytes().split(|&b| b == b',').next()?;
    omp_number(first)
}

/// What `nproc` prints: `(available, configured)` from the core, with the OpenMP variables
/// and `--ignore` applied in GNU's order.
pub fn number(ctx: &RunCtx, all: bool, ignore: u64) -> Result<u64, RunError> {
    let (available, configured) = ctx.cpus().map_err(|e| {
        // GNU 9.4 has no message for this (its fallbacks never both fail); say what could
        // not be read, in the core's error style (04 §4).
        RunError::Other(format!(
            "cannot get number of processors: {}",
            error_text(&e)
        ))
    })?;
    let mut n = if all {
        // `--all` is the configured count: neither OMP_NUM_THREADS nor OMP_THREAD_LIMIT
        // touches it (measured: `OMP_NUM_THREADS=3 nproc --all` and
        // `OMP_THREAD_LIMIT=1 nproc --all` both printed the configured 32).
        configured as u64
    } else {
        let n = omp_var(ctx, "OMP_NUM_THREADS").unwrap_or(available as u64);
        match omp_var(ctx, "OMP_THREAD_LIMIT") {
            Some(limit) => n.min(limit),
            None => n,
        }
    };
    n = n.saturating_sub(ignore);
    Ok(n.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::out;

    #[test]
    fn omp_numbers_are_gnu_grammar() {
        // (value, GNU 9.4 in the reference image: Some(n) = used, None = ignored)
        let cases: &[(&str, Option<u64>)] = &[
            ("3", Some(3)),
            ("042", Some(42)),
            ("18446744073709551615", Some(u64::MAX)),
            // too large for u64: GNU printed 18446744073709551615
            ("18446744073709551616", Some(u64::MAX)),
            ("99999999999999999999", Some(u64::MAX)),
            (" 42 ", Some(42)),
            ("\t42", Some(42)),
            ("42\n", Some(42)),
            ("0", None),
            ("00", None),
            ("", None),
            (" ", None),
            ("+42", None),
            ("-42", None),
            ("42abc", None),
            ("1.5", None),
            ("x", None),
            ("1 2", None),
            ("\u{a0}42", None), // not a digit, and not C whitespace either
        ];
        for (s, want) in cases {
            assert_eq!(omp_number(s.as_bytes()), *want, "{s:?}");
        }
    }

    #[test]
    fn omp_var_takes_the_first_comma_field() {
        // (OMP_NUM_THREADS, the count printed with GVNIX_TEST_CPUS="4 8")
        for (omp, want) in [
            ("2,4", "2"),
            ("2 ,4", "2"),
            ("2,ignored", "2"),
            ("2,2,1", "2"),
            (",4", "4"), // an empty first field is unset: the affinity count wins
            (",", "4"),
            ("42", "42"),
        ] {
            assert_eq!(
                out(&[], &[("OMP_NUM_THREADS", omp)]),
                format!("{want}\n"),
                "OMP_NUM_THREADS={omp:?}"
            );
        }
    }

    #[test]
    fn trim_and_space_rules_are_c_ones() {
        assert_eq!(trim_c_space(b"  \t\n\x0b\x0c\r1\r\n\x0c \t"), b"1");
        assert_eq!(trim_c_space(b"1 2"), b"1 2");
        assert_eq!(trim_c_space(b"   \t"), b"");
        assert_eq!(trim_c_space(b""), b"");
        assert!(!is_c_space(0xc2)); // the first byte of a U+00A0 is not a space
    }
}
