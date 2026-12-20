//! The actions of an invocation (spec card §5). Pure: no I/O.
//!
//! The table has one row: **always** `pwdx.read`, class Read, and no resources — each pid is
//! checked by the process API, and the operands are pids, not paths, so nothing is attached.

use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pwdx.read",
    class: ActionClass::Read,
    doc: "always: the working directory of each named process",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them: one
/// action whatever the operands and options are.
pub fn actions(_: &crate::args::PwdxArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("pwdx.read")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_words;

    #[test]
    fn the_one_row_is_always_pwdx_read() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "pwdx.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
    }

    #[test]
    fn every_invocation_asks_for_pwdx_read() {
        // card §5: the mapping is "always", so no arguments and none at all give the same
        // answer — and no resources, whatever the operands are.
        for w in [
            &["1", "77"][..],
            &["-h"],
            &["-V"],
            &["-h", "-V"],
            &["/proc/1"],
        ] {
            let acts = actions(&parse_words(w), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{w:?}");
            assert_eq!(acts[0].name, "pwdx.read");
            assert!(acts[0].resources.is_empty(), "{w:?}");
        }
    }
}
