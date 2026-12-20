//! Symbolic and octal file modes, as GNU `chmod`, `mkdir -m`, `mkfifo -m`, `install -m`
//! interpret them (gnulib `modechange.c`: `mode_compile` + `mode_adjust`).

use super::GnuParseError;

const S_ISUID: u32 = 0o4000;
const S_ISGID: u32 = 0o2000;
const S_ISVTX: u32 = 0o1000;
const S_IRWXU: u32 = 0o700;
const S_IRWXG: u32 = 0o070;
const S_IRWXO: u32 = 0o007;
const S_IRWXUGO: u32 = 0o777;
const CHMOD_MODE_BITS: u32 = 0o7777;
const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const ALL_R: u32 = 0o444;
const ALL_W: u32 = 0o222;
const ALL_X: u32 = 0o111;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    Ordinary,
    CopyExisting,
    XIfAnyX,
}

#[derive(Clone, Copy)]
struct Change {
    op: u8,
    flag: Flag,
    affected: u32,
    value: u32,
    mentioned: u32,
}

/// Applies a GNU mode specification to `base` and returns the new permission bits.
///
/// * `spec` is what `chmod` takes: an octal number (`0755`, `4755`, at most `07777`) or
///   comma-separated clauses `[ugoa]*([-+=]([rwxXst]*|[ugo]))+|[-+=][0-7]+` (`u+x,g-w`,
///   `a=rX`, `+t`, `u=g`, `go=`, `=`, `-7`, `+0755`).
/// * `base` is the file's current `st_mode`, *including* the `S_IFMT` type bits: they decide
///   `X` (execute if a directory or if any execute bit is already set) and GNU's directory rule
///   that setuid/setgid bits are kept unless explicitly mentioned (`chmod 755 dir` keeps `g+s`;
///   a 5-digit octal like `00755` clears it).
/// * `umask` is applied, as in GNU, to clauses without a who-letter (`+w` honours the umask,
///   `a+w` does not).
///
/// Returns only the permission and special bits (`& 0o7777`). The caller decides whether to
/// warn when the umask kept some bits from changing (`chmod: new permissions are …`).
pub fn parse_gnu_mode(spec: &str, base: u32, umask: u32) -> Result<u32, GnuParseError> {
    parse_gnu_mode_bits(spec, base, umask).map(|m| m.mode)
}

/// The result of [`parse_gnu_mode_bits`]: gnulib `mode_adjust`'s return value and its
/// `*pmode_bits` output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GnuMode {
    /// The new permission and special bits (`& 0o7777`), as [`parse_gnu_mode`] returns.
    pub mode: u32,
    /// The bits the specification *changes* (gnulib's `mode_bits`): for a `+` or `-` clause
    /// the bits it adds or removes (after the umask and the directory setuid/setgid rule),
    /// for `=` every bit it does not preserve. `mkdir -m` uses it to decide whether and how
    /// to `chmod` after `mkdir(2)` (lib/mkdir-p.c, lib/dirchownmod.c); `chmod` uses it for its
    /// "new permissions are …" warning.
    pub mode_bits: u32,
}

/// [`parse_gnu_mode`] that also returns gnulib's `mode_bits` mask (see [`GnuMode`]).
pub fn parse_gnu_mode_bits(spec: &str, base: u32, umask: u32) -> Result<GnuMode, GnuParseError> {
    let changes = compile(spec.as_bytes())?;
    Ok(adjust(base, &changes, umask))
}

fn compile(s: &[u8]) -> Result<Vec<Change>, GnuParseError> {
    if let Some(&c) = s.first()
        && (b'0'..=b'7').contains(&c)
    {
        let mut octal: u32 = 0;
        for &d in s {
            if !(b'0'..=b'7').contains(&d) {
                return Err(GnuParseError::Invalid);
            }
            octal = octal * 8 + u32::from(d - b'0');
            if octal > CHMOD_MODE_BITS {
                return Err(GnuParseError::Invalid);
            }
        }
        let mentioned = if s.len() < 5 {
            (octal & (S_ISUID | S_ISGID)) | S_ISVTX | S_IRWXUGO
        } else {
            CHMOD_MODE_BITS
        };
        return Ok(vec![Change {
            op: b'=',
            flag: Flag::Ordinary,
            affected: CHMOD_MODE_BITS,
            value: octal,
            mentioned,
        }]);
    }

    let mut out = Vec::new();
    let mut p = 0;
    loop {
        // who
        let mut affected = 0;
        loop {
            match s.get(p) {
                Some(b'u') => affected |= S_ISUID | S_IRWXU,
                Some(b'g') => affected |= S_ISGID | S_IRWXG,
                Some(b'o') => affected |= S_ISVTX | S_IRWXO,
                Some(b'a') => affected |= CHMOD_MODE_BITS,
                Some(b'=' | b'+' | b'-') => break,
                _ => return Err(GnuParseError::Invalid),
            }
            p += 1;
        }
        // one or more actions
        while let Some(&op) = s.get(p).filter(|c| matches!(c, b'=' | b'+' | b'-')) {
            p += 1;
            // `[-+=][0-7]+` (modechange.c:214-233, api-0.55): an operator and an octal
            // mask, only without who-letters and only at the end of a clause. It affects
            // and mentions every bit, so the umask does not apply (`chmod +7 f`: 660 → 667).
            if let Some(&c) = s.get(p)
                && (b'0'..=b'7').contains(&c)
            {
                let mut octal: u32 = 0;
                while let Some(&d) = s.get(p).filter(|d| (b'0'..=b'7').contains(*d)) {
                    octal = octal * 8 + u32::from(d - b'0');
                    if octal > CHMOD_MODE_BITS {
                        return Err(GnuParseError::Invalid);
                    }
                    p += 1;
                }
                if affected != 0 || !matches!(s.get(p), None | Some(b',')) {
                    return Err(GnuParseError::Invalid);
                }
                affected = CHMOD_MODE_BITS;
                out.push(Change {
                    op,
                    flag: Flag::Ordinary,
                    affected,
                    value: octal,
                    mentioned: CHMOD_MODE_BITS,
                });
                continue;
            }
            let (value, flag) = match s.get(p) {
                Some(b'u') => {
                    p += 1;
                    (S_IRWXU, Flag::CopyExisting)
                }
                Some(b'g') => {
                    p += 1;
                    (S_IRWXG, Flag::CopyExisting)
                }
                Some(b'o') => {
                    p += 1;
                    (S_IRWXO, Flag::CopyExisting)
                }
                _ => {
                    let mut value = 0;
                    let mut flag = Flag::Ordinary;
                    loop {
                        match s.get(p) {
                            Some(b'r') => value |= ALL_R,
                            Some(b'w') => value |= ALL_W,
                            Some(b'x') => value |= ALL_X,
                            Some(b'X') => flag = Flag::XIfAnyX,
                            Some(b's') => value |= S_ISUID | S_ISGID,
                            Some(b't') => value |= S_ISVTX,
                            _ => break,
                        }
                        p += 1;
                    }
                    (value, flag)
                }
            };
            out.push(Change {
                op,
                flag,
                affected,
                value,
                mentioned: if affected != 0 {
                    affected & value
                } else {
                    value
                },
            });
        }
        match s.get(p) {
            Some(b',') => p += 1,
            None => return Ok(out),
            Some(_) => return Err(GnuParseError::Invalid),
        }
    }
}

fn adjust(oldmode: u32, changes: &[Change], umask: u32) -> GnuMode {
    let dir = oldmode & S_IFMT == S_IFDIR;
    let mut newmode = oldmode & CHMOD_MODE_BITS;
    let mut mode_bits = 0;
    for ch in changes {
        let affected = ch.affected;
        let omit_change = if dir { S_ISUID | S_ISGID } else { 0 } & !ch.mentioned;
        let mut value = ch.value;
        match ch.flag {
            Flag::Ordinary => {}
            Flag::CopyExisting => {
                value &= newmode;
                let mut spread = 0;
                if value & ALL_R != 0 {
                    spread |= ALL_R;
                }
                if value & ALL_W != 0 {
                    spread |= ALL_W;
                }
                if value & ALL_X != 0 {
                    spread |= ALL_X;
                }
                value |= spread;
            }
            Flag::XIfAnyX => {
                if newmode & ALL_X != 0 || dir {
                    value |= ALL_X;
                }
            }
        }
        value &= if affected != 0 { affected } else { !umask } & !omit_change;
        match ch.op {
            b'=' => {
                let preserved = if affected != 0 { !affected } else { 0 } | omit_change;
                mode_bits |= CHMOD_MODE_BITS & !preserved;
                newmode = (newmode & preserved) | value;
            }
            b'+' => {
                mode_bits |= value;
                newmode |= value;
            }
            _ => {
                mode_bits |= value;
                newmode &= !value;
            }
        }
    }
    GnuMode {
        mode: newmode & CHMOD_MODE_BITS,
        mode_bits: mode_bits & CHMOD_MODE_BITS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: u32 = 0o100000;
    const DIR: u32 = 0o040000;

    /// `[-+=][0-7]+` (chmod's CONTRACT_REQUEST §1), measured with GNU 9.4's
    /// `/usr/bin/chmod -- SPEC f` under umask 022.
    #[test]
    fn an_operator_with_an_octal_mask_is_gnus() {
        for (base, spec, want) in [
            (0o664, "-7", 0o660),
            (0o660, "+7", 0o667), // the umask does not apply
            (0o667, "-0", 0o667),
            (0o644, "=7", 0o007),
            (0o644, "+0755", 0o755),
            (0o755, "-022", 0o755),
            (0o644, "+7,u+x", 0o747),
        ] {
            assert_eq!(m(spec, FILE | base), want, "{base:o} {spec}");
        }
        assert_eq!(m("-022", DIR | 0o2755), 0o2755);
        for bad in ["u+7", "+7r", "a+7", "+17777", "+7+1", "+8"] {
            assert!(parse_gnu_mode(bad, FILE | 0o644, 0o022).is_err(), "{bad}");
        }
    }

    fn m(spec: &str, base: u32) -> u32 {
        match parse_gnu_mode(spec, base, 0o022) {
            Ok(v) => v,
            Err(e) => panic!("{spec:?}: {e}"),
        }
    }

    // Each row: (spec, start mode, file type, result) from
    // `umask 022; chmod START f; chmod SPEC f; stat -c %a f` (GNU 9.4; `--` before SPEC).
    #[test]
    fn against_gnu_chmod() {
        let rows: &[(&str, u32, u32, u32)] = &[
            ("u+x,g-w", 0o664, FILE, 0o744),
            ("a=rX", 0o644, FILE, 0o444),
            ("a=rX", 0o744, FILE, 0o555),
            ("a=rX", 0o600, DIR, 0o555),
            ("a+X", 0o644, FILE, 0o644),
            ("a+X", 0o640, DIR, 0o751),
            ("+X", 0o100, FILE, 0o111),
            ("+t", 0o755, DIR, 0o1755),
            ("+t", 0o644, FILE, 0o1644),
            ("u=g", 0o654, FILE, 0o554),
            ("g=u", 0o750, FILE, 0o770),
            ("o=u", 0o700, FILE, 0o707),
            ("go=u-w", 0o755, FILE, 0o755),
            ("0755", 0o600, FILE, 0o755),
            ("755", 0o4777, FILE, 0o755),
            ("4755", 0o644, FILE, 0o4755),
            ("7777", 0o0, FILE, 0o7777),
            ("0", 0o777, FILE, 0o0),
            ("00755", 0o600, FILE, 0o755),
            ("=", 0o777, FILE, 0o0),
            ("=r", 0o777, FILE, 0o444),
            ("=w", 0o000, FILE, 0o200), // umask 022 masks g/o write
            ("+w", 0o444, FILE, 0o644),
            ("a+w", 0o444, FILE, 0o666),
            ("-w", 0o666, FILE, 0o466), // umask also limits removal
            ("a-w", 0o666, FILE, 0o444),
            ("+x", 0o644, FILE, 0o755),
            ("go=", 0o777, FILE, 0o700),
            ("u+s", 0o755, FILE, 0o4755),
            ("g+s", 0o755, FILE, 0o2755),
            ("o+s", 0o755, FILE, 0o755), // s only for u/g
            ("+s", 0o755, FILE, 0o6755),
            ("a+s", 0o755, FILE, 0o6755),
            ("u-s", 0o6755, FILE, 0o2755),
            ("o+t", 0o755, FILE, 0o1755),
            ("u+t", 0o755, FILE, 0o755), // t only for o
            ("u+rw,g=rx,o=", 0o000, FILE, 0o650),
            ("u=rwx,go=rx", 0o000, FILE, 0o755),
            ("ug+rw-x", 0o777, FILE, 0o667),
            ("u+r+w", 0o000, FILE, 0o600),
            ("u=rw,u+x", 0o000, FILE, 0o700),
            ("a=", 0o7777, FILE, 0o0),
            ("+", 0o644, FILE, 0o644),
            ("u+", 0o644, FILE, 0o644),
            ("u=", 0o744, FILE, 0o044),
            ("uo+x", 0o600, FILE, 0o701),
            ("a-x,u+X", 0o755, FILE, 0o644), // X sees the mode as already changed
            ("u+X", 0o600, DIR, 0o700),
        ];
        for &(spec, start, kind, want) in rows {
            assert_eq!(m(spec, kind | start), want, "{spec:?} on {start:o}");
        }
    }

    // GNU keeps setuid/setgid on directories unless the mode mentions them.
    // `mkdir d; chmod 2755 d; chmod SPEC d; stat -c %a d`.
    #[test]
    fn directory_setgid_rule() {
        assert_eq!(m("755", DIR | 0o2755), 0o2755);
        assert_eq!(m("0755", DIR | 0o2755), 0o2755);
        assert_eq!(m("00755", DIR | 0o2755), 0o755);
        assert_eq!(m("2755", DIR | 0o755), 0o2755);
        assert_eq!(m("6755", DIR | 0o755), 0o6755);
        assert_eq!(m("a=rwx", DIR | 0o2755), 0o2777);
        assert_eq!(m("=", DIR | 0o2755), 0o2000);
        assert_eq!(m("g-s", DIR | 0o2755), 0o755);
        assert_eq!(m("u=rwx,g=rx,o=rx", DIR | 0o6755), 0o6755);
        // On a regular file the same octal mode clears it.
        assert_eq!(m("755", FILE | 0o2755), 0o755);
    }

    // gnulib `mode_adjust`'s `*pmode_bits`, by its rules: `+`/`-` add the bits they change,
    // `=` every bit it does not preserve. Checked end to end against GNU 9.4 `mkdir -m`,
    // whose `chmod` after `mkdir(2)` is driven by this mask (lib/dirchownmod.c): the mkdir
    // review's differential (1,200 spec × umask × parent cases) matches only with it.
    #[test]
    fn mode_bits_are_gnulibs() {
        let rows: &[(&str, u32, u32, u32)] = &[
            // (spec, base, umask, mode_bits)
            ("755", DIR | 0o777, 0o022, 0o1777), // dir: setuid/setgid not mentioned
            ("2755", DIR | 0o777, 0o022, 0o3777),
            ("00755", DIR | 0o777, 0o022, 0o7777),
            ("755", FILE | 0o644, 0o022, 0o7777),
            ("+t", DIR | 0o777, 0o022, 0o1000),
            ("a+t", DIR | 0o777, 0o022, 0o1000),
            ("g-s", DIR | 0o777, 0o022, 0o2000),
            ("u+s", DIR | 0o777, 0o022, 0o4000),
            ("-s", DIR | 0o777, 0o022, 0o6000),
            ("-w", DIR | 0o777, 0o022, 0o0200), // the umask limits it
            ("a-w", DIR | 0o777, 0o022, 0o0222),
            ("+r", FILE, 0o077, 0o0400),
            ("a=rwx", DIR | 0o777, 0o022, 0o1777),
            ("=", DIR | 0o777, 0o022, 0o1777),
            ("=", FILE | 0o777, 0o022, 0o7777),
            ("u=rwx", DIR | 0o777, 0o022, 0o0700),
            ("u=rwx,go=", DIR | 0o777, 0o022, 0o1777), // `o` covers the sticky bit
            ("g+s,+t", DIR | 0o777, 0o022, 0o3000),
            ("u+", FILE | 0o644, 0o022, 0),
        ];
        for &(spec, base, umask, want) in rows {
            let got = parse_gnu_mode_bits(spec, base, umask).expect("valid");
            assert_eq!(got.mode_bits, want, "{spec:?} on {base:o} umask {umask:o}");
            assert_eq!(Ok(got.mode), parse_gnu_mode(spec, base, umask), "{spec:?}");
        }
    }

    #[test]
    fn umask_variants() {
        assert_eq!(parse_gnu_mode("+w", FILE | 0o444, 0o077), Ok(0o644));
        assert_eq!(parse_gnu_mode("=rwx", FILE, 0o027), Ok(0o750));
        assert_eq!(parse_gnu_mode("=rwx", FILE, 0o000), Ok(0o777));
        // mkdir -m: base is a=rwx for a directory.
        assert_eq!(parse_gnu_mode("g-w", DIR | 0o777, 0o022), Ok(0o757));
        // Octal ignores the umask.
        assert_eq!(parse_gnu_mode("0777", FILE, 0o777), Ok(0o777));
    }

    #[test]
    fn invalid_specs() {
        // `chmod SPEC f` → "chmod: invalid mode: ‘SPEC’"
        for bad in [
            "", "u", "x", "u+x,", ",u+x", "8", "0758", "17777", "u+x y", "a+q", "u+x,,g+w", "uu",
            "0o755", "+uw", "u=go", "-9", " 755", "u+x ",
        ] {
            assert_eq!(
                parse_gnu_mode(bad, FILE | 0o644, 0o022),
                Err(GnuParseError::Invalid),
                "{bad:?}"
            );
        }
    }
}
