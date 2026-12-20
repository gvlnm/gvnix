//! `net.socket@1` (§4) with the run's presence mask.

use gvnix_applet_api::net::SOCKET;
use gvnix_applet_api::prelude::*;

/// `net.socket@1` with `names` present, in schema order.
pub fn with_present(names: &[&str]) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        SOCKET::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}
