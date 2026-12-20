use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "ss.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(_: &crate::args::SsArgs, _: &PlanCtx) -> Vec<Action> {
    // Card §5: one read action, no resources. ss reads the kernel's socket tables,
    // never a path — the positional words are a FILTER expression, and naming them
    // as paths would ask the policy for files ss only spells in an argument.
    vec![Action::new("ss.read")]
}
