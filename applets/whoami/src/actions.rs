use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, for the name it
/// reads. `whoami` reads no port and takes no operand (spec card §2/§7 pitfall 2: an
/// operand is a usage error), so the ask is always of nothing in particular — the process's
/// own effective id.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "whoami.read",
    class: ActionClass::Read,
    doc: "read the effective user id of the current process and the name of the entry it has",
}];

/// Card §5: the one row, always `whoami.read` with no resource.
pub fn actions(_: &crate::args::WhoamiArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("whoami.read").resource(Resource::None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 2, card §5 row 1: always `whoami.read`, `Resource::None`, no attrs.
    #[test]
    fn the_read_of_the_current_process() {
        let a = crate::args::WhoamiArgs {
            operands: Vec::new(),
        };
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "whoami.read");
        assert_eq!(v[0].resources, vec![Resource::None]);
        assert!(v[0].attrs.is_empty());
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "whoami.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
    }
}
