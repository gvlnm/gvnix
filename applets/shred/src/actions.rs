use gvnix_applet_api::prelude::*;

use crate::upstream::shred::RemoveMethod;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "shred.write",
        class: ActionClass::Write,
        doc: "overwrite each operand file in place",
    },
    ActionDef {
        name: "shred.delete",
        class: ActionClass::Delete,
        doc: "remove each operand file (-u/--remove)",
    },
    ActionDef {
        name: "shred.set_mode",
        class: ActionClass::Write,
        doc: "add owner-write permission to each operand (-f/--force)",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them
/// (§5): `shred.write` always, `shred.delete` on `-u`/`--remove`, `shred.set_mode` on
/// `-f`/`--force`. [`Action::paths`] names every operand but `-`, which is the output
/// port, not a file (the card's §2 puts `-` in scope as GNU does).
pub fn actions(a: &crate::args::ShredArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = vec![Action::new("shred.write").paths(&a.operands)];
    if a.remove != RemoveMethod::None {
        v.push(Action::new("shred.delete").paths(&a.operands));
    }
    if a.force {
        v.push(Action::new("shred.set_mode").paths(&a.operands));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Parse `argv` the way the dispatcher does, minus the getopt cut (the operands here
    /// are all valid, so there is none). [`crate::args::parse`] reads `ParseCtx::args`,
    /// not the `ArgMatches`, which it discards.
    fn args_for(argv: &[&str]) -> crate::args::ShredArgs {
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(OsString::from("shred")).chain(raw.iter().cloned()),
            )
            .expect("command() accepts the operands");
        let c = ParseCtx {
            prog: "shred".into(),
            args: raw,
            ..ParseCtx::default()
        };
        crate::args::parse(&m, &c).expect("parse")
    }

    fn names(v: &[Action]) -> Vec<&str> {
        v.iter().map(|a| a.name).collect()
    }

    fn paths(a: &Action) -> Vec<PathBuf> {
        a.resources
            .iter()
            .map(|r| match r {
                Resource::Path(p) => p.clone(),
                other => panic!("expected a path resource, got {other:?}"),
            })
            .collect()
    }

    /// §5 row 1: `shred.write` is always present and names every operand, in order; `-`
    /// (stdout) is not a path resource.
    #[test]
    fn write_is_always_and_names_operands() {
        let a = args_for(&["b", "a"]);
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(names(&v), ["shred.write"], "default args only write");
        assert_eq!(paths(&v[0]), vec![PathBuf::from("b"), PathBuf::from("a")]);

        let a = args_for(&["-", "f"]);
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(paths(&v[0]), vec![PathBuf::from("f")], "`-` is skipped");
    }

    /// §5 row 2: `shred.delete` appears with `-u` and every `--remove=HOW`, never without.
    #[test]
    fn delete_on_remove() {
        for flag in [
            "-u",
            "--remove",
            "--remove=unlink",
            "--remove=wipe",
            "--remove=wipesync",
        ] {
            let a = args_for(&[flag, "f"]);
            let v = actions(&a, &PlanCtx::default());
            assert_eq!(names(&v), ["shred.write", "shred.delete"], "{flag}");
            assert_eq!(paths(&v[1]), vec![PathBuf::from("f")], "{flag}");
        }
        let a = args_for(&["f"]);
        assert_eq!(names(&actions(&a, &PlanCtx::default())), ["shred.write"]);
    }

    /// §5 row 3: `shred.set_mode` appears with `-f`/`--force`, never without.
    #[test]
    fn set_mode_on_force() {
        for flag in ["-f", "--force"] {
            let a = args_for(&[flag, "f"]);
            let v = actions(&a, &PlanCtx::default());
            assert_eq!(names(&v), ["shred.write", "shred.set_mode"], "{flag}");
            assert_eq!(paths(&v[1]), vec![PathBuf::from("f")], "{flag}");
        }
        let a = args_for(&["f"]);
        assert_eq!(names(&actions(&a, &PlanCtx::default())), ["shred.write"]);
    }

    /// All three rows together, in the card's order, each a manifest entry.
    #[test]
    fn actions_match_manifest() {
        let a = args_for(&["-u", "-f", "f"]);
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(names(&v), ["shred.write", "shred.delete", "shred.set_mode"]);
        for act in &v {
            assert!(
                MANIFEST.iter().any(|d| d.name == act.name),
                "{} is not in the manifest",
                act.name
            );
        }
    }
}
