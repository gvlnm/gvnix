use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5). `seq` reads no files and writes no
/// files: its operands are numbers, not resources, so the one action has no resources.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "seq.generate",
    class: ActionClass::Read,
    doc: "print the sequence FIRST..INCREMENT..LAST",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// always the one action, whatever the arguments are (including `--help`, which prints and
/// stops, and a rejected `-f`, which reports an error — neither reads or writes anything).
pub fn actions(_: &crate::args::SeqArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("seq.generate")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<&'static str> {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|x| x.name)
            .collect()
    }

    /// Spec card §5, the only row: always `seq.generate`, with no resources.
    #[test]
    fn the_one_action_whatever_the_arguments_are() {
        for a in [
            &["5"][..],
            &["1", "2", "9"],
            &["-w", "8", "11"],
            &["-s", ",", "1", "3"],
            &["-f", "%.3f", "1", "3"],
            &["--help"],
        ] {
            assert_eq!(acts(a), vec!["seq.generate"], "{a:?}");
        }
    }

    /// The operands are numbers, not paths: the action must not claim any resource, or the
    /// policy would be asked about files `seq` never touches.
    #[test]
    fn no_action_has_a_resource() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["-w", "1", "2", "3"]),
            &crate::args::ctx_for(&["-w", "1", "2", "3"]),
        )
        .expect("parse");
        let got = actions(&a, &PlanCtx::default());
        assert_eq!(got.len(), 1);
        assert!(got[0].resources.is_empty(), "{:?}", got[0].resources);
    }

    #[test]
    fn manifest_matches_the_table() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "seq.generate");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
    }
}
