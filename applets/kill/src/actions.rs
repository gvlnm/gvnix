//! The two actions of `kill` (`docs/applets/kill.md` §5).
//!
//! One per run, whichever way the run goes: `-l`/`-L`/`-h`/`-V` read the signal table and
//! touch nothing, and a pid operand administers one process. There is nothing to size at
//! plan time — the pids are given, not found — so each pid's permission is asked for when it
//! is reached, inside [`crate::run::attempt`], the way `ctx.signal` does it for pkill.

use gvnix_applet_api::prelude::*;

use crate::args::KillArgs;

pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "kill.signal",
        class: ActionClass::Admin,
        doc: "send one signal to one process, by pid",
    },
    ActionDef {
        name: "kill.read",
        class: ActionClass::Read,
        doc: "print the signal table, one signal's name or number, or this help",
    },
];

pub fn actions(a: &KillArgs, _c: &PlanCtx) -> Vec<Action> {
    let name = if crate::plan::displays(a) {
        "kill.read"
    } else {
        "kill.signal"
    };
    // The class comes from the manifest; one action per run, whichever way the run goes.
    vec![Action::new(name)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_words;

    #[test]
    fn a_run_asks_for_exactly_one_action() {
        for w in [
            vec!["80"],
            vec!["-9", "80"],
            vec!["-0", "80", "90"],
            vec!["-TERM", "--", "80"],
        ] {
            let a = parse_words(&w);
            let v = actions(&a, &PlanCtx::default());
            assert_eq!(v.len(), 1, "{w:?}");
            assert_eq!(v[0].name, "kill.signal", "{w:?}");
            assert_eq!(v[0].class, None, "{w:?}"); // the dispatcher fills it from the manifest
            assert!(v[0].resources.is_empty(), "{w:?}");
        }
        for w in [
            vec!["-l"],
            vec!["-l", "9"],
            vec!["--list=term"],
            vec!["-L"],
            vec!["-h"],
            vec!["--help"],
            vec!["-V"],
            vec!["-80", "-l"], // the display option wins: procps `exit`s where it meets it
        ] {
            let a = parse_words(&w);
            let v = actions(&a, &PlanCtx::default());
            assert_eq!(v.len(), 1, "{w:?}");
            assert_eq!(v[0].name, "kill.read", "{w:?}");
            assert_eq!(v[0].class, None, "{w:?}");
        }
    }

    #[test]
    fn manifest_names_are_the_actions_ever_taken() {
        let names: Vec<&str> = MANIFEST.iter().map(|d| d.name).collect();
        assert_eq!(names, ["kill.signal", "kill.read"]);
        for w in [vec!["80"], vec!["-l"]] {
            let a = parse_words(&w);
            for act in actions(&a, &PlanCtx::default()) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
    }
}
