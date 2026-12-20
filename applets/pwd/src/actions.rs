use gvnix_applet_api::prelude::*;

/// The single row of the spec card's Actions table (§5): `pwd.read`, class `Read`,
/// with `Path(the current directory)`. `pwd` reads nothing else — the operands are
/// ignored (pitfall 4), and even `-L` looks only at `$PWD` as a *name*: it stats the
/// current directory twice (`.` and the name it is compared against, `run.rs`), never
/// a path the caller chose. No flag changes what the applet does, so the actions
/// never change.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pwd.read",
    class: ActionClass::Read,
    doc: "print the stage's current working directory; the only path it reads",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps
/// them: `always` → `pwd.read` with the current directory as its one `Path`
/// resource — `.`, the stage's working directory itself (the resource a walk rooted
/// at the cwd declares, as `du` does for its default operand; `RunCtx::cwd` is what
/// the core resolves it against, 04 §5).
pub fn actions(_: &crate::args::PwdArgs, _: &PlanCtx) -> Vec<Action> {
    // `.` is the stage's working directory as the core resolves it (04 §5), the way
    // `du` names its default operand; `paths` is the right helper: a `-` is never a
    // directory here.
    vec![Action::new("pwd.read").paths(&[OsString::from(".")])]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resources(a: &[&str]) -> Vec<Resource> {
        let m = crate::args::matches_for(a);
        let args = crate::args::parse(&m, &crate::args::ctx_for(a))
            .expect("the core accepts every vector tested here");
        actions(&args, &PlanCtx::default())
            .pop()
            .map(|x| x.resources)
            .unwrap_or_default()
    }

    /// G3 item 2, spec card §5 row 1: one `pwd.read` whose only resource is the
    /// current directory — whatever the arguments are.
    #[test]
    fn always_one_read_action_on_the_current_directory() {
        let cases: &[&[&str]] = &[
            &[],
            &["-L"],
            &["-P"],
            &["-LP"],
            &["--logical"],
            &["x"],
            &["x", "y"],
            &["--", "-L"],
        ];
        for a in cases {
            let acts = actions(
                &crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a))
                    .expect("parse"),
                &PlanCtx::default(),
            );
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "pwd.read", "{a:?}");
            assert_eq!(
                acts[0].resources,
                vec![Resource::Path(PathBuf::from("."))],
                "{a:?}"
            );
            assert!(acts[0].attrs.is_empty(), "{a:?}");
        }
        // and every vector reaches the same resources, by the same door
        assert_eq!(resources(&[]), resources(&["-L", "x"]));
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "pwd.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.is_empty());
    }
}
