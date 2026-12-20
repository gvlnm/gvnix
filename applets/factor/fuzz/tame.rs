//! Keeps the fuzz targets' numeric operands inside the range `factor` is guaranteed to
//! finish fast, so the 5 s-per-unit fuzz budget (05 §G9) measures robustness and not the
//! cost of hard factorization.
//!
//! Why: a random 20-digit composite can carry a 45+ bit prime factor, and Pollard's rho
//! then needs about `sqrt(p)` iterations — seconds even in a release build. GNU is just
//! as slow on those (measured on this host, release GNU `factor`:
//! `11005555555520220210332116107131511` 2.4 s, `6161611161382611161383831593831492`
//! 2.6 s, `8550685444486111111116138383118049` 6.1 s — the last two are exactly the
//! shapes the fuzzer found in the round-1 deep failure). The spec card says a hard number
//! takes as long as it takes (pitfall 2), so the applet itself must not give up; what the
//! targets must not do is *send* numbers whose factorization outruns the budget.
//!
//! The rule, per maximal run of ASCII digits:
//!
//! - the value fits `u64` → keep. Every such number is fast for the applet: `factorize64`
//!   trial-divides, and a composite below 2^64 has a factor at most 2^32, so rho needs at
//!   most ~2^16 rounds (milliseconds even in a debug build).
//! - otherwise trial-divide by the primes below 2^16: if that empties the value, keep (the
//!   applet's own trial division finds the same factors).
//! - otherwise keep it when what is left is prime (BPSW; the applet answers `N: N` right
//!   after its primality test).
//! - otherwise replace the run with `6`: the surrounding bytes, their count and every
//!   non-numeric token stay exactly as the fuzzer wrote them.
//!
//! This is not a weaker gate: the parse, quoting, error and output paths still see every
//! byte mutation; only operands whose factorization is a minutes-long computation by
//! design are tamed. The goldens, the GNU differential and the edge suite carry the hard
//! numbers.

use num_bigint::BigUint;
use num_prime::nt_funcs::is_prime;
use std::sync::OnceLock;

/// The number a tamed digit run becomes: a composite, so the output path still sees
/// `6: 2 3`.
const EASY_REPLACEMENT: &[u8] = b"6";

/// Trial-division bound of the keep rule (primes below it are sieved once per process).
const TAME_TRIAL_LIMIT: u64 = 1 << 16;

static TAME_PRIMES: OnceLock<Vec<u64>> = OnceLock::new();
fn tame_primes() -> &'static [u64] {
    TAME_PRIMES.get_or_init(|| {
        let n = TAME_TRIAL_LIMIT as usize;
        let mut sieve = vec![true; n];
        sieve[0] = false;
        if n > 1 {
            sieve[1] = false;
        }
        let mut i = 2;
        while i * i < n {
            if sieve[i] {
                let mut j = i * i;
                while j < n {
                    sieve[j] = false;
                    j += i;
                }
            }
            i += 1;
        }
        (2..n).filter(|&p| sieve[p]).map(|p| p as u64).collect()
    })
}

/// Returns `data` with every digit run the keep rule rejects (see the module comment)
/// replaced by `6`. Every other byte is passed through untouched.
pub fn tame(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i].is_ascii_digit() {
            let start = i;
            while i < data.len() && data[i].is_ascii_digit() {
                i += 1;
            }
            if keep_run(&data[start..i]) {
                out.extend_from_slice(&data[start..i]);
            } else {
                out.extend_from_slice(EASY_REPLACEMENT);
            }
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// Whether a run of ASCII digits (never empty here) stays: see the module comment.
fn keep_run(run: &[u8]) -> bool {
    let v = match std::str::from_utf8(run) {
        Ok(s) => BigUint::parse_bytes(s.as_bytes(), 10),
        Err(_) => None, // digits are ASCII: unreachable
    };
    let Some(v) = v else { return false };
    // u64 range: fast for the applet whatever it factors into.
    if v.bits() <= 64 {
        return true;
    }
    // Above 2^64: trial-divide below the bound; a fully divided-out value is fast, and
    // so is a prime remainder (the applet's primality test answers it at once).
    let mut rest = v.clone();
    for &p in tame_primes() {
        if rest.bits() < 2 {
            break;
        }
        let pw = BigUint::from(p);
        let zero = BigUint::from(0u8);
        while &rest % &pw == zero {
            rest /= &pw;
        }
    }
    if rest.bits() < 2 {
        return true;
    }
    is_prime(&rest, Some(num_prime::PrimalityTestConfig::strict())).probably()
}

#[cfg(test)]
mod tests {
    use super::tame;

    /// The exact input the round-1 deep failure timed out on (35 digits, two 53/56-bit
    /// prime factors; GNU itself needs 2.4 s).
    #[test]
    fn deep_round1_artifact_is_tamed() {
        let tamed = tame(b"11005555555520220210332116107131511");
        assert_eq!(tamed, b"6");
    }

    /// The two `fuzz_args` artifacts of the same failure: 34-digit operands whose
    /// factorizations take GNU 2.6 s and 6.1 s.
    #[test]
    fn deep_round1_arg_artifacts_are_tamed() {
        assert_eq!(tame(b"6161611161382611161383831593831492"), b"6");
        assert_eq!(tame(b"8550685444486111111116138383118049"), b"6");
    }

    /// A product of two 50-bit primes (a hard composite above 2^64: both factors are
    /// prime, so the prime-remainder rule cannot keep it either). Both factors verified
    /// prime by BPSW.
    #[test]
    fn hard_semiprime_above_u64_is_tamed() {
        // 1000000000000037 * 1000000000000091 (both prime, 50 bits each)
        assert_eq!(tame(b"1000000000000128000000000003367"), b"6");
    }

    /// Every u64 value is kept, at the boundary and below: `2^64 - 1` and `2^64` itself
    /// (the fuzzer's most common mutation shapes).
    #[test]
    fn u64_range_is_kept() {
        for s in [
            b"0".as_slice(),
            b"1",
            b"42",
            b"18446744073709551615",
            b"18446744073709551616",
            b"999999999999999989",
        ] {
            assert_eq!(tame(s), s, "run {s:?}");
        }
    }

    /// A large prime (2^89-1, a Mersenne prime) is kept: the applet answers `N: N` at
    /// once and the output path should keep seeing big operands.
    #[test]
    fn large_prime_is_kept() {
        let s = b"618970019642690137449562111"; // 2^89 - 1
        assert_eq!(tame(s), s);
    }

    /// A big value that trial division empties (a power of two) is kept.
    #[test]
    fn big_smooth_value_is_kept() {
        let s = b"340282366920938463463374607431768211456"; // 2^128
        assert_eq!(tame(s), s);
    }

    /// Leading zeros do not make a run hard: its value is what counts.
    #[test]
    fn leading_zeros_do_not_matter() {
        assert_eq!(
            tame(b"0000000000000000000000006"),
            b"0000000000000000000000006"
        );
        assert_eq!(
            tame(b"00000000000000000000000071100555555555520220210332116107131511"),
            b"6"
        );
    }

    /// Everything that is not a digit run passes through byte for byte: NULs, newlines,
    /// invalid UTF-8, letters, signs.
    #[test]
    fn non_digit_bytes_untouched() {
        let s: &[u8] = b"abc\xff\xfe\0\n \t-+.^_,;:!#$%&*<=>?@[]{}()|~/`'\\";
        assert_eq!(tame(s), s);
    }

    /// The taming keeps the structure around the runs: separators between tokens, and
    /// several runs in one input.
    #[test]
    fn structure_around_runs_is_kept() {
        assert_eq!(
            tame(b"12\n11005555555520220210332116107131511\r\n13\0"),
            b"12\n6\r\n13\0"
        );
    }
}
