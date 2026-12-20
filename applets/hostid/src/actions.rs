use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, `hostid.read`, class
/// `Read`, with **no** resources and no attributes. `hostid` asks the core for the host's
/// numeric identifier (`gethostid(3)` as glibc computes it, which the core does on its
/// behalf — 04 §7): `/etc/hostid`, else the host name's IPv4 address with its 16-bit halves
/// swapped, else 0. Nothing is opened by the applet itself, and no flag changes any of it.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "hostid.read",
    class: ActionClass::Read,
    doc: "read the host's numeric identifier and print it in hexadecimal",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` → `hostid.read`. The command has no flags to choose anything, so every argument
/// vector that reaches `run()` plans this one action.
pub fn actions(_: &crate::args::HostidArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("hostid.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(a: &[&str]) -> crate::args::HostidArgs {
        crate::args::parse(&crate::args::matches_for(a), &crate::args::ctx_for(a)).expect("parse")
    }

    /// G3 item 2, spec card §5 row 1: always exactly one `hostid.read`, with no resources and
    /// no attributes — an identifier is not a path, a pid or a clock.
    #[test]
    fn always_one_read_action_without_resources() {
        for a in [&[][..], &["--help"][..], &["--version"][..]] {
            let acts = actions(&args_of(a), &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{a:?}");
            assert_eq!(acts[0].name, "hostid.read", "{a:?}");
            assert!(acts[0].resources.is_empty(), "{a:?}");
            assert!(acts[0].attrs.is_empty(), "{a:?}");
            assert!(MANIFEST.iter().any(|d| d.name == acts[0].name));
        }
    }

    #[test]
    fn manifest_matches_the_spec_card_row() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "hostid.read");
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert!(!MANIFEST[0].doc.trim().is_empty());
    }
}
