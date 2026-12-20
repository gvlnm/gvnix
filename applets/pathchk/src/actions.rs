use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): one action, only without `-p` and
/// only without `--portability` (both imply `-p`, and `-p` touches nothing).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "pathchk.inspect",
    class: ActionClass::Read,
    doc: "without -p (and without --portability): look each NAME up (lstat) and, when it \
          does not exist, ask the file system for its length limits",
}];

/// The actions of this invocation, exactly as spec card §5 maps them:
///
///   - without `-p` (and without `--portability`): `pathchk.inspect`, one row per NAME
///     operand — the lookup and the limits are file-system reads;
///   - with `-p` (or `--portability`, which implies it): none — the checks touch
///     nothing (spec card §1, §2; measured: `-p /etc/passwd/x` exits 0).
///
/// `Action::files`, not `Action::paths`: for `pathchk` a `-` operand is a name called
/// `-`, not the stage input, so it is a resource like any other (the card's table says
/// Path(each NAME); `pathchk -` looks `-` up, measured).
pub fn actions(a: &crate::args::PathchkArgs, _: &PlanCtx) -> Vec<Action> {
    if !a.mode.uses_fs() {
        return Vec::new();
    }
    vec![Action::new("pathchk.inspect").files(&a.names)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item, spec card §5 row 1: `pathchk.inspect` without `-p`/`--portability`, one
    /// path per NAME operand — `-` included (it is a name here, not the stage input).
    #[test]
    fn inspect_action_without_p() {
        for args in [
            &["a/b/c"][..],
            &["a", "b", "c"][..],
            &["-"][..],
            &["-P", "a", "-b"][..],
            &["-P", ""][..],
        ] {
            let a = acts(args);
            assert_eq!(a.len(), 1, "{args:?}");
            assert_eq!(a[0].name, "pathchk.inspect", "{args:?}");
            // one row per NAME operand — `-P` and friends are options, not operands
            // (GNU's `+`: option parsing stops at the first operand)
            let parsed =
                crate::Pathchk::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
                    .expect("parse");
            assert_eq!(
                a[0].resources,
                parsed
                    .names
                    .iter()
                    .map(|n| Resource::Path(std::path::PathBuf::from(n)))
                    .collect::<Vec<_>>(),
                "{args:?}"
            );
        }
        // `-` is a file called `-`, not the stage input (04 §5; spec card §7 pitfall 3)
        let a = acts(&["-"]);
        assert_eq!(
            a[0].resources[0],
            Resource::Path(std::path::PathBuf::from("-"))
        );
    }

    /// G3 item, spec card §5 row 2: no action with `-p`, `-pP` or `--portability` —
    /// those modes touch nothing.
    #[test]
    fn no_action_with_p() {
        for args in [
            &["-p", "a"][..],
            &["-pP", "a"][..],
            &["--portability", "a"][..],
        ] {
            assert!(acts(args).is_empty(), "{args:?}");
        }
    }

    /// The manifest lists exactly the actions `actions()` can return (G3).
    #[test]
    fn manifest_matches_actions() {
        for args in [&["a"][..], &["-p", "a"][..]] {
            for act in acts(args) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
        assert_eq!(MANIFEST.len(), 1);
    }
}
