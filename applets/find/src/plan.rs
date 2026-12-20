//! Output schema, presence mask and pushdown (spec card §4.1–§4.3). Pure: no I/O.

use crate::expr::{Node, Test, TimeOf};
use crate::parse::{FindArgs, Stdout};
use crate::schema::FIND;
use gvnix_applet_api::prelude::*;

/// `path`, then the fields the expression's tests read (spec card §4.1).
pub fn activated(a: &FindArgs) -> Vec<&'static str> {
    let mut v = vec!["path"];
    a.expr.each(&mut |n| {
        let Node::Test(t) = n else { return };
        let f: &[&'static str] = match t {
            Test::Name(_) => &["name"],
            Test::Path(_) | Test::Regex(_) => &[],
            Test::LName(_) => &["target"],
            Test::Type(_) | Test::XType(_) => &["kind"],
            Test::Size { .. } | Test::Empty => &["size"],
            Test::Age { of, .. } | Test::Newer { of, .. } => match of {
                TimeOf::A => &["atime"],
                TimeOf::B => &["btime"],
                TimeOf::C => &["ctime"],
                TimeOf::M => &["mtime"],
            },
            Test::Used(..) => &["atime", "ctime"],
            Test::User(_) | Test::Uid(..) | Test::NoUser => &["uid"],
            Test::Group(_) | Test::Gid(..) | Test::NoGroup => &["gid"],
            Test::Perm(..) => &["mode"],
            Test::Links(..) => &["nlink"],
            Test::Inum(..) | Test::SameFile(..) => &["inode"],
            _ => &[],
        };
        for x in f {
            if !v.contains(x) {
                v.push(x);
            }
        }
    });
    v
}

/// Fields that never exist on this platform are not made present.
fn here(names: Vec<&str>) -> Vec<&str> {
    let p = PlatformSet::current();
    names
        .into_iter()
        .filter(|n| {
            FIND.field_id(n)
                .is_some_and(|i| FIND.fields[i as usize].platforms.contains(p))
        })
        .collect()
}

pub fn describe(
    a: &FindArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if !matches!(a.stdout, Stdout::Rows(_)) {
        // `-printf`, `-ls`, `-exec` (or both terminators): GNU's text, as lines
        return Ok(Described::text_source());
    }
    let present = match &req.fields {
        None => here(activated(a)),
        Some(fields) => here(
            fields
                .iter()
                .map(String::as_str)
                .filter(|f| FIND.field_id(f).is_some())
                .collect(),
        ),
    };
    let schema = FIND.with_present(&present).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .supports(Supports {
            projection_pushdown: true,
            // path, name and depth are known before any `stat`: a `WHERE` on them is tested
            // first and a rejected entry costs nothing. It never prunes the walk, and it is
            // not used when the expression does more than test and print (`-prune`,
            // `-delete`, `-fprint`…), which must still see every entry.
            filter_pushdown: if a.side_effects {
                FilterSupport::None
            } else {
                FilterSupport::Fields(&["path", "name", "depth"])
            },
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> FindArgs {
        let args: Vec<OsString> = v.iter().map(OsString::from).collect();
        crate::parse::parse(&args, &ParseCtx::default()).unwrap()
    }

    fn present(v: &[&str], req: Option<&[&str]>) -> Vec<String> {
        let r = Requirements {
            fields: req.map(|v| v.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        };
        describe(&a(v), &[], &r, &PlanCtx::default())
            .unwrap()
            .schema
            .present_names()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn activation_table() {
        assert_eq!(present(&["d"], None), ["path"]);
        assert_eq!(
            present(&["d", "-name", "x", "-size", "+1"], None),
            ["path", "name", "size"]
        );
        assert_eq!(present(&["d"], Some(&["size", "nope"])), ["size"]);
        let d = describe(
            &a(&["d", "-printf", "%p"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap();
        assert_eq!(d.schema.id, Schema::text().id);
    }

    #[test]
    fn filter_pushdown_only_without_side_effects() {
        let s = |v: &[&str]| {
            describe(&a(v), &[], &Requirements::default(), &PlanCtx::default())
                .unwrap()
                .supports
                .filter_pushdown
        };
        assert_eq!(s(&["d"]), FilterSupport::Fields(&["path", "name", "depth"]));
        assert_eq!(
            s(&["d", "-name", "x", "-prune", "-o", "-print"]),
            FilterSupport::None
        );
    }
}
