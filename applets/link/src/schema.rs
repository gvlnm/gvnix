//! The output schema (spec card §4): the shared text schema `gvnix.text@1`, no custom
//! fields. `link` produces no rows of its own — it prints nothing on success — so there
//! is nothing here to define beyond the core's schema.

use gvnix_applet_api::prelude::*;

/// The stage's output schema: `Schema::text()` (spec card §4).
pub fn schema() -> Arc<Schema> {
    Schema::text()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the text schema `gvnix.text@1`, fields `line` and `lineno` in that
    /// order, and nothing else.
    #[test]
    fn the_schema_is_the_text_schema() {
        let s = schema();
        assert_eq!(s.id.to_string(), "gvnix.text@1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["line", "lineno"]);
    }
}
