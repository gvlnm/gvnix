use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4): `gvnix.text@1` — `{ line, lineno }` — with no custom
/// fields, and no field present: §4.1's activation table has no row, because `to` has no
/// rows to activate a field in.
///
/// `to` declares the text schema because it has none of its own to describe: it *consumes*
/// the rows it is given, whatever schema they carry, and its answer is a file or a byte
/// stream. The schema named here is therefore never rendered (spec card §4.1, "consumes rows;
/// no row output"), and the one the rows actually have comes from the input at run time, or
/// is the text schema when the input is a plain byte stream (§7.3).
pub fn schema() -> Arc<Schema> {
    // `Schema::text()` with nothing present, the way `split`'s sink schema is declared: the
    // fields of the text schema, none of them carried by this stage's rows.
    let mut s = Schema::text().as_ref().clone();
    s.present = vec![false; s.fields.len()];
    Arc::new(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the text schema, no custom fields.
    #[test]
    fn the_declared_schema_is_the_text_one() {
        let s = schema();
        assert_eq!(s.id, Schema::text().id);
        assert_eq!(
            s.fields.iter().map(|f| f.path.as_ref()).collect::<Vec<_>>(),
            vec!["line", "lineno"]
        );
        assert_eq!(s.present_names(), Vec::<&str>::new(), "spec card §4.1");
    }
}
