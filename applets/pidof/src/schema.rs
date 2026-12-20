use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// killall5 prints only pids, and its text is what the card's §4 asks for; the extra two
// fields are what makes the run answerable as rows: `comm` is the name the kernel kept (the
// one `-x` compares, and the one a truncated long program name hides behind), and `program`
// is the operand that matched, which the text cannot show and a run with several operands
// would otherwise lose.
//
// `pid` and `comm` are the same fields, with the same docs, as in `proc.process@1`
// (gvnix_applet_api::procs::PROCESS), the shared M5.5 process schema; only `program` is new,
// which is why this is a schema of its own rather than a projection of that one.
define_schema! {
    pub PIDOF = "proc.pidof" @ 1 {
        pid     : U64 [Free] "process id",
        comm    : Str [Free] "command name (at most 15 bytes, the kernel's)",
        program : Str [Free] "the PROGRAM operand the process matched, as the command line gave it",
    }
}

/// The rows are `proc.pidof@1`, all three fields present (spec card §4.1: all three,
/// always — the text needs `pid`, and `comm`/`program` are what a query can ask for).
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    let s = PIDOF::schema();
    let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
    Ok(Arc::new(s.with_present(&names).map_err(PlanError::new)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_fields_are_present() {
        let s = schema().unwrap();
        assert_eq!(s.id.to_string(), "proc.pidof@1");
        assert_eq!(s.present_names(), ["pid", "comm", "program"]);
    }

    #[test]
    fn the_field_order_is_the_cards() {
        let s = PIDOF::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["pid", "comm", "program"]);
    }
}
