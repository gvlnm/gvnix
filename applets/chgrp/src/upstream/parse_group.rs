// Copyright © uutils contributors (MIT) — see `vendor/uutils-coreutils/LICENSE`.
//
// upstream: vendor/uutils-coreutils/src/uu/chgrp/src/chgrp.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//           (`parse_gid_from_str`, `get_dest_gid`)
//
// The same two decisions — what a `GROUP` operand asks for, and what `--reference=RFILE`
// takes in its place — with GNU's rules. Upstream's version keeps the shape (the
// reference wins, an empty GROUP asks for nothing, a name is looked up first even for a
// GROUP of digits, a number no group is named after goes to the system call, and the
// group name is printed as it was written), but its behaviour is not the reference's in
// two places, each measured with `cargo xtask gnu-run chgrp -- …` and listed in
// UPSTREAM.md ("Upstream bugs found"): the `:` prefix it strips (GNU refuses `:x` as
// `invalid group: ‘:x’`, card §7 pitfall 7), and the values it accepts (GNU takes
// `strtoumax`'s spellings — leading blanks, a `+` — and refuses anything that does not
// fit the gid).
//
// The rules here are spec card §4 and the measurements named below; the empty-group
// branch is upstream's own (`chgrp.rs:59-61`, which agrees with the reference: measured
// `chgrp -v '' f` → `ownership of 'f' retained`, exit 0).

/// What the group database holds, as the resolver uses it: `getgrnam` through the core
/// (`RunCtx::group_by_name`, which honours the `GVNIX_TEST_GROUP` hook, 04 §0).
pub trait Db {
    /// `getgrnam`: the gid of a group name.
    fn group_by_name(&self, name: &str) -> Option<u32>;
}

/// Why a GROUP operand is not one. The reference has exactly this one
/// (`chgrp: invalid group: ‘<spec>’`, `chgrp.c`'s `error (EXIT_FAILURE, 0, …)`; measured
/// for `:x`, `nosuchgrp`, `1000.`, `1e3`, `0x10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecError {
    /// `invalid group`: neither a name in the database nor a number (`userspec`'s second
    /// of three names is the only one this resolver reaches).
    InvalidGroup,
}

impl SpecError {
    /// The shared prefix of the message; `run()` prints `invalid group: ‘<spec>’`.
    pub fn message(&self) -> &'static str {
        "invalid group"
    }
}

/// What a GROUP operand asks for, after `resolve`: the gid to set, and the name GNU
/// prints beside it — GROUP exactly as the user typed it in every form (`+4` and
/// `0001000` included: GNU keeps `chopt.group_name` the argument, and the failure
/// messages name it so, card §7 pitfall 4), and nothing at all when the operand was
/// empty (card §7 pitfall 6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub gid: Option<u32>,
    pub group_name: Option<Vec<u8>>,
}

/// Resolve one GROUP operand, as GNU's `chgrp.c` does after its option loop:
///
/// * empty: nothing asked for (`Request::default()`);
/// * a leading `+`: always the number (per `crate::args::numeric_gid`: `strtoumax`'s
///   spellings, the value fits the gid), never a name;
/// * anything else: `getgrnam` through `db` **first** — a GROUP made of digits can be
///   the name of a group too (`chgrp.c:83-93`, card §7 pitfall 4), and a name that is
///   not there falls to `numeric_gid`;
/// * neither: `SpecError::InvalidGroup`. A GROUP that is not UTF-8 cannot be a name we
///   can look up, so only a number survives it.
pub fn resolve(spec: &[u8], db: &impl Db) -> Result<Request, SpecError> {
    if spec.is_empty() {
        return Ok(Request::default());
    }
    // A leading `+` forces the number (card §7 pitfall 4): `+N` never reaches the
    // name look-up. Everything else is a name first, digits included.
    if !spec.starts_with(b"+")
        && let Ok(name) = std::str::from_utf8(spec)
        && let Some(gid) = db.group_by_name(name)
    {
        return Ok(Request {
            gid: Some(gid),
            group_name: Some(spec.to_vec()),
        });
    }
    match crate::args::numeric_gid(spec) {
        Some(gid) => Ok(Request {
            gid: Some(gid),
            group_name: Some(spec.to_vec()),
        }),
        None => Err(SpecError::InvalidGroup),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The fixture databases the card's §7 pitfalls name: group names, a group whose
    /// name is a number (which the name-first resolver finds, `chgrp.c:83-93`), and a
    /// group named like a `+` number (which the `+`-forced number never consults).
    struct Fake(BTreeMap<String, u32>);

    impl Db for Fake {
        fn group_by_name(&self, name: &str) -> Option<u32> {
            self.0.get(name).copied()
        }
    }

    fn fake() -> Fake {
        Fake(BTreeMap::from([
            ("ubuntu".to_string(), 1000u32),
            ("docker".to_string(), 113u32),
            ("1000".to_string(), 0u32), // a group named "1000", with gid 0
            ("+1000".to_string(), 7u32), // a group named "+1000": `+` forces the number
            ("weird gr".to_string(), 42u32),
        ]))
    }

    /// A name is looked up, and the request carries the name as written.
    #[test]
    fn a_name_is_looked_up() {
        let r = resolve(b"ubuntu", &fake()).expect("a name in the database");
        assert_eq!(r.gid, Some(1000));
        assert_eq!(r.group_name.as_deref(), Some(&b"ubuntu"[..]));
        let r = resolve(b"docker", &fake()).expect("a name in the database");
        assert_eq!(
            (r.gid, r.group_name.as_deref()),
            (Some(113), Some(&b"docker"[..]))
        );
    }

    /// A name that is not there is the error, and the error names the operand as
    /// written (the caller prints it quoted).
    #[test]
    fn a_missing_name_is_the_error() {
        assert_eq!(resolve(b"nosuchgrp", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(resolve(b":x", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(resolve(b":1000", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(
            resolve(b"", &fake()).expect("empty asks for nothing").gid,
            None
        );
    }

    /// Card §7 pitfall 4 (corrected 2026-12-06, GNU `chgrp.c:83-93`): a GROUP made of
    /// digits is a **name** first. The fixture has a group named "1000" with gid 0, so
    /// `chgrp 1000` asks for gid 0; measured with GNU: `chgrp -v 1000 f` against a
    /// group `1000` of gid 0 prints `group of 'f' retained as root`.
    #[test]
    fn a_group_of_digits_is_a_name_first() {
        // The name wins: gid 0, and the request still names GROUP as typed.
        let r = resolve(b"1000", &fake()).expect("the group named 1000");
        assert_eq!(
            (r.gid, r.group_name.as_deref()),
            (Some(0), Some(&b"1000"[..]))
        );
        // A group named "+1000" exists, but `+` forces the number (pitfall 4): the
        // look-up is not reached, and 1000 — not the group's gid 7 — is asked for.
        let r = resolve(b"+1000", &fake()).expect("a plus number");
        assert_eq!(
            (r.gid, r.group_name.as_deref()),
            (Some(1000), Some(&b"+1000"[..]))
        );
    }

    /// Card §7 pitfall 4: no group is named after the number, so the number goes to
    /// the system call. Measured against the reference: `chgrp 99999 f` reaches the
    /// system call with the id.
    #[test]
    fn an_unnamed_number_is_the_number() {
        // No group is named "99999" in the fixture: the number, as typed.
        let r = resolve(b"99999", &fake()).expect("a number");
        assert_eq!(
            (r.gid, r.group_name.as_deref()),
            (Some(99999), Some(&b"99999"[..]))
        );
        // The whole range of the gid, `strtoumax`'s spellings, and the boundaries.
        assert_eq!(resolve(b"0", &fake()).expect("zero").gid, Some(0));
        assert_eq!(resolve(b"00", &fake()).expect("zero").gid, Some(0));
        assert_eq!(
            resolve(b"4294967295", &fake()).expect("the last").gid,
            Some(u32::MAX)
        );
        assert_eq!(resolve(b" 1000", &fake()).expect("a blank").gid, Some(1000));
        // Not numbers: no `:` stripping (pitfall 7), no trailing junk, nothing past the
        // gid (measured: `invalid group: ‘4294967296’`).
        assert_eq!(
            resolve(b"4294967296", &fake()),
            Err(SpecError::InvalidGroup)
        );
        assert_eq!(
            resolve(b"18446744073709551615", &fake()),
            Err(SpecError::InvalidGroup)
        );
        assert_eq!(resolve(b"1e3", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(resolve(b"0x10", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(resolve(b"1000 ", &fake()), Err(SpecError::InvalidGroup));
        assert_eq!(resolve(b"1000.", &fake()), Err(SpecError::InvalidGroup));
        // A name that is not UTF-8 is neither a name we can look up nor a number.
        assert_eq!(resolve(b"\xff\xfe", &fake()), Err(SpecError::InvalidGroup));
    }

    /// Card §7 pitfall 4: a failure message names GROUP exactly as typed, not the
    /// parsed number — GNU keeps `chopt.group_name` the argument (`chgrp -v +4 f`
    /// says `… to +4`, `chgrp -c 0001000 f` says `… to 0001000`). One test per form.
    #[test]
    fn the_request_names_the_group_as_typed() {
        let plus = resolve(b"+4", &fake()).expect("a plus number");
        assert_eq!(plus.gid, Some(4));
        assert_eq!(
            plus.group_name.as_deref(),
            Some(&b"+4"[..]),
            "the `+` stays"
        );
        let zeros = resolve(b"0001000", &fake()).expect("a number with leading zeros");
        assert_eq!(zeros.gid, Some(1000));
        assert_eq!(
            zeros.group_name.as_deref(),
            Some(&b"0001000"[..]),
            "the zeros stay"
        );
        // and the same for a name: as typed, which here is the name itself.
        let name = resolve(b"ubuntu", &fake()).expect("a name");
        assert_eq!(name.group_name.as_deref(), Some(&b"ubuntu"[..]));
    }

    /// Card §7 pitfall 6: an empty GROUP asks for nothing — no error, no id, no name.
    #[test]
    fn an_empty_group_asks_for_nothing() {
        let r = resolve(b"", &fake()).expect("empty is not an error");
        assert_eq!(r, Request::default());
    }

    /// The message the resolver reaches for, as `run()` prints it: `invalid group: ‘x’`
    /// with the operand quoted the way `quote` (the locale style) does — the quoting is
    /// the caller's, the name is this one.
    #[test]
    fn the_error_names_the_group() {
        assert_eq!(SpecError::InvalidGroup.message(), "invalid group");
    }
}
