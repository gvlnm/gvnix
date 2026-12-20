use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "sysctl.read",
    class: ActionClass::Read,
    doc: "always",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one `sysctl.read`, Resources **None** (§5). The keys are not file paths — a `kernel.ostype`
/// operand is not a path relative to the working directory, and the core checks every
/// `/proc` read itself (G12 round 1, item 12).
pub fn actions(_a: &crate::args::SysctlArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("sysctl.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_read() {
        assert_eq!(MANIFEST.len(), 1);
        assert_eq!(MANIFEST[0].name, "sysctl.read");
    }

    #[test]
    fn actions_match_manifest() {
        let a = crate::args::SysctlArgs {
            help: false,
            version: false,
            variables: vec!["kernel.ostype".to_string()],
            all: false,
            names: false,
            values: false,
            ignore: false,
            binary: false,
            pattern: None,
            quiet: false,
            deprecated: false,
            dry_run: false,
            had_args: false,
        };
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "sysctl.read");
        // §5: Resources None — the key is not a filesystem path (G12 round 1, item 12).
        assert!(acts[0].resources.is_empty());
    }
}
