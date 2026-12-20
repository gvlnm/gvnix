// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// MIT licence, verbatim (the vendored tree is read-only): "Copyright (c) uutils
// developers — Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software …" See vendor/uutils-coreutils/LICENSE.

//! Which values `seq` prints, and in what format: the parts of upstream's `seq.rs` that
//! do no I/O.
// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//!
//! Upstream's `select_precision`, the `-w` padding, `done_printing`, the `print_seq`
//! loop, and the conditions under which the integer fast path is allowed. Adapted (08
//! §1.1 approach 2): `ExtendedBigDecimal` is [`Num`] and `BigUint` is [`Dec`] — see
//! `UPSTREAM.md` for why the vendored `uucore` number types cannot be copied. The
//! writing (`stdout`, `BufWriter`, the separator and terminator) stays in `src/run.rs`,
//! where the separator is the text formatter's job (04 §9).

use super::number::PreciseNumber;
use crate::dec::Dec;
use crate::num::Num;

/// Choose the precision of the default output format: the maximum number of fractional
/// digits of FIRST and INCREMENT, or `None` when any operand is a hexadecimal float
/// (which `seq` prints with the shortest form — spec card §7.2, the ported
/// `test_precision_corner_cases`).
pub fn select_precision(
    first: &PreciseNumber,
    increment: &PreciseNumber,
    last: &PreciseNumber,
) -> Option<usize> {
    match (
        first.num_fractional_digits,
        increment.num_fractional_digits,
        last.num_fractional_digits,
    ) {
        (Some(0), Some(0), Some(0)) => Some(0),
        (Some(f), Some(i), Some(_)) => Some(f.max(i)),
        _ => None,
    }
}

/// The field width `-w` asks for: the wider of FIRST and LAST as written, plus the point and
/// the fractional digits when there are any (spec card §2, §7.5).
///
/// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (the
/// `equal_width` block of `uumain`) — **adapted**, and this is the one place the copy
/// answers differently from the reference. Upstream takes the widest of *all three* operands
/// (`first.num_integral_digits.max(increment…).max(last…)`); GNU's width is
/// `MAX (first_width, last_width)` only (`src/seq.c:373-383` of the pinned 9.4), the
/// increment contributing nothing to it and only raising the precision
/// (`int prec = MAX (first.precision, step.precision);`, `src/seq.c:367`). So
/// `seq -w 1 124 11` is `01` in the reference — width 2, from the last operand — where
/// upstream and this copy before the fix gave `001`. uutils 0.12.0 has the same bug.
/// The increment's argument stays, unnamed, because the three operands are what that block
/// is handed; the precision it can raise already arrives through `precision`
/// ([`select_precision`]), which is exactly GNU's division of labour.
///
/// Saturating, as upstream: an astronomically large exponent makes
/// `num_integral_digits` near `usize::MAX`; the width is rejected by the formatter.
pub fn equal_width_padding(
    first: &PreciseNumber,
    _increment: &PreciseNumber,
    last: &PreciseNumber,
    precision: Option<usize>,
) -> usize {
    let precision_value = precision.unwrap_or(0);
    // gvnix: `.max(increment.num_integral_digits)` is what upstream has here, and the
    // reference does not: the width is `MAX (first_width, last_width)` (`seq.c:383`).
    first
        .num_integral_digits
        .max(last.num_integral_digits)
        .saturating_add(if precision_value > 0 {
            precision_value.saturating_add(1)
        } else {
            0
        })
}

pub fn done_printing(next: &Num, increment: &Num, last: &Num) -> bool {
    if increment.cmp_num(&Num::zero()) != std::cmp::Ordering::Less {
        next.cmp_num(last) == std::cmp::Ordering::Greater
    } else {
        next.cmp_num(last) == std::cmp::Ordering::Less
    }
}

/// The values of the sequence, one at a time (the loop of upstream's `print_seq` minus
/// the writing). A sequence that never ends yields forever; the caller stops when the
/// downstream closes or the run is cancelled, as GNU does.
pub struct SeqValues {
    next: Num,
    increment: Num,
    last: Num,
    finished: bool,
}

impl SeqValues {
    pub fn new(first: Num, increment: Num, last: Num) -> SeqValues {
        SeqValues {
            next: first,
            increment,
            last,
            finished: false,
        }
    }
}

impl Iterator for SeqValues {
    type Item = Num;
    fn next(&mut self) -> Option<Num> {
        if self.finished || done_printing(&self.next, &self.increment, &self.last) {
            self.finished = true;
            return None;
        }
        let v = self.next.clone();
        // "TODO Implement augmenting addition." (upstream) — ours is exact, so this is
        // the whole of it.
        self.next = self.next.add(&self.increment);
        Some(v)
    }
}

/// Whether the integer fast path applies: `precision == 0` (integers throughout), and
/// all three values are non-negative integers, with an increment that fits a machine
/// word. Mirrors upstream's `fast_allowed` plus its `to_biguint` test — including the
/// detail that a `-0` operand does *not* convert, so it prints through the general path
/// and keeps its sign (ported `test_preserve_negative_zero_start`).
pub fn fast_path_range(
    first: &Num,
    increment: &Num,
    last: &Num,
) -> Option<(FastInt, u64, FastInt)> {
    let a = fast_int(first)?;
    let i = match increment {
        Num::Dec(d) if d.scale() == 0 && !d.is_negative() => d.to_u64()?,
        _ => return None,
    };
    if i == 0 {
        return None;
    }
    let l = fast_int(last)?;
    Some((a, i, l))
}

/// A non-negative integer, kept as decimal digits (arbitrary precision: spec card §7.1).
#[derive(Clone, Debug)]
pub struct FastInt {
    digits: Vec<u8>,
}

impl FastInt {
    pub fn digits(&self) -> &[u8] {
        &self.digits
    }
}
fn fast_int(v: &Num) -> Option<FastInt> {
    match v {
        Num::Dec(d) if d.scale() == 0 && !d.is_negative() => Some(FastInt {
            digits: if d.digits().is_empty() {
                vec![0]
            } else {
                d.digits().to_vec()
            },
        }),
        _ => None,
    }
}

fn dec_of(v: &FastInt) -> Dec {
    Dec::from_parts(false, v.digits.clone(), 0)
}

/// How many values the fast path prints: `(last - first) / increment + 1`, saturating
/// at `u64::MAX` exactly as upstream's `to_u64().unwrap_or(u64::MAX)` does (a sequence
/// that long takes hundreds of years to write, so nothing else about it is observable).
pub fn fast_count(first: &FastInt, increment: u64, last: &FastInt) -> u64 {
    if cmp_fast(first, last) == std::cmp::Ordering::Greater {
        return 0;
    }
    let diff = dec_of(last).add(&dec_of(first).negated());
    let (q, _) = diff.div_u64(increment);
    let n = q.to_u64().unwrap_or(u64::MAX);
    n.saturating_add(1)
}

fn cmp_fast(a: &FastInt, b: &FastInt) -> std::cmp::Ordering {
    dec_of(a).cmp_abs(&dec_of(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::numberparse::parse_operand;

    fn pn(s: &str) -> PreciseNumber {
        parse_operand(s).expect("parses")
    }

    fn num(s: &str) -> Num {
        parse_operand(s).expect("parses").number
    }

    #[test]
    fn precision_comes_from_first_and_increment() {
        assert_eq!(select_precision(&pn("1"), &pn("1"), &pn("5")), Some(0));
        assert_eq!(select_precision(&pn("1"), &pn("0.5"), &pn("3")), Some(1));
        assert_eq!(
            select_precision(&pn(".1000"), &pn("1e-2"), &pn(".11")),
            Some(4)
        );
        assert_eq!(
            select_precision(&pn("1e-1"), &pn("0.0100"), &pn(".11")),
            Some(4)
        );
        // a hexadecimal float has no decimal precision
        assert_eq!(select_precision(&pn("0x1.00"), &pn("0.90"), &pn("3")), None);
        // but a hexadecimal *integer* counts as an integer
        assert_eq!(select_precision(&pn("0x1"), &pn("0.90"), &pn("3")), Some(2));
    }

    /// §7.5: the width is the wider of FIRST and LAST. The increment never widens it —
    /// that is the reference's rule (`src/seq.c:373-383`) and the bug in uutils 0.12.0; the
    /// expected value on the right of each row is what the pinned GNU prints for the same
    /// three operands, as the `seq-w-*` goldens and the gnu-diff rows record.
    #[test]
    fn equal_width_widens_to_first_and_last_only() {
        for (first, inc, last, prec, want, note) in [
            // the rows the review measured: GNU `01`, `8…0`, `0`, `02.0`, `-4`
            ("1", "124", "11", Some(0), 2, "seq -w 1 124 11 -> 01"),
            ("8", "-1", "0", Some(0), 1, "seq -w 8 -1 0 -> 8 7 … 0"),
            ("0", "182", "7", Some(0), 1, "seq -w 0 182 7 -> 0"),
            ("2.0", "-18", "-2", Some(1), 4, "seq -w 2.0 -18 -2 -> 02.0"),
            (
                "-4",
                "18446744073709551616",
                "5.",
                Some(0),
                2,
                "seq -w -4 2^64 5. -> -4",
            ),
            // the increment's precision does raise it, its digits do not
            ("1", "0.25", "2", Some(2), 4, "1.00 … 2.00"),
            (
                "1",
                "0.0025",
                "1.005",
                Some(4),
                6,
                "1.0000 1.0025 1.0050 — 4 digits from the step, width from the ends",
            ),
            ("1", "1000000", "2", Some(0), 1, "1 then 2, unpadded"),
            // first wider than last, and last wider than first
            ("10000", "1", "1", Some(0), 5, "first sets the width"),
            ("1", "1", "10000", Some(0), 5, "last sets the width"),
            // a negative sign is a column, in either operand
            ("-10", "1", "0", Some(0), 3, "-10 … 000"),
            ("0", "-1", "-10", Some(0), 3, "000 … -10"),
            // unchanged from before the fix: what first/last spell still counts, exponent
            // shifts included
            ("8", "1", "11", Some(0), 2, "the reviewed row"),
            ("-3", "1", "3", Some(0), 2, "sign in width"),
            ("9.0", "1", "10.0", Some(1), 4, "point and digits"),
            ("-0.000e5", "1", "1", Some(0), 7, "exponent in first"),
        ] {
            let got = equal_width_padding(&pn(first), &pn(inc), &pn(last), prec);
            assert_eq!(got, want, "{first} {inc} {last} ({prec:?}): {note}");
        }
        // no overflow on the largest exponent GNU accepts (`1e4932` is inside
        // LDBL_MAX, `1e4933` is not — see numberparse's long_double_range_matches_gnu)
        let w = equal_width_padding(&pn("1e4932"), &pn("1"), &pn("1"), Some(0));
        assert_eq!(w, 4933);
        // and an astronomical *increment* still cannot widen anything
        let w = equal_width_padding(&pn("1"), &pn("1e4932"), &pn("1"), Some(0));
        assert_eq!(w, 1);
    }

    #[test]
    fn counting_up_stops_after_the_last() {
        let v: Vec<String> = SeqValues::new(num("3"), num("1"), num("5"))
            .map(|n| plain(&n))
            .collect();
        assert_eq!(v, ["3", "4", "5"]);
    }

    #[test]
    fn empty_sequence_when_it_would_never_start() {
        // spec card §7.3
        assert!(
            SeqValues::new(num("5"), num("1"), num("1"))
                .next()
                .is_none(),
            "seq 5 1 prints nothing"
        );
        assert_eq!(
            SeqValues::new(num("1"), num("-1"), num("-0"))
                .map(|n| plain(&n))
                .collect::<Vec<_>>(),
            ["1", "0"],
            "the negative zero bound does not print as -0"
        );
    }

    #[test]
    fn counts_down_when_the_increment_is_negative() {
        let v: Vec<String> = SeqValues::new(num("5"), num("-1"), num("1"))
            .map(|n| plain(&n))
            .collect();
        assert_eq!(v, ["5", "4", "3", "2", "1"]);
    }

    #[test]
    fn decimals_are_exact() {
        // spec card §7.1/§7.2
        let v: Vec<String> = SeqValues::new(num("1"), num("0.5"), num("3"))
            .map(|n| plain(&n))
            .collect();
        assert_eq!(v, ["1", "1.5", "2", "2.5", "3"]);
        let v: Vec<String> = SeqValues::new(
            num("18446744073709551615"),
            num("1"),
            num("18446744073709551617"),
        )
        .map(|n| plain(&n))
        .collect();
        assert_eq!(
            v,
            [
                "18446744073709551615",
                "18446744073709551616",
                "18446744073709551617"
            ]
        );
    }

    #[test]
    fn fast_path_is_taken_only_for_plain_integers() {
        assert!(fast_path_range(&num("1"), &num("1"), &num("5")).is_some());
        assert!(fast_path_range(&num("0"), &num("3"), &num("10")).is_some());
        // negative first or increment, fractions, infinities and -0 do not qualify
        assert!(fast_path_range(&num("-3"), &num("1"), &num("3")).is_none());
        assert!(fast_path_range(&num("5"), &num("-1"), &num("1")).is_none());
        assert!(fast_path_range(&num("1"), &num("0.5"), &num("3")).is_none());
        assert!(fast_path_range(&num("-0"), &num("1"), &num("2")).is_none());
        assert!(fast_path_range(&num("1"), &num("inf"), &num("inf")).is_none());
        assert_eq!(
            fast_count(
                &FastInt { digits: vec![9] },
                1,
                &FastInt { digits: vec![7] }
            ),
            0
        );
        assert_eq!(
            fast_count(
                &FastInt { digits: vec![1] },
                2,
                &FastInt { digits: vec![9] }
            ),
            5
        );
        // `seq 0 0`: the difference of the two operands is `-0`, which must count as one
        // row and not as "does not fit in a u64" (found by the fuzzer).
        assert_eq!(
            fast_count(
                &FastInt { digits: vec![0] },
                1,
                &FastInt { digits: vec![0] }
            ),
            1
        );
        assert_eq!(
            fast_count(
                &FastInt { digits: vec![0] },
                1,
                &FastInt { digits: vec![1] }
            ),
            2
        );
        // `FastInt` holds digit *values*, so [1, 0] is 10: the count crosses a digit.
        assert_eq!(
            fast_count(
                &FastInt { digits: vec![0] },
                1,
                &FastInt { digits: vec![1, 0] }
            ),
            11
        );
    }

    fn plain(n: &Num) -> String {
        match n {
            Num::Dec(d) => d.to_plain(),
            Num::Infinity { neg } => format!("{}inf", if *neg { "-" } else { "" }),
            Num::Nan => "nan".into(),
        }
    }
}
