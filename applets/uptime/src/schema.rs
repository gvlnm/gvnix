use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// The text mode is this applet's own formatter (`crate::text`), which renders the uptime
// line from these same fields; the six fields are what a run answers as rows ("rows
// requested" in §4.1: time, up_secs, users, load1, load5, load15). `time` is the clock the
// run printed (`ctx.clock()`); `up_secs` the fractional seconds of `/proc/uptime` as the
// double procps keeps (the review's B2b: `3600.50` must reach the `-p` wording, and the
// C `(int)` cast truncates — so the row keeps the fraction); `users` the count of utmp
// `USER_PROCESS` entries with a name; the three loads the first three numbers of
// `/proc/loadavg`.
//
// Round 2 (job 265): the schema field `up_secs` goes `U64` → `F64`. The field count and
// order are unchanged, so a consumer that reads the row by name still works; the change is
// noted in the CHANGELOG and the report for the spec card.
define_schema! {
    pub UPTIME = "proc.uptime" @ 1 {
        time    : Time [Free] "the clock the run printed, in local terms (nanoseconds since the epoch)",
        up_secs : F64  [Free] "seconds the system has been up, as procps keeps them (fractional)",
        users   : U64  [Free] "logged-in users (utmp USER_PROCESS entries with a name)",
        load1   : F64  [Free] "load average, 1 minute" ; platforms = UNIX,
        load5   : F64  [Free] "load average, 5 minutes" ; platforms = UNIX,
        load15  : F64  [Free] "load average, 15 minutes" ; platforms = UNIX,
    }
}

/// The rows are `proc.uptime@1`, all six fields present (spec card §4.1: the six are what
/// "rows requested" names, and the text line is rendered from them, so none is ever absent), but for the load on Windows,
/// which does not measure it.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    let s = UPTIME::schema();
    let here = PlatformSet::current();
    let names: Vec<&str> = s
        .fields
        .iter()
        .filter(|f| f.platforms.contains(here))
        .map(|f| f.path.as_ref())
        .collect();
    Ok(Arc::new(s.with_present(&names).map_err(PlanError::new)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_fields_are_present() {
        let s = schema().unwrap();
        assert_eq!(s.id.to_string(), "proc.uptime@1");
        assert_eq!(
            s.present_names(),
            ["time", "up_secs", "users", "load1", "load5", "load15"]
        );
    }

    #[test]
    fn the_field_order_is_the_cards() {
        let s = UPTIME::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(
            names,
            ["time", "up_secs", "users", "load1", "load5", "load15"]
        );
    }
}
