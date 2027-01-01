//! Output schema, presence mask and plan lowering (spec card §4.1–§4.3). Pure: no I/O.

use crate::args::{Format, Indicator, LsArgs, SortBy, TimeField};
use crate::schema::LS;
use gvnix_applet_api::prelude::*;

/// The time field `-l` shows and `-t` sorts by.
pub fn time_field(a: &LsArgs) -> &'static str {
    match a.time {
        TimeField::Mtime => "mtime",
        TimeField::Atime => "atime",
        TimeField::Ctime => "ctime",
        TimeField::Btime => "btime",
    }
}

/// The fields the arguments activate (spec card §4.1).
pub fn activated(a: &LsArgs) -> Vec<&'static str> {
    let mut v = vec!["name", "path", "dir"];
    if a.indicator != Indicator::None {
        v.extend(["kind", "indicator", "mode"]);
    }
    if a.format == Format::Long {
        v.extend(["kind", "mode", "mode_str", "nlink"]);
        // names, with the number as GNU's fallback when a name cannot be looked up
        if a.owner {
            if !a.numeric {
                v.push("owner");
            }
            v.push("uid");
        }
        if a.group {
            if !a.numeric {
                v.push("group");
            }
            v.push("gid");
        }
        // `blocks` for the `total` line; `major`/`minor` for device files
        v.extend(["size", "blocks", "target", "major", "minor"]);
        v.push(time_field(a));
        // `-p` shows it only when links are followed for another reason, as GNU
        if matches!(a.indicator, Indicator::Classify | Indicator::FileType)
            || (a.indicator == Indicator::Slash && a.dirs_first)
        {
            v.push("target_indicator");
        }
    }
    if a.size {
        v.push("blocks");
    }
    if a.inode {
        v.push("inode");
    }
    match a.sort {
        SortBy::Size => v.push("size"),
        SortBy::Time => v.push(time_field(a)),
        _ => {}
    }
    let mut out: Vec<&'static str> = Vec::with_capacity(v.len());
    for f in v {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// Fields that never exist on this platform are not made present.
fn here(names: Vec<&str>) -> Vec<&str> {
    let p = PlatformSet::current();
    names
        .into_iter()
        .filter(|n| {
            LS.field_id(n)
                .is_some_and(|i| LS.fields[i as usize].platforms.contains(p))
        })
        .collect()
}

/// `ls`'s sort as a plan operation: per directory (`dir`), `-S` size descending, `-t`
/// time descending, otherwise the name; `-r` reverses; `-U` none (spec card §4.2).
pub fn lowering(a: &LsArgs) -> PlanFragment {
    let key = match a.sort {
        SortBy::None => return PlanFragment::none(),
        SortBy::Size => SortKey::desc("size"),
        SortBy::Time => SortKey::desc(time_field(a)),
        SortBy::Name | SortBy::Extension | SortBy::Version => SortKey::asc("name"),
    };
    let key = if a.reverse { key.reversed() } else { key };
    PlanFragment::sort_within("dir", vec![key])
}

pub fn describe(
    a: &LsArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let present = match &req.fields {
        // what the arguments activate (the formatter renders exactly that)
        None => {
            let mut v = activated(a);
            // only the text is coloured: JSON, routes and snapshots do not get the keys
            if a.color && req.text {
                v.push("color_key");
                if a.format == Format::Long {
                    v.push("target_color_key");
                    if a.indicator == Indicator::Slash && a.colors.links_need_stat(true) {
                        v.push("target_indicator");
                    }
                }
            }
            if a.icons.is_some() && req.text {
                v.extend(["kind", "mode"]);
            }
            here(v)
        }
        // pushdown: exactly what downstream reads; names this schema lacks are the core's
        Some(fields) => here(
            fields
                .iter()
                .map(String::as_str)
                .filter(|f| LS.field_id(f).is_some())
                .collect(),
        ),
    };
    let schema = LS.with_present(&present).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(lowering(a))
        .supports(Supports {
            projection_pushdown: true,
            // A directory entry's name and path are known from `readdir`, before the
            // `stat` behind every other field: a `WHERE` term on them alone is tested
            // there, and an entry it rejects is never `stat`ed. Not with `-R`: an entry
            // the query drops may still be a directory to descend into.
            filter_pushdown: if a.recursive {
                FilterSupport::None
            } else {
                FilterSupport::Fields(&["name", "path"])
            },
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(argv: &[&str]) -> LsArgs {
        let mut v = vec!["ls"];
        v.extend_from_slice(argv);
        let m = crate::args::command().try_get_matches_from(v).unwrap();
        crate::args::parse_env(&m, &crate::args::Env::default(), &ParseCtx::default()).unwrap()
    }

    fn present(argv: &[&str], req: Option<&[&str]>) -> Vec<String> {
        let r = Requirements {
            fields: req.map(|v| v.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        };
        describe(&a(argv), &[], &r, &PlanCtx::default())
            .unwrap()
            .schema
            .present_names()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn activation_table() {
        assert_eq!(present(&[], None), ["name", "path", "dir"]);
        assert_eq!(
            present(&["-F"], None),
            ["name", "path", "dir", "kind", "mode", "indicator"]
        );
        let l = present(&["-l"], None);
        for f in [
            "kind", "mode", "mode_str", "nlink", "owner", "group", "size", "mtime", "target",
            "blocks",
        ] {
            assert!(l.contains(&f.to_string()), "{f} in {l:?}");
        }
        assert!(!l.contains(&"inode".to_string()));
        let n = present(&["-ln"], None);
        assert!(n.contains(&"uid".to_string()) && !n.contains(&"owner".to_string()));
        assert!(
            l.contains(&"uid".to_string()),
            "the fallback for an unknown name"
        );
        let g = present(&["-g"], None);
        assert!(!g.contains(&"owner".to_string()) && g.contains(&"group".to_string()));
        let o = present(&["-o"], None);
        assert!(o.contains(&"owner".to_string()) && !o.contains(&"group".to_string()));
        assert!(present(&["-lu"], None).contains(&"atime".to_string()));
        assert!(!present(&["-lu"], None).contains(&"mtime".to_string()));
        assert!(present(&["-i"], None).contains(&"inode".to_string()));
        assert!(present(&["-s"], None).contains(&"blocks".to_string()));
        assert!(present(&["-S"], None).contains(&"size".to_string()));
        assert!(present(&["-t"], None).contains(&"mtime".to_string()));
        assert!(
            present(&["-c"], None).contains(&"ctime".to_string()),
            "-c sorts by ctime"
        );
    }

    #[test]
    fn colour_keys_are_for_the_text_only() {
        let args = |argv: &[&str]| {
            let m = crate::args::command()
                .try_get_matches_from([&["ls", "--color=always"], argv].concat())
                .unwrap();
            let env = crate::args::Env {
                term: Some("xterm".into()),
                ..Default::default()
            };
            crate::args::parse_env(&m, &env, &ParseCtx::default()).unwrap()
        };
        let has = |argv: &[&str], text| {
            let r = Requirements {
                text,
                ..Default::default()
            };
            let d = describe(&args(argv), &[], &r, &PlanCtx::default()).unwrap();
            let n = d.schema.present_names();
            ["color_key", "target_color_key"].map(|k| n.contains(&k))
        };
        assert_eq!(has(&[], true), [true, false]);
        assert_eq!(has(&["-l"], true), [true, true]);
        assert_eq!(has(&["-l"], false), [false, false]);
    }

    #[test]
    fn pushdown_is_exactly_what_is_asked() {
        assert_eq!(present(&["-l"], Some(&["name", "size"])), ["name", "size"]);
        assert_eq!(present(&[], Some(&["owner"])), ["owner"]);
        assert_eq!(
            present(&[], Some(&["nope", "name"])),
            ["name"],
            "the core reports unknown names"
        );
    }

    #[test]
    fn lowering_is_a_sort_per_directory() {
        let PlanFragment::SortWithin { group, keys } = lowering(&a(&["-S"])) else {
            panic!()
        };
        assert_eq!(group, "dir");
        assert_eq!(keys, vec![SortKey::desc("size")]);
        let PlanFragment::SortWithin { keys, .. } = lowering(&a(&["-tr"])) else {
            panic!()
        };
        assert_eq!(keys, vec![SortKey::desc("mtime").reversed()]);
        assert_eq!(lowering(&a(&["-U"])), PlanFragment::None);
        let PlanFragment::SortWithin { keys, .. } = lowering(&a(&[])) else {
            panic!()
        };
        assert_eq!(keys, vec![SortKey::asc("name")]);
    }

    #[test]
    fn projection_pushdown_is_declared() {
        let d = describe(&a(&[]), &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert!(d.supports.projection_pushdown);
        assert_eq!(d.output, OutputKind::Rows);
    }

    /// Predicate pushdown: `name`/`path` are known from readdir, before the stat. Not with
    /// `-R`, where an entry the query drops may still be a directory to descend into.
    #[test]
    fn filter_pushdown_is_name_and_path_except_recursive() {
        let d = |args: &[&str]| {
            describe(&a(args), &[], &Requirements::default(), &PlanCtx::default())
                .unwrap()
                .supports
                .filter_pushdown
        };
        assert_eq!(d(&["-l"]), FilterSupport::Fields(&["name", "path"]));
        assert_eq!(d(&["-lR"]), FilterSupport::None);
    }
}
