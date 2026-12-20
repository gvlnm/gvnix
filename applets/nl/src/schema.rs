use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): the text schema, `{line, lineno}`. `nl` has no
/// fields of its own — the number it prints is part of the line it writes.
pub fn schema() -> Arc<Schema> {
    Schema::text()
}
