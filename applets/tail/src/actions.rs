use gvnix_applet_api::prelude::*;

/// Every distinct action of the spec card's Actions table (§5): `tail.read` for the
/// default form and for `--pid`, which adds only the `watch_pid` attribute.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "tail.read",
    class: ActionClass::Read,
    doc: "read each operand (or standard input) and write its last part; with --pid the\n         run also watches that process (attr `watch_pid`)",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// one `tail.read` whose resources are the operand paths, plus the `watch_pid` attribute
/// when `--pid=PID` named a process. `Action::paths` leaves `-` out — like `cat` and
/// `head`, tail reads the stage input for `-`, which the core has already authorized.
pub fn actions(a: &crate::args::TailArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("tail.read").paths(&a.operands);
    if a.pid != 0 {
        // §5, row 2: `--pid` → the same action with the `watch_pid` attribute.
        act = act.attr("watch_pid", a.pid);
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(argv: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("tail").chain(argv.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "tail".into(),
            args: argv.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    // spec card §5, row 1: always `tail.read`, Path(each operand)
    #[test]
    fn read_action_lists_operands_but_not_stdin() {
        let a = acts(&["-n", "2", "f1", "-", "g 2"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "tail.read");
        assert_eq!(
            a[0].resources,
            vec![Resource::Path("f1".into()), Resource::Path("g 2".into())]
        );
        assert!(MANIFEST.iter().any(|d| d.name == a[0].name));
    }

    #[test]
    fn stdin_only_has_no_path_resource() {
        for argv in [vec![], vec!["-"], vec!["-c", "5"], vec!["-5"]] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].resources, vec![], "{argv:?}");
        }
    }

    // spec card §5, row 2: `--pid` keeps the action and adds the attribute.
    #[test]
    fn pid_adds_the_watch_pid_attribute() {
        let a = acts(&["--pid=1234", "f"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "tail.read");
        assert_eq!(a[0].resources, vec![Resource::Path("f".into())]);
        assert_eq!(
            a[0].attrs
                .iter()
                .find(|(k, _)| *k == "watch_pid")
                .map(|(_, v)| v.clone()),
            Some(Value::from(1234u64))
        );
    }

    #[test]
    fn pid_zero_is_no_pid_and_no_attribute() {
        for argv in [vec!["--pid=0", "f"], vec!["f"]] {
            let a = acts(&argv);
            assert!(
                !a[0].attrs.iter().any(|(k, _)| *k == "watch_pid"),
                "{argv:?}"
            );
        }
    }

    #[test]
    fn other_flags_never_change_the_action() {
        for argv in [
            vec!["-q"],
            vec!["-v", "f"],
            vec!["-z"],
            vec!["--retry"],
            vec!["-s", "0.5"],
            vec!["---presume-input-pipe"],
            vec!["--help"],
            vec!["-c", "x"],
        ] {
            let a = acts(&argv);
            assert_eq!(a.len(), 1, "{argv:?}");
            assert_eq!(a[0].name, "tail.read", "{argv:?}");
            assert!(
                !a[0].attrs.iter().any(|(k, _)| *k == "watch_pid"),
                "{argv:?}"
            );
        }
    }
}
