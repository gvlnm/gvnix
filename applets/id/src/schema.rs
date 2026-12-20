use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// One row per subject: the current process when there is no USER operand, and each USER
// operand that resolves (`src/run.rs`). What a field means follows GNU's `id.c`, which
// prints a different id under the same name in different formats (`src/id.c:358-382` for
// the default format, `428-442` for `-u/-g/-G`); the rules are the ones the card's §4.1
// activation table can only be read as:
//
// | field    | the value GNU prints under that name |
//|---|---|
//| `uid`    | the default format: the real uid (`id.c:358`). With `-u`: the effective uid, or the real one with `-r` (`id.c:431`). |
//| `user`   | the name of `uid`, null when the user database has none. |
//| `gid`    | the default format: the real gid (`id.c:363`). With `-g`: the effective gid, or the real one with `-r` (`id.c:439`). |
//| `group`  | the name of `gid`, null when the group database has none. |
//| `groups` | the group list of the format in use, in its order: the default format's `groups=` list (`id.c:384-417`), and `-G`'s list (`src/group-list.c:34-87`), which GNU builds differently — see `src/upstream/id.rs`. `-u`/`-g` print no list; a query naming the field is answered with the default format's, the only order those arguments imply. |
//| `euid`   | the effective uid. The default format prints it only when it differs from `uid` (`id.c:368`), which is the formatter's rule, not a reason to leave it out. |
//| `egid`   | the effective gid, same rule (`id.c:376`). |
//| `euid_user` | the name of `euid`, for the `euid=…(name)` the default format prints (`id.c:370-373`). |
//| `egid_group` | the name of `egid`, for the same reason (`id.c:379-381`). |
//
// The last two are **not on the spec card's §4 table**, and the card's seven cannot print
// its own pitfall 1: when the real and the effective user differ, GNU prints a *name* after
// each of them (`uid=1000(ubuntu) … euid=0(root)`), and one `user` field cannot hold two
// names. Field order is append-only (04 §3), so they are appended after the card's order
// instead of the card being contradicted about the first seven. Review round 1 accepted this
// (NOTES.md, "The review's answers"); the proof it asked about is the setuid measurement in
// NOTES.md and the golden case `id-edge-effective-ids-differ`.
//
// A `groups` element is a map keyed by **this schema's own `gid` and `group` field ids**
// (`ID::GID`, `ID::GROUP`): the card's "list of {gid, name}", and the only structured value
// the model has (`Value::Map`, crates/gvnix-core/src/value.rs:25, whose keys are field ids).
// api-0.57 spells such a key as the field's name in the text formats, so `--emit jsonl`
// writes `{"gid":0,"group":"root"}`; binary formats keep the numbers. A projection names its
// own fields instead — CONTRACT_REQUEST.md §3. Review round 1 kept the shape.
define_schema! {
    pub ID = "coreutils.id" @ 1 {
        uid    : U64  [Lookup] "user id these arguments report, as `id -u` would print it" ; platforms = UNIX,
        user   : Str  [Lookup] "name of `uid`, null when the user database has none" ; platforms = UNIX,
        gid    : U64  [Lookup] "group id these arguments report, as `id -g` would print it" ; platforms = UNIX,
        group  : Str  [Lookup] "name of `gid`, null when the group database has none" ; platforms = UNIX,
        groups : List [Lookup] "the group list of the format in use, in its order (`-G`'s for `-G`, the default format's otherwise); each entry a map of this schema's `gid` and `group` fields" ; platforms = UNIX,
        euid   : U64  [Lookup] "effective user id (shown by the default format only when it differs from `uid`)" ; platforms = UNIX,
        egid   : U64  [Lookup] "effective group id (shown by the default format only when it differs from `gid`)" ; platforms = UNIX,
        euid_user  : Str [Lookup] "name of `euid`, null when the user database has none" ; platforms = UNIX,
        egid_group : Str [Lookup] "name of `egid`, null when the group database has none" ; platforms = UNIX,
    }
}

/// Which ids and which list a row carries, from the arguments (spec card §4.1). This is
/// the one place that reads GNU's `-u/-g/-G/-r` choice; `run` and `text` both ask it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// No `-u/-g/-G`: GNU's `print_full_info` (`id.c:352-423`).
    Full,
    /// `-u`: `print_user` (`id.c:330-348`, `id.c:431`).
    User,
    /// `-g`: `print_group` (`src/group-list.c:101-129`, `id.c:439`).
    Group,
    /// `-G`: `print_group_list` (`src/group-list.c:34-87`, `id.c:441`).
    GroupList,
}

impl Mode {
    pub fn of(a: &crate::args::IdArgs) -> Mode {
        if a.user {
            Mode::User
        } else if a.group {
            Mode::Group
        } else if a.groups {
            Mode::GroupList
        } else {
            Mode::Full
        }
    }
}

/// The fields the arguments make present (spec card §4.1): the default format all seven,
/// `-u`/`-g`/`-G` the one they print, plus the name field with `-n`. `-G` carries its
/// names inside `groups`, so `-n` adds nothing there.
pub fn activated(a: &crate::args::IdArgs) -> Vec<&'static str> {
    let n = a.name;
    match Mode::of(a) {
        Mode::Full => vec![
            "uid",
            "user",
            "gid",
            "group",
            "groups",
            "euid",
            "egid",
            "euid_user",
            "egid_group",
        ],
        Mode::User if n => vec!["uid", "user"],
        Mode::User => vec!["uid"],
        Mode::Group if n => vec!["gid", "group"],
        Mode::Group => vec!["gid"],
        Mode::GroupList => vec!["groups"],
    }
}

/// The schema with the mask of these arguments, widened by what a query reads
/// (`plan.rs`, 04 §2.2): every field of this schema can be computed for any subject, so a
/// request only adds fields, never removes the ones the arguments need to print their text.
pub fn with_present(own: &[&str], requested: &[&str]) -> Result<Arc<Schema>, PlanError> {
    let mut names: Vec<&str> = own.to_vec();
    for f in requested {
        if ID.field_id(f).is_some() && !names.contains(f) {
            names.push(f);
        }
    }
    Ok(Arc::new(
        ID::schema().with_present(&names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// G3 item 3 / spec card §4: the field list, order, types, costs and platforms.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = ID::schema();
        assert_eq!(s.id.to_string(), "coreutils.id@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        // the card's seven, in its order, then the two names the default format needs
        assert_eq!(
            names,
            [
                "uid",
                "user",
                "gid",
                "group",
                "groups",
                "euid",
                "egid",
                "euid_user",
                "egid_group"
            ]
        );
        let kinds: Vec<(LogicalType, FieldCost)> =
            s.fields.iter().map(|f| (f.ty, f.cost)).collect();
        assert_eq!(
            kinds,
            [
                (LogicalType::U64, FieldCost::Lookup),
                (LogicalType::Str, FieldCost::Lookup),
                (LogicalType::U64, FieldCost::Lookup),
                (LogicalType::Str, FieldCost::Lookup),
                (LogicalType::List, FieldCost::Lookup),
                (LogicalType::U64, FieldCost::Lookup),
                (LogicalType::U64, FieldCost::Lookup),
                (LogicalType::Str, FieldCost::Lookup),
                (LogicalType::Str, FieldCost::Lookup),
            ]
        );
        for f in &s.fields {
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
            // card §4: every field is UNIX-only (the applet is UNIX-only, §6)
            assert_eq!(f.platforms, PlatformSet::UNIX, "{}", f.path);
        }
        assert_eq!(ID::UID as usize, 0);
        assert_eq!(ID::USER as usize, 1);
        assert_eq!(ID::GID as usize, 2);
        assert_eq!(ID::GROUP as usize, 3);
        assert_eq!(ID::GROUPS as usize, 4);
        assert_eq!(ID::EUID as usize, 5);
        assert_eq!(ID::EGID as usize, 6);
        assert_eq!(ID::EUID_USER as usize, 7);
        assert_eq!(ID::EGID_GROUP as usize, 8);
    }

    /// Spec card §4.1: the activation table, one row per mode.
    #[test]
    fn the_activation_table() {
        let a = |args: &[&str]| crate::args::parse_args(args);
        assert_eq!(
            activated(&a(&[])),
            [
                "uid",
                "user",
                "gid",
                "group",
                "groups",
                "euid",
                "egid",
                "euid_user",
                "egid_group"
            ]
        );
        assert_eq!(activated(&a(&["-u"])), ["uid"]);
        assert_eq!(activated(&a(&["-u", "-n"])), ["uid", "user"]);
        assert_eq!(activated(&a(&["--user", "--name"])), ["uid", "user"]);
        assert_eq!(activated(&a(&["-g"])), ["gid"]);
        assert_eq!(activated(&a(&["-g", "-n"])), ["gid", "group"]);
        assert_eq!(activated(&a(&["-G"])), ["groups"]);
        // `-G` carries the names inside the list, so `-n` adds no field of its own
        assert_eq!(activated(&a(&["-G", "-n"])), ["groups"]);
        // `-r` picks which id the same field carries, never another field
        assert_eq!(activated(&a(&["-u", "-r"])), ["uid"]);
        assert_eq!(activated(&a(&["-g", "-r", "-n"])), ["gid", "group"]);
        // `-a` and `-z` change nothing here
        assert_eq!(activated(&a(&["-a", "-u"])), ["uid"]);
        assert_eq!(activated(&a(&["-uz"])), ["uid"]);
    }

    /// A query may widen the mask to any field of this schema; names it is not asked for
    /// stay out, and an unknown name changes nothing (the core reports those, 04 §2.2).
    #[test]
    fn a_query_widens_the_mask_and_nothing_narrows_it() {
        let s = with_present(&["uid"], &["user", "groups"]).expect("s");
        assert_eq!(s.present_names(), ["uid", "user", "groups"]);
        let s = with_present(&["uid"], &[]).expect("s");
        assert_eq!(s.present_names(), ["uid"]);
        let s = with_present(&["uid"], &["nope", "uid"]).expect("s");
        assert_eq!(s.present_names(), ["uid"]);
        // the mask hides fields, never the field list
        assert_eq!(s.fields.len(), 9);
    }
}
