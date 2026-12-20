use gvnix_applet_api::prelude::*;

use crate::args::Type;

/// Every row of the spec card's Actions table (§5): `hostname.read` always, and
/// `hostname.resolve` when the invocation resolves the name (`-f -d -i -A`).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "hostname.read",
        class: ActionClass::Read,
        doc: "Read the host name and its parts (always)",
    },
    ActionDef {
        name: "hostname.resolve",
        class: ActionClass::Read,
        doc: "Resolve the host name for -f, -d, -i or -A",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
/// The name the resolver gets is the current nodename, which only `run()` knows
/// (`RunCtx::uname`), so `hostname.resolve` carries the attribute the policy reasons
/// about rather than a resource: a nodename is not a file, a pid or a destination.
pub fn actions(a: &crate::args::HostnameArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = vec![Action::new("hostname.read")];
    if matches!(a.kind, Type::Fqdn | Type::Dns | Type::Ip | Type::AllFqdns) {
        v.push(
            Action::new("hostname.resolve")
                .attr("resolve", "nodename")
                .attr("via", "resolver"),
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::command;

    fn parse(args: &[&str]) -> crate::args::HostnameArgs {
        let mut v = vec![OsString::from("hostname")];
        v.extend(args.iter().map(OsString::from));
        let m = command().try_get_matches_from(v.clone()).expect("valid");
        crate::args::parse(
            &m,
            &ParseCtx {
                args: v[1..].to_vec(),
                ..ParseCtx::default()
            },
        )
        .expect("parse")
    }

    #[test]
    fn plain_reads_only() {
        let a = parse(&[]);
        assert_eq!(
            actions(&a, &PlanCtx::default()),
            vec![Action::new("hostname.read")]
        );
    }

    #[test]
    fn fqdn_and_friends_resolve() {
        for args in [
            vec!["-f"],
            vec!["-d"],
            vec!["-i"],
            vec!["-A"],
            vec!["--long"],
            vec!["--all-fqdns"],
        ] {
            let a = parse(&args);
            let acts = actions(&a, &PlanCtx::default());
            assert_eq!(acts.len(), 2, "{args:?}");
            assert_eq!(acts[1].name, "hostname.resolve");
        }
    }

    #[test]
    fn display_and_set_flags_do_not_resolve() {
        for args in [
            vec!["-s"],
            vec!["-I"],
            vec!["-a"],
            vec!["newname"],
            vec!["-y"],
        ] {
            let a = parse(&args);
            let acts = actions(&a, &PlanCtx::default());
            assert_eq!(acts.len(), 1, "{args:?}");
            assert_eq!(acts[0].name, "hostname.read");
        }
    }

    #[test]
    fn the_manifest_lists_both() {
        assert!(MANIFEST.iter().any(|d| d.name == "hostname.read"));
        assert!(MANIFEST.iter().any(|d| d.name == "hostname.resolve"));
        assert_eq!(
            MANIFEST
                .iter()
                .find(|d| d.name == "hostname.resolve")
                .unwrap()
                .class,
            ActionClass::Read
        );
    }
}
