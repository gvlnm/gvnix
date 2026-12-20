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
        state      : Str  [Free] "after this attempt: starting, healthy, unhealthy or gave_up",
        changed    : Bool [Free] "state differs from the state before this attempt",
        error      : Str  [Free] "why the attempt failed when it was not its status (timed out, out of time); null otherwise",
    }
}

/// The output schema (spec card §4): every field is always present (§4.1).
pub fn schema() -> Arc<Schema> {
    RETRY::schema()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_of_the_card_in_order() {
        let s = schema();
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
                "error"
            ]
        );
        assert_eq!(s.present_names().len(), 9);
    }
}
