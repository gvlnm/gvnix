//! The output schema (spec card §4): one row per mapping of one process. `pid`,
//! `address`, `kbytes`, `mode`, `mapping` are always present; `-x` adds `rss` and
//! `dirty` (§4.1). The rows of `-d` and `-X`/`-XX` print offset, device and the smaps
//! fields the card's schema does not carry, so those formats render as text-only
//! structure (side rows, [`crate::schema::line_schema`]) and their data rows are the
//! default-format ones (NOTES.md).

use std::sync::Arc;

use gvnix_applet_api::prelude::*;

define_schema! {
    pub PMAP = "gvnix.pmap" @ 1 {
        pid     : U64  [Free]  "the process id the mapping belongs to",
        address : U64  [Free]  "the mapping's start address",
        kbytes  : U64  [Free]  "the mapping's size in KiB",
        rss     : U64  [Free]  "resident set in KiB (smaps Rss, with -x)",
        dirty   : U64  [Free]  "Shared_Dirty + Private_Dirty in KiB (with -x)",
        mode    : Str  [Free]  "the permissions, procps's five-character mode",
        mapping : Str  [Free]  "the mapping as procps renders it",
    }
}

// The text-only structure the stage's formatter renders: one pre-rendered line per
// value (the header line, the column header, the trailer, and the data lines of the
// `-d`/`-X`/`-XX` formats, which carry fields the data schema does not). Like
// `ping`'s event rows: `--sql`/`--select` never see them.
define_schema! {
    pub LINE = "gvnix.pmap.line" @ 1 {
        text : Str  [Free]  "the line, exactly as procps prints it",
    }
}

pub fn line_schema() -> Arc<Schema> {
    LINE.clone()
}

/// The data schema with the fields the arguments make present (card §4.1).
pub fn with_present(extended: bool) -> Result<Arc<Schema>, PlanError> {
    let names = if extended {
        &[
            "pid", "address", "kbytes", "rss", "dirty", "mode", "mapping",
        ][..]
    } else {
        &["pid", "address", "kbytes", "mode", "mapping"][..]
    };
    Ok(Arc::new(
        PMAP.clone().with_present(names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the fields, in the card's order.
    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = PMAP.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "pid", "address", "kbytes", "rss", "dirty", "mode", "mapping"
            ]
        );
    }

    /// Spec card §4.1: the default mask, and `-x` adding `rss` and `dirty`.
    #[test]
    fn the_present_masks() {
        let d = with_present(false).expect("s");
        assert_eq!(
            d.present_names(),
            ["pid", "address", "kbytes", "mode", "mapping"]
        );
        let x = with_present(true).expect("s");
        assert_eq!(
            x.present_names(),
            [
                "pid", "address", "kbytes", "rss", "dirty", "mode", "mapping"
            ]
        );
    }

    #[test]
    fn the_ids_name_the_schemas() {
        assert_eq!(PMAP::schema().id.applet.as_ref(), "gvnix.pmap");
        assert_eq!(PMAP::schema().id.version.as_ref(), "1");
        assert_eq!(LINE::schema().id.applet.as_ref(), "gvnix.pmap.line");
    }
}
