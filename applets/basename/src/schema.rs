use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema. Only `line` is ever present
/// (§4.1) — `basename` has no input stream to number, so `lineno` is never computed.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
