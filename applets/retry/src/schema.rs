use gvnix_applet_api::prelude::*;

// Spec card §4: `gvnix.retry@1`, one row per attempt (wait), or per state change (watch).
// Append-only within major version 1.
define_schema! {
    pub RETRY = "gvnix.retry" @ 1 {
        attempt    : I64  [Free] "the attempt, 1, 2, …",
        started    : Time [Free] "wall-clock start of the attempt",
        elapsed_ms : I64  [Free] "how long the attempt ran, in milliseconds",
        slept_ms   : I64  [Free] "how long retry waited before it (0 for the first)",
        status     : I64  [Free] "the command's exit status as a shell reports it (128 + signal); null when it was stopped",
        ok         : Bool [Free] "the attempt succeeded (status 0)",
        state      : Str  [Free] "after this attempt: starting, healthy, unhealthy, gave_up, failed or stopped",
        changed    : Bool [Free] "state differs from the state before this attempt",
        error      : Str  [Free] "why the attempt failed when it was not its status (timed out, out of time); null otherwise",
        ended      : Time [Free] "wall-clock end of the attempt",
        stdout     : StrOrBytes [Free] "--capture: the end of what the command wrote on stdout",
        stderr     : StrOrBytes [Free] "--capture: the end of what the command wrote on stderr",
        truncated  : Bool [Free] "--capture: earlier output was dropped (--capture-max)",
    }
}

const CAPTURED: [&str; 3] = ["stdout", "stderr", "truncated"];

/// The output schema (spec card §4.1): the captured fields only with `--capture`, every
/// other field always.
pub fn schema(capture: bool) -> Result<Arc<Schema>, PlanError> {
    let all = RETRY::schema();
    if capture {
        return Ok(all);
    }
    let names: Vec<&str> = all
        .present_names()
        .into_iter()
        .filter(|n| !CAPTURED.contains(n))
        .collect();
    Ok(Arc::new(all.with_present(&names).map_err(PlanError::new)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_of_the_card_in_order() {
        let s = schema(false).unwrap();
        assert_eq!(s.id.applet, "gvnix.retry");
        let names = s.present_names();
        assert_eq!(
            names,
            [
                "attempt",
                "started",
                "elapsed_ms",
                "slept_ms",
                "status",
                "ok",
                "state",
                "changed",
                "error",
                "ended"
            ]
        );
        let c = schema(true).unwrap();
        assert_eq!(c.present_names()[10..], ["stdout", "stderr", "truncated"]);
    }
}
