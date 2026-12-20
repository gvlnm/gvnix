use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the text schema (`gvnix.text@1 = { line, lineno }`),
/// because `shred` has **no rows of its own** — `-v` writes its progress text on stderr,
/// as GNU does, and stdout stays empty. This is what a stage with no rows of its own
/// declares (`applets/sleep/src/schema.rs` does the same), with the one difference the
/// card makes in §4.1: `line` is present always.
pub fn schema() -> Arc<Schema> {
    Schema::text()
}

/// The schema with the fields the arguments make present (spec card §4.1): `line` is
/// present **always** — no flag activates or hides it, unlike `rm`/`mkdir` where `-v`
/// switches the mask on — and no pushdown widens it (spec card §4.3 says None).
pub fn with_present() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        schema().with_present(&["line"]).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4/§4.1: the text schema with `line` present, always.
    #[test]
    fn text_schema_with_line_present() {
        let s = with_present().expect("schema");
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), ["line"], "§4.1: always → line");
        // `lineno` is in the field list but not in the mask: shred has no row numbers.
        let lineno = s.field_id("lineno").expect("the text schema has the field");
        assert!(!s.is_present(lineno), "§4.1 names only `line`");
        // the mask hides fields, never the field list
        assert_eq!(s.fields.len(), 2);
        assert_eq!(schema().id.applet, "gvnix.text");
    }
}
