use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }`.
/// No custom fields.
pub fn schema() -> Arc<Schema> {
    Schema::text()
}

/// The same schema with the mask of §4.1 — `line`, the login user's name, and nothing
/// else. `lineno` stays absent: the name is one line, not the line of any input, and GNU
/// numbers nothing here. The mask is the same for every invocation: the command has no
/// flags that choose fields (spec card §2), and nothing is pushed down (§4.3).
pub fn printed() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        schema().with_present(&["line"]).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schema is `gvnix.text@1` with the shared field names and their order (04 §3.1).
    #[test]
    fn it_is_the_text_schema() {
        let s = schema();
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        let names: Vec<String> = s.fields.iter().map(|f| f.path.to_string()).collect();
        assert_eq!(names, ["line", "lineno"]);
    }

    /// §4.1: the mask holds `line` alone, and the field list stays whole (04 §3).
    #[test]
    fn the_printed_mask_hides_lineno() {
        let s = printed().expect("line is a field of gvnix.text");
        assert_eq!(s.present_names(), ["line"]);
        assert_eq!(s.fields.len(), 2, "the mask hides fields, never the list");
        assert_eq!(s.id, schema().id);
    }
}
