//! The output schema (spec card §4). Pure: no I/O.
//!
//! Spec card §4: rows `gvnix.pwdx@1` are `{ pid: U64, cwd: Str|Bytes }`. `cwd` is
//! `StrOrBytes` because a working directory is bytes on Linux: a path that is not UTF-8 stays
//! bytes in the row (04 §7 — never a lossy conversion), and `Value::from_bytes` makes that
//! choice per row. §4.1 activates both fields always, so `schema()` is the full schema.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub PWDX = "gvnix.pwdx" @ 1 {
        pid : U64 [Free] "the process id, as the operand named it",
        cwd : StrOrBytes [Free] "the process's current working directory (bytes stay bytes)",
    }
}

/// The output schema: `gvnix.pwdx@1` with the mask of spec card §4.1 — both fields, always.
pub fn schema() -> Arc<Schema> {
    PWDX::schema()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_the_two_fields_of_the_card() {
        let s = schema();
        assert_eq!(s.id.to_string(), "gvnix.pwdx@1");
        assert_eq!(s.present_names(), ["pid", "cwd"]);
        let ty = |name: &str| {
            s.fields
                .iter()
                .find(|f| f.path.as_ref() == name)
                .map(|f| f.ty)
        };
        assert_eq!(ty("pid"), Some(LogicalType::U64));
        assert_eq!(ty("cwd"), Some(LogicalType::StrOrBytes));
    }

    #[test]
    fn a_query_naming_a_field_that_is_not_there_is_a_plan_error() {
        // §4.1 has no activation to widen: the two fields are always all present.
        assert!(schema().with_present(&["cwd", "nope"]).is_err());
        assert_eq!(
            schema().with_present(&["pid"]).unwrap().present_names(),
            ["pid"]
        );
    }
}
