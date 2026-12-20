//! Spec card §5: `ln.create` for every argument vector, and `ln.replace` with `-f`.

use crate::args::LnArgs;
use crate::pathsplit;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "ln.create",
        class: ActionClass::Write,
        doc: "create the link (linkat for a hard link, symlinkat for -s); one resource per \
              destination name the invocation can write",
    },
    ActionDef {
        name: "ln.replace",
        class: ActionClass::Delete,
        doc: "-f: remove an existing destination (GNU does it by linking a temporary name in \
              the destination directory and renaming it over)",
    },
];

fn bytes(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

fn os(b: &[u8]) -> OsString {
    crate::platform::os_from_bytes(b)
}

/// The destination names of this invocation — what `ln.c` calls `dest`.
///
/// `run.rs` computes them the same way, from the same rule (`main`, ln.c:580-678): `-t D`
/// and "the last operand is a directory" join `D` with the last component of each operand
/// (`file_name_concat` + `strip_trailing_slashes`, ln.c:669-672); a lone operand means the
/// current directory (ln.c:597-601, which is why GNU's own message for `ln a` names `./a`);
/// `-T` names the second operand exactly (ln.c:580-596). With exactly two operands and no
/// `-T` both are listed: GNU first tries the direct link (`atomic_link`, ln.c:604-605) and
/// only on `EEXIST`/`ENOTDIR`/`EINVAL` treats the second as a directory (ln.c:606-617), and
/// which of the two happens is a file-system question this pure function cannot answer.
pub fn link_paths(a: &LnArgs) -> Vec<OsString> {
    let mut out: Vec<OsString> = Vec::new();
    match (&a.target_directory, a.no_target_dir) {
        (Some(d), _) => in_dir(&mut out, d, &a.files),
        (_, true) => {
            if a.files.len() == 2 {
                out.push(a.files[1].clone());
            }
        }
        _ => match a.files.len() {
            0 => {}
            1 => in_dir(&mut out, OsStr::new("."), &a.files),
            // `target_directory = file[n_files - 1]` unless the direct link wins
            2 => {
                out.push(a.files[1].clone());
                in_dir(&mut out, &a.files[1], &a.files[..1]);
            }
            n => in_dir(&mut out, &a.files[n - 1], &a.files[..n - 1]),
        },
    }
    out
}

/// `dest` for the messages and the name the link is created under: the directory joined
/// with the operand's last component, whose trailing slashes are cut before the system call
/// (`ln.c:669-672`).
fn in_dir(out: &mut Vec<OsString>, dir: &OsStr, files: &[OsString]) {
    for f in files {
        // `dest_base` is `last_component` of the operand (`ln.c:670`)
        let base = pathsplit::strip_trailing_slashes(pathsplit::last_component(bytes(f)));
        let (dest, at) = pathsplit::file_name_concat(bytes(dir), base);
        let mut name = dest[..at].to_vec();
        name.extend_from_slice(pathsplit::strip_trailing_slashes(&dest[at..]));
        out.push(os(&name));
    }
}

/// The actions of this invocation, exactly as spec card §5 maps them.
///
/// `Action::files`, not `Action::paths`: for `ln` a `-` operand is a link called `-`, not
/// the stage input (`ln.c` never reads the stage input; `ln -s a -` is measured to create
/// `l -> a` under the name `-`), so it is a resource like any other name.
pub fn actions(a: &LnArgs, _: &PlanCtx) -> Vec<Action> {
    let paths = link_paths(a);
    let mut v = vec![Action::new("ln.create").files(&paths)];
    if a.force {
        v.push(Action::new("ln.replace").files(&paths));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn names(args: &[&str]) -> Vec<String> {
        acts(args)
            .iter()
            .map(|x| x.name.to_string())
            .collect::<Vec<_>>()
    }

    fn paths(args: &[&str]) -> Vec<OsString> {
        paths_of(args, 0)
    }

    fn paths_of(args: &[&str], action: usize) -> Vec<OsString> {
        acts(args)[action]
            .resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.as_os_str().to_owned(),
                other => panic!("expected a path resource, got {other:?}"),
            })
            .collect()
    }

    /// G3 item 2, spec card §5 row 1: `ln.create` always, with the destination names.
    #[test]
    fn create_is_always_listed_and_classified() {
        for args in [
            &["a", "b"][..],
            &["-s", "a", "b"][..],
            &["-t", "d", "a"][..],
        ] {
            assert_eq!(names(args), ["ln.create"], "{args:?}");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "ln.create")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    /// Spec card §5 row 2: `-f` adds `ln.replace` on the same names, class Delete.
    #[test]
    fn force_adds_the_delete() {
        assert_eq!(names(&["-f", "a", "b"]), ["ln.create", "ln.replace"]);
        assert_eq!(
            paths_of(&["-f", "a", "b"], 0),
            paths_of(&["-f", "a", "b"], 1)
        );
        assert_eq!(paths(&["-f", "a", "b"]), paths(&["-s", "a", "b"]));
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "ln.replace")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Delete);
        assert!(!def.doc.is_empty());
        // no other flag changes the actions
        for argv in [
            vec!["-n", "a", "b"],
            vec!["-s", "-r", "a", "b"],
            vec!["-v", "a", "b"],
            vec!["-L", "-P", "al", "bl"],
            vec!["-T", "a", "b"],
            vec!["-s", "a", "b"],
            vec!["--verbose", "a", "b"],
            vec!["--force", "a", "b"],
        ] {
            let want = if argv[0] == "--force" { 2 } else { 1 };
            assert_eq!(acts(&argv).len(), want, "{argv:?}");
        }
    }

    /// The destination names for each of GNU's four forms (ln.c:580-678).
    #[test]
    fn the_destination_names_follow_gnu_s_forms() {
        // 1st form: TARGET LINK_NAME — both names are candidates (see `link_paths`).
        assert_eq!(
            paths(&["a", "b"]),
            [OsString::from("b"), OsString::from("b/a")]
        );
        // 2nd form: TARGET → the current directory (ln.c:597-601), as in GNU's `./a`.
        assert_eq!(paths(&["a"]), [OsString::from("./a")]);
        // 3rd form: TARGET… DIRECTORY
        assert_eq!(
            paths(&["a", "b", "d"]),
            [OsString::from("d/a"), OsString::from("d/b")]
        );
        // 4th form: -t DIRECTORY TARGET…
        assert_eq!(
            paths(&["-t", "d", "a", "b"]),
            [OsString::from("d/a"), OsString::from("d/b")]
        );
        // -T: the second operand, always (ln.c:580-596).
        assert_eq!(paths(&["-T", "a", "d"]), [OsString::from("d")]);
    }

    /// The last component of an operand, with its trailing slashes cut (ln.c:670-672).
    #[test]
    fn a_directory_operand_names_the_link_by_its_basename() {
        // the direct attempt names the destination as written (`ln.c:604-605`), the
        // directory form names it with the operand's last component, slashes cut
        assert_eq!(
            paths(&["sub/x", "d/"]),
            [OsString::from("d/"), OsString::from("d/x")]
        );
        assert_eq!(paths(&["-t", "d/", "sub/x"]), [OsString::from("d/x")]);
        assert_eq!(paths(&["-t", "d//", "x"]), [OsString::from("d/x")]);
    }

    /// A `-` operand is a name, not the stage input.
    #[test]
    fn dash_is_a_name() {
        assert_eq!(
            paths(&["-s", "a", "-"]),
            [OsString::from("-"), OsString::from("-/a")]
        );
        assert_eq!(
            paths(&["-s", "-", "l"]),
            [OsString::from("l"), OsString::from("l/-")]
        );
    }

    /// The empty operand GNU keeps as an empty name (`ln -s a ''` is measured).
    #[test]
    fn an_empty_operand_stays_empty() {
        assert_eq!(
            paths(&["-s", "a", ""]),
            [OsString::new(), OsString::from("a")]
        );
    }
}
