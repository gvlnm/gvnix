use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "from.read",
    class: ActionClass::Read,
    doc: "read each FILE operand (standard input needs no action)",
}];

/// `from.read` on each FILE operand (not `-`, which is standard input).
pub fn actions(a: &crate::args::FromArgs, _: &PlanCtx) -> Vec<Action> {
    let files: Vec<OsString> = a
        .operands
        .iter()
        .filter(|o| o.as_os_str() != "-")
        .cloned()
        .collect();
    if files.is_empty() {
        return Vec::new();
    }
    vec![
        Action::new("from.read")
            .class(ActionClass::Read)
            .paths(&files),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_read_action_for_the_files() {
        let a = crate::args::FromArgs {
            format: "jsonl",
            operands: vec!["a".into(), "-".into(), "b".into()],
        };
        let acts = actions(&a, &PlanCtx::default());
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "from.read");
        let none = crate::args::FromArgs {
            format: "jsonl",
            operands: vec![],
        };
        assert!(actions(&none, &PlanCtx::default()).is_empty());
    }
}
