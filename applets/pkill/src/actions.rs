//! The actions of an invocation (docs/applets/pkill.md §5).

use gvnix_applet_api::prelude::*;

/// Spec card §5, the one row of its table: pkill signals, which is `Admin`. The resources
/// are none at plan time — the targets come from the system's process table, which the plan
/// cannot name, and each one is checked at run time by `ctx.signal`'s own
/// [`RunCtx::authorize_pid`] with `Admin` (`crates/gvnix-applet-api/src/ctx.rs:649`).
///
/// [`RunCtx::authorize_pid`]: gvnix_applet_api::RunCtx::authorize_pid
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pkill.signal",
    class: ActionClass::Admin,
    doc: "send a signal to every process the pattern and the selection criteria match",
}];

/// `always` → the one action, whatever the options: `--signal` changes what is sent, not
/// what is asked for, and the criteria change whom the run signals without letting the plan
/// name them. `-h`/`-V` print text and signal nobody, and declare the action anyway — as
/// `pgrep` and `ps` do with their read (docs/applets/pgrep.md §5).
pub fn actions(_: &crate::args::PkillArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("pkill.signal")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_one_admin_action_without_resources() {
        for w in [
            &["sh"][..],
            &["-9", "sh"],
            &["--signal", "HUP", "sh"],
            &["-e", "-c", "sh"],
            &["-0", "-f", "sh"],
            &["-P", "1"],
            &["--help"],
        ] {
            let acts = actions(&crate::args::parse_words(w), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{w:?}");
            assert_eq!(acts[0].name, "pkill.signal", "{w:?}");
            assert!(acts[0].resources.is_empty(), "{w:?}");
        }
    }

    /// G8: the class is the one `ctx.signal` asks the policy for, so `--explain` and the
    /// policy speak of the same thing as the run.
    #[test]
    fn the_action_is_the_admin_the_run_asks_for() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "pkill.signal");
        assert_eq!(MANIFEST[0].class, ActionClass::Admin);
        assert!(
            !MANIFEST[0].doc.is_empty(),
            "G11: a manifest entry is documented"
        );
    }
}
