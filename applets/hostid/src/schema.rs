use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema. Only `line` is ever present
/// (§4.1) — `hostid` has no input stream to number, so `lineno` is never computed.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4/§4.1: the text schema with `line` present and `lineno` not present.
    #[test]
    fn text_schema_with_only_line_present() {
        let s = schema().expect("schema");
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), vec!["line"]);
        let lineno = s.field_id("lineno").expect("the text schema has a lineno");
        assert!(!s.is_present(lineno), "lineno is never computed (§4.1)");
        let line = s.field_id("line").expect("line");
        assert!(s.is_present(line));
    }
}
