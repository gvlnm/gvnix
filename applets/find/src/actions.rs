use crate::expr::{Act, Dest, Node};
use crate::parse::FindArgs;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "find.read",
        class: ActionClass::Read,
        doc: "walk the start points (`.` without any), attr recursive=true; every directory is checked as it is read",
    },
    ActionDef {
        name: "find.delete",
        class: ActionClass::Delete,
        doc: "-delete: the start points as the scope; each matched path is checked as it is removed",
    },
    ActionDef {
        name: "find.exec",
        class: ActionClass::Exec,
        doc: "-exec/-execdir: the command run for the matched paths",
    },
    ActionDef {
        name: "find.write",
        class: ActionClass::Write,
        doc: "-fprint/-fprint0/-fprintf/-fls FILE: the file created",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &FindArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = vec![
        Action::new("find.read")
            .paths(&a.starts)
            .attr("recursive", true),
    ];
    if a.delete {
        v.push(Action::new("find.delete").paths(&a.starts));
    }
    for e in &a.execs {
        v.push(Action::new("find.exec").paths(&e.argv[..1]));
    }
    let mut seen = false;
    a.expr.each(&mut |n| {
        if let Node::Act(
            Act::Print(Dest::File(_), _) | Act::Printf(Dest::File(_), _) | Act::Ls(Dest::File(_)),
        ) = n
        {
            seen = true;
        }
    });
    if seen {
        v.push(Action::new("find.write").files(&a.files));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(v: &[&str]) -> Vec<(String, ActionClass)> {
        let args: Vec<OsString> = v.iter().map(OsString::from).collect();
        let a = crate::parse::parse(&args, &ParseCtx::default()).unwrap();
        actions(&a, &PlanCtx::default())
            .into_iter()
            .map(|x| {
                let class = MANIFEST.iter().find(|d| d.name == x.name).map(|d| d.class);
                (x.name.to_string(), class.expect("in the manifest"))
            })
            .collect()
    }

    #[test]
    fn the_actions_table() {
        assert_eq!(acts(&["d"]), [("find.read".into(), ActionClass::Read)]);
        assert_eq!(
            acts(&["d", "-delete"])[1],
            ("find.delete".into(), ActionClass::Delete)
        );
        assert_eq!(
            acts(&["d", "-exec", "echo", "{}", ";"])[1],
            ("find.exec".into(), ActionClass::Exec)
        );
        assert_eq!(
            acts(&["d", "-fprint", "out"])[1],
            ("find.write".into(), ActionClass::Write)
        );
        assert_eq!(acts(&["d", "-fprint", "/dev/stdout"]).len(), 1);
        assert_eq!(
            acts(&["d", "-delete", "-exec", "x", ";", "-fls", "f"]).len(),
            4
        );
    }
}
