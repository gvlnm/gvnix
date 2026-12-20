//! `KeyEncoder` (02 §14.1): what a line's comparison needs, computed once when the line
//! is sorted in a buffer instead of in every comparison (`sort` 0.1.1). GNU does the same
//! for the first key (`struct line`'s `keybeg`/`keylim`, filled by `fillbuf`).
//!
//! An encoding is the first key's byte range in the line plus an order-preserving 8-byte
//! prefix (big-endian, zero-padded) of the bytes the first comparison looks at, when that
//! comparison is a plain byte comparison: unequal prefixes decide the order without
//! touching the line; equal ones fall back to the full comparison ("prefix may tie").
//!
//! The encoder is chosen in [`pick_encoder`] from the comparator alone; a new one (typed
//! numeric prefixes, SIMD-built prefixes, F18) is one more [`Encoder`] arm there. Every
//! encoder gives the order of [`Cmp::compare`]; the tests check that on random lines.

use crate::cmp::Cmp;
use crate::keys::Ignore;
use std::cmp::Ordering;

/// What an encoder stores per line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Enc {
    /// The first key: `line[kb..kl]` (unused without keys).
    pub kb: u32,
    pub kl: u32,
    /// The first eight bytes of what is compared first, big-endian, zero-padded
    /// (meaningful only when the encoder has a prefix).
    pub pre: u64,
}

/// Turns a line into its [`Enc`] and compares two encoded lines.
pub trait KeyEncoder {
    fn encode(&self, line: &[u8]) -> Enc;
    /// The order of [`Cmp::compare`] on the two lines.
    fn compare(&self, a: &[u8], ea: &Enc, b: &[u8], eb: &Enc) -> Ordering;
}

#[inline]
fn prefix(s: &[u8]) -> u64 {
    let mut p = [0u8; 8];
    let n = s.len().min(8);
    p[..n].copy_from_slice(&s[..n]);
    u64::from_be_bytes(p)
}

/// No keys, byte collation: the whole line by bytes (the default `sort`).
pub struct WholeLine<'c> {
    reverse: bool,
    _cmp: &'c Cmp,
}

impl KeyEncoder for WholeLine<'_> {
    #[inline]
    fn encode(&self, line: &[u8]) -> Enc {
        Enc {
            kb: 0,
            kl: 0,
            pre: prefix(line),
        }
    }
    #[inline]
    fn compare(&self, a: &[u8], ea: &Enc, b: &[u8], eb: &Enc) -> Ordering {
        let o = ea.pre.cmp(&eb.pre).then_with(|| {
            if a.len() <= 8 && b.len() <= 8 {
                a.len().cmp(&b.len())
            } else {
                a.cmp(b)
            }
        });
        if self.reverse { o.reverse() } else { o }
    }
}

/// Keys: the first key's range is found once per line; when the first key compares by
/// plain bytes, its prefix too; when it is a `-n` key without a thousands separator and
/// without ignore/fold options, [`num_prefix`]'s order-preserving prefix (job 357), so a
/// comparison usually decides on two integers without parsing either number.
pub struct FirstKey<'c> {
    cmp: &'c Cmp,
    /// The first key compares its bytes as they are.
    bytes: bool,
    /// The first key is `-n` and carries a [`num_prefix`] in `Enc::pre`.
    numeric: bool,
}

impl KeyEncoder for FirstKey<'_> {
    #[inline]
    fn encode(&self, line: &[u8]) -> Enc {
        let (b, l) = self.cmp.key_range(line, &self.cmp.keys[0]);
        let pre = if self.numeric {
            crate::cmp::num_prefix(&line[b..l], self.cmp.num.decimal_point)
        } else if self.bytes {
            prefix(&line[b..l])
        } else {
            0
        };
        Enc {
            kb: b as u32,
            kl: l as u32,
            pre,
        }
    }

    #[inline]
    fn compare(&self, a: &[u8], ea: &Enc, b: &[u8], eb: &Enc) -> Ordering {
        let c = self.cmp;
        let k0 = &c.keys[0];
        let ka = &a[ea.kb as usize..ea.kl as usize];
        let kb = &b[eb.kb as usize..eb.kl as usize];
        let mut d = if self.numeric {
            // different prefixes order as numcompare orders (num_prefix); an equal one says
            // nothing, so the full key comparison decides — except two zero prefixes, which
            // are both "not a number" and compare equal without parsing either key
            if ea.pre != eb.pre {
                ea.pre.cmp(&eb.pre)
            } else if ea.pre == crate::cmp::ZERO_NUM_PREFIX {
                Ordering::Equal
            } else {
                c.compare_key(ka, kb, k0)
            }
        } else if self.bytes {
            // keys of at most 8 bytes are wholly in the prefix: (prefix, length) decides
            // (equal zero-padded prefixes and a shorter key: the longer one goes on with
            // NULs, so the shorter is less, as the byte comparison says)
            ea.pre.cmp(&eb.pre).then_with(|| {
                if ka.len() <= 8 && kb.len() <= 8 {
                    ka.len().cmp(&kb.len())
                } else {
                    ka.cmp(kb)
                }
            })
        } else {
            c.compare_key(ka, kb, k0)
        };
        if k0.reverse {
            d = d.reverse();
        }
        if d == Ordering::Equal {
            d = c.keycompare_from(a, b, 1);
        }
        if d != Ordering::Equal || c.unique || c.stable {
            return d;
        }
        let d = c.last_resort(a, b);
        if c.reverse { d.reverse() } else { d }
    }
}

/// Anything else (no keys, a locale's collation): no encoding, [`Cmp::compare`].
pub struct Plain<'c> {
    cmp: &'c Cmp,
}

impl KeyEncoder for Plain<'_> {
    #[inline]
    fn encode(&self, _: &[u8]) -> Enc {
        Enc::default()
    }
    #[inline]
    fn compare(&self, a: &[u8], _: &Enc, b: &[u8], _: &Enc) -> Ordering {
        self.cmp.compare(a, b)
    }
}

/// The encoders, as one type so the sort loop is monomorphic per arm.
pub enum Encoder<'c> {
    WholeLine(WholeLine<'c>),
    FirstKey(FirstKey<'c>),
    Plain(Plain<'c>),
}

impl KeyEncoder for Encoder<'_> {
    #[inline]
    fn encode(&self, line: &[u8]) -> Enc {
        match self {
            Encoder::WholeLine(e) => e.encode(line),
            Encoder::FirstKey(e) => e.encode(line),
            Encoder::Plain(e) => e.encode(line),
        }
    }
    #[inline]
    fn compare(&self, a: &[u8], ea: &Enc, b: &[u8], eb: &Enc) -> Ordering {
        match self {
            Encoder::WholeLine(e) => e.compare(a, ea, b, eb),
            Encoder::FirstKey(e) => e.compare(a, ea, b, eb),
            Encoder::Plain(e) => e.compare(a, ea, b, eb),
        }
    }
}

/// The encoder for a comparator.
pub fn pick_encoder(cmp: &Cmp) -> Encoder<'_> {
    if cmp.plain_bytes() {
        return Encoder::WholeLine(WholeLine {
            reverse: cmp.reverse,
            _cmp: cmp,
        });
    }
    let Some(k0) = cmp.keys.first() else {
        return Encoder::Plain(Plain { cmp });
    };
    let special = k0.is_numeric() || k0.month || k0.random || k0.version;
    let bytes = !special && cmp.coll.is_bytes() && k0.ignore == Ignore::None && !k0.fold;
    let numeric = k0.numeric
        && !k0.general
        && !k0.human
        && cmp.num.thousands_sep.is_none()
        && k0.ignore == Ignore::None
        && !k0.fold;
    Encoder::FirstKey(FirstKey {
        cmp,
        bytes,
        numeric,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::tests::p;
    use crate::cmp::Numeric;
    use gvnix_applet_api::prelude::*;

    fn cmp_for(argv: &[&str]) -> Cmp {
        Cmp::new(
            &p(argv).unwrap(),
            Collation::bytes(),
            false,
            Numeric::C,
            None,
        )
    }

    fn check<E: KeyEncoder>(e: &E, c: &Cmp, lines: &[Vec<u8>], what: &str) {
        let enc: Vec<Enc> = lines.iter().map(|l| e.encode(l)).collect();
        for (i, a) in lines.iter().enumerate() {
            for (j, b) in lines.iter().enumerate() {
                assert_eq!(
                    e.compare(a, &enc[i], b, &enc[j]),
                    c.compare(a, b),
                    "{what}: {:?} vs {:?}",
                    String::from_utf8_lossy(a),
                    String::from_utf8_lossy(b)
                );
            }
        }
    }

    #[test]
    fn encoders_give_the_comparators_order() {
        let rng = Rng::new(42);
        // digits beyond the first and a second decimal point: `-n` prefixes tie on these
        // while the values differ (.5 vs 0.0001), which the fallback must then order
        let alpha = b"ab \t\0\xff:1-.05";
        let lines: Vec<Vec<u8>> = (0..120)
            .map(|_| {
                let n = (rng.next_u64() % 14) as usize;
                (0..n)
                    .map(|_| alpha[(rng.next_u64() % alpha.len() as u64) as usize])
                    .collect()
            })
            .collect();
        for argv in [
            &[][..],
            &["-r"],
            &["-k2,2"],
            &["-k2"],
            &["-t", ":", "-k2,2", "-k1,1"],
            &["-t", " ", "-k2,2r", "-k1,1"],
            &["-k1.2,1.3", "-s"],
            &["-u", "-k2,2"],
            &["-r", "-k2,2"],
            &["-k2,2n", "-k1,1"],
            &["-k1,1f"],
            &["-b", "-k2,2"],
            &["-k3,2"],
            &["-n"],
            &["-rn"],
            &["-n", "-s"],
            &["-u", "-n"],
            &["-b", "-k2,2n", "-k1,1"],
            &["-n", "-k2"],
        ] {
            let c = cmp_for(argv);
            let what = argv.join(" ");
            match pick_encoder(&c) {
                Encoder::WholeLine(e) => check(&e, &c, &lines, &what),
                Encoder::FirstKey(e) => check(&e, &c, &lines, &what),
                Encoder::Plain(e) => check(&e, &c, &lines, &what),
            }
        }
    }

    /// 0.1.5 (F16): `Cmp::encode`'s bytes, compared with `memcmp`, are the comparator's
    /// order for every option set `Cmp::encodable` accepts; the others are refused.
    #[test]
    fn the_sqlite_store_key_bytes_give_the_comparators_order() {
        let rng = Rng::new(7);
        let alpha = b"ab AB\t\0\xff:1-.09 \x01z";
        let mut lines: Vec<Vec<u8>> = (0..160)
            .map(|_| {
                let n = (rng.next_u64() % 12) as usize;
                (0..n)
                    .map(|_| alpha[(rng.next_u64() % alpha.len() as u64) as usize])
                    .collect()
            })
            .collect();
        // numbers the -n keys can tell apart
        for n in [
            "0", "-0", "00", "0.0", ".5", "0.50", "1", "01", "1.", "1.0", "9", "10", "-1", "-10",
            "-1.5", "-.5", "123.456", "123.4560", " 7", "-", "+5", "1e5", "",
        ] {
            lines.push(format!("{n}:x").into_bytes());
            lines.push(format!("a {n}").into_bytes());
        }
        let ok: &[&[&str]] = &[
            &[],
            &["-r"],
            &["-k2,2"],
            &["-k2"],
            &["-t", ":", "-k2,2", "-k1,1"],
            &["-t", " ", "-k2,2r", "-k1,1"],
            &["-k1.2,1.3", "-s"],
            &["-u", "-k2,2"],
            &["-r", "-k2,2"],
            &["-k2,2n", "-k1,1"],
            &["-n"],
            &["-rn"],
            &["-t", ":", "-k1,1n"],
            &["-t", ":", "-k1,1nr", "-s"],
            &["-k1,1f"],
            &["-f"],
            &["-d"],
            &["-i"],
            &["-df", "-k1,1"],
            &["-b", "-k2,2"],
            &["-k3,2"],
            &["-u"],
        ];
        for argv in ok {
            let c = cmp_for(argv);
            assert!(c.encodable(), "{argv:?}");
            let enc: Vec<Vec<u8>> = lines
                .iter()
                .map(|l| {
                    let mut v = Vec::new();
                    c.encode(l, &mut v);
                    v
                })
                .collect();
            for (i, a) in lines.iter().enumerate() {
                for (j, b) in lines.iter().enumerate() {
                    assert_eq!(
                        enc[i].cmp(&enc[j]),
                        c.compare(a, b),
                        "{argv:?}: {:?} vs {:?}",
                        String::from_utf8_lossy(a),
                        String::from_utf8_lossy(b)
                    );
                }
            }
        }
        for argv in [&["-g"][..], &["-h"], &["-M"], &["-V"], &["-k2,2h"]] {
            assert!(!cmp_for(argv).encodable(), "{argv:?}");
        }
    }

    #[test]
    fn picks() {
        assert!(matches!(pick_encoder(&cmp_for(&[])), Encoder::WholeLine(_)));
        match pick_encoder(&cmp_for(&["-k2,2"])) {
            Encoder::FirstKey(e) => assert!(e.bytes),
            _ => panic!(),
        }
        match pick_encoder(&cmp_for(&["-k2,2n"])) {
            Encoder::FirstKey(e) => assert!(!e.bytes),
            _ => panic!(),
        }
    }
}
