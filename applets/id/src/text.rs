use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{ID, Mode};

/// `id`'s GNU rendering of its rows (04 §9): the default format of `print_full_info`
/// (`src/id.c:352-423`), and the one-value lines of `print_user` (`id.c:330-348`),
/// `print_group` (`src/group-list.c:101-129`) and `print_group_list` (`:34-87`), each
/// ended as `print_stuff` ends it (`id.c:448-459`).
///
/// The names are printed as the databases hold them: GNU writes them with `%s`, with no
/// quoting in any format.
///
/// The text is built by [`Full::text`] and [`IdText::one`]/[`IdText::group_list`], which
/// are pure and take what a row carries; `row()` only reads a row into those, so a test can
/// ask for the text of a subject without a stage — and so the same functions answer both
/// paths a case is run on (04 §9.1).
pub struct IdText {
    mode: Mode,
    /// `-n`: a name instead of the number, for `-u`/`-g`/`-G`.
    name: bool,
    /// `-z`: NUL delimiters and line ends.
    zero: bool,
    /// More than one USER operand (`id.c:226`: `multiple_users`), which is what makes
    /// `-G` end each record with two NULs (`id.c:451-455`).
    multiple_users: bool,
}

impl IdText {
    pub fn new(a: &crate::args::IdArgs) -> IdText {
        IdText {
            mode: Mode::of(a),
            name: a.name,
            zero: a.zero,
            multiple_users: a.users.len() > 1,
        }
    }

    /// The delimiter between the values of one line (`id.c:442`: `opt_zero ? '\0' : ' '`).
    fn delim(&self) -> u8 {
        if self.zero { b'\0' } else { b' ' }
    }

    /// What ends a record (`id.c:448-459`).
    fn terminator(&self) -> &'static [u8] {
        match (self.zero, self.mode, self.multiple_users) {
            (true, Mode::GroupList, true) => b"\0\0",
            (true, _, _) => b"\0",
            (false, _, _) => b"\n",
        }
    }

    /// One id as the format prints it: the name when `-n` asks for a name and the row has
    /// one, the number otherwise (`print_user`'s `char *s = pwd ? pwd->pw_name :
    /// uidtostr (uid)`, `id.c:346`; `print_group`'s equivalent, `group-list.c:126`).
    fn one(&self, number: Option<u64>, name: Option<&[u8]>) -> Vec<u8> {
        match (self.name, name) {
            (true, Some(n)) => n.to_vec(),
            _ => number
                .map(|n| n.to_string().into_bytes())
                .unwrap_or_default(),
        }
    }

    /// The `-G` line: the list, separated by `delim` (`group-list.c:54, 80`). Each element
    /// is printed by `one`, so a group with no name is a number there too.
    fn group_list(&self, groups: &[(u64, Option<&[u8]>)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, (g, name)) in groups.iter().enumerate() {
            if i > 0 {
                out.push(self.delim());
            }
            out.extend_from_slice(&self.one(Some(*g), *name));
        }
        out
    }
}

/// What a default-format row carries, in the shape [`Full::text`] wants: the nine values
/// `print_full_info` asks the system for, each `None` when the row does not carry it.
#[derive(Clone, Copy, Default)]
pub struct Full<'a> {
    pub uid: Option<u64>,
    pub user: Option<&'a [u8]>,
    pub gid: Option<u64>,
    pub group: Option<&'a [u8]>,
    pub euid: Option<u64>,
    pub euid_user: Option<&'a [u8]>,
    pub egid: Option<u64>,
    pub egid_group: Option<&'a [u8]>,
    pub groups: &'a [(u64, Option<&'a [u8]>)],
}

/// A name in parentheses: what GNU writes after each id when the lookup found one
/// (`id.c:360-361, 372-373, 380-381, 412-414`) and nothing when it did not.
fn write_name(out: &mut Vec<u8>, name: Option<&[u8]>) {
    if let Some(n) = name {
        out.extend_from_slice(b"(");
        out.extend_from_slice(n);
        out.extend_from_slice(b")");
    }
}

impl Full<'_> {
    /// `id.c:358-417`, the whole default line for one subject. A part is written only when
    /// its row carries it — a query may keep this applet's schema while naming fewer
    /// fields (04 §2.2), and the text then describes what the row carries — and the
    /// effective ids only when they differ, which is GNU's rule, not a projection's.
    pub fn text(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut first = true;
        let field = |out: &mut Vec<u8>,
                     first: &mut bool,
                     label: &str,
                     id: Option<u64>,
                     name: Option<&[u8]>| {
            if id.is_none() && name.is_none() {
                return;
            }
            if !*first {
                out.push(b' ');
            }
            *first = false;
            out.extend_from_slice(label.as_bytes());
            if let Some(n) = id {
                out.extend_from_slice(n.to_string().as_bytes());
            }
            write_name(out, name);
        };
        field(&mut out, &mut first, "uid=", self.uid, self.user);
        field(&mut out, &mut first, "gid=", self.gid, self.group);
        // `id.c:368, 376`: the effective ids appear only when they differ. A row that
        // carries one of them and not the real one cannot answer that question, so a
        // projection that asks for it is taken to be asking to see it.
        let show_euid = matches!((self.euid, self.uid), (Some(e), Some(u)) if e != u)
            || (self.euid.is_some() && self.uid.is_none());
        let show_egid = matches!((self.egid, self.gid), (Some(e), Some(g)) if e != g)
            || (self.egid.is_some() && self.gid.is_none());
        if show_euid {
            field(&mut out, &mut first, "euid=", self.euid, self.euid_user);
        }
        if show_egid {
            field(&mut out, &mut first, "egid=", self.egid, self.egid_group);
        }
        // `id.c:405-415`: the list is comma-separated, and there is no `groups=` at all
        // for an empty one
        if !self.groups.is_empty() {
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(b"groups=");
            for (i, (g, name)) in self.groups.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(g.to_string().as_bytes());
                write_name(&mut out, *name);
            }
        }
        out
    }
}

/// A `groups` element as the row carries it: a map of this schema's `gid`/`group` fields
/// (`src/schema.rs`).
fn group_of(v: &Value) -> (u64, Option<&[u8]>) {
    let Value::Map(entries) = v else {
        return (0, None);
    };
    let mut gid = None;
    let mut name = None;
    for (k, x) in entries {
        match *k {
            ID::GID => {
                gid = match x {
                    Value::U64(n) => Some(*n),
                    _ => None,
                }
            }
            ID::GROUP => {
                name = match x {
                    Value::Str(_) | Value::Bytes(_) => x.as_bytes(),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    (gid.unwrap_or(0), name)
}

/// A number field: `None` for `Null`/`Absent` (a row that does not say).
fn number(r: &RowRef<'_>, id: FieldId) -> Option<u64> {
    match r.get(id) {
        Value::U64(n) => Some(*n),
        _ => None,
    }
}

/// A name field: `None` for `Null`/`Absent`; `Some(b"")` for a name that is empty.
fn text<'a>(r: &RowRef<'a>, id: FieldId) -> Option<&'a [u8]> {
    match r.get(id) {
        Value::Str(_) | Value::Bytes(_) => r.get(id).as_bytes(),
        _ => None,
    }
}

/// The list field, in the row's order.
fn list<'a>(r: &RowRef<'a>) -> Vec<(u64, Option<&'a [u8]>)> {
    match r.get(ID::GROUPS) {
        Value::List(l) => l.iter().map(group_of).collect(),
        _ => Vec::new(),
    }
}

impl TextFormatter for IdText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let groups = list(r);
        let out = match self.mode {
            Mode::Full => {
                let mut line = Full {
                    uid: number(r, ID::UID),
                    user: text(r, ID::USER),
                    gid: number(r, ID::GID),
                    group: text(r, ID::GROUP),
                    euid: number(r, ID::EUID),
                    euid_user: text(r, ID::EUID_USER),
                    egid: number(r, ID::EGID),
                    egid_group: text(r, ID::EGID_GROUP),
                    groups: &groups,
                }
                .text();
                line.extend_from_slice(self.terminator());
                line
            }
            Mode::User => {
                let mut line = self.one(number(r, ID::UID), text(r, ID::USER));
                line.extend_from_slice(self.terminator());
                line
            }
            Mode::Group => {
                let mut line = self.one(number(r, ID::GID), text(r, ID::GROUP));
                line.extend_from_slice(self.terminator());
                line
            }
            Mode::GroupList => {
                let mut line = self.group_list(&groups);
                line.extend_from_slice(self.terminator());
                line
            }
        };
        w.write_all(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(b: &str) -> Option<&[u8]> {
        Some(b.as_bytes())
    }

    fn groups<'a>(v: &'a [(u64, Option<&'a [u8]>)]) -> Full<'a> {
        Full {
            uid: Some(0),
            user: s("root"),
            gid: Some(0),
            group: s("root"),
            euid: Some(0),
            euid_user: s("root"),
            egid: Some(0),
            egid_group: s("root"),
            groups: v,
        }
    }

    /// Spec card §7 pitfall 1: the default format, byte for byte as the reference writes it.
    #[test]
    fn the_default_line_is_gnus() {
        assert_eq!(
            String::from_utf8(
                Full {
                    uid: Some(1000),
                    user: s("ubuntu"),
                    gid: Some(1000),
                    group: s("ubuntu"),
                    euid: Some(1000),
                    euid_user: s("ubuntu"),
                    egid: Some(1000),
                    egid_group: s("ubuntu"),
                    groups: &[(1000, s("ubuntu")), (4, s("adm")), (27, s("sudo"))],
                }
                .text()
            )
            .expect("utf-8"),
            "uid=1000(ubuntu) gid=1000(ubuntu) groups=1000(ubuntu),4(adm),27(sudo)"
        );
        // the effective ids appear only when they differ (`id.c:368, 376`), each with its
        // own name (`id.c:370-373, 379-381`)
        assert_eq!(
            String::from_utf8(
                Full {
                    uid: Some(1000),
                    user: s("ubuntu"),
                    gid: Some(100),
                    group: s("users"),
                    euid: Some(0),
                    euid_user: s("root"),
                    egid: Some(0),
                    egid_group: s("root"),
                    groups: &[(0, s("root")), (100, s("users")), (27, s("sudo"))],
                }
                .text()
            )
            .expect("utf-8"),
            "uid=1000(ubuntu) gid=100(users) euid=0(root) egid=0(root) \
             groups=0(root),100(users),27(sudo)"
        );
        assert_eq!(
            String::from_utf8(
                Full {
                    egid: Some(200),
                    egid_group: s("dialout"),
                    ..groups(&[(100, s("users")), (200, s("dialout"))])
                }
                .text()
            )
            .expect("utf-8"),
            "uid=0(root) gid=0(root) egid=200(dialout) groups=100(users),200(dialout)"
        );
        // an id with no name is printed as the number alone (`id.c:360-361`), and a failed
        // name lookup is not an error in this format
        assert_eq!(
            String::from_utf8(
                Full {
                    uid: Some(1234),
                    gid: Some(999),
                    euid: Some(1234),
                    egid: Some(999),
                    groups: &[(999, None), (27, s("sudo"))],
                    ..Default::default()
                }
                .text()
            )
            .expect("utf-8"),
            "uid=1234 gid=999 groups=999,27(sudo)"
        );
        // no groups at all: the ` groups=` part is not written (`id.c:405-406`)
        assert_eq!(
            String::from_utf8(groups(&[]).text()).expect("utf-8"),
            "uid=0(root) gid=0(root)"
        );
    }

    /// The one-value formats, with `-z`'s delimiters and `print_stuff`'s terminators.
    #[test]
    fn the_single_value_formats() {
        let t = |args: &[&str]| IdText::new(&crate::args::parse_args(args));
        assert_eq!(t(&["-u"]).one(Some(1000), s("ubuntu")), b"1000");
        assert_eq!(t(&["-un"]).one(Some(1000), s("ubuntu")), b"ubuntu");
        // `-n` with no name to print falls back to the number (`id.c:346`)
        assert_eq!(t(&["-un"]).one(Some(1234), None), b"1234");
        assert_eq!(t(&["-gn"]).one(Some(100), s("users")), b"users");
        assert_eq!(t(&["-z", "-u"]).terminator(), b"\0");
        assert_eq!(t(&["-u"]).terminator(), b"\n");
        // `-Gz` with one user ends with one NUL, with several users two (`id.c:451-455`)
        assert_eq!(t(&["-Gz", "root"]).terminator(), b"\0");
        assert_eq!(t(&["-Gz", "root", "man"]).terminator(), b"\0\0");
        assert_eq!(
            t(&["-Gz"]).terminator(),
            b"\0",
            "no operands is never multiple users"
        );
        assert_eq!(t(&["-G", "a", "b"]).terminator(), b"\n");
        assert_eq!(
            t(&["-G"]).group_list(&[(100, s("users")), (4, s("adm"))]),
            b"100 4"
        );
        assert_eq!(
            t(&["-Gn"]).group_list(&[(100, s("users")), (4, None)]),
            b"users 4",
            "`-Gn` prints the number for a group with no name, and `run` says so"
        );
        let nul_delimited: Vec<u8> = [&b"100"[..], &b"\0"[..], &b"4"[..]].concat();
        assert_eq!(
            t(&["-Gz"]).group_list(&[(100, s("users")), (4, s("adm"))]),
            nul_delimited,
            "NUL-delimited"
        );
    }

    /// A row that does not carry a field prints what it does (`--select` may keep this
    /// schema while naming fewer fields, 04 §2.2).
    #[test]
    fn a_row_that_carries_less() {
        // an `euid` with no `uid` beside it is still shown, and starts the line
        assert_eq!(
            String::from_utf8(
                Full {
                    euid: Some(0),
                    euid_user: s("root"),
                    ..Default::default()
                }
                .text()
            )
            .expect("utf-8"),
            "euid=0(root)"
        );
        // a row that carries nothing prints nothing
        assert_eq!(
            String::from_utf8(Full::default().text()).expect("utf-8"),
            ""
        );
        // the `-u` format with only the name field
        let t = IdText::new(&crate::args::parse_args(&["-un"]));
        assert_eq!(t.one(None, s("ubuntu")), b"ubuntu");
    }

    /// The map shape a `groups` element carries (see `src/schema.rs`).
    #[test]
    fn a_group_element_reads_back_from_the_row_shape() {
        let v = Value::List(vec![
            Value::Map(vec![
                (ID::GID, Value::U64(100)),
                (ID::GROUP, Value::Str("users".into())),
            ]),
            Value::Map(vec![(ID::GID, Value::U64(999)), (ID::GROUP, Value::Null)]),
        ]);
        let Value::List(l) = &v else { unreachable!() };
        let got: Vec<(u64, Option<&[u8]>)> = l.iter().map(group_of).collect();
        assert_eq!(got, vec![(100, Some(&b"users"[..])), (999, None)]);
        let t = IdText::new(&crate::args::parse_args(&["-G"]));
        assert_eq!(t.group_list(&got), b"100 999");
    }
}
