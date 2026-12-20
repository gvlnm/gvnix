use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): the default report's rows, in the card's field order.
// The text (headers, widths, `-a`/`-t`/`-w` forms) is `crate::text`'s; `-s`, `-d`, `-D`,
// `-p`, `-f`, `-m` are text-only in 0.1 (the card), so they keep `Schema::text()` and the
// run writes their bytes itself.
//
// `buff`/`cache` hold what the report's memory columns show: `buff`/`cache` by default,
// `inactive`/`active` memory under `-a` (the card's §4.1: the two pairs replace each other
// in the `present` mask). `time` is present only under `-t`.
define_schema! {
    pub VMSTAT = "gvnix.vmstat" @ 1 {
        r      : U64 [Free] "processes in the run queue",
        b      : U64 [Free] "processes blocked waiting for I/O",
        swpd   : U64 [Free] "swap used (in the display unit)",
        free   : U64 [Free] "free memory (in the display unit)",
        buff   : U64 [Free] "buffered memory, or inactive memory under -a (display unit)",
        cache  : U64 [Free] "cached memory, or active memory under -a (display unit)",
        inact  : U64 [Free] "inactive memory (display unit, -a)",
        active : U64 [Free] "active memory (display unit, -a)",
        si     : U64 [Free] "swapped in from disk per second (KiB/s)",
        so     : U64 [Free] "swapped out to disk per second (KiB/s)",
        bi     : U64 [Free] "blocks received from a block device per second",
        bo     : U64 [Free] "blocks sent to a block device per second",
        r#in   : U64 [Free] "interrupts per second",
        cs     : U64 [Free] "context switches per second",
        us     : U64 [Free] "CPU time running user code (percent)",
        sy     : U64 [Free] "CPU time running system code (percent)",
        id     : U64 [Free] "CPU time idle (percent)",
        wa     : U64 [Free] "CPU time waiting for I/O (percent)",
        st     : U64 [Free] "CPU time stolen by the hypervisor (percent)",
        gu     : U64 [Free] "CPU time running guest code (percent)",
        time   : Time [Free] "report time (-t, ns since the epoch, UTC)",
    }
}

/// The rows of one report: the default present set (`r` … `gu`, spec card §4.1), minus
/// `buff`/`cache` plus `inact`/`active` under `active`, plus `time` under `timestamp`.
pub fn schema(active: bool, timestamp: bool) -> Result<Arc<Schema>, PlanError> {
    let s = VMSTAT::schema();
    let mut names: Vec<&str> = Vec::new();
    for f in &s.fields {
        let n = f.path.as_ref();
        let want = match n {
            "buff" | "cache" => !active,
            "inact" | "active" => active,
            "time" => timestamp,
            _ => true,
        };
        if want {
            names.push(n);
        }
    }
    Ok(Arc::new(s.with_present(&names).map_err(PlanError::new)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_present_set_is_r_through_gu() {
        let s = schema(false, false).unwrap();
        assert_eq!(s.id.to_string(), "gvnix.vmstat@1");
        assert_eq!(
            s.present_names(),
            [
                "r", "b", "swpd", "free", "buff", "cache", "si", "so", "bi", "bo", "in", "cs",
                "us", "sy", "id", "wa", "st", "gu"
            ]
        );
    }

    #[test]
    fn active_replaces_buff_cache() {
        let s = schema(true, false).unwrap();
        assert_eq!(
            s.present_names(),
            [
                "r", "b", "swpd", "free", "inact", "active", "si", "so", "bi", "bo", "in", "cs",
                "us", "sy", "id", "wa", "st", "gu"
            ]
        );
    }

    #[test]
    fn timestamp_adds_time() {
        let s = schema(false, true).unwrap();
        assert!(s.present_names().contains(&"time"));
        let s = schema(true, true).unwrap();
        let names = s.present_names();
        assert!(names.contains(&"time") && names.contains(&"inact"));
        assert!(!names.contains(&"buff"));
    }
}
