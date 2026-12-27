//! `proc.pkill@1` (docs/applets/pkill.md §4), in the card's field order (append-only).
//!
//! Not `proc.process@1`: a pkill run reports what it did to one target, not what the
//! process table says about it. The four fields are the whole record, and §4.1 keeps them
//! present whatever the options are.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub PKILL = "proc.pkill" @ 1 {
        // The systems whose process table the core reads (§6); `platforms` is what
        // the routing gate (G7) and `--describe` report.
        pid:    U64 [Free] "the target" ; platforms = LINUX | MACOS | WINDOWS,
        comm:   Str [Free] "its name" ; platforms = LINUX | MACOS | WINDOWS,
        signal: Str [Free] "signal name, `0` for the check" ; platforms = LINUX | MACOS | WINDOWS,
        result: Str [Free] "sent, gone (exited or its pid reused), denied (policy or EPERM)" ; platforms = LINUX | MACOS | WINDOWS,
    }
}

/// The mask of spec card §4.1: all four, always.
pub const PRESENT: &[&str] = &["pid", "comm", "signal", "result"];

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the id, the fields in the card's order, their types, costs and
    /// platforms.
    #[test]
    fn the_schema_is_the_card_s() {
        assert_eq!(PKILL.id.to_string(), "proc.pkill@1");
        let names: Vec<&str> = PKILL.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["pid", "comm", "signal", "result"]);
        for (i, (ty, name)) in [
            (LogicalType::U64, PKILL::PID),
            (LogicalType::Str, PKILL::COMM),
            (LogicalType::Str, PKILL::SIGNAL),
            (LogicalType::Str, PKILL::RESULT),
        ]
        .into_iter()
        .enumerate()
        {
            let f = &PKILL.fields[i];
            assert_eq!(f.ty, ty, "{name}");
            // §4: every field is `Free` — the target was read for the match anyway, and the
            // signal and result are this program's own decisions.
            assert_eq!(f.cost, FieldCost::Free, "{name}");
            assert_eq!(
                f.platforms,
                PlatformSet(1 | 2 | 4),
                "{name}: Linux, macOS and Windows"
            );
            assert!(!f.doc.is_empty(), "{name} needs a doc string (G11)");
        }
    }

    #[test]
    fn all_four_are_present_and_they_are_the_only_ones() {
        let s = PKILL.with_present(PRESENT).unwrap();
        assert_eq!(s.present_names(), ["pid", "comm", "signal", "result"]);
    }
}
