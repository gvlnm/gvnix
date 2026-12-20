use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tee.write",
    class: ActionClass::Write,
    doc: "create or truncate (append with -a) each FILE operand and write the input to it",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `tee.write` always, `Path(each FILE)`, and the `append` attribute when `-a` is given.
///
/// `Action::files`, not `Action::paths`: for `tee` a `-` operand is a file named `-`
/// (POSIX, spec card §2), not the stage input, so it is a resource like any other.
pub fn actions(a: &crate::args::TeeArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("tee.write").files(&a.files);
    if a.append {
        act = act.attr("append", true);
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("tee").chain(args.iter().copied()))
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    #[test]
    fn one_action_always_and_no_resource_without_operands() {
        let v = acts(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "tee.write");
        assert_eq!(v[0].resources, vec![]);
        assert_eq!(v[0].attrs, vec![]);
        // the class comes from the manifest (the dispatcher fills it in from there)
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "tee.write")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
    }

    #[test]
    fn every_operand_is_a_path_resource_in_order_including_dash() {
        let v = acts(&["a", "-", "b c", "./d"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d".into()),
            ],
            "`-` is a file name for tee (spec card §2), so it is a resource"
        );
    }

    #[test]
    fn append_changes_the_action() {
        assert_eq!(acts(&["f"])[0].attrs, vec![]);
        let v = acts(&["-a", "f"]);
        assert_eq!(v[0].attrs, vec![("append", Value::Bool(true))]);
        assert_eq!(acts(&["--append", "f"])[0].attrs, v[0].attrs);
    }

    #[test]
    fn the_write_modes_are_not_actions() {
        // `-p`, `--output-error=…` and `-i` change what is reported and when the run ends,
        // not what this invocation writes; the spec card's table maps no flag else.
        for args in [
            vec!["-p", "f"],
            vec!["--output-error=exit", "f"],
            vec!["-i", "f"],
        ] {
            assert_eq!(acts(&args)[0].attrs, vec![], "{args:?}");
            assert_eq!(acts(&args)[0].name, "tee.write");
        }
    }
}
