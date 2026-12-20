use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{GROUPS, MAP_GID, MAP_NAME};

/// `groups`'s GNU rendering of its rows (04 §9): the one line of `main` (`groups.c:95-131`)
/// — the names of the subject's groups, space-separated (`print_group_list`,
/// `src/group-list.c:31-81`, called with `use_names = true` and `delim = ' '`), ended with
/// `\n` (`groups.c:106, 122`) — with the `USERNAME : ` prefix the operand branch writes
/// (`groups.c:120`: `printf ("%s : ", argv[optind])`) and none for the current process.
///
/// The names are printed as the databases hold them: GNU writes them with `%s`, with no
/// quoting. A group with no name is printed as its number (`print_group`,
/// `group-list.c:88-113`) — the run has already complained about it on the error port.
///
/// The text is built by [`line`] and [`GroupsText::row`], which are pure and take what a
/// row carries, so a test can ask for the text of a subject without a stage — and so the
/// same functions answer both paths a case is run on (04 §9.1).
pub struct GroupsText {
    /// More than the schema's default: nothing to vary — `groups` has no flags. The struct
    /// exists so `TextFormatter::row` can be given one per stage, as 04 §9 asks.
    _private: (),
}

impl GroupsText {
    pub fn new() -> GroupsText {
        GroupsText { _private: () }
    }
}

impl Default for GroupsText {
    fn default() -> Self {
        GroupsText::new()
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
    match r.get(GROUPS::GROUPS) {
        Value::List(l) => l
            .iter()
            .map(|v| {
                let Value::Map(entries) = v else {
                    return (0, None);
                };
                let mut gid = None;
                let mut name = None;
                for (k, x) in entries {
                    match *k {
                        MAP_GID => {
                            gid = match x {
                                Value::U64(n) => Some(*n),
                                _ => None,
                            }
                        }
                        MAP_NAME => {
                            name = match x {
                                Value::Str(_) | Value::Bytes(_) => x.as_bytes(),
                                _ => None,
                            }
                        }
                        _ => {}
                    }
                }
                (gid.unwrap_or(0), name)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// One subject's line, without its end: the `user : ` prefix when the row carries the
/// operand, then the names (or numbers) of the list, space-separated
/// (`group-list.c:54, 66, 74`: `putchar (delim)` between them).
fn line(user: Option<&[u8]>, groups: &[(u64, Option<&[u8]>)]) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(u) = user {
        out.extend_from_slice(u);
        out.extend_from_slice(b" : ");
    }
    for (i, (g, name)) in groups.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        match name {
            Some(n) => out.extend_from_slice(n),
            // `print_group`'s `char *s = grp ? grp->gr_name : gidtostr (gid)`
            // (`group-list.c:112`)
            None => out.extend_from_slice(g.to_string().as_bytes()),
        }
    }
    out
}

impl TextFormatter for GroupsText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let mut out = line(text(r, GROUPS::USER), &list(r));
        out.push(b'\n');
        w.write_all(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(b: &str) -> Option<&[u8]> {
        Some(b.as_bytes())
    }

    /// Spec card §7 pitfall 1: no operand, the names on one line, space-separated.
    #[test]
    fn the_current_process_line_is_gnus() {
        assert_eq!(
            String::from_utf8(line(
                None,
                &[(1000, s("ubuntu")), (4, s("adm")), (27, s("sudo"))]
            ))
            .expect("utf-8"),
            "ubuntu adm sudo"
        );
    }

    /// Spec card §7 pitfall 2: with operands, `USERNAME : ` and the list.
    #[test]
    fn the_user_line_is_gnus() {
        assert_eq!(
            String::from_utf8(line(s("root"), &[(0, s("root"))])).expect("utf-8"),
            "root : root"
        );
        assert_eq!(
            String::from_utf8(line(s("ubuntu"), &[(100, s("users")), (27, s("sudo"))]))
                .expect("utf-8"),
            "ubuntu : users sudo"
        );
    }

    /// Spec card §7 pitfall 4: a group with no name is the number (`group-list.c:112`).
    #[test]
    fn a_nameless_group_is_the_number() {
        assert_eq!(
            String::from_utf8(line(None, &[(998, None), (27, s("sudo"))])).expect("utf-8"),
            "998 sudo"
        );
    }

    /// The pure line function reads the element shape `src/run.rs` writes: a map of the
    /// gid and the name, with and without the prefix.
    #[test]
    fn the_line_with_and_without_the_prefix() {
        assert_eq!(line(None, &[(100, s("users"))]), b"users");
        assert_eq!(line(s("ubuntu"), &[(100, s("users"))]), b"ubuntu : users");
        // an empty list with a prefix: the prefix alone, then the `\n` (`groups.c:120-122`)
        assert_eq!(line(s("ubuntu"), &[]), b"ubuntu : ");
    }
}
