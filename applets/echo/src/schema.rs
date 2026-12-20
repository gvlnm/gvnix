use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema, with only `line` ever
/// present (§4.1) — `echo` generates its output, it has no input lines to number.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
