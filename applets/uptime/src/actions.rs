use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "uptime.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// always `uptime.read`, class Read, no resources and no attrs (§5) — the one row is one
/// action, whatever the flags are.
pub fn actions(_: &crate::args::UptimeArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("uptime.read")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::PlanCtx;

    /// §5: one row, `uptime.read`, Read, always — for every command line.
    #[test]
    fn the_action_map_is_one_read_action_for_every_command_line() {
        assert_eq!(
            MANIFEST,
            &[ActionDef {
                name: "uptime.read",
                class: ActionClass::Read,
                doc: "always",
            }]
        );
        for args in [
            crate::args::UptimeArgs::default(),
            crate::args::UptimeArgs {
                pretty: true,
                ..Default::default()
            },
        ] {
            let acts = actions(&args, &PlanCtx::default());
            assert_eq!(acts.len(), 1);
            assert_eq!(acts[0].name, "uptime.read");
            // §5: no resources, no attrs — the dispatcher fills the class from the manifest
            assert!(acts[0].resources.is_empty());
            assert!(acts[0].attrs.is_empty());
        }
    }
}
