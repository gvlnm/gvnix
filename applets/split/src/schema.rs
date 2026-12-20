use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the text schema `gvnix.text@1` = `{line, lineno}`.
///
/// `split` writes its pieces to files, so the only lines this stage produces are the
/// `creating file 'xaa'` diagnostics of `--verbose`, which is what spec card §4.1 says
/// activates `line`; nothing else does.
pub fn schema(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose { &["line"] } else { &[] };
    Ok(Arc::new(
        Schema::text().with_present(names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the text schema, with both fields in the list.
    #[test]
    fn the_schema_is_the_text_schema() {
        let s = schema(false).expect("s");
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(
            s.fields.iter().map(|f| f.path.as_ref()).collect::<Vec<_>>(),
            vec!["line", "lineno"]
        );
        // the mask hides fields, never the field list (02 §2.2)
        assert_eq!(schema(true).expect("s").fields.len(), 2);
    }

    /// Spec card §4.1: only `--verbose` makes a field present.
    #[test]
    fn only_verbose_activates_a_field() {
        assert_eq!(
            schema(false).expect("s").present_names().len(),
            0,
            "a sink presents no fields by default"
        );
        assert_eq!(schema(true).expect("s").present_names(), vec!["line"]);
    }
}
