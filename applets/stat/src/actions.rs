//! Actions (spec card §5): reading a file's attributes is one Read action per operand.

use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "stat.read",
    class: ActionClass::Read,
    doc: "read a file's or file system's attributes; nothing is written",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` one `stat.read` with a `Path` resource per operand. `-f` asks the same
/// question of the same name (`statfs`), so it is the same action.
pub fn actions(a: &crate::args::StatArgs, _: &PlanCtx) -> Vec<Action> {
    if a.display.is_some() {
        // `--help`/`--version` read no file (stat.c:1944-1946): the action stays the one
        // `stat.read`, without the operands' resources.
        return vec![Action::new("stat.read")];
    }
    vec![Action::new("stat.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let mut v: Vec<OsString> = vec![OsString::from("stat")];
        v.extend(argv.iter().map(OsString::from));
        let m = crate::args::command()
            .try_get_matches_from(v)
            .expect("clap");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn paths(a: &Action) -> Vec<String> {
        a.resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.as_os_str().to_string_lossy().into_owned(), // lint: allow(lossy) a test assertion message
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// Card §5, the one row: `always` → `stat.read`, `Path(each operand)`.
    #[test]
    fn every_operand_is_a_path_resource() {
        let v = acts(&["f"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "stat.read");
        assert_eq!(paths(&v[0]), ["f"]);
        let v = acts(&["a", "b c"]);
        assert_eq!(paths(&v[0]), ["a", "b c"]);
        // `-` is the stage's input, not a path: `Action::paths` skips it
        let v = acts(&["-", "f"]);
        assert_eq!(paths(&v[0]), ["f"]);
        // `--help`/`--version` read nothing at all (stat.c:1944-1946): the action is
        // still `stat.read`, without resources
        for a in [&["--help"][..], &["f", "--help"], &["--version"]] {
            let v = acts(a);
            assert_eq!(v.len(), 1, "{a:?}");
            assert_eq!(v[0].name, "stat.read", "{a:?}");
            assert!(v[0].resources.is_empty(), "{a:?}");
        }
    }

    #[test]
    fn the_flags_do_not_change_the_actions() {
        for argv in [
            vec!["-L", "f"],
            vec!["-f", "f"],
            vec!["-t", "f"],
            vec!["-c", "%n", "f"],
            vec!["--printf", "%n", "f"],
        ] {
            let v = acts(&argv);
            assert_eq!(v.len(), 1, "{argv:?}");
            assert_eq!(v[0].name, "stat.read", "{argv:?}");
        }
    }

    #[test]
    fn every_action_name_is_in_the_manifest() {
        for argv in [vec!["f"], vec!["-f", "f"]] {
            for a in acts(&argv) {
                assert!(MANIFEST.iter().any(|d| d.name == a.name), "{}", a.name);
            }
        }
    }
}
