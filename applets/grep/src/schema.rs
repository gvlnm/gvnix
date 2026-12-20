use crate::args::GrepArgs;
use crate::args::ListMode;
use gvnix_applet_api::prelude::*;

// The output schema, exactly the spec card's §4 table (`gvnix.grep@1`), in that order
// (field order is append-only, 04 §3), every field free (this stage computes them; it
// looks nothing up) and available on every platform (the card's Platforms row is ALL).
//
// A row is one line of output: the file the line came from, the line itself (with `-o`
// the matched part of it), and what kind of output line it is — a match, a context
// line, or a group separator: the three values §4 names for `kind`. The `-c` row shape
// is a file and its count instead.
define_schema! {
    pub GREP = "gvnix.grep" @ 1 {
        file         : Path [Free] "file the line came from (`-` for the stage input)",
        lineno       : U64  [Free] "1-based line number in the input",
        byte_offset  : U64  [Free] "byte offset of the line, or of the match with -o",
        line         : Str  [Free] "the line; with -o the matched part is in `match`",
        r#match      : Str  [Free] "the matched text (-o)",
        kind         : Str  [Free] "match | context | separator",
        count        : U64  [Free] "-c: number of selected lines for the file",
    }
}
/// The fields every match row carries (§4.1's default row), in schema order.
const ALWAYS: [&str; 3] = ["file", "line", "kind"];

/// §4.1: the mask the arguments make present, before any projection.
///
/// `-n` adds `lineno`, `-b` adds `byte_offset`, `-o` adds `match` (the card's "-o | +
/// match" row is the default row plus `match`: the `line` field stays the whole line and
/// `match` carries the part of it that matched, which is what §4 documents `byte_offset`
/// as "byte offset of line (or match with -o)"). `-c` is the other row shape: `file`,
/// `count`.
///
/// `-l`/`-L`/`-Z` print only file names, which is `file` alone: §4.1 has no row for them,
/// so this is the reading NOTES.md records. `-q` emits no row at all (its mask is what the
/// flags ask for, unused by the run).
pub fn present(a: &GrepArgs) -> Vec<&'static str> {
    // grep.c:2895-2902: `-q` overrides `-l`/`-L`, which override `-c`.
    let list = if a.quiet { ListMode::No } else { a.list };
    if a.count && !a.quiet && list == ListMode::No {
        return ["file", "count"].to_vec();
    }
    if list != ListMode::No {
        return ["file"].to_vec();
    }
    // In schema order, which is what `Schema::present_names` reports.
    let mut v: Vec<&'static str> = Vec::new();
    for name in ["file", "lineno", "byte_offset", "line", "match", "kind"] {
        if name == "lineno" && !a.line_number {
            continue;
        }
        if name == "byte_offset" && !a.byte_offset {
            continue;
        }
        if name == "match" && !a.only_matching {
            continue;
        }
        v.push(name);
    }
    debug_assert_eq!(ALWAYS.len(), 3);
    v
}

/// The schema with §4.1's mask. Spec card §4.3 asks for no pushdown (`None (it is the
/// filter)`), so `describe` publishes exactly what the arguments make present and does not
/// narrow it by `req.fields`.
pub fn schema(a: &GrepArgs) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        GREP.with_present(&present(a)).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = GREP.clone();
        assert_eq!(s.id.applet, "gvnix.grep");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "file",
                "lineno",
                "byte_offset",
                "line",
                "match",
                "kind",
                "count",
            ]
        );
        assert_eq!(
            (
                GREP::FILE,
                GREP::LINENO,
                GREP::BYTE_OFFSET,
                GREP::LINE,
                GREP::MATCH,
                GREP::KIND,
                GREP::COUNT,
            ),
            (0, 1, 2, 3, 4, 5, 6),
        );
        let types = [
            LogicalType::Path,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::Str,
            LogicalType::Str,
            LogicalType::Str,
            LogicalType::U64,
        ];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    /// §4.1, one flag at a time and combined.
    #[test]
    fn the_mask_follows_the_flags() {
        let m = |argv: &[&str]| {
            let a =
                crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
                    .expect("parse");
            present(&a)
        };
        assert_eq!(m(&["x"][..]), ["file", "line", "kind"]);
        assert_eq!(m(&["-n", "x"][..]), ["file", "lineno", "line", "kind"]);
        assert_eq!(m(&["-b", "x"][..]), ["file", "byte_offset", "line", "kind"]);
        assert_eq!(m(&["-o", "x"][..]), ["file", "line", "match", "kind"]);
        assert_eq!(
            m(&["-nbo", "x"][..]),
            ["file", "lineno", "byte_offset", "line", "match", "kind"],
        );
        assert_eq!(m(&["-c", "x"][..]), ["file", "count"]);
        assert_eq!(m(&["-l", "x"][..]), ["file"]);
        assert_eq!(m(&["-L", "x"][..]), ["file"]);
        // grep.c:2895-2902: `-q` overrides `-l`/`-L`, which override `-c`; a quiet run
        // emits no row, so its mask is the plain line row it did not print.
        assert_eq!(m(&["-q", "-c", "-l", "x"][..]), ["file", "line", "kind"]);
    }

    #[test]
    fn schema_carries_the_mask() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["-c", "x"][..]),
            &crate::args::ctx_for(&["-c", "x"][..]),
        )
        .expect("parse");
        let s = schema(&a).expect("schema");
        assert_eq!(s.present_names(), ["file", "count"]);
        assert_eq!(s.id.applet, "gvnix.grep");
    }
}
