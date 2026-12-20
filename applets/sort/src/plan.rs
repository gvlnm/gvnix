//! Output schema, presence mask and plan lowering (spec card §4). Pure: no I/O.

use crate::args::SortArgs;
use gvnix_applet_api::prelude::*;

/// The structured input `-k NAME` keys apply to: rows of a schema other than text.
fn rows_input<'s>(input: &'s [Arc<Schema>], ctx: &PlanCtx) -> Option<&'s Arc<Schema>> {
    input
        .first()
        .filter(|s| ctx.input_rows && s.id != Schema::text().id)
}

/// The sort keys as plan keys: named fields, `-r` (global or per key) reversing them.
fn sort_keys(a: &SortArgs) -> Vec<SortKey> {
    a.keys
        .iter()
        .filter_map(|k| {
            let key = SortKey::asc(k.field.as_deref()?);
            Some(if k.reverse { key.reversed() } else { key })
        })
        .collect()
}

pub fn describe(
    a: &SortArgs,
    input: &[Arc<Schema>],
    req: &Requirements,
    ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.named_keys()
        && let Some(s) = rows_input(input, ctx)
    {
        let mut names: Vec<String> = Vec::new();
        for k in &a.keys {
            let Some(f) = &k.field else {
                return Err(PlanError::new(
                    "a field position (-k N) cannot be combined with field names on rows",
                ));
            };
            if s.field_id(f).is_none() {
                return Err(PlanError::new(format!("unknown field {}", quote_arg(f))));
            }
            names.push(f.clone());
        }
        // pass-through: what downstream reads (or what the input has), plus the keys
        let mut present: Vec<String> = match &req.fields {
            None => s.present_names().iter().map(|n| n.to_string()).collect(),
            Some(f) => f
                .iter()
                .filter(|n| s.field_id(n).is_some())
                .cloned()
                .collect(),
        };
        for n in names {
            if !present.contains(&n) {
                present.push(n);
            }
        }
        let refs: Vec<&str> = present.iter().map(String::as_str).collect();
        let schema = s.with_present(&refs).map_err(PlanError::new)?;
        return Ok(Described::rows(Arc::new(schema))
            .lowering(PlanFragment::sort(sort_keys(a)))
            .supports(Supports {
                projection_pushdown: true,
                ..Supports::default()
            })
            .build());
    }
    // Text: the whole line with no ordering option other than -r is a plain sort of
    // `line`; anything else is sort's own comparator.
    let plain = a.keys.is_empty()
        && !a.unique
        && a.check.is_none()
        && !a.merge
        && a.eol == b'\n'
        && !a.debug
        && input.first().is_none_or(|s| s.id == Schema::text().id)
        && !ctx.input_rows;
    let lowering = if plain {
        let k = SortKey::asc("line");
        PlanFragment::sort(vec![if a.reverse { k.reversed() } else { k }])
    } else {
        PlanFragment::opaque()
    };
    Ok(Described {
        schema: crate::schema::schema(),
        lowering,
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::tests::p;

    fn d(
        argv: &[&str],
        input: &[Arc<Schema>],
        rows: bool,
        req: Option<&[&str]>,
    ) -> Result<Described, PlanError> {
        let r = Requirements {
            fields: req.map(|v| v.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        };
        let ctx = PlanCtx {
            input_rows: rows,
            ..PlanCtx::default()
        };
        describe(&p(argv).unwrap(), input, &r, &ctx)
    }

    fn rows_schema() -> Arc<Schema> {
        use gvnix_applet_api::__private::{FieldCost, FieldDef, SchemaId};
        let f = |n: &'static str, t| FieldDef::new(n, t, FieldCost::Free, "x");
        Arc::new(Schema::new(
            SchemaId::new("test.rows", "1"),
            vec![f("name", LogicalType::Str), f("size", LogicalType::U64)],
        ))
    }

    #[test]
    fn text_lowering() {
        let t = [Schema::text()];
        assert_eq!(
            d(&[], &t, false, None).unwrap().lowering,
            PlanFragment::sort(vec![SortKey::asc("line")])
        );
        assert_eq!(
            d(&["-r"], &t, false, None).unwrap().lowering,
            PlanFragment::sort(vec![SortKey::asc("line").reversed()])
        );
        for f in ["-n", "-u", "-k2", "-c", "-m", "-z", "-f"] {
            assert_eq!(
                d(&[f], &t, false, None).unwrap().lowering,
                PlanFragment::Opaque,
                "{f}"
            );
        }
        let s = d(&[], &t, false, None).unwrap();
        assert_eq!(s.schema.present_names(), ["line", "lineno"]);
        assert_eq!(s.output, OutputKind::Bytes);
        assert_eq!(s.supports, Supports::default());
        // a structured producer whose rows arrive as text: sort's comparator
        assert_eq!(
            d(&[], &[rows_schema()], true, None).unwrap().lowering,
            PlanFragment::Opaque
        );
    }

    #[test]
    fn named_keys_on_rows() {
        let s = [rows_schema()];
        let x = d(&["-k", "size"], &s, true, None).unwrap();
        assert_eq!(x.lowering, PlanFragment::sort(vec![SortKey::asc("size")]));
        assert_eq!(x.output, OutputKind::Rows);
        assert!(x.supports.projection_pushdown);
        assert_eq!(x.schema.present_names(), ["name", "size"]);
        let x = d(&["-r", "-k", "size"], &s, true, Some(&["name"])).unwrap();
        assert_eq!(
            x.lowering,
            PlanFragment::sort(vec![SortKey::asc("size").reversed()])
        );
        assert_eq!(
            x.schema.present_names(),
            ["name", "size"],
            "the key is computed too"
        );
        assert!(d(&["-k", "nope"], &s, true, None).is_err());
        assert!(d(&["-k", "size", "-k2"], &s, true, None).is_err());
        // on text the name is GNU's error at run time
        assert_eq!(
            d(&["-k", "size"], &[Schema::text()], false, None)
                .unwrap()
                .lowering,
            PlanFragment::Opaque
        );
    }
}
