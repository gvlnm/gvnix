use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::PROCESS;

/// `proc.process@1` (spec card §4) with `names` present (spec card §4.1), in schema order.
pub fn with_present(names: &[&str]) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        PROCESS::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}
