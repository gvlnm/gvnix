use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::ChownArgs;
use crate::schema::CHOWN;

/// What happened to one file, as GNU's `enum Change_status` in `src/chown-core.h` names
/// it. The row carries it as the table in `src/schema.rs` describes: `changed` is
/// `true`/`false`/`null` for SUCCEEDED/(NO_CHANGE_REQUESTED or NOT_APPLIED)/FAILED, and
/// a null `old_owner` with a `new_owner` set is NOT_APPLIED — the only shape GNU's
/// `describe_change` reaches for that state, because it prints nothing about the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Succeeded,
    Failed,
    NoChangeRequested,
    NotApplied,
}

/// How `describe_change` words its line: whether the request touched the owner, the
/// group, or both (`chown-core.c:156-190`). Its test is `user ?` and `group ?` at
/// `chown-core.c:176-196`, where `user`/`group` are the `new_usr`/`new_grp` of
/// `chown-core.c:503-508` — properties of the **request**, identical for every file of a
/// run. A row cannot carry them: `chown 4 f` and `chown :4 f` give GNU the same `spec`
/// string (`4`) and different lines, which is why the formatter is built from the
/// arguments (`AppletImpl::text_formatter`, 04 §9) and holds them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parts {
    Both,
    OwnerOnly,
    GroupOnly,
    Nothing,
}

/// `Parts` of the run, from its arguments — the shape of the request, which is all a
/// formatter can see without the databases (`text_formatter` runs before `run()`).
///
/// `--reference` names both parts always: `chown.c:276-286` takes `user_name` and
/// `group_name` from `uid_to_name`/`gid_to_name`, which never return null. A spec's parts
/// follow from `parse_user_spec_warn` (`userspec.c:100-235`, mirrored in
/// `src/upstream/userspec.rs`): a part that is present either names a user/group or is a
/// number, and a spec that is neither is an error before any file is processed — so for
/// every run that reaches a row, a present part is a touched part. The one part that is
/// touched without being present is the group of `OWNER:` (`userspec.c:180-189`, the
/// login group) and the owner of a *named* group with no owner (`chown.c:294-299`, which
/// sets `user_name` to the empty string so the wording is the owner-including one).
///
/// Only two distinctions are observable in the text: the group-only wording (`group of …`)
/// and the nothing-at-all wording. `Both` and `OwnerOnly` share every format string, so a
/// `.`-spec that really is a user name (`joe.smith`, `userspec.c:262-266`) reads as
/// `Both` here and words the same line.
pub fn parts_of_request(a: &ChownArgs) -> Parts {
    if a.reference.is_some() {
        return Parts::Both;
    }
    let spec = match a.spec.as_ref().map(|s| s.as_encoded_bytes()) {
        Some(s) => s,
        // `--reference` is answered above; every other run that reaches a row has a spec.
        None => return Parts::Nothing,
    };
    // `userspec.c:257-266`: a `:` is the separator; with no `:`, the first `.` is tried
    // after the whole spec failed as a user name. The split is by byte offset, as
    // `parse_with_separator` does (`src/upstream/userspec.rs`), on the bytes of the operand
    // — a spec that is not UTF-8 is not a name and not a number, and is an error before
    // any row is emitted.
    let pos = |c: u8| spec.iter().position(|x| *x == c);
    let sep = pos(b':').or_else(|| pos(b'.'));
    let (u, g): (Option<&[u8]>, Option<&[u8]>) = match sep {
        None => (Some(spec), None),
        Some(i) => (
            if i > 0 { Some(&spec[..i]) } else { None },
            if i + 1 < spec.len() {
                Some(&spec[i + 1..])
            } else {
                None
            },
        ),
    };
    // An empty spec has no user part (`userspec.c:124-131`), and `.`/`:` ask for nothing.
    let u = u.filter(|p| !p.is_empty());
    // `chown.c:294-299`, as `run()` applies it: a group given by name makes the owner part
    // present as the empty string. A group given as a number does not.
    let named_group = g.is_some_and(|g| crate::upstream::userspec::parse_id(g).is_none());
    match (u.is_some() || named_group, g.is_some()) {
        (true, true) => Parts::Both,
        (true, false) => Parts::OwnerOnly,
        (false, true) => Parts::GroupOnly,
        (false, false) => Parts::Nothing,
    }
}

/// `chown`'s GNU rendering of one processed file (04 §9): `describe_change`
/// (`src/chown-core.c:151-199`) choosing a format, byte for byte, from the row and from
/// the request this formatter was built for.
pub struct ChownText {
    /// What the request touched: the same for every row of the run.
    parts: Parts,
}

impl ChownText {
    /// The formatter for one run's arguments (`04 §9`, `AppletImpl::text_formatter`).
    pub fn for_args(a: &ChownArgs) -> ChownText {
        ChownText {
            parts: parts_of_request(a),
        }
    }

    /// `quoteaf`: shell-escape, always quoted (what `describe_change` uses for the name).
    fn quoted(path: &[u8]) -> String {
        let p = crate::platform::path_from_bytes(path);
        quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
    }

    /// The whole line for one file's state. `parts` is what the request touched, `old` is
    /// GNU's `old_spec`, `new` its `spec`.
    pub fn line(
        parts: Parts,
        path: &[u8],
        old: Option<&[u8]>,
        new: Option<&[u8]>,
        change: Change,
    ) -> Vec<u8> {
        let q = Self::quoted(path);
        let text = match change {
            // CH_NOT_APPLIED: the call was not applied to this entry at all.
            Change::NotApplied => {
                format!("neither symbolic link {q} nor referent has been changed\n")
            }
            other => {
                // The row's `new_owner` is GNU's `spec` text exactly; a group asked for by
                // number is a bare number there, and only `parts` says it is a group.
                let spec = new.unwrap_or_default();
                // GNU passes `(file, old_spec, spec)` to every format, and a format with
                // two `%s` therefore prints `old_spec` as its value — which is why
                // `retained as` names the owner the file *had* (`chown-core.c:197`).
                let old_text = old.map(bytes_text).unwrap_or_default();
                let spec_text = bytes_text(spec);
                match (other, parts, old) {
                    // `NotApplied` is answered by the arm above, before any of this; a row
                    // that reaches here cannot carry it.
                    (Change::NotApplied, _, _) => {
                        format!("neither symbolic link {q} nor referent has been changed\n")
                    }
                    (Change::Succeeded, Parts::Both | Parts::OwnerOnly, _) => {
                        format!("changed ownership of {q} from {old_text} to {spec_text}\n")
                    }
                    (Change::Succeeded, Parts::GroupOnly, _) => {
                        format!("changed group of {q} from {old_text} to {spec_text}\n")
                    }
                    (Change::Succeeded, Parts::Nothing, _) => {
                        format!("no change to ownership of {q}\n")
                    }
                    // CH_FAILED with an `old_spec`: the three-argument form.
                    (Change::Failed, Parts::Both | Parts::OwnerOnly, Some(_)) => {
                        format!(
                            "failed to change ownership of {q} from {old_text} to {spec_text}\n"
                        )
                    }
                    (Change::Failed, Parts::GroupOnly, Some(_)) => {
                        format!("failed to change group of {q} from {old_text} to {spec_text}\n")
                    }
                    // CH_FAILED without one: `old_spec = spec; spec = nullptr;`
                    // (`chown-core.c:177-186`), so the value printed is the request.
                    (Change::Failed, Parts::Both | Parts::OwnerOnly, None) => {
                        format!("failed to change ownership of {q} to {spec_text}\n")
                    }
                    (Change::Failed, Parts::GroupOnly, None) => {
                        format!("failed to change group of {q} to {spec_text}\n")
                    }
                    (Change::Failed, Parts::Nothing, _) => {
                        format!("failed to change ownership of {q}\n")
                    }
                    (Change::NoChangeRequested, Parts::Both | Parts::OwnerOnly, _) => {
                        format!("ownership of {q} retained as {old_text}\n")
                    }
                    (Change::NoChangeRequested, Parts::GroupOnly, _) => {
                        format!("group of {q} retained as {old_text}\n")
                    }
                    (Change::NoChangeRequested, Parts::Nothing, _) => {
                        format!("ownership of {q} retained\n")
                    }
                }
            }
        };
        text.into_bytes()
    }
}

/// A `Str`/`Bytes` field as the bytes it holds.
fn bytes_text(v: &[u8]) -> String {
    String::from_utf8_lossy(v).into_owned() // lint: allow(lossy) display of a name
}

/// `old_owner`/`new_owner` from a row: `None` for `Null`/`Absent`.
fn str_of(r: &RowRef<'_>, id: FieldId) -> Option<Vec<u8>> {
    match r.get(id) {
        Value::Absent | Value::Null => None,
        v => v.as_bytes().map(|b| b.to_vec()),
    }
}

/// `changed` as a tri-state.
fn change_of(r: &RowRef<'_>) -> Change {
    match r.get(CHOWN::CHANGED) {
        Value::Bool(true) => Change::Succeeded,
        Value::Bool(false) => {
            // `false` with no `old_owner` but a `new_owner` is the state GNU calls
            // CH_NOT_APPLIED; with both null nothing at all was asked for.
            match (str_of(r, CHOWN::OLD_OWNER), str_of(r, CHOWN::NEW_OWNER)) {
                (None, Some(_)) => Change::NotApplied,
                _ => Change::NoChangeRequested,
            }
        }
        _ => Change::Failed,
    }
}

impl TextFormatter for ChownText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let path = match r.get(CHOWN::PATH) {
            Value::Absent | Value::Null => return Ok(()),
            v => v.as_bytes().unwrap_or_default().to_vec(),
        };
        let old = str_of(r, CHOWN::OLD_OWNER);
        let new = str_of(r, CHOWN::NEW_OWNER);
        w.write_all(&ChownText::line(
            self.parts,
            &path,
            old.as_deref(),
            new.as_deref(),
            change_of(r),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(
        parts: Parts,
        path: &str,
        old: Option<&str>,
        new: Option<&str>,
        change: Change,
    ) -> String {
        String::from_utf8(ChownText::line(
            parts,
            path.as_bytes(),
            old.map(str::as_bytes),
            new.map(str::as_bytes),
            change,
        ))
        .expect("utf-8")
    }

    /// Every format `describe_change` has, against `cargo xtask gnu-run chown` and the
    /// host's `/usr/bin/chown` 9.4. `parts` is what the request touched — the argument
    /// `describe_change` tests (`chown-core.c:176-196`) — and `new` is its `spec`, which is
    /// the row's `new_owner` unchanged.
    #[test]
    fn the_formats_of_describe_change() {
        // CH_SUCCEEDED, both parts, owner asked for by name
        assert_eq!(
            line(
                Parts::Both,
                "f",
                Some("alice:alice"),
                Some("alice:staff"),
                Change::Succeeded
            ),
            "changed ownership of 'f' from alice:alice to alice:staff\n"
        );
        // CH_SUCCEEDED, the group only, as a number: `chown -v :4 f`, whose `spec` is the
        // bare number GNU prints (`chown-core.c:120-137`)
        assert_eq!(
            line(
                Parts::GroupOnly,
                "f",
                Some("staff"),
                Some("4"),
                Change::Succeeded
            ),
            "changed group of 'f' from staff to 4\n"
        );
        // …and the same text from a request that touched the owner: `chown -v 4 f`
        assert_eq!(
            line(
                Parts::OwnerOnly,
                "f",
                Some("alice"),
                Some("4"),
                Change::Succeeded
            ),
            "changed ownership of 'f' from alice to 4\n"
        );
        // CH_FAILED, with and without an old spec
        assert_eq!(
            line(
                Parts::OwnerOnly,
                "f",
                Some("alice"),
                Some("0"),
                Change::Failed
            ),
            "failed to change ownership of 'f' from alice to 0\n"
        );
        assert_eq!(
            line(Parts::OwnerOnly, "missing", None, Some("0"), Change::Failed),
            "failed to change ownership of 'missing' to 0\n"
        );
        assert_eq!(
            line(
                Parts::GroupOnly,
                "missing",
                None,
                Some("113"),
                Change::Failed
            ),
            "failed to change group of 'missing' to 113\n"
        );
        assert_eq!(
            line(Parts::Nothing, "missing", None, None, Change::Failed),
            "failed to change ownership of 'missing'\n"
        );
        // CH_NO_CHANGE_REQUESTED: the value printed is the owner the file *had*.
        assert_eq!(
            line(
                Parts::OwnerOnly,
                "f",
                Some("alice"),
                Some("1000"),
                Change::NoChangeRequested
            ),
            "ownership of 'f' retained as alice\n"
        );
        assert_eq!(
            line(
                Parts::GroupOnly,
                "f",
                Some("staff"),
                Some("113"),
                Change::NoChangeRequested
            ),
            "group of 'f' retained as staff\n"
        );
        assert_eq!(
            line(Parts::Nothing, "f", None, None, Change::NoChangeRequested),
            "ownership of 'f' retained\n"
        );
        // CH_NOT_APPLIED
        assert_eq!(
            line(
                Parts::OwnerOnly,
                "l",
                None,
                Some("1000"),
                Change::NotApplied
            ),
            "neither symbolic link 'l' nor referent has been changed\n"
        );
        // the fourth format of CH_SUCCEEDED, for a request that touches neither part
        assert_eq!(
            line(Parts::Nothing, "f", None, None, Change::Succeeded),
            "no change to ownership of 'f'\n"
        );
    }

    /// One argument vector, as `text_formatter` would be given it.
    fn args_of(argv: &[&str]) -> ChownArgs {
        let m = crate::args::matches_for(argv);
        crate::args::parse(&m, &crate::args::ctx_for(argv)).expect("valid arguments")
    }

    /// `parts_of_request`: the part of the row that the *request* decides, for every form
    /// of the spec. `4` and `:4` have the same `new_owner` text and different lines, and
    /// only the arguments tell them apart (`chown.c:294-299`, `userspec.c:124-142`).
    #[test]
    fn the_request_parts_of_every_spec_form() {
        for (spec, want) in [
            // an owner part is always a touched owner: by name, by number, with a `+`
            ("4", Parts::OwnerOnly),
            ("root", Parts::OwnerOnly),
            ("+4", Parts::OwnerOnly),
            // a group asked by number, with nothing before the separator: the group-only
            // wording, which is the whole reason this is not read from the row
            (":4", Parts::GroupOnly),
            (".+4", Parts::GroupOnly),
            ("65000", Parts::OwnerOnly),
            // a group asked by name makes the owner part present as the empty string
            // (`chown.c:294-299`), so the wording is the owner-including one
            (":adm", Parts::Both),
            ("4:5", Parts::Both),
            ("root:staff", Parts::Both),
            // a separator with nothing after it asks for the login group of the owner part,
            // which is decided with the databases and not here; the line it prints is the
            // owner-including one either way
            ("root:", Parts::OwnerOnly),
            ("4:", Parts::OwnerOnly),
            // nothing asked for: `:`, `.`, and the empty spec (`userspec.c:124-131`)
            (":", Parts::Nothing),
            (".", Parts::Nothing),
            ("", Parts::Nothing),
            // `OWNER.GROUP` is the same pair with the other separator (`userspec.c:266-281`)
            ("root.staff", Parts::Both),
            ("4.5", Parts::Both),
            // a name that happens to hold a dot is a user; reading it as `Both` words the
            // identical line, because `Both` and `OwnerOnly` share every format
            ("joe.smith", Parts::Both),
        ] {
            assert_eq!(
                parts_of_request(&args_of(&[spec, "f"])),
                want,
                "spec {spec:?}"
            );
        }
        // `--reference` names both parts, whatever its RFILE is (`chown.c:276-286`).
        assert_eq!(
            parts_of_request(&args_of(&["--reference", "r", "f"])),
            Parts::Both
        );
    }

    /// `describe_change` quotes with `quoteaf` (always shell-quoted).
    #[test]
    fn quoting_is_gnus() {
        assert_eq!(
            line(
                Parts::Both,
                "we'ird/x y",
                Some("a"),
                Some("b"),
                Change::Succeeded
            ),
            "changed ownership of \"we'ird/x y\" from a to b\n"
        );
        assert_eq!(
            line(Parts::OwnerOnly, "a\nb", None, Some("1000"), Change::Failed),
            "failed to change ownership of 'a'$'\\n''b' to 1000\n"
        );
        assert_eq!(
            line(Parts::Both, "", Some("a"), Some("b"), Change::Succeeded),
            "changed ownership of '' from a to b\n"
        );
    }

    /// A row that carries no owner text: the wording still follows the **request**, and the
    /// `%s` of the format print an empty string. (`--select` does not reach this: a
    /// projection renumbers the row and the core renders it generically — `chown-select`
    /// and `chown-select-rename` in the structured suite. A `--sql` fragment that keeps the
    /// schema keeps all four fields, present exactly as `-v`/`-c` made them.)
    #[test]
    fn a_row_without_the_owner_fields_words_the_request() {
        // a request that touched neither part: the shortest form of each shape
        assert_eq!(
            ChownText::line(Parts::Nothing, b"f", None, None, Change::Succeeded),
            b"no change to ownership of 'f'\n"
        );
        assert_eq!(
            ChownText::line(Parts::Nothing, b"f", None, None, Change::NoChangeRequested),
            b"ownership of 'f' retained\n"
        );
        // and the same row under a request that did: the line is the group one, with an
        // empty value where the file's owner would have been named
        assert_eq!(
            ChownText::line(
                Parts::GroupOnly,
                b"f",
                None,
                None,
                Change::NoChangeRequested
            ),
            b"group of 'f' retained as \n"
        );
    }
}
