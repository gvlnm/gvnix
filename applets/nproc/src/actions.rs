use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, `Read`, with **no** resources
/// and no attributes. `nproc` asks the kernel how many processing units this process may use
/// (`sched_getaffinity(2)` + `sysconf(_SC_NPROCESSORS_ONLN/_SC_NPROCESSORS_CONF)`, which the
/// core does on its behalf — 04 §7), and opens nothing: spec card §2 puts
/// `/sys/fs/cgroup/{cpus,max,cgroup}` out of scope precisely because GNU 9.4 never reads
/// them.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "nproc.read",
    class: ActionClass::Read,
    doc: "ask the kernel for this process's processor counts and print one of them",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` → `nproc.read`, whatever the flags are (`--all` and `--ignore=N` choose which
/// count to print, not what the applet does to the system).
pub fn actions(_: &crate::args::NprocArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("nproc.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::NprocArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly one `nproc.read`, with no resources and
    /// no attributes — a count is not a path, a pid, a host or a clock.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [
            &[][..],
            &["--all"][..],
            &["--ignore=0"][..],
            &["--ignore=18446744073709551615"][..],
            &["--all", "--ignore=2"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "nproc.read", "{a:?}");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "nproc.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.trim().is_empty());
    }
}
