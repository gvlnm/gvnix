use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "mknod.create",
    class: ActionClass::Write,
    doc: "make the NAME operand as a node of TYPE's kind; -m sets its permission bits",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `mknod.create`
/// for every argument vector, `Path(NAME)`, and the `type`, `mode`, `major` and `minor`
/// attributes (the card's Resources/attrs column).
///
/// `Action::files`, not `Action::paths`: for `mknod` a `-` operand is a node called `-`,
/// not the stage input, so it is a resource like any other (as `applets/mkfifo`'s). The
/// attributes carry the operands **as typed** (`type` `pipe` stays `pipe`, `major`
/// `0x1` stays `0x1`): 04 §5 asks for the option, not for the computed value. The mode
/// is absent when `-m` was not given (the default is `a=rw - umask`).
pub fn actions(a: &crate::args::MknodArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("mknod.create").files(std::slice::from_ref(&a.name));
    // the operands as typed: `Value::from(&OsStr)` carries the bytes, not a lossy String
    act = act.attr("type", a.type_arg.as_os_str());
    if let Some(m) = &a.mode {
        act = act.attr("mode", m.as_str());
    }
    if let (Some(major), Some(minor)) = (&a.major, &a.minor) {
        act = act
            .attr("major", major.as_os_str())
            .attr("minor", minor.as_os_str());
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

    /// G3 item 2, spec card §5: `mknod.create` always, with the NAME operand as path.
    #[test]
    fn one_action_always() {
        for args in [
            &["f", "p"][..],
            &["-m", "600", "f", "p"][..],
            &["f", "c", "1", "3"][..],
        ] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "mknod.create");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "mknod.create")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    /// The NAME is the only resource, and `-` names a node called `-`, not the input.
    #[test]
    fn the_name_is_a_path_resource() {
        let v = acts(&["a", "p"]);
        assert_eq!(v[0].resources, vec![Resource::Path("a".into())]);
        let v = acts(&["-", "p"]);
        assert_eq!(
            v[0].resources,
            vec![Resource::Path("-".into())],
            "`-` names a node called `-` for mknod, so it is a resource"
        );
    }

    /// Spec card §5: the `type`, `mode`, `major`, `minor` attributes, as typed.
    #[test]
    fn the_attributes_are_the_cards() {
        let v = acts(&["f", "p"]);
        assert_eq!(v[0].attrs, vec![("type", Value::from("p"))]);
        let v = acts(&["f", "pipe"]);
        assert_eq!(v[0].attrs, vec![("type", Value::from("pipe"))], "as typed");
        let v = acts(&["-m", "600", "f", "p"]);
        assert_eq!(
            v[0].attrs,
            vec![("type", Value::from("p")), ("mode", Value::from("600"))]
        );
        let v = acts(&["f", "c", "0x1", "3"]);
        assert_eq!(
            v[0].attrs,
            vec![
                ("type", Value::from("c")),
                ("major", Value::from("0x1")),
                ("minor", Value::from("3")),
            ],
            "the numbers as typed"
        );
        let v = acts(&["-m", "a=rw,u+x", "f", "b", "7", "0"]);
        assert_eq!(
            v[0].attrs,
            vec![
                ("type", Value::from("b")),
                ("mode", Value::from("a=rw,u+x")),
                ("major", Value::from("7")),
                ("minor", Value::from("0")),
            ]
        );
    }
}
