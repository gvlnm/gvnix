use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the standard text schema `gvnix.text@1`, with no
/// custom fields; the field list is [`Schema::text`]'s.
pub fn with_present() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the text schema, `gvnix.text@1 = { line, lineno }`, no custom fields.
    #[test]
    fn the_schema_is_the_text_schema() {
        let s = with_present().expect("s");
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["line", "lineno"]);
    }

    /// Spec card §4.1: `line` is present always, `lineno` never. No rows are produced:
    /// the diagnostics go to stderr (the mask still has to be the table's).
    #[test]
    fn only_line_is_present() {
        assert_eq!(with_present().expect("s").present_names(), ["line"]);
        // the mask hides fields, never the field list
        assert_eq!(with_present().expect("s").fields.len(), 2);
    }
}
