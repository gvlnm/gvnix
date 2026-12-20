// Copyright © uutils contributors (MIT) — see `vendor/uutils-coreutils/LICENSE`.
//
// upstream: vendor/uutils-coreutils/src/uu/id/src/id.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//           (`Passwd::locate(users[i].as_str())`, the one call its main loop makes)
//
// What a `id USER` operand asks for. Upstream reaches for `uucore::entries::Locate`, which
// is not a dependency here (04 §1) and whose rules are not the reference's: it tries
// `getpwnam` and then `str::parse::<u32>()`. The reference splits the same two attempts
// but with `lib/userspec.c`'s rules, and the difference is measurable
// (`cargo xtask gnu-run id -- …`):
//
// | operand | GNU (`userspec.c`) | upstream (`Locate`) |
//|---|---|---|
//| `+1000` | uid 1000 — a `+` skips the name look-up and `strtoul` takes the sign (`userspec.c:156, 170`) | no such user |
//| `' 1000'` | uid 1000 — `strtoul` skips leading blanks (`:170`) | no such user |
//| `'1000 '` | no such user — a suffix character makes the value invalid (`xstrtol.c:129-139`, an empty suffix set) | uid 1000 |
//| `4294967295` | no such user — `(uid_t) tmp != (uid_t) -1` (`userspec.c:171`) | uid 4294967295 |
//| `007` | uid 7 (base 10, leading zeros are not octal) | uid 7 |
//
// So this is the half of `parse_user_spec` that `id` calls — `parse_user_spec (spec,
// &euid, nullptr, &pw_name, nullptr)` (`src/id.c:243`): with the `gid` argument null there
// is no separator, so no `:`/`.` splitting at all (`userspec.c:261`: `char const *colon =
// gid ? strchr (spec, ':') : NULL;` and `:266`: `if (gid && !colon && error_msg)`) and no
// `invalid spec`/`invalid group` answer — every failure is `no such user` (`id.c:245-247`).
// The numeric rules are `userspec.c:100-192` and `lib/xstrtol.c:100-139`.
//
// The name in `Resolved` is what `getgrouplist` is asked with: the operand as typed when it
// was a name (`userspec.c:220-222`: `*username = u`), and otherwise the name of the entry the
// number resolved to (`id.c:252-253`: `if (!pw_name) pw_name = xstrdup (pwd->pw_name);`).
// Upstream's own comment on `id` says the group list of `id USER` comes from
// `getgrouplist`, of `id` alone from `getgroups()` — the two paths GNU really does take;
// which of the two is decided by `username == NULL`, which only happens with no operand.

use std::ffi::OsStr;

/// The largest uid GNU accepts as a number: `MAXUID` is `UID_T_MAX` (`userspec.c:66-68`)
/// and `(uid_t) tmp != (uid_t) -1` is required as well (`:171`), so 4294967295 is out.
const MAX_ACCEPTED_UID: u64 = u32::MAX as u64 - 1;

/// The part of a `struct passwd` GNU uses: the name it prints and hands `getgrouplist`,
/// and the two ids (`id.c:254-255`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
}

/// What a USER operand resolved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub uid: u32,
    pub gid: u32,
    /// The name for `getgrouplist` — see the note at the top of this file.
    pub name: String,
}

/// Why a USER operand is not one. The `Range` case is the only one that leaves an `errno`
/// behind, which is what the reference prints after the message (`id.c:248`:
/// `error (0, errno, …)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecError {
    /// Neither a name in the database nor a number: no errno is set, so no `: …` follows.
    NotFound,
    /// A number too wide for `unsigned long`: `xstrtoul` reports `LONGINT_OVERFLOW` and
    /// `strtoul` has set `ERANGE` (`xstrtol.c:113-118`), which GNU prints.
    Range,
}

/// The databases `userspec.c` uses (`getpwnam`, `getpwuid`).
pub trait Db {
    fn by_name(&self, name: &str) -> Option<Pass>;
    fn by_uid(&self, uid: u32) -> Option<Pass>;
}

/// `parse_user_spec` as `id` calls it, plus the look-up it then makes itself
/// (`id.c:243`: `pwd = pw_name ? getpwnam (pw_name) : getpwuid (euid);`).
pub fn parse_user_spec(spec: &OsStr, db: &dyn Db) -> Result<Resolved, SpecError> {
    let bytes = spec.as_encoded_bytes();
    // `id.c:241`: an empty operand is not looked at at all.
    if bytes.is_empty() {
        return Err(SpecError::NotFound);
    }
    // `userspec.c:156`: `pwd = (*u == '+' ? NULL : getpwnam (u))`. A name with bytes that
    // are not valid UTF-8 has no look-up here either: the databases are keyed by text
    // (`RunCtx::passwd_by_name(&str)`, crates/gvnix-applet-api/src/ctx.rs:404). NOTES.md.
    if bytes[0] != b'+'
        && let Some(typed) = std::str::from_utf8(bytes).ok()
        && let Some(p) = db.by_name(typed)
    {
        // `userspec.c:179, 221`: `unum = pwd->pw_uid`, `*username = u` — the operand as
        // typed, which is also the name the entry has, since the look-up was exact.
        return Ok(Resolved {
            uid: p.uid,
            gid: p.gid,
            name: typed.to_owned(),
        });
    }
    // `userspec.c:167-176`: the numeric fallback.
    match c_strtoul(bytes) {
        Num::Overflow => Err(SpecError::Range),
        Num::NoNumber => Err(SpecError::NotFound),
        Num::Value(v) if v > MAX_ACCEPTED_UID => Err(SpecError::NotFound),
        Num::Value(v) => {
            // `id.c:243`: `getpwuid (euid)`, then `id.c:252-253`: `pw_name` was left null
            // by `userspec.c:115-116`, so it becomes the entry's own name.
            let p = db.by_uid(v as u32).ok_or(SpecError::NotFound)?;
            Ok(Resolved {
                uid: p.uid,
                gid: p.gid,
                name: p.name,
            })
        }
    }
}

/// What `xstrtoul (s, NULL, 10, &tmp, "")` answers (`xstrtol.c:100-139` with an empty
/// suffix set): `strtoul` skips blanks and a sign, and any character after the digits
/// makes the whole spec invalid.
enum Num {
    /// the digits do not fit an `unsigned long`: `errno` is `ERANGE`
    Overflow,
    /// no digits at all, or characters after them
    NoNumber,
    Value(u64),
}

fn c_strtoul(s: &[u8]) -> Num {
    let mut i = 0;
    // `strtoul`'s leading whitespace (`isspace` of the C locale).
    while let Some(b) = s.get(i) {
        if matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
            i += 1;
        } else {
            break;
        }
    }
    // an optional sign; a `-` is taken as the unsigned negation, not as an error
    let mut negative = false;
    match s.get(i) {
        Some(b'+') => i += 1,
        Some(b'-') => {
            negative = true;
            i += 1;
        }
        _ => {}
    }
    let start = i;
    // base 10, accumulating past `u64` to see the overflow `strtoul` reports
    let mut v: u128 = 0;
    let mut overflow = false;
    while let Some(b @ b'0'..=b'9') = s.get(i) {
        let d = u128::from(b - b'0');
        // `u128` holds more than `unsigned long`, so the digits that do not fit it are
        // tracked rather than wrapped: `strtoul` returns `ULONG_MAX` and sets `ERANGE`.
        v = v.saturating_mul(10).saturating_add(d);
        if v > u128::from(u64::MAX) {
            overflow = true;
        }
        i += 1;
    }
    if i == start {
        return Num::NoNumber;
    }
    // `xstrtol.c:129-139`: with no valid suffixes, a character after the number is
    // `LONGINT_INVALID_SUFFIX_CHAR`, which is not `LONGINT_OK`.
    if i != s.len() {
        return Num::NoNumber;
    }
    if overflow {
        return Num::Overflow;
    }
    let v = v as u64;
    Num::Value(if negative {
        0u64.wrapping_sub(v) // `strtoul`'s unsigned negation
    } else {
        v
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A pinned database, so every rule of `userspec.c` is checked without a system.
    struct Table {
        by_name: HashMap<String, Pass>,
        by_uid: HashMap<u32, Pass>,
    }

    impl Db for Table {
        fn by_name(&self, name: &str) -> Option<Pass> {
            self.by_name.get(name).cloned()
        }
        fn by_uid(&self, uid: u32) -> Option<Pass> {
            self.by_uid.get(&uid).cloned()
        }
    }

    fn db() -> Table {
        let mut t = Table {
            by_name: HashMap::new(),
            by_uid: HashMap::new(),
        };
        for (name, uid, gid) in [
            ("root", 0u32, 0u32),
            ("ubuntu", 1000, 100),
            // a user whose *name* is a number (upstream's test_id_digital_username)
            ("200", 200, 200),
            // a name with a dot: never split (`id.c:243` passes no gid)
            ("no.gnome", 500, 500),
            ("lp", 7, 7),
        ] {
            let p = Pass {
                name: name.to_string(),
                uid,
                gid,
            };
            t.by_name.insert(name.to_string(), p.clone());
            t.by_uid.insert(uid, p);
        }
        t
    }

    fn r(spec: &str) -> Result<Resolved, SpecError> {
        parse_user_spec(OsStr::new(spec), &db())
    }

    /// A name resolves through the name database; a number through the id database, and
    /// then the *entry's* name is the one carried on (`id.c:252-253`), because
    /// `getgrouplist` is asked with a name either way.
    #[test]
    fn names_and_numbers() {
        assert_eq!(
            r("root").expect("root"),
            Resolved {
                uid: 0,
                gid: 0,
                name: "root".into()
            }
        );
        assert_eq!(
            r("ubuntu").expect("ubuntu"),
            Resolved {
                uid: 1000,
                gid: 100,
                name: "ubuntu".into()
            }
        );
        assert_eq!(
            r("1000").expect("uid 1000"),
            Resolved {
                uid: 1000,
                gid: 100,
                name: "ubuntu".into()
            },
            "the numeric form names the entry it resolved to, not the operand"
        );
        // a name that is also a number is found as a name first (`userspec.c:156` precedes
        // the numeric fallback)
        assert_eq!(
            r("200").expect("the user named 200"),
            Resolved {
                uid: 200,
                gid: 200,
                name: "200".into()
            }
        );
        // leading zeros: `strtoul` with base 10 does not read octal
        assert_eq!(r("007").expect("uid 7").name, "lp");
    }

    /// The numeric rules of `xstrtoul`/`strtoul`, each against the reference.
    #[test]
    fn the_numeric_form_is_gnus() {
        // `+` skips the look-up and the sign is taken: measured `id +0` → root
        assert_eq!(r("+0").expect("+0").uid, 0);
        assert_eq!(r("+1000").expect("+1000").uid, 1000);
        assert_eq!(r("+1000").expect("+1000").name, "ubuntu");
        // leading blanks are skipped: measured `id ' 1000'` → uid 1000
        assert_eq!(r(" 1000").expect("' 1000'").uid, 1000);
        assert_eq!(r("\t1000").expect("tab").uid, 1000);
        // a character after the digits — including a blank — is not a number: measured
        // `id '1000 '` → no such user
        assert_eq!(r("1000 "), Err(SpecError::NotFound));
        assert_eq!(r("1000abc"), Err(SpecError::NotFound));
        assert_eq!(r("0x10"), Err(SpecError::NotFound));
        // the range: `tmp <= MAXUID` and `(uid_t) tmp != -1`. Measured both:
        assert_eq!(r("4294967295"), Err(SpecError::NotFound));
        assert_eq!(r("4294967296"), Err(SpecError::NotFound));
        assert_eq!(r("18446744073709551616"), Err(SpecError::Range));
        assert_eq!(r("99999999999999999999999"), Err(SpecError::Range));
        // a negative sign negates in unsigned arithmetic, so it is out of range
        assert_eq!(r(" -12"), Err(SpecError::NotFound));
        // no digits at all
        assert_eq!(r(""), Err(SpecError::NotFound));
        assert_eq!(r("  "), Err(SpecError::NotFound));
        assert_eq!(r("+"), Err(SpecError::NotFound));
    }

    /// No separator, ever: `id` passes no `gid` to `parse_user_spec`.
    #[test]
    fn a_dot_or_a_colon_is_part_of_the_name() {
        assert_eq!(r("no.gnome").expect("a dotted name").uid, 500);
        assert_eq!(r("root:wheel"), Err(SpecError::NotFound));
        assert_eq!(r("root:"), Err(SpecError::NotFound));
        assert_eq!(r("root.wheel"), Err(SpecError::NotFound));
        assert_eq!(r(".."), Err(SpecError::NotFound));
    }

    /// A `+`-prefixed operand that is not a number is not looked up at all
    /// (`userspec.c:156`), so it cannot be a user either.
    #[test]
    fn a_plus_never_names_a_user() {
        assert_eq!(r("+root"), Err(SpecError::NotFound));
    }

    /// An unknown name and an unknown id both answer `NotFound` — the reference's single
    /// message, `%s: no such user` (`id.c:248`).
    #[test]
    fn unknown_users() {
        assert_eq!(r("nouser-xyz"), Err(SpecError::NotFound));
        assert_eq!(r("100000"), Err(SpecError::NotFound));
    }
}
