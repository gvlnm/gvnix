//! The argument splitter (04 §8): removes the core-owned options before the applet's
//! parser runs. Reserved names match **exactly** (`--out_` with the underscore), so GNU
//! `--output` and its abbreviation `--out` stay the applet's. An applet option that takes
//! the next argument as its value keeps it (`grep -e --sql` searches for "--sql").

use gvnix_applet_api::getopt::OptTable;
use std::ffi::OsString;

/// The gvnix options of one stage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GvnixOpts {
    pub sql: Vec<String>,
    pub select: Vec<String>,
    /// `--out_<Port>[+]=<cond>` in command-line order (`+=`: a copy rule, 02 §6).
    pub out_rules: Vec<gvnix_plan::RouteCond>,
    pub err_rules: Vec<gvnix_plan::RouteCond>,
    /// `(port, uri)`.
    pub ports: Vec<(String, String)>,
    pub emit: Option<String>,
    pub input: Option<String>,
    pub profile: Option<String>,
    pub routes: Option<String>,
    pub crlf: Option<String>,
    /// `--seed N` (02 §5.2): the stage's `random()` generator.
    pub seed: Option<String>,
    /// `--schema @NAME|FILE` (02 §13.2): the decoded records' fields.
    pub schema: Option<String>,
    /// `--schema-required` (F47): an input without a schema is refused.
    pub schema_required: bool,
    /// `--store memory|spill|sqlite|auto` (F16): where the stage's sorts, groups and
    /// distincts keep their rows; `GVNIX_STORE` otherwise.
    pub store: Option<String>,
    /// `--snapshot [s:|u:]NAME` (01 M5.7): store the stage's rows under NAME too.
    pub snapshot: Option<String>,
    /// `--snapshot-force NAME` (api-0.143, owner 2026-12-09): `--snapshot` that replaces an
    /// existing NAME (`--snapshot` refuses to).
    pub snapshot_force: bool,
    /// `--diff [s:|u:]NAME`: the stage's rows become their changes since snapshot NAME.
    pub diff: Option<String>,
    /// `--diff-ignore FIELD,…` (repeatable): fields `--diff` does not compare.
    pub diff_ignore: Vec<String>,
    /// `--fail-on-change`: with `--diff`, exit 1 when any change row is written.
    pub fail_on_change: bool,
    /// `--examples[=WORD]` (api-0.140): print the applet's examples (those matching WORD)
    /// instead of running; `Some("")` is all of them.
    pub examples: Option<String>,
    /// Core only, not an option: `gvnix sql`'s query as written, and the fragment made from
    /// it (its first `--sql`), so messages quote what the user wrote.
    pub sql_query: Option<(String, String)>,
    pub dry_run: bool,
    pub stats: bool,
    pub explain: bool,
    pub allow_inline_secrets: bool,
    /// `--gvnix-NAME[=VALUE]`.
    pub gvnix: Vec<(String, Option<String>)>,
}

impl GvnixOpts {
    /// The first option this build can't act on yet, as it was spelled.
    pub fn unsupported(&self) -> Option<&'static str> {
        let checks: [(&'static str, bool); 1] = [("--crlf", self.crlf.is_some())];
        checks.into_iter().find(|(_, used)| *used).map(|(n, _)| n)
    }
}

/// Why splitting failed (exit 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitError(pub String);

impl std::fmt::Display for SplitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

const WITH_VALUE: &[&str] = &[
    "sql",
    "select",
    "port",
    "emit",
    "in",
    "profile",
    "routes",
    "crlf",
    "seed",
    "schema",
    "store",
    "snapshot",
    "snapshot-force",
    "diff",
    "diff-ignore",
];
const FLAGS: &[&str] = &[
    "dry-run",
    "stats",
    "explain",
    "allow-inline-secrets",
    "schema-required",
    "fail-on-change",
];

/// The marker after which gvnix options follow (required for `VERBATIM_ARGS` applets,
/// optional elsewhere): `echo a b --gvnix --emit jsonl`.
pub const MARKER: &str = "--gvnix";

/// Splits `args` (without argv[0]) into the applet's arguments and the gvnix options. For a
/// `verbatim` applet everything before `--gvnix` is the applet's, untouched; everything
/// after it must be gvnix options.
pub fn split_for(
    args: &[OsString],
    table: &OptTable,
    verbatim: bool,
    claimed: &[&str],
) -> Result<(Vec<OsString>, GvnixOpts), SplitError> {
    let Some(m) = args.iter().position(|a| a == MARKER) else {
        return if verbatim {
            Ok((args.to_vec(), GvnixOpts::default()))
        } else {
            split_claimed(args, table, claimed)
        };
    };
    let (mut keep, o) = if verbatim {
        (args[..m].to_vec(), GvnixOpts::default())
    } else {
        split_claimed(&args[..m], table, claimed)?
    };
    let (rest, after) = split(&args[m + 1..], &OptTable::default())?;
    if let Some(x) = rest.first() {
        return Err(SplitError(format!(
            "only gvnix options may follow '{MARKER}', got '{}'",
            x.to_string_lossy() // lint: allow(lossy) message
        )));
    }
    keep.shrink_to_fit();
    Ok((keep, merge(o, after)))
}

fn merge(mut a: GvnixOpts, b: GvnixOpts) -> GvnixOpts {
    a.sql.extend(b.sql);
    a.select.extend(b.select);
    a.out_rules.extend(b.out_rules);
    a.err_rules.extend(b.err_rules);
    a.ports.extend(b.ports);
    a.emit = b.emit.or(a.emit);
    a.input = b.input.or(a.input);
    a.profile = b.profile.or(a.profile);
    a.routes = b.routes.or(a.routes);
    a.crlf = b.crlf.or(a.crlf);
    a.seed = b.seed.or(a.seed);
    a.schema = b.schema.or(a.schema);
    a.schema_required |= b.schema_required;
    a.store = b.store.or(a.store);
    if b.snapshot.is_some() {
        a.snapshot_force = b.snapshot_force;
    }
    a.snapshot = b.snapshot.or(a.snapshot);
    a.diff = b.diff.or(a.diff);
    a.diff_ignore.extend(b.diff_ignore);
    a.fail_on_change |= b.fail_on_change;
    a.examples = b.examples.or(a.examples);
    a.dry_run |= b.dry_run;
    a.stats |= b.stats;
    a.explain |= b.explain;
    a.allow_inline_secrets |= b.allow_inline_secrets;
    a.gvnix.extend(b.gvnix);
    a
}

/// Splits `args` (without argv[0]) into the applet's arguments and the gvnix options.
pub fn split(
    args: &[OsString],
    table: &OptTable,
) -> Result<(Vec<OsString>, GvnixOpts), SplitError> {
    split_claimed(args, table, &[])
}

/// Reserved names an applet may claim (`AppletImpl::CLAIMED_OPTIONS`): the exact ones.
pub const CLAIMABLE: &[&str] = &[
    "sql",
    "select",
    "port",
    "emit",
    "in",
    "profile",
    "routes",
    "crlf",
    "seed",
    "schema",
    "schema-required",
    "store",
    "snapshot",
    "snapshot-force",
    "diff",
    "diff-ignore",
    "dry-run",
    "stats",
    "explain",
    "allow-inline-secrets",
    "fail-on-change",
    "examples",
];

/// [`split`], leaving the reserved names in `claimed` to the applet (before the marker).
pub fn split_claimed(
    args: &[OsString],
    table: &OptTable,
    claimed: &[&str],
) -> Result<(Vec<OsString>, GvnixOpts), SplitError> {
    let mut keep = Vec::with_capacity(args.len());
    let mut o = GvnixOpts::default();
    let mut i = 0;
    while i < args.len() {
        let raw = &args[i];
        i += 1;
        let Some(a) = raw.to_str() else {
            keep.push(raw.clone());
            continue;
        };
        if a == "--" {
            keep.extend(args[i - 1..].iter().cloned());
            break;
        }
        let Some(long) = a.strip_prefix("--") else {
            keep.push(raw.clone());
            if a.starts_with('-') && table.takes_next(a) && i < args.len() {
                keep.push(args[i].clone());
                i += 1;
            }
            continue;
        };
        let (name, inline) = match long.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (long, None),
        };
        if claimed.contains(&name) {
            // The applet's own option: kept with its value, as any applet option.
            keep.push(raw.clone());
            if inline.is_none() && table.takes_next(a) && i < args.len() {
                keep.push(args[i].clone());
                i += 1;
            }
            continue;
        }
        let mut value = |what: &str| -> Result<String, SplitError> {
            if let Some(v) = &inline {
                return Ok(v.clone());
            }
            match args.get(i).and_then(|v| v.to_str()) {
                Some(v) => {
                    i += 1;
                    Ok(v.to_string())
                }
                None => Err(SplitError(format!(
                    "option '--{what}' requires an argument"
                ))),
            }
        };
        if let Some(port) = name
            .strip_prefix("out_")
            .or_else(|| name.strip_prefix("err_"))
        {
            let is_out = name.starts_with("out_");
            // `--out_X+='cond'`: a copy rule (owner's decision 2026-11-14)
            let (port, copy) = match port.strip_suffix('+') {
                Some(p) => (p, true),
                None => (port, false),
            };
            if port.is_empty() || !port.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(SplitError(format!("invalid port name in '--{name}'")));
            }
            let cond = value(name)?;
            let rule = gvnix_plan::RouteCond {
                port: port.to_string(),
                cond,
                copy,
            };
            if is_out {
                o.out_rules.push(rule);
            } else {
                o.err_rules.push(rule);
            }
            continue;
        }
        if let Some(rest) = name.strip_prefix("gvnix-") {
            o.gvnix.push((rest.to_string(), inline));
            continue;
        }
        if name == "examples" {
            // `--examples` or `--examples=WORD`; never the next argument
            o.examples = Some(inline.unwrap_or_default());
            continue;
        }
        if WITH_VALUE.contains(&name) {
            let v = value(name)?;
            match name {
                "sql" => o.sql.push(v),
                "select" => o.select.push(v),
                "port" => {
                    let (p, uri) = v
                        .split_once('=')
                        .ok_or_else(|| SplitError(format!("--port expects NAME=URI, got '{v}'")))?;
                    o.ports.push((p.to_string(), uri.to_string()));
                }
                "emit" => o.emit = Some(v),
                "in" => o.input = Some(v),
                "profile" => o.profile = Some(v),
                "routes" => o.routes = Some(v),
                "seed" => o.seed = Some(v),
                "schema" => o.schema = Some(v),
                "store" => o.store = Some(v),
                "snapshot" | "snapshot-force" => {
                    o.snapshot = Some(v);
                    o.snapshot_force = name == "snapshot-force";
                }
                "diff" => o.diff = Some(v),
                "diff-ignore" => o
                    .diff_ignore
                    .extend(v.split(',').filter(|f| !f.is_empty()).map(str::to_string)),
                _ => o.crlf = Some(v),
            }
            continue;
        }
        if FLAGS.contains(&name) {
            if inline.is_some() {
                return Err(SplitError(format!(
                    "option '--{name}' doesn't allow an argument"
                )));
            }
            match name {
                "dry-run" => o.dry_run = true,
                "stats" => o.stats = true,
                "explain" => o.explain = true,
                "fail-on-change" => o.fail_on_change = true,
                "schema-required" => o.schema_required = true,
                _ => o.allow_inline_secrets = true,
            }
            continue;
        }
        keep.push(raw.clone());
        if table.takes_next(a) && i < args.len() {
            keep.push(args[i].clone());
            i += 1;
        }
    }
    Ok((keep, o))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::*;

    #[test]
    fn examples_is_exact_and_takes_only_an_inline_word() {
        let t = OptTable::default();
        let v = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        let (k, o) = split(&v(&["--examples", "x"]), &t).unwrap();
        assert_eq!((k, o.examples), (v(&["x"]), Some(String::new())));
        let (_, o) = split(&v(&["--examples=port"]), &t).unwrap();
        assert_eq!(o.examples.as_deref(), Some("port"));
        // an abbreviation stays the applet's (GNU's `od --e` is `--endian`)
        let (k, o) = split(&v(&["--exam", "--e"]), &t).unwrap();
        assert_eq!((k, o.examples), (v(&["--exam", "--e"]), None));
        let (k, o) = split(&v(&["--", "--examples"]), &t).unwrap();
        assert_eq!((k, o.examples), (v(&["--", "--examples"]), None));
    }

    fn table() -> OptTable {
        OptTable::new(
            &Command::new("t")
                .infer_long_args(true)
                .arg(
                    Arg::new("output")
                        .long("output")
                        .short('o')
                        .action(ArgAction::Set),
                )
                .arg(Arg::new("e").short('e').action(ArgAction::Set))
                .arg(Arg::new("n").short('n').action(ArgAction::SetTrue))
                .arg(Arg::new("f").num_args(0..)),
        )
    }

    fn sp(args: &[&str]) -> Result<(Vec<String>, GvnixOpts), SplitError> {
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        split(&a, &table())
            .map(|(k, o)| (k.into_iter().map(|s| s.into_string().unwrap()).collect(), o))
    }

    #[test]
    fn reserved_options_are_removed() {
        let (k, o) = sp(&[
            "-n",
            "--sql",
            "WHERE x",
            "f",
            "--sql=LIMIT 1",
            "--select",
            "a,b",
            "--emit=jsonl",
            "--port",
            "Big=file:b.txt",
            "--dry-run",
            "--gvnix-legacy",
        ])
        .unwrap();
        assert_eq!(k, vec!["-n", "f"]);
        assert_eq!(o.sql, vec!["WHERE x", "LIMIT 1"]);
        assert_eq!(o.select, vec!["a,b"]);
        assert_eq!(o.emit.as_deref(), Some("jsonl"));
        assert_eq!(o.ports, vec![("Big".into(), "file:b.txt".into())]);
        assert!(o.dry_run);
        assert_eq!(o.gvnix, vec![("legacy".into(), None)]);
        // everything here is supported since M4 (C4.1-C4.5)
        assert_eq!(o.unsupported(), None);
    }

    #[test]
    fn out_port_vs_gnu_out_abbreviation() {
        let (k, o) = sp(&[
            "--out",
            "x",
            "--out_Big=size > 1",
            "--output=y",
            "--out_Logs",
            "c",
        ])
        .unwrap();
        assert_eq!(k, vec!["--out", "x", "--output=y"]);
        let r = |p: &str, c: &str, copy| gvnix_plan::RouteCond {
            port: p.into(),
            cond: c.into(),
            copy,
        };
        assert_eq!(
            o.out_rules,
            vec![r("Big", "size > 1", false), r("Logs", "c", false)]
        );
        let (_, o) = sp(&[
            "--err_Perm=errno = \"EACCES\"",
            "--out_All+=TRUE",
            "--out_X+",
            "a",
        ])
        .unwrap();
        assert_eq!(o.err_rules, vec![r("Perm", "errno = \"EACCES\"", false)]);
        assert_eq!(o.out_rules, vec![r("All", "TRUE", true), r("X", "a", true)]);
    }

    #[test]
    fn option_values_are_not_split() {
        let (k, o) = sp(&["-e", "--sql", "-o", "--select", "-ne", "--emit"]).unwrap();
        assert_eq!(k, vec!["-e", "--sql", "-o", "--select", "-ne", "--emit"]);
        assert_eq!(o, GvnixOpts::default());
        let (k, _) = sp(&["--output", "--sql"]).unwrap();
        assert_eq!(k, vec!["--output", "--sql"]);
    }

    #[test]
    fn after_double_dash_everything_is_an_operand() {
        let (k, o) = sp(&["-n", "--", "--sql", "x"]).unwrap();
        assert_eq!(k, vec!["-n", "--", "--sql", "x"]);
        assert!(o.sql.is_empty());
    }

    fn spv(args: &[&str], verbatim: bool) -> Result<(Vec<String>, GvnixOpts), SplitError> {
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        split_for(&a, &table(), verbatim, &[])
            .map(|(k, o)| (k.into_iter().map(|s| s.into_string().unwrap()).collect(), o))
    }

    #[test]
    fn verbatim_applets_keep_everything_before_the_marker() {
        let (k, o) = spv(&["--sql", "x", "-n", "--out_X=y"], true).unwrap();
        assert_eq!(k, vec!["--sql", "x", "-n", "--out_X=y"]);
        assert_eq!(o, GvnixOpts::default());
        let (k, o) = spv(
            &["a", "--sql", "--gvnix", "--emit", "jsonl", "--sql=WHERE 1"],
            true,
        )
        .unwrap();
        assert_eq!(k, vec!["a", "--sql"]);
        assert_eq!(o.emit.as_deref(), Some("jsonl"));
        assert_eq!(o.sql, vec!["WHERE 1"]);
        assert!(
            spv(&["a", "--gvnix", "b"], true)
                .unwrap_err()
                .0
                .contains("only gvnix options")
        );
    }

    #[test]
    fn the_marker_is_optional_for_other_applets() {
        let (k, o) = spv(
            &["-n", "--sql", "A", "f", "--gvnix", "--select", "x"],
            false,
        )
        .unwrap();
        assert_eq!(k, vec!["-n", "f"]);
        assert_eq!(
            (o.sql, o.select),
            (vec!["A".to_string()], vec!["x".to_string()])
        );
        assert_eq!(spv(&["-n", "f"], false).unwrap().0, vec!["-n", "f"]);
    }

    #[test]
    fn errors() {
        assert!(
            sp(&["--sql"])
                .unwrap_err()
                .0
                .contains("requires an argument")
        );
        assert!(sp(&["--out_+=c"]).unwrap_err().0.contains("invalid port"));
        assert!(sp(&["--out_=c"]).unwrap_err().0.contains("invalid port"));
        assert!(sp(&["--port", "nope"]).unwrap_err().0.contains("NAME=URI"));
        assert!(sp(&["--stats=1"]).unwrap_err().0.contains("doesn't allow"));
    }

    /// An applet that claims `--sql` and `--in` (`CLAIMED_OPTIONS`) keeps them with their
    /// values; their gvnix meaning is used after the marker; unclaimed names stay the core's.
    #[test]
    fn claimed_names_stay_with_the_applet() {
        let t = OptTable::new(
            &Command::new("tool")
                .arg(Arg::new("sql").long("sql").action(ArgAction::Set))
                .arg(Arg::new("in").long("in").action(ArgAction::Set))
                .arg(Arg::new("f").num_args(0..)),
        );
        let a: Vec<OsString> = [
            "--sql",
            "select 1",
            "--in=x.db",
            "--emit",
            "jsonl",
            "--gvnix",
            "--sql",
            "WHERE n > 1",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        let (keep, o) = split_for(&a, &t, false, &["sql", "in"]).unwrap();
        let keep: Vec<_> = keep.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(keep, ["--sql", "select 1", "--in=x.db"]);
        assert_eq!(o.sql, ["WHERE n > 1"]);
        assert_eq!(o.emit.as_deref(), Some("jsonl"));
        assert_eq!(o.input, None);
        // Without the claim the same line is the core's.
        let (keep, o) = split_for(&a[..5], &t, false, &[]).unwrap();
        assert!(keep.is_empty());
        assert_eq!(o.sql, ["select 1"]);
        assert_eq!(o.input.as_deref(), Some("x.db"));
    }
}
