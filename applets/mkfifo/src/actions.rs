use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "mkfifo.create",
    class: ActionClass::Write,
    doc: "create each NAME operand as a FIFO; -m sets its permission bits",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `mkfifo.create`
/// for every argument vector, `Path(each NAME)`, and the `mode` attribute.
///
/// `Action::files`, not `Action::paths`: for `mkfifo` a `-` operand is a FIFO called
/// `-`, not the stage input, so it is a resource like any other (the card's table says
/// Path(each NAME); `mkfifo -` makes a FIFO `-`, measured).
pub fn actions(a: &crate::args::MkfifoArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("mkfifo.create").files(&a.operands);
    if let Some(m) = &a.mode {
        // the mode as the user wrote it: its value needs the run's umask, which is not
        // known at plan time (04 §5 asks for the option, not for the computed bits), as
        // in applets/mkdir/src/actions.rs.
        act = act.attr("mode", m.as_str());
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, spec card §5 row 1: `mkfifo.create` always, with the operands as paths.
    #[test]
    fn one_action_always() {
        for args in [&[][..], &["a"][..], &["-m", "600", "a", "b"][..]] {
            let v = acts(if args.is_empty() { &["d"] } else { args });
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "mkfifo.create");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "mkfifo.create")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    #[test]
    fn every_operand_is_a_path_resource_in_order() {
        let v = acts(&["a", "-", "b c", "./d/e"]);
        assert_eq!(
            v[0].resources,
            vec![
                Resource::Path("a".into()),
                Resource::Path("-".into()),
                Resource::Path("b c".into()),
                Resource::Path("./d/e".into()),
            ],
            "`-` names a FIFO called `-` for mkfifo, so it is a resource"
        );
        assert_eq!(acts(&["a"])[0].resources.len(), 1);
    }

    /// The attribute spec card §5 names; the flags that change nothing else do not.
    #[test]
    fn mode_is_an_attribute() {
        assert_eq!(
            acts(&["a"])[0].attrs,
            Vec::<(&str, Value)>::new(),
            "no -m: no mode attribute (the default is a=rw - umask)"
        );
        let v = acts(&["-m", "600", "a"]).remove(0);
        assert_eq!(v.attrs, vec![("mode", Value::from("600"))]);
        assert_eq!(
            acts(&["-m", "a=rw,u+x", "a"])[0].attrs[0],
            ("mode", Value::from("a=rw,u+x"))
        );
    }
}
