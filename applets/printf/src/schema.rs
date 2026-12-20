use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the shared text schema `gvnix.text@1`, with only
/// `line` ever present (§4.1). `printf` generates its output, so there is no input line to
/// number — `lineno` can never be present. NOTES.md records that §4.1's row says "bytes":
/// that is the `OutputKind`, which `plan::describe` sets, not a field of this schema.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        Schema::text()
            .with_present(&["line"])
            .map_err(PlanError::new)?,
    ))
}
