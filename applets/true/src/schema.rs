use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema `gvnix.text@1`, with only
/// `line` ever present (§4.1). `true` reads no input and emits rows only for `--help` and
/// `--version`; on every other run the schema is still this one, with no rows in it.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
