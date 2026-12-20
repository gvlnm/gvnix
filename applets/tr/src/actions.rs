use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5). `tr` has no file operands (spec card
/// §7.1), so the one action has no resources and no attributes: no flag changes what
/// `tr` does to the system, it only changes how the bytes it reads are written.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tr.read",
    class: ActionClass::Read,
    doc: "read the stage input, write the translated bytes",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` → `tr.read`, `None (stdin only)`.
pub fn actions(_: &crate::args::TrArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("tr.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 2: the one row of the spec card's Actions table, for every flag combination
    /// (no flag changes it) and with operands that must never become resources.
    #[test]
    fn the_read_action_is_always_the_same_one_action() {
        for args in [
            vec!["a-z", "A-Z"],
            vec!["-d", "0-9"],
            vec!["-s", " "],
            vec!["-ds", "a", "b"],
            vec!["-c", "-t", "a", "b"],
            // an operand that spells a path stays a set: `tr` opens no files
            vec!["/etc/passwd", "x"],
        ] {
            let m = crate::args::matches_for(&args);
            let a = crate::args::parse(&m, &crate::args::ctx_for(&args)).expect("parse");
            let acts = actions(&a, &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{args:?}");
            assert_eq!(acts[0].name, "tr.read", "{args:?}");
            assert!(
                acts[0].resources.is_empty(),
                "{args:?} {:?}",
                acts[0].resources
            );
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }
}
