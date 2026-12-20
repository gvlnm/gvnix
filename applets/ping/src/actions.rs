use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, always.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "ping.probe",
    class: ActionClass::Net,
    doc: "sends ICMP echo requests to the host and reads the replies",
}];

/// The actions of this invocation: `ping.probe`, class Net, `Host(HOST)` (§5). Every
/// operand is pinged at some point (`ping4_run` resolves them all), so every operand is
/// a resource of the action.
pub fn actions(a: &crate::args::PingArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = Vec::with_capacity(a.operands.len());
    for op in &a.operands {
        v.push(
            // The core's `Resource::Host` is a `String`; a host that is not UTF-8 is
            // refused by the resolver in `run()`, so the policy never acts on a lossy
            // name.
            Action::new("ping.probe").resource(Resource::Host(op.to_string_lossy().into_owned())), // lint: allow(lossy) Resource::Host is a String; the resolver refuses a non-text host
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    #[test]
    fn one_action_naming_the_host() {
        let m = args::command().get_matches_from(["ping", "db"]);
        let a = args::parse(&m, &ParseCtx::default()).expect("parse");
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "ping.probe");
        assert_eq!(
            acts[0].resources,
            vec![Resource::Host("db".into())],
            "the operand is the host"
        );
    }

    #[test]
    fn the_class_comes_from_the_manifest() {
        let m = args::command().get_matches_from(["ping", "db"]);
        let a = args::parse(&m, &ParseCtx::default()).expect("parse");
        let acts = actions(&a, &PlanCtx::default());
        let def = MANIFEST.iter().find(|d| d.name == acts[0].name).unwrap();
        assert_eq!(def.class, ActionClass::Net);
    }
}
