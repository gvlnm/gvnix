use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always, for the terminal
/// name it reads. `tty` reads no port and takes no operand (spec card §2/§7 pitfall 4: an
/// operand is a usage error), so the ask is always of nothing in particular — whether the
/// stage's stdin is a terminal, and its name if it is.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tty.read",
    class: ActionClass::Read,
    doc: "read whether standard input is a terminal and the name of the terminal it is",
}];

/// Card §5: the one row, always `tty.read` with no resource.
pub fn actions(_: &crate::args::TtyArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("tty.read").resource(Resource::None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 2, card §5 row 1: always `tty.read`, `Resource::None`, no attrs.
    #[test]
    fn the_read_of_the_terminal() {
        let a = crate::args::TtyArgs {
            silent: false,
            stdin_tty: false,
            operands: Vec::new(),
        };
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "tty.read");
        assert_eq!(v[0].resources, vec![Resource::None]);
        assert!(v[0].attrs.is_empty());
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "tty.read")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Read);
        assert!(!def.doc.is_empty());
    }
}
