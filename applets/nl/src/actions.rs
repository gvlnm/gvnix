use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "nl.read",
    class: ActionClass::Read,
    doc: "number the lines of each operand (and/or stdin)",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one read action naming every operand (`-` is stdin, which the stage already has).
pub fn actions(a: &crate::args::NlArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("nl.read").paths(&a.files)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("nl").chain(args.iter().copied()))
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    #[test]
    fn read_action_lists_operands_but_not_stdin() {
        let got = acts(&["-ba", "a", "-", "b c"]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "nl.read");
        assert_eq!(
            got[0].resources,
            vec![Resource::Path("a".into()), Resource::Path("b c".into())]
        );
        assert!(MANIFEST.iter().any(|d| d.name == got[0].name));
    }

    #[test]
    fn the_action_is_the_same_for_every_flag_combination() {
        // the spec card maps "always" to `nl.read`: no flag changes what the applet does
        // to the system, so no flag changes the actions.
        for args in [
            vec![],
            vec!["-p"],
            vec!["-b", "a", "-h", "a", "-f", "a"],
            vec![
                "-d", "ab", "-s", "x", "-w", "3", "-i", "2", "-l", "2", "-v", "7", "-n", "rz",
            ],
            vec!["--help"],
        ] {
            let got = acts(&args);
            assert_eq!(got.len(), 1, "{args:?}");
            assert_eq!(got[0].name, "nl.read", "{args:?}");
            assert!(got[0].resources.is_empty(), "{args:?}");
        }
    }
}
