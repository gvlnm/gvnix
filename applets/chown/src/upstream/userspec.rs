// Copyright © uutils contributors (MIT) — see `vendor/uutils-coreutils/LICENSE`.
//
// upstream: vendor/uutils-coreutils/src/uu/chown/src/chown.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//           (`parse_spec`, `parse_uid`, `parse_gid`)
//
// The same three functions, with GNU's rules. Upstream's version keeps the shape (split
// the spec at the separator, look the user part up, fall back to the number, the same
// three error names), but its behaviour is not the reference's in four places, each
// measured with `cargo xtask gnu-run chown -- …` and listed in UPSTREAM.md ("Upstream
// bugs found"): `OWNER:` and the login group, the `'.'`-as-`':'` fallback, the `+` that
// skips the look-up, and the value range a numeric id may have.
//
// The rules here are GNU coreutils 9.4 `lib/userspec.c` (`parse_with_separator` at
// lines 100-235, `parse_user_spec_warn` at 257-286), read in the unpacked source. Every
// branch in that file has a counterpart below; `// gnu:` comments give its line numbers.

/// What the databases hold, as `userspec.c` uses it: `getpwnam` (which also gives the
/// login group), `getgrnam`, and `getgrgid` for the name of a login group.
pub trait Db {
    /// `getpwnam`: the uid and the login gid of a user name.
    fn user_by_name(&self, name: &str) -> Option<(u32, u32)>;
    /// `getgrnam`: the gid of a group name.
    fn group_by_name(&self, name: &str) -> Option<u32>;
    /// `getgrgid`: the name of a gid.
    fn group_name(&self, gid: u32) -> Option<Vec<u8>>;
}

/// Why a spec is not one. `userspec.c` has exactly these three (`error_msg`, lines 165,
/// 174, 207); the program's message is `invalid <name>: ‘<spec>’` (`src/chown.c:283`).
// The three names are the three messages (`chown.c:283` prints `invalid <name>`), so the
// shared prefix is the point.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecError {
    /// `invalid spec`: a separator with no group after it, where the part before it is
    /// not a user name (`userspec.c:160-166`).
    InvalidSpec,
    /// `invalid user`: the user part is neither a name nor an id (`userspec.c:169-174`).
    InvalidUser,
    /// `invalid group`: the group part is neither a name nor an id (`userspec.c:203-207`).
    InvalidGroup,
}

impl SpecError {
    /// The message GNU prints before the quoted spec (`chown.c:283` prints
    /// `%s: %s` of this and `quote (argv[optind])`).
    pub fn message(&self) -> &'static str {
        match self {
            SpecError::InvalidSpec => "invalid spec",
            SpecError::InvalidUser => "invalid user",
            SpecError::InvalidGroup => "invalid group",
        }
    }
}

/// What a spec asks for. `None` for an id means "leave it alone" — GNU's `-1`
/// (`chown.c:145-146`, `uid_t uid = -1; /* -1 if not to be changed */`).
///
/// The two names are what GNU hands `describe_change` as `user` and `group`
/// (`chown-core.c:289-296`): the text the user wrote when that part *was* a name — the
/// empty string when only a group was named (`chown.c:294-299`) — and nothing when the
/// part was a number or absent. They are not the same as the ids: see the table in
/// `src/schema.rs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnerSpec {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub user_name: Option<Vec<u8>>,
    pub group_name: Option<Vec<u8>>,
    /// `warning: '.' should be ':'`: the spec was read with the dot as the separator
    /// after the whole-spec look-up failed (`userspec.c:266-281`).
    pub warning: bool,
}

/// `parse_user_spec_warn` (`userspec.c:257-286`): a `:` in the spec is the separator;
/// with no `:` and a `.`, the whole spec is tried as a user name first and only then
/// split at the first `.` — which is a warning, not an error.
pub fn parse_user_spec(spec: &[u8], db: &dyn Db) -> Result<OwnerSpec, SpecError> {
    let colon = find_byte(spec, b':');
    match parse_with_separator(spec, colon, db) {
        Ok(o) => Ok(o),
        Err(e) => {
            // gnu: 266 `if (gid && !colon && error_msg)`. `chown` always passes a non-null
            // `gid`, so only the "no colon" half of that condition is applet-visible.
            // gnu: 274-280: only a spec with no colon has a dot to try.
            if let (None, Some(dot)) = (colon, find_byte(spec, b'.'))
                && let Ok(mut o) = parse_with_separator(spec, Some(dot), db)
            {
                // gnu: 278-279: the warning text, and the run continues.
                o.warning = true;
                return Ok(o);
            }
            Err(e)
        }
    }
}

/// `parse_with_separator` (`userspec.c:100-235`). `sep` is the offset of the separator,
/// or `None` when the whole spec is the user part.
///
/// upstream: `parse_spec` (`chown.rs:176-215`) has this job; it splits with
/// `spec.splitn(2, sep)` and takes the separator as a `char`, which cannot express an
/// empty part (`:` and `..`), so the split is done on the offsets here. // gvnix
fn parse_with_separator(
    spec: &[u8],
    sep: Option<usize>,
    db: &dyn Db,
) -> Result<OwnerSpec, SpecError> {
    let mut out = OwnerSpec::default();

    // gnu: 124-142. `u` is the part before the separator (the whole spec without one),
    // `g` the part after it; an empty part is NULL, and a separator at the end leaves
    // `g` NULL rather than empty.
    let u: Option<&[u8]> = match sep {
        None if !spec.is_empty() => Some(spec),
        None => None,
        Some(i) if i > 0 => Some(&spec[..i]),
        Some(_) => None,
    };
    let g: Option<&[u8]> = match sep {
        Some(i) if i + 1 < spec.len() => Some(&spec[i + 1..]),
        _ => None,
    };

    if let Some(u) = u {
        // gnu: 156 `pwd = (*u == '+' ? NULL : getpwnam (u));` — a leading `+` skips the
        // look-up, which is how `chown +1000` reaches the number.
        let pw = match text_of(u) {
            // gvnix: bytes that are not UTF-8 name no user, which is the same answer as a
            // look-up that fails.
            Some(name) if u.first() != Some(&b'+') => db.user_by_name(name),
            _ => None,
        };
        match pw {
            // gnu: 157-176
            None => {
                // gnu: 159 `username = NULL;` — the text of a numeric part is not the
                // user name `describe_change` prints, which is why `-v` says `1000`.
                if sep.is_some() && g.is_none() {
                    // gnu: 160-166: the login group was asked for, and there is no user
                    // to take it from.
                    return Err(SpecError::InvalidSpec);
                }
                out.uid = Some(parse_id(u).ok_or(SpecError::InvalidUser)?);
            }
            // gnu: 177-190
            Some((uid, login_gid)) => {
                out.uid = Some(uid);
                out.user_name = Some(u.to_vec());
                if g.is_none() && sep.is_some() {
                    // gnu: 180-189: `OWNER:` takes the user's login group, by name when
                    // the group database has one. (Card §7 pitfall 1.)
                    out.gid = Some(login_gid);
                    out.group_name = Some(
                        db.group_name(login_gid)
                            .unwrap_or_else(|| login_gid.to_string().into_bytes()),
                    );
                }
            }
        }
    }

    if let Some(g) = g {
        // gnu: 194-213.
        let gid = if g.first() == Some(&b'+') {
            None
        } else {
            text_of(g).and_then(|s| db.group_by_name(s))
        };
        match gid {
            Some(gid) => {
                out.gid = Some(gid);
                // gnu: 212 `gname = xstrdup (g);` — the text as written.
                out.group_name = Some(g.to_vec());
            }
            None => {
                out.gid = Some(parse_id(g).ok_or(SpecError::InvalidGroup)?);
                // gnu: 201 `groupname = NULL;`: a numeric group has no name to print.
            }
        }
    }

    Ok(out)
}

/// `xstrtoul (u, NULL, 10, &tmp, "")` accepted, in range, and not the `-1` that means
/// "unchanged" (`userspec.c:169-172` and 202-206, with `MAXUID`/`MAXGID` from 57-71).
/// glibc's `strtoul` skips leading white space and takes a `+`; anything else that is
/// not a digit ends the number, and the empty suffix set then refuses the rest.
/// Measured: ` 1000`, `+1000` and `00001000` are 1000; `1000 `, `0x10`, `1e3`,
/// `4294967295` (that is `(uid_t) -1`) and a value above `u32::MAX` are not ids.
pub(crate) fn parse_id(text: &[u8]) -> Option<u32> {
    let t = match_bytes(text, |c| c.is_ascii_whitespace());
    let t = t.strip_prefix(b"+").unwrap_or(t);
    if t.is_empty() || !t.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let value: u128 = std::str::from_utf8(t).ok()?.parse().ok()?;
    // gnu: `tmp <= MAXUID && (uid_t) tmp != (uid_t) -1`, and on Linux both maxima are
    // those of `uint32_t`.
    u32::try_from(value).ok().filter(|v| *v != u32::MAX)
}

/// The same text with the leading bytes of one class removed.
fn match_bytes(text: &[u8], f: impl Fn(u8) -> bool) -> &[u8] {
    let i = text.iter().position(|c| !f(*c)).unwrap_or(text.len());
    &text[i..]
}

/// A spec part as text, for a database call. Bytes that are not UTF-8 name no user or
/// group, which is what `getpwnam` answers for them on this system.
fn text_of(part: &[u8]) -> Option<&str> {
    std::str::from_utf8(part).ok()
}

fn find_byte(hay: &[u8], needle: u8) -> Option<usize> {
    hay.iter().position(|c| *c == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database out of the two formats the core parses (`/etc/passwd`, `/etc/group`),
    /// so the tests say exactly who exists without reading the host.
    struct Fake {
        users: Vec<(String, u32, u32)>,
        groups: Vec<(String, u32)>,
    }

    impl Db for Fake {
        fn user_by_name(&self, name: &str) -> Option<(u32, u32)> {
            self.users
                .iter()
                .find(|(n, _, _)| n == name)
                .map(|(_, u, g)| (*u, *g))
        }
        fn group_by_name(&self, name: &str) -> Option<u32> {
            self.groups.iter().find(|(n, _)| n == name).map(|(_, g)| *g)
        }
        fn group_name(&self, gid: u32) -> Option<Vec<u8>> {
            self.groups
                .iter()
                .find(|(_, g)| *g == gid)
                .map(|(n, _)| n.clone().into_bytes())
        }
    }

    fn db() -> Fake {
        Fake {
            users: vec![
                ("root".into(), 0, 0),
                ("ubuntu".into(), 1000, 1000),
                ("nogrp".into(), 1001, 4242),
                ("joe.smith".into(), 1002, 1002),
            ],
            groups: vec![
                ("root".into(), 0),
                ("ubuntu".into(), 1000),
                ("staff".into(), 50),
            ],
        }
    }

    fn p(spec: &str) -> Result<OwnerSpec, SpecError> {
        parse_user_spec(spec.as_bytes(), &db())
    }

    /// The forms of the card's §2 first row: `OWNER`, `OWNER:GROUP`, `:GROUP`, and each
    /// of them numeric.
    #[test]
    fn the_forms_of_the_cards_first_row() {
        assert_eq!(
            p("ubuntu").unwrap(),
            OwnerSpec {
                uid: Some(1000),
                user_name: Some(b"ubuntu".to_vec()),
                ..Default::default()
            },
            "the text of a name that resolves is what GNU prints (`userspec.c:220-224`)"
        );
        assert_eq!(
            p("ubuntu:staff").unwrap(),
            OwnerSpec {
                uid: Some(1000),
                gid: Some(50),
                user_name: Some(b"ubuntu".to_vec()),
                group_name: Some(b"staff".to_vec()),
                warning: false,
            }
        );
        assert_eq!(
            p(":staff").unwrap(),
            OwnerSpec {
                gid: Some(50),
                group_name: Some(b"staff".to_vec()),
                ..Default::default()
            }
        );
        assert_eq!(
            p("1000:50").unwrap(),
            OwnerSpec {
                uid: Some(1000),
                gid: Some(50),
                ..Default::default()
            },
            "a numeric part is not a name"
        );
        assert_eq!(
            p(":50").unwrap(),
            OwnerSpec {
                gid: Some(50),
                ..Default::default()
            }
        );
    }

    /// Card §7 pitfall 1: `OWNER:` takes the login group, by name when the group
    /// database has it and by number when it does not.
    #[test]
    fn a_trailing_colon_takes_the_login_group() {
        assert_eq!(
            p("ubuntu:").unwrap(),
            OwnerSpec {
                uid: Some(1000),
                gid: Some(1000),
                user_name: Some(b"ubuntu".to_vec()),
                group_name: Some(b"ubuntu".to_vec()),
                ..Default::default()
            }
        );
        assert_eq!(
            p("nogrp:").unwrap().group_name,
            Some(b"4242".to_vec()),
            "a login group with no entry in the group database is named by its number \
             (userspec.c:187)"
        );
        // An unknown user has no login group to take: `invalid spec`, measured.
        assert_eq!(p("nouser:").unwrap_err(), SpecError::InvalidSpec);
        assert_eq!(p("1000:").unwrap_err(), SpecError::InvalidSpec);
        assert_eq!(p("+1000:").unwrap_err(), SpecError::InvalidSpec);
    }

    /// `OWNER.GROUP` is read as a user name containing a dot first; only when that
    /// look-up fails is the dot a separator — and then it is a warning (`userspec.c:266-281`,
    /// measured `chown -v root.staff f`).
    #[test]
    fn a_dot_is_a_name_first_and_only_then_a_separator() {
        assert_eq!(
            p("joe.smith").unwrap(),
            OwnerSpec {
                uid: Some(1002),
                user_name: Some(b"joe.smith".to_vec()),
                ..Default::default()
            },
            "a name with a dot wins"
        );
        let o = p("ubuntu.staff").unwrap();
        assert!(o.warning);
        assert_eq!((o.uid, o.gid), (Some(1000), Some(50)));
        // A colon anywhere wins over a dot, and the dot is then never a separator:
        // `ubuntu.staff` is a group name that is nothing, and the whole spec stays a
        // user:group pair (`userspec.c:261, 266`).
        assert_eq!(p("ubuntu:staff.x").unwrap_err(), SpecError::InvalidGroup);
        // `.` alone: the whole-spec look-up fails, the dot split has an empty user and an
        // empty group, so nothing is asked for and the warning stands (measured:
        // `chown -v . f` warns and prints `ownership of 'f' retained`).
        assert_eq!(
            p(".").unwrap(),
            OwnerSpec {
                warning: true,
                ..Default::default()
            }
        );
        // `..`: both attempts fail, and the message names the *first* one — the whole
        // spec as a user (`userspec.c:262-263` returns the first `error_msg`, and only
        // replaces it when the dot attempt succeeds). Measured against the reference:
        // `chown .. f` → `chown: invalid user: ‘..’`. Upstream's `parse_spec` answers
        // `invalid group` here, which its own `test_chown_only_colon` asserts.
        assert_eq!(p("..").unwrap_err(), SpecError::InvalidUser);
        assert_eq!(p("::").unwrap_err(), SpecError::InvalidGroup);
    }

    /// The three messages, and the spec they name (`chown.c:283`).
    #[test]
    fn the_three_errors_name_the_whole_spec() {
        for (spec, want) in [
            ("nouser", SpecError::InvalidUser),
            (":nogroup", SpecError::InvalidGroup),
            ("1000:nogroup", SpecError::InvalidGroup),
            ("bogus:x", SpecError::InvalidUser),
            ("1000:", SpecError::InvalidSpec),
        ] {
            assert_eq!(p(spec).unwrap_err(), want, "{spec}");
        }
        assert_eq!(SpecError::InvalidUser.message(), "invalid user");
    }

    /// What is a number, from glibc's `strtoul` with an empty suffix set.
    #[test]
    fn numeric_ids_follow_strtoul() {
        for (s, want) in [
            ("1000", 1000u32),
            ("00001000", 1000),
            (" 1000", 1000),
            ("+1000", 1000),
            ("0", 0),
            ("4294967294", u32::MAX - 1),
        ] {
            assert_eq!(parse_id(s.as_bytes()), Some(want), "{s}");
        }
        for s in [
            "1000 ",
            "0x10",
            "1e3",
            "-1",
            "",
            "4294967295",
            "18446744073709551615",
            "99999999999999999999999999999",
        ] {
            assert_eq!(parse_id(s.as_bytes()), None, "{s}");
        }
    }

    /// A spec that asks for nothing: `:` and the empty spec change no id, which is what
    /// makes GNU print `ownership of 'f' retained` (`chown-core.c:189`).
    #[test]
    fn a_spec_may_ask_for_nothing() {
        assert_eq!(p("").unwrap(), OwnerSpec::default());
        assert_eq!(p(":").unwrap(), OwnerSpec::default());
    }
}
