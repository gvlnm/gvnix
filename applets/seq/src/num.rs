//! The value `seq` counts over: an exact decimal, or an infinity.
//!
//! Part of the same fresh number model as [`crate::dec`]; see its header comment and
//! `UPSTREAM.md`. This mirrors `uucore`'s `ExtendedBigDecimal` minus the arbitrary
//! precision internals: `Infinity`/`-Infinity` are what a spelled-out `inf` names, and
//! `Nan` can only be produced by arithmetic (`inf + -inf`) because a NaN operand is an
//! error (spec card §7: "none of FIRST, INCREMENT and LAST may be NaN").

use crate::dec::Dec;
use std::cmp::Ordering;

#[derive(Clone, Debug)]
pub enum Num {
    Dec(Dec),
    Infinity {
        neg: bool,
    },
    /// Only from `inf + -inf`. Compares unordered, which is what keeps such a sequence
    /// going forever, as GNU's does.
    Nan,
}

impl Num {
    pub fn zero() -> Num {
        Num::Dec(Dec::zero(false))
    }

    pub fn one() -> Num {
        Num::Dec(Dec::one())
    }

    pub fn decimal(&self) -> Option<&Dec> {
        match self {
            Num::Dec(d) => Some(d),
            _ => None,
        }
    }

    /// The value as the nearest `f64`: the `n` field of a row whenever the row's value is
    /// not an integer that fits an `i64` (spec card §4, `run::n_of`). An infinity stays an
    /// infinity, and a NaN stays a NaN.
    pub fn to_f64(&self) -> f64 {
        match self {
            Num::Dec(d) => d.to_f64(),
            Num::Infinity { neg } => {
                if *neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
            Num::Nan => f64::NAN,
        }
    }

    pub fn is_zero(&self) -> bool {
        matches!(self, Num::Dec(d) if d.is_zero())
    }

    /// Negative, including a negative zero: what the sign of `-0` means for printing.
    pub fn is_negative(&self) -> bool {
        match self {
            Num::Dec(d) => d.is_negative(),
            Num::Infinity { neg } => *neg,
            Num::Nan => false,
        }
    }

    pub fn negate(&self) -> Num {
        match self {
            Num::Dec(d) => Num::Dec(d.negated()),
            Num::Infinity { neg } => Num::Infinity { neg: !neg },
            Num::Nan => Num::Nan,
        }
    }

    /// The exact sum, with the float rules for the infinities.
    pub fn add(&self, other: &Num) -> Num {
        match (self, other) {
            (Num::Dec(a), Num::Dec(b)) => Num::Dec(a.add(b)),
            (Num::Infinity { neg, .. }, Num::Dec(b)) if b.is_zero() => Num::Infinity { neg: *neg },
            (Num::Dec(a), Num::Infinity { neg, .. }) if a.is_zero() => Num::Infinity { neg: *neg },
            (Num::Infinity { neg: a, .. }, Num::Infinity { neg: b, .. }) => {
                if a == b {
                    Num::Infinity { neg: *a }
                } else {
                    Num::Nan
                }
            }
            (Num::Infinity { neg, .. }, _) | (_, Num::Infinity { neg, .. }) => {
                Num::Infinity { neg: *neg }
            }
            (Num::Nan, _) | (_, Num::Nan) => Num::Nan,
        }
    }

    /// Ordering, with NaN unordered: `Nan` compares `Equal` to everything, so both
    /// `>` and `<` are false, exactly as a C `long double` NaN behaves in GNU's
    /// `done_printing`.
    pub fn cmp_num(&self, other: &Num) -> Ordering {
        use Num::{Dec, Infinity, Nan};
        match (self, other) {
            (Nan, _) | (_, Nan) => Ordering::Equal,
            (Infinity { neg: a }, Infinity { neg: b }) => a.cmp(b).reverse(),
            (Infinity { neg }, Dec(_)) => {
                if *neg {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (Dec(_), Infinity { neg }) => {
                if *neg {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (Dec(a), Dec(b)) => cmp_dec(a, b),
        }
    }
}

/// Signed comparison of two decimals (both finite).
fn cmp_dec(a: &Dec, b: &Dec) -> Ordering {
    let (sa, sb) = (a.sign(), b.sign());
    if sa != sb {
        return sa.cmp(&sb);
    }
    match sa {
        0 => Ordering::Equal,
        1 => a.cmp_abs(b),
        _ => a.cmp_abs(b).reverse(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Num {
        let neg = s.starts_with('-');
        let s = s.strip_prefix('-').unwrap_or(s);
        let (ip, fp) = s.split_once('.').map_or((s, ""), |(a, b)| (a, b));
        let digits: Vec<u8> = ip.bytes().chain(fp.bytes()).map(|b| b - b'0').collect();
        Num::Dec(Dec::from_parts(neg, digits, fp.len()))
    }

    #[test]
    fn infinities_absorb_finite_values() {
        let inf = Num::Infinity { neg: false };
        let ninf = Num::Infinity { neg: true };
        assert!(matches!(inf.add(&d("1")), Num::Infinity { neg: false }));
        assert!(matches!(ninf.add(&d("1")), Num::Infinity { neg: true }));
        assert!(matches!(inf.add(&ninf), Num::Nan));
        assert!(matches!(
            ninf.add(&d("0.000001")),
            Num::Infinity { neg: true }
        ));
    }

    #[test]
    fn orders_like_a_float() {
        let inf = Num::Infinity { neg: false };
        let ninf = Num::Infinity { neg: true };
        assert_eq!(d("-1").cmp_num(&d("1")), Ordering::Less);
        assert_eq!(d("-0").cmp_num(&d("0")), Ordering::Equal);
        assert_eq!(ninf.cmp_num(&d("-1e400")), Ordering::Less);
        assert_eq!(d("1e400").cmp_num(&inf), Ordering::Less);
        assert_eq!(inf.cmp_num(&inf), Ordering::Equal);
        // NaN: neither greater nor last, so a sequence with it never ends.
        assert_eq!(Num::Nan.cmp_num(&d("1")), Ordering::Equal);
    }

    #[test]
    fn negative_of_zero_is_zero() {
        assert!(d("-0").add(&d("1")).cmp_num(&d("1")) == Ordering::Equal);
        assert!(d("1").add(&d("-1")).is_zero());
    }
}
