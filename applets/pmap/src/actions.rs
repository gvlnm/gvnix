//! The Actions table (spec card §5): one action, always. `pmap` reads `/proc/<pid>/maps`
//! (and `smaps`) through `RunCtx::proc_read` and the command line through the process
//! API; neither is a resource the policy names, and the card's table gives the action no
//! resources (each pid is checked by the process API).

use gvnix_applet_api::prelude::*;

use crate::args::PmapArgs;

pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pmap.read",
    class: ActionClass::Read,
    doc: "read the memory maps of the pids named on the command line",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `pmap.read`, class Read, no resources — whatever the flags and operands.
pub fn actions(_a: &PmapArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("pmap.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Card §5: the one action of a run, whatever the flags and operands (G3 row).
    #[test]
    fn one_read_action_with_no_resources() {
        for w in [
            vec!["1"],
            vec!["-x", "7"],
            vec!["-q", "-p", "-A", "1,2", "7", "8"],
            vec!["-X", "999999"],
        ] {
            let mut argv = vec!["pmap"];
            argv.extend(w.iter().copied());
            let a = crate::args::parse(
                &crate::args::command()
                    .try_get_matches_from(argv)
                    .expect("clap"),
                &ParseCtx::default(),
            )
            .expect("parse");
            let acts = actions(&a, &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{w:?}");
            assert_eq!(acts[0].name, "pmap.read");
            assert!(acts[0].resources.is_empty(), "{w:?}");
            assert!(MANIFEST.iter().any(|d| d.name == "pmap.read"));
        }
    }
}
