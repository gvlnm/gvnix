use gvnix_applet_api::prelude::*;

// Spec card §4: the text schema `gvnix.text@1` (`Schema::text()`), and in rows mode also
// `offset: U64` (the line's first byte offset) and `bytes: Bytes` (the raw bytes of the
// line), so `--sql "SELECT offset WHERE bytes LIKE …"` works.
//
// The rows-mode schema is its own id (`gvnix.od@1`), not `gvnix.text@1`: the core reads a
// stage described as `gvnix.text@1` as the plain text schema for its query stage
// (gvnix-runner `exec.rs`: "a text applet's output reaches the query stage as bytes, read
// as full `gvnix.text@1` rows"), which has no `offset`/`bytes` — the card's example query
// would find neither field. The field order keeps the text schema's two fields first, in
// their order, so the list is append-only within major version 1 (04 §3).
define_schema! {
    pub OD = "gvnix.od" @ 1 {
        line   : StrOrBytes [Free] "one line as od prints it, without the terminator",
        lineno : U64 [Free] "1-based number of od's output line",
        offset : U64 [Free] "the line's first byte offset, as the address column prints it",
        bytes  : Bytes [Free] "the raw input bytes the line dumps; Null for a `*` line, the final offset line",
    }
}

/// The output schema (spec card §4): the text schema with `line` present (§4.1 "always")
/// until rows are requested — then `gvnix.od@1` with §4.1's "rows requested" mask
/// (`line`, `offset`, `bytes`) plus every requested name this schema has (e.g. `lineno`).
///
/// Names a query asks for that this schema does not have are left out: the core reports
/// those (04 §2.2), never an error here.
pub fn schema(req: &Requirements) -> Result<Arc<Schema>, PlanError> {
    let Some(fields) = req.fields.as_ref() else {
        // No rows requested: the text schema, `line` the only present field (§4.1).
        return Schema::text()
            .with_present(&["line"])
            .map(Arc::new)
            .map_err(PlanError::new);
    };
    let mut names: Vec<&str> = Vec::new();
    for field in OD.fields.iter() {
        let name: &str = &field.path;
        // §4.1: rows requested → `line`, `offset`, `bytes`; plus whatever was asked for.
        if matches!(name, "line" | "offset" | "bytes") || fields.iter().any(|f| f == name) {
            names.push(name);
        }
    }
    OD.with_present(&names)
        .map(Arc::new)
        .map_err(PlanError::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(fields: Option<&[&str]>) -> Requirements {
        Requirements {
            fields: fields.map(|f| f.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        }
    }

    /// Spec card §4: the text schema until rows are requested, then `gvnix.od@1` with
    /// the text schema's two fields plus `offset` and `bytes`.
    #[test]
    fn the_schema_is_the_text_schema_until_rows_are_requested() {
        let s = schema(&req(None)).expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        assert_eq!(s.present_names(), ["line"], "§4.1: always → line");

        let s = schema(&req(Some(&["offset"]))).expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.od@1");
        let names: Vec<&str> = s.fields.iter().map(|f| -> &str { &f.path }).collect();
        assert_eq!(names, ["line", "lineno", "offset", "bytes"]);
        for f in s.fields.iter() {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        let types = [
            LogicalType::StrOrBytes,
            LogicalType::U64,
            LogicalType::U64,
            LogicalType::Bytes,
        ];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
        }
    }

    /// Spec card §4.1: `line` always; rows requested → `line`, `offset`, `bytes`, plus
    /// every requested name the schema has (in schema order).
    #[test]
    fn the_mask_is_what_the_card_says() {
        assert_eq!(
            schema(&req(None)).unwrap().present_names(),
            ["line"],
            "no rows requested"
        );
        assert_eq!(
            schema(&req(Some(&["offset", "bytes"])))
                .unwrap()
                .present_names(),
            ["line", "offset", "bytes"],
            "the card's example query"
        );
        assert_eq!(
            schema(&req(Some(&["lineno"]))).unwrap().present_names(),
            ["line", "lineno", "offset", "bytes"],
            "a requested name joins the rows-requested mask"
        );
        // A name the schema does not have is the core's to report, not a field of its own.
        assert_eq!(
            schema(&req(Some(&["nope", "line"])))
                .unwrap()
                .present_names(),
            ["line", "offset", "bytes"]
        );
        // An empty request still asks for rows.
        assert_eq!(
            schema(&req(Some(&[]))).unwrap().present_names(),
            ["line", "offset", "bytes"]
        );
    }
}
