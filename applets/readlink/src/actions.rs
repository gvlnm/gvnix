use gvnix_applet_api::prelude::*;

/// The single row of the spec card's Actions table (§5): `readlink.read`, class `Read`, with
/// `Path(each operand)`. Both halves of the tool read the file system — the default mode asks
/// `readlink(2)` what is stored at the name (readlink.c:158, `areadlink_with_size`), and
/// `-f`/`-e`/`-m` walk the name component by component (`canonicalize_filename_mode`) — so no
/// flag changes what the applet does, and the actions never change.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "readlink.read",
    class: ActionClass::Read,
    doc: "print each FILE operand's stored link target, or its canonical name with -f/-e/-m",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `always` →
/// `readlink.read` with every FILE operand as a `Path` resource. `-q` suppresses the
/// *messages* about a path (readlink.c:171), not the reading of it, and `-m` may name a path
/// that does not exist: `canonicalize_filename_mode` still resolves each existing prefix
/// through the file system, so the operand is a path this stage touches. `-` is a file name
/// for `readlink`, so `files` (not `paths`, which skips `-`, 04 §5) keeps it.
pub fn actions(a: &crate::args::ReadlinkArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("readlink.read").files(&a.files)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::ReadlinkArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    fn resources(a: &[&str]) -> Vec<Resource> {
        actions(&args_of(a), &PlanCtx::default())
            .pop()
            .map(|x| x.resources)
            .unwrap_or_default()
    }

    /// G3 item 2, spec card §5 row 1: one `readlink.read`, with the operands as paths, in
    /// order — including a `-` operand, which is a file name here.
    #[test]
    fn always_one_read_action_with_the_operands_as_paths() {
        let acts = actions(&args_of(&["a"]), &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "readlink.read");
        // the action names a manifest row, and that row is the spec card's `Read` one
        // (an `Action` instance carries the class only when it differs from its row)
        assert_eq!(acts[0].class, None);
        let row = crate::Readlink::manifest()
            .iter()
            .find(|d| d.name == acts[0].name)
            .expect("the action is in the manifest");
        assert_eq!(row.class, ActionClass::Read);
        assert_eq!(resources(&["a"]), [Resource::Path(PathBuf::from("a"))]);
        assert_eq!(
            resources(&["a", "b", "-"]),
            vec![
                Resource::Path(PathBuf::from("a")),
                Resource::Path(PathBuf::from("b")),
                Resource::Path(PathBuf::from("-")),
            ]
        );
        assert_eq!(
            resources(&["-f", "-z", "../x", "./y"]),
            vec![
                Resource::Path(PathBuf::from("../x")),
                Resource::Path(PathBuf::from("./y")),
            ]
        );
    }

    /// No option changes the action or its resources: `-f`/`-e`/`-m` read the same paths, and
    /// so do the message options.
    #[test]
    fn no_flag_changes_the_action() {
        let base = resources(&["x"]);
        for a in [
            &["-f", "x"][..],
            &["-e", "x"][..],
            &["-m", "x"][..],
            &["-n", "x"][..],
            &["-q", "x"][..],
            &["-s", "x"][..],
            &["-v", "x"][..],
            &["-z", "x"][..],
            &["-fme", "-n", "-z", "x"][..],
            &["x", "-f"][..],
            &["--", "x"][..],
        ] {
            assert_eq!(resources(a), base, "{a:?}");
        }
    }

    /// A `--help`/`--version` run prints text and touches nothing: the action carries no
    /// operand, because there is none (`parse()` returns before the missing-operand check).
    #[test]
    fn a_display_run_reads_nothing() {
        for a in ["--help", "--version"] {
            let acts = actions(&args_of(&[a]), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a}");
            assert!(acts[0].resources.is_empty(), "{a}");
        }
    }

    #[test]
    fn manifest_has_the_one_action_of_the_spec_card() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "readlink.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
