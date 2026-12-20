use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema. Only `line` is ever present
/// (§4.1) — `lineno` numbers the *input* lines, and what `tsort` prints are the nodes of the
/// graph, which belong to no input line.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
