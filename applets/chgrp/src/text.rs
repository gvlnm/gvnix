use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::ChgrpArgs;
use crate::schema::CHGRP;

/// What happened to one file, as GNU's `enum Change_status` in `src/chown-core.h` names
/// it. The row carries it as the table in `src/schema.rs` describes: `changed` is
/// `true`/`false`/`null` for SUCCEEDED/(NO_CHANGE_REQUESTED or NOT_APPLIED)/FAILED, and
/// a null `old_group` with a `new_group` set is NOT_APPLIED — the only shape GNU's
/// `describe_change` reaches for that state, because it prints nothing about the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Succeeded,
    Failed,
    NoChangeRequested,
    NotApplied,
}

/// How `describe_change` words its line: whether the request asked for the group or for
/// nothing at all (`chown-core.c:156-190`). Its test is `user ?` and `group ?` at
/// `chown-core.c:176-196`, where `user`/`group` are the `new_usr`/`new_grp` of
/// `chown-core.c:503-508` — properties of the **request**, identical for every file of a
/// run. A row cannot carry them, which is why the formatter is built from the arguments
/// (`AppletImpl::text_formatter`, 04 §9).
///
/// chgrp's request never asks for the owner, so the four forms `chown` reaches reduce to
/// two: the group wording (`group of …`) and the nothing-at-all wording. An empty GROUP
/// asks for nothing at all (card §7 pitfall 6, measured: `chgrp -v '' f` prints
/// `ownership of 'f' retained`, the ownership wording); every other run names a group,
/// including `--reference` (which `chgrp.c:276-286` takes from `gid_to_name`, which never
/// returns null).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parts {
    /// The group was asked for: every run except an empty GROUP.
    Group,
    /// Nothing was asked for: the empty GROUP.
    Nothing,
}

/// `Parts` of the run, from its arguments — the shape of the request, which is all a
/// formatter can see without the databases (`text_formatter` runs before `run()`).
pub fn parts_of_request(a: &ChgrpArgs) -> Parts {
    match a.reference.as_ref() {
        Some(_) => Parts::Group,
        None => match a.group.as_ref().map(|g| g.as_encoded_bytes()) {
            // An empty GROUP is the run that asks for nothing. A group that is not a name
            // and not a number is an error before any file is processed, so for every run
            // that reaches a row, a present GROUP is a touched group.
            Some(bytes) if !bytes.is_empty() => Parts::Group,
            _ => Parts::Nothing,
        },
    }
}

/// `chgrp`'s GNU rendering of one processed file (04 §9): `describe_change`
/// (`src/chown-core.c:151-199`) choosing a format, byte for byte, from the row and from
/// the request this formatter was built for.
pub struct ChgrpText {
    /// What the request touched: the same for every row of the run.
    parts: Parts,
}

impl ChgrpText {
    /// The formatter for one run's arguments (`04 §9`, `AppletImpl::text_formatter`).
    pub fn for_args(a: &ChgrpArgs) -> ChgrpText {
        ChgrpText {
            parts: parts_of_request(a),
        }
    }

    /// `quoteaf`: shell-escape, always quoted (what `describe_change` uses for the name).
    fn quoted(path: &[u8]) -> String {
        let p = crate::platform::path_from_bytes(path);
        quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
    }

    /// The whole line for one file's state. `parts` is what the request touched, `old` is
    /// GNU's `old_spec` (the group the file had), `new` its `spec`.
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
                // The row's `new_group` is GNU's `spec` text exactly.
                let spec = new.unwrap_or_default();
                // GNU passes `(file, old_spec, spec)` to every format, and a format with
                // two `%s` therefore prints `old_spec` as its value — which is why
                // `retained as` names the group the file *had* (`chown-core.c:197`).
                let old_text = old.map(bytes_text).unwrap_or_default();
                let spec_text = bytes_text(spec);
                match (other, parts, old) {
                    // `NotApplied` is answered by the arm above, before any of this; a row
                    // that reaches here cannot carry it.
                    (Change::NotApplied, _, _) => {
                        format!("neither symbolic link {q} nor referent has been changed\n")
                    }
                    (Change::Succeeded, Parts::Group, _) => {
                        format!("changed group of {q} from {old_text} to {spec_text}\n")
                    }
                    (Change::Succeeded, Parts::Nothing, _) => {
                        format!("no change to ownership of {q}\n")
                    }
                    // CH_FAILED with an `old_spec`: the three-argument form.
                    (Change::Failed, Parts::Group, Some(_)) => {
                        format!("failed to change group of {q} from {old_text} to {spec_text}\n")
                    }
                    // CH_FAILED without one: `old_spec = spec; spec = nullptr;`
                    // (`chown-core.c:177-186`), so the value printed is the request.
                    (Change::Failed, Parts::Group, None) => {
                        format!("failed to change group of {q} to {spec_text}\n")
                    }
                    (Change::Failed, Parts::Nothing, _) => {
                        format!("failed to change ownership of {q}\n")
                    }
                    (Change::NoChangeRequested, Parts::Group, _) => {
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

/// `old_group`/`new_group` from a row: `None` for `Null`/`Absent`.
fn str_of(r: &RowRef<'_>, id: FieldId) -> Option<Vec<u8>> {
    match r.get(id) {
        Value::Absent | Value::Null => None,
        v => v.as_bytes().map(|b| b.to_vec()),
    }
}

/// `changed` as a tri-state.
fn change_of(r: &RowRef<'_>) -> Change {
    match r.get(CHGRP::CHANGED) {
        Value::Bool(true) => Change::Succeeded,
        Value::Bool(false) => {
            // `false` with no `old_group` but a `new_group` is the state GNU calls
            // CH_NOT_APPLIED; with both null nothing at all was asked for.
            match (str_of(r, CHGRP::OLD_GROUP), str_of(r, CHGRP::NEW_GROUP)) {
                (None, Some(_)) => Change::NotApplied,
                _ => Change::NoChangeRequested,
            }
        }
        _ => Change::Failed,
    }
}

impl TextFormatter for ChgrpText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let path = match r.get(CHGRP::PATH) {
            Value::Absent | Value::Null => return Ok(()),
            v => v.as_bytes().unwrap_or_default().to_vec(),
        };
        let old = str_of(r, CHGRP::OLD_GROUP);
        let new = str_of(r, CHGRP::NEW_GROUP);
        w.write_all(&ChgrpText::line(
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
        String::from_utf8(ChgrpText::line(
            parts,
            path.as_bytes(),
            old.map(str::as_bytes),
            new.map(str::as_bytes),
            change,
        ))
        .expect("utf-8")
    }

    /// Every format `describe_change` has for a group-only request, against
    /// `cargo xtask gnu-run chgrp` and the host's `/usr/bin/chgrp` 9.4. `parts` is what
    /// the request touched (`chown-core.c:176-196`) and `new` is its `spec`, which is the
    /// row's `new_group` unchanged.
    #[test]
    fn the_formats_of_describe_change() {
        // CH_SUCCEEDED, the group asked for by name
        assert_eq!(
            line(
                Parts::Group,
                "f",
                Some("ubuntu"),
                Some("docker"),
                Change::Succeeded
            ),
            "changed group of 'f' from ubuntu to docker\n"
        );
        // CH_SUCCEEDED, the group asked for by number: GNU prints the bare number the
        // user wrote (`chown-core.c:120-137`) — `chopt.group_name` is the argument in
        // every form, `+4` and `0001000` included (pitfall 4)
        assert_eq!(
            line(
                Parts::Group,
                "f",
                Some("docker"),
                Some("113"),
                Change::Succeeded
            ),
            "changed group of 'f' from docker to 113\n"
        );
        // CH_FAILED, with and without an old spec
        assert_eq!(
            line(
                Parts::Group,
                "f",
                Some("ubuntu"),
                Some("root"),
                Change::Failed
            ),
            "failed to change group of 'f' from ubuntu to root\n"
        );
        assert_eq!(
            line(Parts::Group, "missing", None, Some("root"), Change::Failed),
            "failed to change group of 'missing' to root\n"
        );
        assert_eq!(
            line(Parts::Nothing, "missing", None, None, Change::Failed),
            "failed to change ownership of 'missing'\n"
        );
        // CH_NO_CHANGE_REQUESTED: the value printed is the group the file *had*.
        assert_eq!(
            line(
                Parts::Group,
                "f",
                Some("ubuntu"),
                Some("1000"),
                Change::NoChangeRequested
            ),
            "group of 'f' retained as ubuntu\n"
        );
        assert_eq!(
            line(Parts::Nothing, "f", None, None, Change::NoChangeRequested),
            "ownership of 'f' retained\n"
        );
        // CH_NOT_APPLIED
        assert_eq!(
            line(Parts::Group, "l", None, Some("113"), Change::NotApplied),
            "neither symbolic link 'l' nor referent has been changed\n"
        );
        // the fourth format of CH_SUCCEEDED, for a request that touches nothing
        assert_eq!(
            line(Parts::Nothing, "f", None, None, Change::Succeeded),
            "no change to ownership of 'f'\n"
        );
    }

    /// One argument vector, as `text_formatter` would be given it.
    fn args_of(argv: &[&str]) -> ChgrpArgs {
        let m = crate::args::matches_for(argv);
        crate::args::parse(&m, &crate::args::ctx_for(argv)).expect("valid arguments")
    }

    /// `parts_of_request`: the empty GROUP words the ownership line and every other run
    /// the group line (`chgrp.c:276-286` for `--reference`; card §7 pitfall 6).
    #[test]
    fn the_request_wording_of_every_group_form() {
        for (group, want) in [
            // a group by name and by number: the group wording
            ("root", Parts::Group),
            ("ubuntu", Parts::Group),
            ("0", Parts::Group),
            ("1000", Parts::Group),
            ("+1000", Parts::Group),
            // the empty GROUP: nothing asked for
            ("", Parts::Nothing),
        ] {
            assert_eq!(
                parts_of_request(&args_of(&[group, "f"])),
                want,
                "group {group:?}"
            );
        }
        // `--reference` names the group, whatever its RFILE is.
        assert_eq!(
            parts_of_request(&args_of(&["--reference", "r", "f"])),
            Parts::Group
        );
    }

    /// `describe_change` quotes with `quoteaf` (always shell-quoted).
    #[test]
    fn quoting_is_gnus() {
        assert_eq!(
            line(
                Parts::Group,
                "we'ird/x y",
                Some("a"),
                Some("b"),
                Change::Succeeded
            ),
            "changed group of \"we'ird/x y\" from a to b\n"
        );
        assert_eq!(
            line(Parts::Group, "a\nb", None, Some("113"), Change::Failed),
            "failed to change group of 'a'$'\\n''b' to 113\n"
        );
        assert_eq!(
            line(Parts::Group, "", Some("a"), Some("b"), Change::Succeeded),
            "changed group of '' from a to b\n"
        );
    }

    /// A row that carries no group text: the wording still follows the **request**, and
    /// the `%s` of the format print an empty string.
    #[test]
    fn a_row_without_the_group_fields_words_the_request() {
        // a request that touched nothing: the shortest form of each shape
        assert_eq!(
            ChgrpText::line(Parts::Nothing, b"f", None, None, Change::Succeeded),
            b"no change to ownership of 'f'\n"
        );
        assert_eq!(
            ChgrpText::line(Parts::Nothing, b"f", None, None, Change::NoChangeRequested),
            b"ownership of 'f' retained\n"
        );
        // and the same row under a request that did: the line is the group one, with an
        // empty value where the file's group would have been named
        assert_eq!(
            ChgrpText::line(Parts::Group, b"f", None, None, Change::NoChangeRequested),
            b"group of 'f' retained as \n"
        );
    }
}
