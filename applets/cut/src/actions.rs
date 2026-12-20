use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5). `cut` has one: it reads its operands
/// (or the stage input) and writes; no flag changes that, and no flag touches the system.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "cut.read",
    class: ActionClass::Read,
    doc: "read operands, or standard input, and print the selected bytes, characters or fields",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `always` the one row, with a `Path` resource per operand.
pub fn actions(a: &crate::args::CutArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("cut.read").paths(&a.operands)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(args: &[&str]) -> Vec<(&'static str, ActionClass, Vec<Resource>)> {
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(OsString::from("cut")).chain(argv.iter().cloned()),
            )
            .expect("args");
        let ctx = ParseCtx {
            prog: "cut".into(),
            args: argv,
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|x| {
                // the dispatcher fills `class` from the manifest; do the same here
                let class = x.class.unwrap_or_else(|| {
                    MANIFEST
                        .iter()
                        .find(|d| d.name == x.name)
                        .expect("manifest")
                        .class
                });
                (x.name, class, x.resources)
            })
            .collect()
    }

    fn resources(args: &[&str]) -> Vec<Resource> {
        act(args).remove(0).2
    }

    #[test]
    fn the_default_is_one_read_with_no_path() {
        // spec card §5, row 1; no operands means the stage input, which is not a path
        let a = act(&["-f1"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].0, "cut.read");
        assert_eq!(a[0].1, ActionClass::Read);
        assert_eq!(a[0].2, Vec::<Resource>::new());
    }

    #[test]
    fn every_operand_is_a_path_resource_in_order() {
        assert_eq!(
            resources(&["-f1", "a", "b c"]),
            vec![Resource::Path("a".into()), Resource::Path("b c".into())]
        );
        // `-` is the stage input, not a path: `paths` skips it, as 04 §5 says
        assert_eq!(
            resources(&["-f1", "a", "-", "-"]),
            vec![Resource::Path("a".into())]
        );
        assert_eq!(
            resources(&["-b1", "./-leading-dash"]),
            vec![Resource::Path("./-leading-dash".into())]
        );
    }

    #[test]
    fn no_flag_changes_the_action() {
        // spec card §5: `always`. Every in-scope flag is checked so that a future change
        // in the mapping is noticed here (05 §G3.2).
        for args in [
            vec!["-b1"],
            vec!["-c1"],
            vec!["-f1"],
            vec!["-f1", "-d", ","],
            vec!["-f1", "-s"],
            vec!["-f1", "--complement"],
            vec!["-f1", "--output-delimiter=:"],
            vec!["-f1", "-z"],
            vec!["-f1", "-n"],
            vec!["-f1", "a", "b"],
        ] {
            let a = act(&args);
            assert_eq!(a.len(), 1, "{args:?}");
            assert_eq!(a[0].0, "cut.read", "{args:?}");
            assert_eq!(a[0].1, ActionClass::Read, "{args:?}");
        }
    }

    #[test]
    fn a_field_name_list_asks_for_the_same_read() {
        // the gvnix extension projects rows; it reads nothing new
        assert_eq!(resources(&["-f", "name,size"]), Vec::<Resource>::new());
    }

    #[test]
    fn manifest_names_every_action_it_returns() {
        for a in act(&["-f1", "x"]) {
            assert!(
                MANIFEST.iter().any(|d| d.name == a.0 && d.class == a.1),
                "{}",
                a.0
            );
        }
        for d in MANIFEST {
            assert!(d.name.starts_with("cut."));
            assert!(!d.doc.is_empty());
        }
    }
}
