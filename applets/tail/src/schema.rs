use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the text schema `gvnix.text@1` with `{line, lineno}`.
/// No custom fields, and §4.1 activates both fields always.
pub fn schema() -> Arc<Schema> {
    Schema::text()
}
