use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "uniq.read",
        class: ActionClass::Read,
        doc: "read INPUT (or the stage input), write the filtered lines",
    },
    ActionDef {
        name: "uniq.write",
        class: ActionClass::Write,
        doc: "write OUTPUT (the second operand), truncated, through ctx.fs().open_write",
    },
];

/// The actions of this invocation, exactly the spec card's mapping (§5: the read is
/// always there, a second operand adds the write; no flag changes them).
///
/// `--help`/`--version` are glibc's option-loop exit points (uniq.c:632-633): the
/// reference never reaches `check_file`, so it reads nothing and writes nothing — no
/// action (see NOTES.md). `Action::paths` skips `-`, which names the stage input, not a
/// path (04 §5).
pub fn actions(a: &crate::args::UniqArgs, _: &PlanCtx) -> Vec<Action> {
    if a.display.is_some() {
        return Vec::new();
    }
    let input: Vec<OsString> = match !a.operands.is_empty() {
        true => vec![a.operands[0].clone()],
        false => Vec::new(),
    };
    let mut acts = vec![Action::new("uniq.read").paths(&input)];
    if a.operands.len() == 2 {
        acts.push(Action::new("uniq.write").paths(&[a.operands[1].clone()]))
    }
    acts
}
