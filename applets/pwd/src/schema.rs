use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema `gvnix.text@1`, with only
/// `line` ever present (§4.1) — `pwd` prints the stage's directory, one line it
/// generates itself; there is no input stream to number, so `lineno` stays absent.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
