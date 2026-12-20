use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "mkdir.create",
    class: ActionClass::Write,
    doc: "make each DIRECTORY operand, and its missing ancestors with -p; -m sets the mode \
          of the last component only",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `mkdir.create` for
/// every argument vector, `Path(each operand)`, and the `parents`/`mode` attributes.
///
/// `Action::files`, not `Action::paths`: for `mkdir` a `-` operand is a directory called
/// `-`, not the stage input, so it is a resource like any other (the card's table says
/// Path(each operand); `mkdir -` makes a directory `-`, measured).
pub fn actions(a: &crate::args::MkdirArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("mkdir.create")
        .files(&a.operands)
        .attr("parents", a.parents);
    if let Some(m) = &a.mode {
        // the mode as the user wrote it: its value needs the run's umask, which is not
        // known at plan time (04 §5 asks for the option, not for the computed bits).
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

    /// G3 item 2, spec card §5 row 1: `mkdir.create` always, with the operands as paths.
    #[test]
    fn one_action_always() {
        for args in [&[][..], &["a"][..], &["-p", "-v", "a/b"][..]] {
            let v = acts(if args.is_empty() { &["d"] } else { args });
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "mkdir.create");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "mkdir.create")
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
            "`-` names a directory called `-` for mkdir, so it is a resource"
        );
        assert_eq!(acts(&["a"])[0].resources.len(), 1);
    }

    /// The attributes spec card §5 names; the flags that change nothing else do not.
    #[test]
    fn parents_and_mode_are_attributes() {
        assert_eq!(
            acts(&["a"])[0].attrs,
            vec![("parents", Value::Bool(false))],
            "no -m: no mode attribute (the default is a=rwx - umask)"
        );
        let v = acts(&["-p", "a"]).remove(0);
        assert_eq!(v.attrs, vec![("parents", Value::Bool(true))]);
        let v = acts(&["--parents", "-m", "700", "a"]).remove(0);
        assert_eq!(
            v.attrs,
            [("parents", Value::Bool(true)), ("mode", Value::from("700")),]
        );
        assert_eq!(
            acts(&["-m", "u=rwx,go=", "a"])[0].attrs[1],
            ("mode", Value::from("u=rwx,go="))
        );
        // -v only changes what is reported; it is not an action attribute
        assert_eq!(acts(&["-v", "a"])[0].attrs, acts(&["a"])[0].attrs);
    }
}
