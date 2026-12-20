use crate::upstream::wc::Show;
use gvnix_applet_api::prelude::*;

// The output schema, exactly as the spec card §4 defines it: `coreutils.wc@1`, these fields
// in this order (append-only), all of them free (they are what this stage computes, not
// something it looks up) and available on every platform.
define_schema! {
    pub WC = "coreutils.wc" @ 1 {
        file            : Path [Free] "operand (`-` for the standard input; null for the total row)",
        lines           : U64  [Free] "newline count",
        words           : U64  [Free] "word count",
        chars           : U64  [Free] "character count",
        bytes           : U64  [Free] "byte count",
        max_line_length : U64  [Free] "maximum display width",
        is_total        : Bool [Free] "true for the total row",
    }
}

/// The two fields that are part of every row: which input this row is, and whether it is a
/// total (spec card §4.1).
const ALWAYS: [&str; 2] = ["file", "is_total"];

/// The count fields the arguments ask for, in schema order.
pub fn shown(show: &Show) -> Vec<&'static str> {
    let mut v = Vec::new();
    if show.lines {
        v.push("lines");
    }
    if show.words {
        v.push("words");
    }
    if show.chars {
        v.push("chars");
    }
    if show.bytes {
        v.push("bytes");
    }
    if show.max_line_length {
        v.push("max_line_length");
    }
    v
}

/// The mask `describe()` publishes: §4.1's, narrowed by §4.3's projection.
///
/// `fields` is 04 §2.2's `req.fields`: `None` means "what your arguments make present", so
/// the mask is the flags' exactly as §4.1 says; `Some(list)` means the caller reads those,
/// which cannot add a count the flags did not select (the flags decide what is printed, and
/// a `wc -l` run has no word count to hand over — the core reports the query that asks for
/// one as a plan-time error, and `tests/golden/structured.yaml` pins its wording). What a
/// projection does remove is a count nobody downstream reads, and `run()` follows the mask
/// that comes back out of it (`compute`).
pub fn present(show: &Show, fields: Option<&[String]>) -> Vec<&'static str> {
    let mut names: Vec<&str> = ALWAYS.to_vec();
    names.extend(
        shown(show)
            .into_iter()
            .filter(|n| fields.is_none_or(|l| l.iter().any(|f| f == *n))),
    );
    names
}

/// The schema with that mask (spec card §4.1, §4.3).
pub fn schema(show: &Show, fields: Option<&[String]>) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        WC.with_present(&present(show, fields))
            .map_err(PlanError::new)?,
    ))
}

/// The counts this run computes: the flags', kept only where the output port still presents
/// them (spec card §4.3). The port carries the mask `describe()` settled on after pushdown
/// (`Output::schema()`, api-0.21), so with no projection this is `*show` and the run is the
/// flag-only run of GNU. Narrowing it is what lets `wc -l … | select lines` stay on
/// GNU's newline-counting path: `decodes()` says the bytes never have to mean anything.
pub fn compute(show: &Show, out: &Schema) -> Show {
    let kept = |id: u32, on: bool| on && out.is_present(id);
    Show {
        bytes: kept(WC::BYTES, show.bytes),
        chars: kept(WC::CHARS, show.chars),
        lines: kept(WC::LINES, show.lines),
        words: kept(WC::WORDS, show.words),
        max_line_length: kept(WC::MAX_LINE_LENGTH, show.max_line_length),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = WC.clone();
        assert_eq!(s.id.applet, "coreutils.wc");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "file",
                "lines",
                "words",
                "chars",
                "bytes",
                "max_line_length",
                "is_total"
            ]
        );
        assert_eq!(
            (
                WC::FILE,
                WC::LINES,
                WC::WORDS,
                WC::CHARS,
                WC::BYTES,
                WC::MAX_LINE_LENGTH,
                WC::IS_TOTAL
            ),
            (0, 1, 2, 3, 4, 5, 6)
        );
        let types = [
            LogicalType::Path,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::Bool,
        ];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    /// Spec card §4.1: no flag → file, lines, words, bytes, is_total.
    #[test]
    fn the_default_mask_shows_newline_word_and_byte_counts() {
        let show = Show::default().or_default();
        let s = schema(&show, None).expect("schema");
        assert_eq!(
            s.present_names(),
            ["file", "lines", "words", "bytes", "is_total"]
        );
    }

    /// Spec card §4.1: with a count flag, only the counts that flag asks for (plus
    /// `file`/`is_total`, which every row carries).
    #[test]
    fn each_flag_activates_only_its_own_field() {
        // `present_names` is in field order, which is the order the schema declares.
        for (args, want) in [
            (&["-c"][..], &["bytes", "file", "is_total"][..]),
            (&["-m"][..], &["chars", "file", "is_total"][..]),
            (&["-l"][..], &["file", "lines", "is_total"][..]),
            (&["-w"][..], &["file", "words", "is_total"][..]),
            (&["-L"][..], &["file", "is_total", "max_line_length"][..]),
            (
                &["-l", "-w"][..],
                &["file", "lines", "words", "is_total"][..],
            ),
            (
                &["-lwc"][..],
                &["file", "lines", "words", "bytes", "is_total"][..],
            ),
            (
                &["-lwmcL"][..],
                &[
                    "file",
                    "lines",
                    "words",
                    "chars",
                    "bytes",
                    "max_line_length",
                    "is_total",
                ][..],
            ),
        ] {
            let parsed =
                crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
                    .expect("parse");
            let s = schema(&parsed.show, None).expect("schema");
            let mut want: Vec<&str> = want.to_vec();
            want.sort();
            let mut got: Vec<&str> = s.present_names();
            got.sort();
            assert_eq!(got, want, "{args:?}");
        }
    }

    #[test]
    fn shown_follows_schema_order() {
        let show = Show {
            max_line_length: true,
            bytes: true,
            lines: true,
            ..Show::default()
        };
        assert_eq!(shown(&show), ["lines", "bytes", "max_line_length"]);
    }

    /// §4.3: a projection removes counts the caller does not read; it never adds one the
    /// flags did not select. Names are checked in field order, which is what
    /// `present_names` returns.
    #[test]
    fn a_projection_keeps_the_intersection_and_drops_the_rest() {
        let list = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for (args, fields, want) in [
            // `None` is §4.1's mask, unchanged (04 §2.2: "what your arguments make present")
            (
                &["-lw"][..],
                None,
                vec!["file", "lines", "words", "is_total"],
            ),
            // the default three counts, projected down to one
            (&[][..], list(&["lines"]), vec!["file", "lines", "is_total"]),
            (
                &["-lwc"][..],
                list(&["bytes", "words"]),
                vec!["file", "words", "bytes", "is_total"],
            ),
            // a count the flags did not select is not added by the caller asking for it
            (&["-l"][..], list(&["words"]), vec!["file", "is_total"]),
            (
                &["-m"][..],
                list(&["lines", "chars"]),
                vec!["file", "chars", "is_total"],
            ),
            // every row keeps its name and its total mark: they are not counts
            (
                &["-lwc"][..],
                list(&["file", "is_total", "lines"]),
                vec!["file", "lines", "is_total"],
            ),
            // a name the schema does not have is the core's to report, not ours
            (&["-l"][..], list(&["nope"]), vec!["file", "is_total"]),
            // the empty list asks for nothing beyond what every row carries
            (&["-lwmcL"][..], list(&[]), vec!["file", "is_total"]),
        ] {
            let parsed =
                crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
                    .expect("parse");
            let s = schema(&parsed.show, fields.as_deref()).expect("schema");
            assert_eq!(s.present_names(), want, "{args:?} {fields:?}");
        }
    }

    /// What `run()` counts follows the mask of the port it writes to, never the mask alone:
    /// a count the flags did not select was never being computed, and one the caller stopped
    /// reading stops being computed.
    #[test]
    fn compute_keeps_only_what_both_the_flags_and_the_mask_ask_for() {
        let all = Show {
            bytes: true,
            chars: true,
            lines: true,
            words: true,
            max_line_length: true,
        };
        let out = |names: &[&str]| WC.with_present(names).expect("present");
        // No pushdown: the mask is the flags', and every flagged count is computed.
        let flags_only = schema(&all, None).expect("schema");
        assert_eq!(compute(&all, &flags_only), all);
        // A projection to the line count alone: nothing that needs to know what the bytes
        // mean is computed (`decodes()` false is what keeps the run on the memchr path).
        let lines_only = out(&["file", "lines", "is_total"]);
        assert_eq!(
            compute(&all, &lines_only),
            Show {
                lines: true,
                ..Show::default()
            }
        );
        assert!(!compute(&all, &lines_only).decodes());
        // Bytes alone, which is the case `count_input` answers with `skip_sized`.
        let bytes_only = out(&["file", "bytes", "is_total"]);
        assert_eq!(
            compute(&all, &bytes_only),
            Show {
                bytes: true,
                ..Show::default()
            }
        );
        // A mask that kept nothing of what the flags selected: nothing is computed. The core
        // refuses such a query before the run (see the `wc-sql-select-unselected` golden).
        assert_eq!(compute(&all, &out(&["file", "is_total"])), Show::default());
    }
}
