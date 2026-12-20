use crate::args::Command;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "retry.wait",
        class: ActionClass::Read,
        doc: "run a command again on a schedule (always)",
    },
    ActionDef {
        name: "retry.exec",
        class: ActionClass::Exec,
        doc: "PROGRAM [ARG]... where PROGRAM is not a gvnix applet: the program as written",
    },
];

/// The actions of this invocation (card §5): always `retry.wait`; an external program adds
/// `retry.exec` on its name as written. At run time each start is checked again as
/// `gvnix.exec` on the file that runs (api-0.133); a gvnix child checks its own actions.
pub fn actions(a: &crate::args::RetryArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = vec![Action::new("retry.wait")];
    if let Command::External(argv) = &a.command {
        v.push(Action::new("retry.exec").paths(&argv[..1]));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_args;

    fn names(args: &[&str]) -> Vec<(&'static str, usize)> {
        actions(&parse_args(args).unwrap(), &PlanCtx::default())
            .iter()
            .map(|a| {
                let d = MANIFEST
                    .iter()
                    .find(|d| d.name == a.name)
                    .expect("in manifest");
                (d.name, a.resources.len())
            })
            .collect()
    }

    #[test]
    fn wait_always_and_exec_for_an_external_program() {
        assert_eq!(names(&["curl -s http://h/"]), [("retry.wait", 0)]);
        // a gvnix applet (the unit tests' registry holds `retry` alone)
        assert_eq!(names(&["retry", "--plan", "x"]), [("retry.wait", 0)]);
        assert_eq!(
            names(&["--", "/usr/bin/nc", "-z", "db", "5432"]),
            [("retry.wait", 0), ("retry.exec", 1)]
        );
        assert_eq!(MANIFEST[1].class, ActionClass::Exec);
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
    }
}
