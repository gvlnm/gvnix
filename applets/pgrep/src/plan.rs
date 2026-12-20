//! Output schema, presence mask and plan lowering (docs/applets/pgrep.md §4). Pure: no I/O.

use crate::args::PgrepArgs;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::PROCESS;

/// The rows are `proc.process@1`. Present are the pid and, for `-l`/`-a`, the name the text
/// prints; a `--select`/`--sql` query adds the fields it names (§4.1, projection pushdown).
///
/// The mask does not decide what is *matched*: the matcher always reads the process name,
/// and the command line with `-f` (§4.1) — it reads the snapshot from
/// [`RunCtx::processes`](gvnix_applet_api::RunCtx::processes), not the rows.
pub fn describe(
    a: &PgrepArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        // `-h`/`-V` print text and no rows.
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    let names = present_fields(a, req);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(Described::rows(crate::schema::with_present(&names)?)
        .lowering(PlanFragment::opaque())
        .supports(Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

/// The present fields, in schema order (the mask §4.1 asks for: `pid`, plus `comm` for
/// `-l` or the command line for `-a`, plus whatever a query names).
///
/// `-a` presents `comm` and `state` as well as `args`: procps' `CMDLINE` string falls back
/// to `[name]`, and to `[name] <defunct>` for a zombie, when the command line is empty
/// (`fill_cmdline_cvt` → `escape_command` with `ESC_BRACKETS | ESC_DEFUNCT`, library/
/// readproc.c:946-952, escape.c:130-157). Without them the row could not read as procps'
/// does; §4.1 lists the fields each flag *adds*, and these are part of what `-a` shows.
pub fn present_fields(a: &PgrepArgs, req: &Requirements) -> Vec<String> {
    let s = PROCESS::schema();
    let asked: Vec<String> = req.fields.iter().flatten().cloned().collect();
    s.fields
        .iter()
        .map(|f| f.path.to_string())
        .filter(|n| {
            n == "pid"
                || (a.list_name && n == "comm")
                || (a.list_full && matches!(n.as_str(), "state" | "comm" | "args"))
                || asked.iter().any(|q| q == n)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::Requirements;

    fn fields(w: &[&str], asked: &[&str]) -> Vec<String> {
        let a = crate::args::parse_words(w);
        let req = Requirements {
            fields: (!asked.is_empty()).then(|| asked.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        };
        present_fields(&a, &req)
    }

    #[test]
    fn the_default_row_is_the_pid() {
        assert_eq!(fields(&["sh"], &[]), ["pid"]);
    }

    #[test]
    fn list_name_and_list_full_add_their_field_only() {
        assert_eq!(fields(&["-l", "sh"], &[]), ["pid", "comm"]);
        // `-a`'s command line needs the name and the state for procps' `[name]` and
        // `[name] <defunct>` fallbacks (see `present_fields`)
        let full = fields(&["-a", "sh"], &[]);
        assert_eq!(
            full.iter()
                .filter(|n| **n != "state")
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["pid", "comm", "args"]
        );
        assert!(full.iter().any(|n| n == "state"));
        // `-c` changes nothing about the rows (docs/applets/pgrep.md §4.1)
        assert_eq!(fields(&["-c", "sh"], &[]), ["pid"]);
    }

    #[test]
    fn a_query_naming_exe_and_cwd_widens_the_mask_to_them() {
        // review 0.1.1, finding 1. `run` asks the process table for `exe`, `cwd` and
        // `wchan` exactly when they are present, so this mask is the whole of what decides
        // whether their link is read. The fixture's links and the rows they produce are the
        // structured goldens `pgrep-jsonl-exe` and `pgrep-jsonl-exe-cwd`.
        assert_eq!(fields(&["sleep"], &[]), ["pid"]);
        assert_eq!(
            fields(&["sleep"], &["pid", "exe", "cwd"]),
            ["pid", "exe", "cwd"]
        );
        assert_eq!(
            fields(&["-l", "sleep"], &["wchan"]),
            ["pid", "comm", "wchan"]
        );
    }

    #[test]
    fn a_query_widens_the_mask_and_the_order_stays_the_schema_s() {
        assert_eq!(
            fields(&["-l", "sh"], &["args", "user", "pid"]),
            ["pid", "user", "comm", "args"]
        );
    }

    #[test]
    fn the_described_schema_is_the_mask() {
        let a = crate::args::parse_words(&["-l", "sh"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.schema.present_names(), ["pid", "comm"]);
        assert_eq!(d.output, OutputKind::Rows);
        let a = crate::args::parse_words(&["--help"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.output, OutputKind::Bytes);
    }
}
