use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::PROCESS;

/// `proc.process@1` (docs/applets/pgrep.md §4) with only `names` present (§4.1), in schema
/// order. The shared schema is api-0.82's: the matcher of `pgrep`, `pkill` and `ps` reads
/// it, so the rows are the same records everywhere.
pub fn with_present(names: &[&str]) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        PROCESS::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pid_alone_is_a_row() {
        let s = with_present(&["pid"]).unwrap();
        assert_eq!(s.id.to_string(), "proc.process@1");
        assert_eq!(s.present_names(), ["pid"]);
    }

    #[test]
    fn an_unknown_field_is_a_plan_error() {
        assert!(with_present(&["nope"]).is_err());
    }
}
