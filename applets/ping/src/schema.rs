//! `net.ping@1` (spec card §4): one row per probe plus one summary row. The stage keeps
//! only the running statistics (`bounded_memory`), so the rows are built as each probe
//! finishes, in probe order, and the summary last. All fields are always present (§4.1);
//! fields that do not apply to a row are `Value::Null` (the core's row rule: every present
//! field must be set — a probe has no `sent`, a summary has no `seq`).

use std::sync::Arc;

use gvnix_applet_api::prelude::*;

define_schema! {
    pub PING = "net.ping" @ 1 {
        kind      : Str  [Free]  "probe or summary",
        seq       : U64  [Free]  "the probe's icmp_seq (summary: none)",
        host      : Str  [Free]  "HOST as given",
        addr      : Str  [Free]  "the address pinged",
        bytes     : U64  [Free]  "reply bytes (ICMP header included: 64 for -s 56)",
        ttl       : U64  [Free]  "the reply's TTL / hop limit",
        rtt       : Dur  [Free]  "round trip (probe); average (summary)",
        status    : Str  [Free]  "ok, dup, timeout (probe); ok, loss (summary: any probe lost)",
        sent      : U64  [Free]  "packets transmitted (summary only)",
        received  : U64  [Free]  "replies received (summary only)",
        loss_pct  : F64  [Free]  "packet loss percentage (summary only)",
        rtt_min   : Dur  [Free]  "minimum round trip (summary only)",
        rtt_max   : Dur  [Free]  "maximum round trip (summary only)",
        rtt_mdev  : Dur  [Free]  "mean deviation, as iputils computes it (summary only)",
    }
}

pub fn schema() -> Arc<Schema> {
    PING.clone()
}

// Side rows (`Output::side_row`): text-only structure that is not data. The header goes
// out before the first probe, and `-O`'s `no answer yet for icmp_seq=N` line when the
// next probe goes out with the last one unanswered (review round 1, should-fixes 7-9:
// an `outstanding` status on the data schema would double a probe in SQL and is not in
// card §4's vocabulary). `--sql`/`--select` never see them; only this applet's text
// formatter renders them.
define_schema! {
    pub EVT = "net.ping.event" @ 1 {
        event : Str  [Free] "header, or outstanding",
        seq   : U64  [Free] "the probe number of an outstanding line (a header: none)",
    }
}

pub fn event_schema() -> Arc<Schema> {
    EVT.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = PING.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "kind", "seq", "host", "addr", "bytes", "ttl", "rtt", "status", "sent", "received",
                "loss_pct", "rtt_min", "rtt_max", "rtt_mdev",
            ]
        );
    }

    #[test]
    fn types_follow_the_card() {
        let t: Vec<LogicalType> = PING.fields.iter().map(|f| f.ty).collect();
        assert_eq!(
            t,
            [
                LogicalType::Str,
                LogicalType::U64,
                LogicalType::Str,
                LogicalType::Str,
                LogicalType::U64,
                LogicalType::U64,
                LogicalType::Dur,
                LogicalType::Str,
                LogicalType::U64,
                LogicalType::U64,
                LogicalType::F64,
                LogicalType::Dur,
                LogicalType::Dur,
                LogicalType::Dur,
            ]
        );
    }

    /// Spec card §4.1: all fields present.
    #[test]
    fn every_field_is_present() {
        let s = schema();
        assert!(s.present.iter().all(|p| *p));
        assert_eq!(s.present.len(), s.fields.len());
    }

    #[test]
    fn the_ids_name_the_fields() {
        assert_eq!(PING::schema().id.applet.as_ref(), "net.ping");
        assert_eq!(PING::schema().id.version.as_ref(), "1");
    }
}
