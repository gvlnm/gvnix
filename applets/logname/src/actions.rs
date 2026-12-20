use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, for the name it
/// reads. `logname` reads no port and takes no operand (spec card §2/§7 pitfall 3: an
/// operand is a usage error), so the ask is always of nothing in particular — the
/// process's own audit login uid.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "logname.read",
    class: ActionClass::Read,
    doc: "read the audit login uid of the current process and the name of the entry it has",
}];

/// Card §5: the one row, always `logname.read` with no resource.
pub fn actions(_: &crate::args::LognameArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("logname.read").resource(Resource::None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 2, card §5 row 1: always `logname.read`, `Resource::None`, no attrs.
    #[test]
    fn the_read_of_the_current_process() {
        let a = crate::args::LognameArgs {
            operands: Vec::new(),
        };
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "logname.read");
        assert_eq!(v[0].resources, vec![Resource::None]);
        assert!(v[0].attrs.is_empty());
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "logname.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
    }
}
