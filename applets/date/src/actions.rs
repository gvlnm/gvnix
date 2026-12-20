use gvnix_applet_api::prelude::*;

/// The two rows of the spec card's Actions table (§5). Its four cases share two action
/// names — `-r FILE` and `-f FILE` are `date.read` with the file as a resource, and the
/// default is `date.read` with none — so the manifest holds the two names once each
/// (`xtask lint-applet` rejects a duplicate), and `actions()` produces the card's rows.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "date.read",
        class: ActionClass::Read,
        doc: "print the current date and time, or the one -d, -f or -r names",
    },
    ActionDef {
        name: "date.set_clock",
        class: ActionClass::Admin,
        doc: "-s STRING, or a bare [MMDDhhmm[[CC]YY][.ss]] operand: set the system clock",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::DateArgs, _: &PlanCtx) -> Vec<Action> {
    use crate::args::{DateArgs, When};
    match a {
        // `--help`/`--version` write text and read nothing.
        DateArgs::Display(_) => vec![Action::new("date.read")],
        DateArgs::Print(p) => {
            let mut act = Action::new("date.read");
            // §5: `-r FILE` and `-f FILE` name a path; `-d` and the clock do not.
            // `-f -` is the stage input, not a path (`Action::paths` leaves `-`).
            if let When::File(f) | When::Reference(f) = &p.when {
                act = act.paths(std::slice::from_ref(f));
            }
            vec![act]
        }
        DateArgs::SetClock(_) => vec![Action::new("date.set_clock").resource(Resource::Clock)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{DateArgs, Display, Format, Print, SetClock, When};

    fn acts(args: &[&str]) -> Vec<Action> {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// §5 row 1: the default.
    #[test]
    fn default_is_a_bare_read() {
        assert_eq!(
            acts(&[]),
            vec![Action {
                name: "date.read",
                class: None,
                resources: vec![],
                attrs: vec![],
            }]
        );
        assert_eq!(acts(&["-u"]), acts(&[]));
        assert_eq!(acts(&["+%s"]), acts(&[]));
        assert_eq!(acts(&["--help"]), acts(&[]));
    }

    /// §5: `-d` stays a plain read — the string is not a path.
    #[test]
    fn date_string_adds_no_resource() {
        assert_eq!(acts(&["-d", "2020-01-01"]), acts(&[]));
    }

    /// §5 rows 2 and 3: `-r FILE` and `-f FILE` carry the file.
    #[test]
    fn file_options_name_the_path() {
        assert_eq!(
            acts(&["-r", "f"]),
            vec![Action {
                name: "date.read",
                class: None,
                resources: vec![Resource::Path("f".into())],
                attrs: vec![],
            }]
        );
        assert_eq!(
            acts(&["--file=DATEFILE", "+%s"])
                .into_iter()
                .map(|a| a.resources)
                .collect::<Vec<_>>(),
            vec![vec![Resource::Path("DATEFILE".into())]]
        );
        // `-f -` is the stage input: no path (04 §5, `Action::paths` skips `-`).
        assert_eq!(
            acts(&["-f", "-"])
                .into_iter()
                .map(|a| a.resources)
                .collect::<Vec<_>>(),
            vec![Vec::new()]
        );
        // A name with spaces or invalid bytes is a path like any other.
        assert_eq!(
            acts(&["-r", "a b"])
                .into_iter()
                .map(|a| a.resources)
                .collect::<Vec<_>>(),
            vec![vec![Resource::Path("a b".into())]]
        );
    }

    /// §5 row 4: both clock-setting forms are the Admin action on the clock.
    #[test]
    fn the_clock_forms_are_admin_on_the_clock() {
        let want = vec![Action {
            name: "date.set_clock",
            class: None,
            resources: vec![Resource::Clock],
            attrs: vec![],
        }];
        assert_eq!(
            actions(
                &DateArgs::SetClock(Box::new(SetClock {
                    string: "2020-01-01".into(),
                    posix_operand: false,
                    utc: false
                })),
                &PlanCtx::default()
            ),
            want
        );
        assert_eq!(
            actions(
                &DateArgs::SetClock(Box::new(SetClock {
                    string: "01010000".into(),
                    posix_operand: true,
                    utc: true
                })),
                &PlanCtx::default()
            ),
            want
        );
    }

    /// Every name `actions()` can return is in the manifest, and every manifest entry is
    /// documented (G2, G8.4).
    #[test]
    fn manifest_covers_every_action() {
        for a in [
            DateArgs::Display(Display::Help),
            DateArgs::Print(Box::new(Print {
                when: When::Now,
                format: Format::Default,
                utc: false,
            })),
            DateArgs::Print(Box::new(Print {
                when: When::Reference("f".into()),
                format: Format::Default,
                utc: false,
            })),
            DateArgs::SetClock(Box::new(SetClock {
                string: "x".into(),
                posix_operand: false,
                utc: false,
            })),
        ] {
            for act in actions(&a, &PlanCtx::default()) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
        for d in MANIFEST {
            assert!(!d.doc.trim().is_empty(), "{}", d.name);
            assert!(d.name.starts_with("date."), "{}", d.name);
        }
    }
}
