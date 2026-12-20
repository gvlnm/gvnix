use crate::args::BasencArgs;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, `always`, with the operand
/// as its resource.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "basenc.read",
    class: ActionClass::Read,
    doc: "read the operand (or the stage input) and encode or decode it",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
/// `Action::paths` skips `-`, which is the stage input and not a path; `--help`,
/// `--version`, a rejected `-w` and a missing encoding type read nothing, so they list the
/// action without resources.
pub fn actions(a: &BasencArgs, _: &PlanCtx) -> Vec<Action> {
    const NONE: &[OsString] = &[];
    let operands = match a {
        BasencArgs::Run(i) => &i.operands,
        BasencArgs::Display(_) | BasencArgs::BadWrap { .. } => NONE,
    };
    vec![Action::new("basenc.read").paths(operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> BasencArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: one Read action whose resources are the operand.
    /// At most one operand ever reaches `actions()`: a second one is the extra-operand
    /// usage error, so `parse()` never produces those arguments.
    #[test]
    fn read_action_lists_the_operand_but_not_stdin() {
        for (a, want) in [
            (vec!["--base64"], vec![]),
            (vec!["--base64", "-d"], vec![]),
            (vec!["--base64", "-"], vec![]),
            (vec!["--base64", "--", "-"], vec![]),
            (vec!["--base64", "f.txt"], vec!["f.txt"]),
            (vec!["--base64", "-w", "0", "--", "-d"], vec!["-d"]),
            (vec!["--base64", "./-", "--decode"], vec!["./-"]),
            (vec!["--base64", "a b"], vec!["a b"]),
            // A missing type still lists the action; `parse()` errored, so this row is
            // reached only through a successful parse — the empty vector is what the core
            // sees for `--help`.
            (vec!["--help"], vec![]),
        ] {
            let acts = actions(&args_of(&a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "basenc.read", "{a:?}");
            let got: Vec<String> = acts[0]
                .resources
                .iter()
                .map(|r| match r {
                    Resource::Path(p) => p.to_string_lossy().into_owned(),
                    other => panic!("{a:?}: {other:?}"),
                })
                .collect();
            assert_eq!(got, want, "{a:?}");
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "basenc.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.trim().is_empty());
    }
}
