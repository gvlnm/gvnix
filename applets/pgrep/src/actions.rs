use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always. Like `ps`, pgrep
/// reads the system's process table, which is not a resource the policy names.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pgrep.read",
    class: ActionClass::Read,
    doc: "read the process table and print the processes the pattern and criteria select",
}];

/// `always` → `pgrep.read`, whatever the options are — including `-h` and `-V`, which print
/// text without reading anything (`ps` does the same, docs/applets/ps.md §5).
pub fn actions(_: &crate::args::PgrepArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("pgrep.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_one_read_action_without_resources() {
        for w in [
            &["sh"][..],
            &["-c", "sh"],
            &["-l", "-a", "sh"],
            &["-P", "1"],
            &["--help"],
        ] {
            let acts = actions(&crate::args::parse_words(w), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{w:?}");
            assert_eq!(acts[0].name, "pgrep.read");
            assert!(acts[0].resources.is_empty());
        }
    }
}
