use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one row, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "unlink.delete",
    class: ActionClass::Delete,
    doc: "unlink the one FILE operand, removing exactly that one name \
          (never a directory, never anything below it)",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `unlink.delete`
/// for every argument vector, with the operand as a `Path` resource.
///
/// `Action::files`, not `Action::paths`: for `unlink` a `-` operand is a file called `-`,
/// not the stage input (the applet reads no port at all), so it is a resource like any
/// other — as in `rm`, whose `-` operand is a file too.
pub fn actions(a: &crate::args::UnlinkArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("unlink.delete").files(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        actions(&crate::args::p(args), &PlanCtx::default())
    }

    /// G3 item 2, spec card §5 row 1: `unlink.delete` always, with the operand as the
    /// `Path(FILE)` resource.
    #[test]
    fn one_delete_action_always() {
        let v = acts(&["f"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "unlink.delete");
        assert_eq!(v[0].resources, vec![Resource::Path("f".into())]);
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "unlink.delete")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Delete);
        assert!(!def.doc.is_empty());
        // every argument vector that reaches actions() (parse() has already made it
        // exactly one operand) maps to the same one action
        assert_eq!(acts(&["./d/e"]).len(), 1);
        assert_eq!(acts(&["-"]).len(), 1);
    }

    /// The operand is the resource, in the order given (there is only ever one).
    #[test]
    fn the_operand_is_the_path_resource() {
        assert_eq!(
            acts(&["a b"])[0].resources,
            vec![Resource::Path("a b".into())],
            "the operand as it was given"
        );
        assert_eq!(
            acts(&["-"])[0].resources,
            vec![Resource::Path("-".into())],
            "`-` names a file called `-` for unlink, so it is a resource"
        );
        assert!(
            acts(&["f"])[0].attrs.is_empty(),
            "the card gives no attributes for the row"
        );
    }
}
