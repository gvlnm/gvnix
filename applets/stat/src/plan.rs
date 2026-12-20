//! Output schema, field activation and plan lowering (spec card §4.1–§4.3, §4.0). Pure: no I/O.

use crate::args::StatArgs;
use crate::schema::{STAT, STATFS};
use crate::upstream::format::{Token, generate_tokens};
use gvnix_applet_api::prelude::*;

/// The fields one directive renders from (card §4.1: `-c`/`--printf` activate "only the
/// fields its directives reference").
///
/// `// gvnix:` fresh — upstream keeps the directives next to the `std::fs::Metadata` they
/// read, and here a directive is rendered from a row, so each one needs a field list.
/// `%B` is the constant 512 (GNU's `ST_NBLOCKSIZE`, stat.c:1597) and needs none; an
/// unknown directive prints `?` (stat.c:1652) and needs none either.
pub fn fields_of(directive: u8) -> &'static [&'static str] {
    match directive {
        b'a' => &["mode"],
        b'A' => &["mode_str"],
        b'b' => &["blocks"],
        b'B' => &[],
        b'd' | b'D' => &["dev"],
        b'f' => &["mode", "kind"],
        b'F' => &["kind", "size"],
        b'g' => &["gid"],
        b'G' => &["group"],
        b'h' => &["nlink"],
        b'i' => &["inode"],
        b'm' => &["mount"],
        b'n' => &["path"],
        b'N' => &["path", "kind", "target"],
        b'o' => &["io_block"],
        b'r' | b'R' | b't' | b'T' => &["rdev"],
        b's' => &["size"],
        b'u' => &["uid"],
        b'U' => &["owner"],
        b'w' | b'W' => &["btime"],
        b'x' | b'X' => &["atime"],
        b'y' | b'Y' => &["mtime"],
        b'z' | b'Z' => &["ctime"],
        _ => &[],
    }
}

/// The fields one `-f` directive renders from (card §4.0: `-f -c`/`--printf` activates
/// only the fields its directives name).
///
/// The `-f` letters mean something else than the file mode's: there `%i %l %t %T` are the
/// file system's id, name limit and type magic/name, `%b %f %a %c %d` its counters
/// (GNU's `print_statfs`, stat.c:859-937). An unknown letter prints `?` (its `default:`)
/// and needs no field.
pub fn fields_of_fs(directive: u8) -> &'static [&'static str] {
    match directive {
        b'n' => &["path"],
        b'i' => &["fsid"],
        b'l' => &["name_max"],
        b't' => &["fs_type"],
        b'T' => &["type_name"],
        b's' => &["io_size"],
        b'S' => &["block_size"],
        b'b' => &["blocks"],
        b'f' => &["blocks_free"],
        b'a' => &["blocks_avail"],
        b'c' => &["files"],
        b'd' => &["files_free"],
        _ => &[],
    }
}

/// The fields the arguments activate (card §4.1). With no `-c`/`--printf` the card says
/// "all fields" — and the default multi-line format does choose between two variants at
/// run time (a block or character device gets the `Device type:` line), so every field has
/// to be available. In `-f` mode the same rule runs over card §4.0's fields.
pub fn activated(a: &StatArgs) -> Vec<&'static str> {
    let fs = a.file_system;
    let Some(format) = &a.format else {
        // the "default" row of §4.1, in whichever table `-f` points at
        return if fs {
            STATFS.fields.iter().map(|f| &*f.path).collect::<Vec<_>>()
        } else {
            STAT.fields.iter().map(|f| &*f.path).collect::<Vec<_>>()
        };
    };
    let fields = if fs { fields_of_fs } else { fields_of };
    // the `H`/`L` device-number modifier is file-mode only (`print_it`, stat.c:1160-1189);
    // in `-f` mode `H` is an unknown conversion and prints `?`
    let (tokens, _) = generate_tokens(format, a.use_printf, !fs, false);
    let mut out: Vec<&'static str> = Vec::new();
    for t in tokens {
        let Token::Directive { format: d, .. } = t else {
            continue;
        };
        for f in fields(d) {
            if !out.contains(f) {
                out.push(f);
            }
        }
    }
    out
}

/// Fields that never exist on this platform are not made present. The two functions are
/// the card's two tables (§4 and §4.0); which one runs is the same `-f` choice `describe`
/// makes.
fn here_file(names: impl IntoIterator<Item = impl Into<String>>) -> Vec<&'static str> {
    let p = PlatformSet::current();
    names
        .into_iter()
        .filter_map(|n| STAT.field_id(&n.into()))
        .filter(|i| STAT.fields[*i as usize].platforms.contains(p))
        .map(|i| &*STAT.fields[i as usize].path)
        .collect()
}

fn here_fs(names: impl IntoIterator<Item = impl Into<String>>) -> Vec<&'static str> {
    let p = PlatformSet::current();
    names
        .into_iter()
        .filter_map(|n| STATFS.field_id(&n.into()))
        .filter(|i| STATFS.fields[*i as usize].platforms.contains(p))
        .map(|i| &*STATFS.fields[i as usize].path)
        .collect()
}

pub fn describe(
    a: &StatArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        // `--help`/`--version`: GNU prints its own text and exits — no row (as in
        // `uname`, `cat`).
        return Ok(Described::text_source());
    }
    // Card §4 for a file, §4.0 for `-f`: two row shapes, one activation rule, one
    // lowering and one pushdown declaration.
    let fs = a.file_system;
    let present = match &req.fields {
        None => {
            if fs {
                here_fs(activated(a))
            } else {
                here_file(activated(a))
            }
        }
        Some(fields) => {
            let asked = fields.iter().map(String::as_str).collect::<Vec<_>>();
            if fs { here_fs(asked) } else { here_file(asked) }
        }
    };
    let schema = if fs { STATFS::schema() } else { STAT::schema() };
    let schema = schema.with_present(&present).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        // card §4.2
        .lowering(PlanFragment::Opaque)
        .supports(Supports {
            // card §4.3: projection only
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::StatArgs;

    fn a(argv: &[&str]) -> StatArgs {
        let mut v: Vec<OsString> = vec![OsString::from("stat")];
        v.extend(argv.iter().map(OsString::from));
        let m = crate::args::command()
            .try_get_matches_from(v)
            .expect("clap");
        crate::args::parse(&m, &ParseCtx::default()).expect("parse")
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

    /// Card §4.1, row "default": every field the built-in formats can render.
    #[test]
    fn the_default_activates_all_fields() {
        let all = present(&["f"], None);
        assert_eq!(all.len(), STAT.fields.len());
        for f in [
            "path", "mode_str", "owner", "btime", "target", "rdev", "mount",
        ] {
            assert!(all.contains(&f.to_string()), "{f} in {all:?}");
        }
        assert_eq!(present(&["-t", "f"], None), all);
        assert_eq!(present(&["-L", "f"], None), all);
    }

    /// Card §4.1, row "-c/--printf": only the fields its directives reference.
    #[test]
    fn a_format_activates_only_its_directives() {
        assert_eq!(
            present(&["-c", "%n %s %a", "f"], None),
            ["path", "size", "mode"]
        );
        assert_eq!(
            present(&["-c", "%N", "f"], None),
            ["path", "kind", "target"]
        );
        assert_eq!(present(&["--printf=%u%U", "f"], None), ["uid", "owner"]);
        // %B is a constant, `%q` prints `?`: neither asks for a field
        assert_eq!(present(&["-c", "%B %q 5", "f"], None), Vec::<String>::new());
        // %f needs the type bits as well as the permission bits
        assert_eq!(present(&["-c", "%f", "f"], None), ["kind", "mode"]);
        assert_eq!(present(&["-c", "%Hd %Lr %t", "f"], None), ["dev", "rdev"]);
        assert_eq!(present(&["-c", "%m", "f"], None), ["mount"]);
        assert_eq!(present(&["-c", "%y", "f"], None), ["mtime"]);
        assert_eq!(present(&["-c", "%%", "f"], None), Vec::<String>::new());
    }

    /// Card §4.1, row "downstream needs".
    #[test]
    fn pushdown_is_exactly_what_is_asked() {
        assert_eq!(present(&["-c", "%n %s", "f"], Some(&["size"])), ["size"]);
        assert_eq!(
            present(&["f"], Some(&["name", "nope"])),
            Vec::<String>::new()
        );
        assert!(present(&["f"], Some(&["mode"])).contains(&"mode".to_string()));
    }

    #[test]
    fn projection_pushdown_is_declared_and_the_lowering_is_opaque() {
        let d = describe(
            &a(&["f"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap();
        assert!(d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
        assert_eq!(d.lowering, PlanFragment::Opaque);
        assert_eq!(d.output, OutputKind::Rows);
        assert_eq!(d.schema.id.to_string(), "coreutils.stat@1");
    }

    /// Card §4.0: `-f` is a row stage too, of its own schema.
    #[test]
    fn file_system_mode_is_rows_of_the_fs_schema() {
        let d = describe(
            &a(&["-f", "f"]),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .unwrap();
        assert_eq!(d.output, OutputKind::Rows);
        assert_eq!(d.schema.id.to_string(), "coreutils.stat.fs@1");
        assert_eq!(d.lowering, PlanFragment::Opaque);
        assert!(d.supports.projection_pushdown);
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
        // §4.1's "default" row, over §4.0: the built-in `-f` formats can render every
        // field, so all of them are present
        assert_eq!(
            present(&["-f", "f"], None),
            STATFS
                .fields
                .iter()
                .map(|f| (*f.path).to_string())
                .collect::<Vec<String>>()
        );
        assert_eq!(
            present(&["-f", "-t", "f"], None),
            present(&["-f", "f"], None)
        );
    }

    /// Card §4.0's last line: `-f -c`/`--printf` activates only the fields its directives
    /// name. The same letters mean different fields in the two modes.
    #[test]
    fn an_fs_format_activates_only_its_directives() {
        assert_eq!(
            present(&["-f", "-c", "%n %T", "/"], None),
            ["path", "type_name"]
        );
        // GNU's `fmt_terse_fs` field list, in the order the directives appear
        assert_eq!(
            present(&["-f", "-c", "%i %l %t %s %S %b %f %a %c %d", "/"], None),
            [
                "fsid",
                "name_max",
                "fs_type",
                "io_size",
                "block_size",
                "blocks",
                "blocks_free",
                "blocks_avail",
                "files",
                "files_free",
            ]
        );
        // `%a` is a block count in `-f` mode and the permission bits in file mode
        assert_eq!(present(&["-f", "-c", "%a", "/"], None), ["blocks_avail"]);
        assert_eq!(present(&["-f", "-c", "%a", "/"], None).len(), 1);
        // a file-mode letter with no `-f` meaning prints `?` and needs no field
        assert_eq!(
            present(&["-f", "-c", "%m %N %Hd %q", "/"], None),
            Vec::<String>::new()
        );
    }

    /// Card §4.1's "downstream needs" row, in `-f` mode: the fields asked for are
    /// looked up in `coreutils.stat.fs@1`, so a file-mode name answers nothing.
    #[test]
    fn the_fs_pushdown_is_over_the_fs_fields_too() {
        assert_eq!(present(&["-f", "-c", "%n", "/"], Some(&["path"])), ["path"]);
        assert_eq!(
            present(&["-f", "-c", "%T %n", "/"], Some(&["path", "type_name"])),
            ["path", "type_name"]
        );
        assert_eq!(
            present(&["-f", "f"], Some(&["size", "mode_str"])),
            Vec::<String>::new()
        );
    }

    /// A directive with no field of its own still renders: the two tables above agree.
    #[test]
    fn every_known_directive_has_its_field() {
        for (d, want) in [
            ('n', "path"),
            ('s', "size"),
            ('b', "blocks"),
            ('o', "io_block"),
            ('d', "dev"),
            ('i', "inode"),
            ('h', "nlink"),
            ('g', "gid"),
            ('u', "uid"),
            ('U', "owner"),
            ('w', "btime"),
            ('x', "atime"),
            ('y', "mtime"),
            ('z', "ctime"),
        ] {
            assert!(fields_of(d as u8).contains(&want), "%{d} -> {want}");
        }
        // the `-f` table, card §4.0's GNU column
        for (d, want) in [
            ('n', "path"),
            ('i', "fsid"),
            ('l', "name_max"),
            ('t', "fs_type"),
            ('T', "type_name"),
            ('s', "io_size"),
            ('S', "block_size"),
            ('b', "blocks"),
            ('f', "blocks_free"),
            ('a', "blocks_avail"),
            ('c', "files"),
            ('d', "files_free"),
        ] {
            assert!(fields_of_fs(d as u8).contains(&want), "`-f` %{d} -> {want}");
            assert_eq!(
                fields_of_fs(d as u8).len(),
                1,
                "`-f` %{d} must name only {want}",
            );
        }
    }
}
