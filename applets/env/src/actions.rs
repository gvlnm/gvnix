use gvnix_applet_api::prelude::*;

/// Every action of the spec card's Actions table (§5).
///
/// The card's second row is not an action and cannot be listed: "COMMAND is a gvnix applet →
/// *(that applet's actions)*" names no `env.<verb>`, and an applet that runs another applet
/// asks for nothing of its own — the core authorizes the nested applet's actions when it
/// plans that run (`RunCtx::run_applet`). `actions()` therefore answers with no action at
/// all in that case. `lint-applet` asks for two incompatible things here (a manifest entry
/// must be named `env.<verb>`, and every row of the card must be in the manifest), so this
/// applet carries one finding until Claude settles it — NOTES.md, "The card's second
/// Actions row", CONTRACT_REQUEST.md 2.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "env.read",
        class: ActionClass::Read,
        doc: "no COMMAND: print the resulting environment",
    },
    ActionDef {
        name: "env.exec",
        class: ActionClass::Exec,
        doc: "COMMAND is external: the command named on the command line",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
///
/// `Path(resolved command)` is what the card asks for; a name given without a directory is
/// resolved against `PATH`, which `actions()` cannot see — `PlanCtx` carries no environment
/// (04 §2.1). The command is therefore named as it was given, as `find -exec` does
/// (`crates/gvnix-applet-api`'s `Resource::Path` is then checked against the stage's rules
/// for that name). NOTES.md, "`env.exec` names the command as it was given".
pub fn actions(a: &crate::args::EnvArgs, _: &PlanCtx) -> Vec<Action> {
    if let Some(first) = a.command.first() {
        if crate::applet_named(first).is_some() {
            return Vec::new();
        }
        return vec![Action::new("env.exec").paths(&a.command[..1])];
    }
    vec![Action::new("env.read")]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The actions of `argv`, with the class the dispatcher takes from the manifest
    /// (`Action::class` is `None` until it does, 04 §5).
    fn acts(argv: &[&str]) -> Vec<Action> {
        let a = crate::args::parse_of(argv).expect("parse");
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|mut x| {
                x.class = MANIFEST.iter().find(|d| d.name == x.name).map(|d| d.class);
                x
            })
            .collect()
    }

    /// G3 item 2: one test per row of spec card §5.
    #[test]
    fn printing_the_environment_reads_it() {
        for argv in [
            vec!["env"],
            vec!["env", "-i"],
            vec!["env", "-"],
            vec!["env", "-i", "A=1", "B=2"],
            vec!["env", "-u", "PATH"],
            vec!["env", "-0"],
        ] {
            let v = acts(&argv);
            assert_eq!(v.len(), 1, "{argv:?}");
            assert_eq!(v[0].name, "env.read", "{argv:?}");
            assert_eq!(v[0].class, Some(ActionClass::Read), "{argv:?}");
        }
    }

    /// Row 3: an external command, named as it was given.
    #[test]
    fn an_external_command_is_an_exec_of_its_name() {
        let v = acts(&["env", "printenv", "A"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "env.exec");
        assert_eq!(v[0].class, Some(ActionClass::Exec));
        assert_eq!(
            v[0].resources,
            vec![Resource::Path("printenv".into())],
            "the command alone, not its arguments"
        );
        // a path is external whatever it points at, and `-` of all shapes is a name too
        for (argv, name) in [
            (vec!["env", "/bin/true"], "/bin/true"),
            (vec!["env", "./x"], "./x"),
            (vec!["env", "-i", ""], ""),
        ] {
            let v = acts(&argv);
            assert_eq!(v[0].name, "env.exec", "{argv:?}");
            assert_eq!(
                v[0].resources,
                vec![Resource::Path(name.into())],
                "{argv:?}"
            );
        }
    }

    /// Row 2: a gvnix applet is not `env`'s action to declare. Which names those are belongs
    /// to the binary that runs, so the claim is made through `crate::applet_named`, which
    /// `run()` uses for the same decision.
    #[test]
    fn a_gvnix_applet_contributes_no_action_of_its_own() {
        // `env` itself is a registered applet, so it stands for the applet case here.
        let v = acts(&["env", "env", "-i"]);
        assert!(v.is_empty(), "{v:?}");
        // …and a name of the same shape that no applet has is external
        assert_eq!(acts(&["env", "env-not", "-i"])[0].name, "env.exec");
    }

    /// Every action this module can return is in the manifest (04 §5, gate G8).
    #[test]
    fn the_manifest_covers_every_action() {
        for argv in [
            vec!["env"],
            vec!["env", "printenv"],
            vec!["env", "/bin/true", "x"],
            vec!["env", "--"],
        ] {
            for act in acts(&argv) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == act.name),
                    "{} not in manifest()",
                    act.name
                );
            }
        }
        for d in MANIFEST {
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }
}
