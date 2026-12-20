//! Generated rows and random values (02 §5.2): the `range` / `generate_series` table
//! functions and the volatile scalars `random()` / `random_int(lo, hi)`.
//!
//! The generator is SplitMix64 (Steele, Lea, Flood 2014): a fixed, tiny algorithm kept here
//! rather than a dependency's default RNG, whose output may change between versions, so a
//! seeded run prints the same values on every build. Not cryptographic.

use crate::func::{Env, ScalarFn, TableFn};
use crate::types::Ty;
use gvnix_core::{LogicalType, Value};

pub use gvnix_core::Rng;

fn with_rng<T>(env: &Env, f: impl FnOnce(&Rng) -> T) -> T {
    match &env.rng {
        Some(r) => f(r),
        // an expression evaluated outside a query stage (tests, tools): a fresh OS seed
        None => f(&Rng::new(Rng::os_seed())),
    }
}

pub(crate) struct Random;

impl ScalarFn for Random {
    fn name(&self) -> &str {
        "random"
    }
    fn signature(&self) -> &str {
        "random() -> float"
    }
    fn doc(&self) -> &str {
        "a uniform random number in [0, 1) per row (volatile; --seed N or GVNIX_SEED repeats a run; not cryptographic)"
    }
    fn check(&self, args: &[Ty]) -> Result<Ty, String> {
        if args.is_empty() {
            Ok(Ty::Float)
        } else {
            Err("random() takes no arguments".into())
        }
    }
    fn call(&self, _: &[Value], env: &Env) -> Value {
        Value::F64(with_rng(env, Rng::next_f64))
    }
    fn pure(&self) -> bool {
        false
    }
    fn volatile(&self) -> bool {
        true
    }
}

pub(crate) struct RandomInt;

fn int_arg(v: &Value) -> Option<i64> {
    match v {
        Value::I64(n) => Some(*n),
        Value::U64(n) => i64::try_from(*n).ok(),
        _ => None,
    }
}

impl ScalarFn for RandomInt {
    fn name(&self) -> &str {
        "random_int"
    }
    fn signature(&self) -> &str {
        "random_int(lo integer, hi integer) -> integer"
    }
    fn doc(&self) -> &str {
        "a uniform random integer with lo <= n <= hi per row (volatile; NULL when lo > hi)"
    }
    fn check(&self, args: &[Ty]) -> Result<Ty, String> {
        if args.len() != 2 {
            return Err("random_int() takes 2 arguments (lo, hi)".into());
        }
        for (i, t) in args.iter().enumerate() {
            if !matches!(t, Ty::Int | Ty::Null | Ty::Any) {
                return Err(format!(
                    "argument {} of random_int() must be integer, not {t}",
                    i + 1
                ));
            }
        }
        Ok(Ty::Int)
    }
    fn call(&self, a: &[Value], env: &Env) -> Value {
        let (Some(lo), Some(hi)) = (int_arg(&a[0]), int_arg(&a[1])) else {
            return Value::Null;
        };
        if lo > hi {
            return Value::Null;
        }
        let span = (hi as i128 - lo as i128 + 1) as u128;
        let off = if span > u128::from(u64::MAX) {
            with_rng(env, Rng::next_u64)
        } else {
            with_rng(env, |r| r.below(span as u64))
        };
        Value::I64((lo as i128 + off as i128) as i64)
    }
    fn pure(&self) -> bool {
        false
    }
    fn volatile(&self) -> bool {
        true
    }
}

/// `range(start, stop[, step])` (stop excluded) and `generate_series(…)` (stop included).
pub(crate) struct Range {
    pub inclusive: bool,
}

impl TableFn for Range {
    fn name(&self) -> &str {
        if self.inclusive {
            "generate_series"
        } else {
            "range"
        }
    }
    fn signature(&self) -> &str {
        if self.inclusive {
            "generate_series(start, stop [, step]) -> {value integer}"
        } else {
            "range(start, stop [, step]) -> {value integer}"
        }
    }
    fn doc(&self) -> &str {
        if self.inclusive {
            "rows start, start+step, … up to and including stop (step 1 by default; negative counts down)"
        } else {
            "rows start, start+step, … stopping before stop (step 1 by default; negative counts down)"
        }
    }
    fn columns(&self) -> Vec<(&'static str, LogicalType)> {
        vec![("value", LogicalType::I64)]
    }
    fn open(&self, args: &[Value]) -> Result<Box<dyn Iterator<Item = Vec<Value>> + Send>, String> {
        let name = self.name();
        if !(2..=3).contains(&args.len()) {
            return Err(format!(
                "{name}() takes 2 or 3 arguments (start, stop [, step])"
            ));
        }
        let mut n = [0i64, 0, 1];
        for (i, v) in args.iter().enumerate() {
            n[i] = match v {
                Value::I64(x) => *x,
                Value::U64(x) => i64::try_from(*x)
                    .map_err(|_| format!("argument {} of {name}() is too large", i + 1))?,
                Value::F64(x) if x.fract() == 0.0 && x.abs() < 9.2e18 => *x as i64,
                other => {
                    return Err(format!(
                        "argument {} of {name}() must be a constant integer, not {}",
                        i + 1,
                        crate::ast::lit_sql(other)
                    ));
                }
            };
        }
        let [start, stop, step] = n;
        if step == 0 {
            return Err(format!("{name}(): step must not be 0"));
        }
        let inclusive = self.inclusive;
        let mut next = Some(start);
        Ok(Box::new(std::iter::from_fn(move || {
            let v = next?;
            let more = if step > 0 {
                if inclusive { v <= stop } else { v < stop }
            } else if inclusive {
                v >= stop
            } else {
                v > stop
            };
            if !more {
                next = None;
                return None;
            }
            next = v.checked_add(step);
            Some(vec![Value::I64(v)])
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(f: &Range, a: &[i64]) -> Vec<i64> {
        let a: Vec<Value> = a.iter().map(|x| Value::I64(*x)).collect();
        f.open(&a)
            .unwrap()
            .map(|r| match r[0] {
                Value::I64(x) => x,
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn range_and_series_bounds() {
        let r = Range { inclusive: false };
        let g = Range { inclusive: true };
        assert_eq!(rows(&r, &[0, 5]), vec![0, 1, 2, 3, 4]);
        assert_eq!(rows(&g, &[0, 5]), vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(rows(&r, &[0, 10, 3]), vec![0, 3, 6, 9]);
        assert_eq!(rows(&g, &[0, 9, 3]), vec![0, 3, 6, 9]);
        assert_eq!(rows(&r, &[5, 0, -2]), vec![5, 3, 1]);
        assert_eq!(rows(&g, &[5, 1, -2]), vec![5, 3, 1]);
        assert!(rows(&r, &[3, 3]).is_empty());
        assert_eq!(rows(&g, &[3, 3]), vec![3]);
        assert!(rows(&r, &[5, 0]).is_empty());
        // no overflow at the ends
        assert_eq!(
            rows(&g, &[i64::MAX - 1, i64::MAX]),
            vec![i64::MAX - 1, i64::MAX]
        );
        assert_eq!(
            rows(&g, &[i64::MIN + 1, i64::MIN, -1]),
            vec![i64::MIN + 1, i64::MIN]
        );
        // streams: a huge range costs nothing until read
        assert_eq!(
            r.open(&[Value::I64(0), Value::F64(1e12)])
                .unwrap()
                .take(3)
                .count(),
            3
        );
        assert!(
            r.open(&[Value::I64(0), Value::I64(1), Value::I64(0)])
                .err()
                .unwrap_or_default()
                .contains("step must not be 0")
        );
        assert!(
            r.open(&[Value::I64(0)])
                .err()
                .unwrap_or_default()
                .contains("2 or 3 arguments")
        );
        assert!(
            r.open(&[Value::I64(0), Value::from("x")])
                .err()
                .unwrap_or_default()
                .contains("constant integer")
        );
        assert!(
            r.open(&[Value::I64(0), Value::F64(1.5)])
                .err()
                .unwrap_or_default()
                .contains("constant integer")
        );
    }

    #[test]
    fn seeded_generator_is_fixed() {
        // SplitMix64 reference values for seed 0 (from the published algorithm)
        let r = Rng::new(0);
        assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(r.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        let a = Rng::new(42);
        let b = Rng::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn random_int_covers_its_range_uniformly() {
        let env = Env::seeded(0, Some(7));
        let mut seen = [0u32; 6];
        for _ in 0..60_000 {
            match RandomInt.call(&[Value::I64(-2), Value::I64(3)], &env) {
                Value::I64(x) => seen[(x + 2) as usize] += 1,
                v => panic!("{v:?}"),
            }
        }
        assert!(
            seen.iter().all(|&c| (9_000..11_000).contains(&c)),
            "{seen:?}"
        );
        assert_eq!(
            RandomInt.call(&[Value::I64(3), Value::I64(2)], &env),
            Value::Null
        );
        assert_eq!(
            RandomInt.call(&[Value::I64(5), Value::I64(5)], &env),
            Value::I64(5)
        );
        // the full i64 span does not overflow
        assert!(matches!(
            RandomInt.call(&[Value::I64(i64::MIN), Value::I64(i64::MAX)], &env),
            Value::I64(_)
        ));
        for _ in 0..1000 {
            match Random.call(&[], &env) {
                Value::F64(x) => assert!((0.0..1.0).contains(&x)),
                v => panic!("{v:?}"),
            }
        }
    }
}
