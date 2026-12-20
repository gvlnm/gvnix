use gvnix_applet_api::prelude::*;

// Spec card §2. M4 (minimal): FORMAT and FILE operands. The other flags are listed in
// `--help` and refused until M6 (`UsageError::unsupported`).

/// The formats `from` reads in M4 (`gvnix_formats::DECODERS`).
pub const FORMATS: &[&str] = &["jsonl", "ljsonl", "csv", "tsv", "msgpack", "cbor", "bson"];
/// Named in the spec card, later: `text` and the Arrow formats.
const LATER: &[&str] = &["text", "arrow", "parquet"];
/// Flags of the full card (M6).
// `--schema @NAME` is the core's (02 §13.2, api-0.36): it is not one of from's own flags.
const M6_FLAGS: &[&str] = &[
    "infer",
    "delimiter",
    "header",
    "no-header",
    "flatten",
    "on-error",
];

#[derive(Clone, Debug)]
pub struct FromArgs {
    /// One of [`FORMATS`].
    pub format: &'static str,
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    clap::Command::new("from")
        .about("Read records in a structured format; --sql, --select, --emit and --out_* see their fields.")
        .infer_long_args(true)
        .arg(
            Arg::new("format")
                .value_name("FORMAT")
                .help("jsonl, ljsonl, csv, tsv, msgpack, cbor or bson")
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new("operands")
                .value_name("FILE")
                .num_args(0..)
                .help("files to read; none or - reads standard input")
                .value_parser(value_parser!(OsString)),
        )
        .arg(Arg::new("infer").long("infer").value_name("N").help("infer types from the first N records (not supported yet)"))
        .arg(Arg::new("delimiter").long("delimiter").value_name("C").help("csv/tsv delimiter (not supported yet)"))
        .arg(Arg::new("header").long("header").action(ArgAction::SetTrue).help("csv/tsv: the first line is a header (not supported yet)"))
        .arg(Arg::new("no-header").long("no-header").action(ArgAction::SetTrue).help("csv/tsv: no header line (not supported yet)"))
        .arg(
            Arg::new("flatten")
                .long("flatten")
                .value_name("SEP")
                .num_args(0..=1)
                .require_equals(true)
                .help("flatten nested objects into dotted fields (not supported yet)"),
        )
        .arg(Arg::new("on-error").long("on-error").value_name("fail|skip|port").help("bad records (not supported yet; bad input stops with exit 1)"))
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<FromArgs, UsageError> {
    for f in M6_FLAGS {
        let given = match m.try_get_one::<bool>(f) {
            Ok(Some(b)) => *b,
            _ => {
                m.contains_id(f)
                    && m.value_source(f) == Some(clap::parser::ValueSource::CommandLine)
            }
        };
        if given {
            return Err(UsageError::unsupported(&format!("--{f}")));
        }
    }
    let Some(f) = m.get_one::<OsString>("format") else {
        return Err(UsageError::new("missing format operand".to_string()));
    };
    let f = f.to_str().unwrap_or("");
    let format = match FORMATS.iter().find(|x| **x == f) {
        Some(x) => *x,
        None if LATER.contains(&f) => {
            return Err(UsageError::new(format!(
                "format '{f}' is not supported by gvnix yet"
            )));
        }
        None => {
            return Err(UsageError::new(format!(
                "invalid format {} (formats: {})",
                quote_arg(f),
                FORMATS.join(", ")
            )));
        }
    };
    Ok(FromArgs {
        format,
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<FromArgs, UsageError> {
        let mut v = vec!["from"];
        v.extend_from_slice(args);
        parse(
            &command().try_get_matches_from(v).expect("clap"),
            &ParseCtx::default(),
        )
    }

    #[test]
    fn formats_and_operands() {
        let a = p(&["jsonl", "a.jsonl", "b.jsonl"]).unwrap();
        assert_eq!(a.format, "jsonl");
        assert_eq!(
            a.operands,
            [OsString::from("a.jsonl"), OsString::from("b.jsonl")]
        );
        for f in FORMATS {
            assert_eq!(p(&[f]).unwrap().format, *f);
        }
    }

    #[test]
    fn usage_errors() {
        assert_eq!(p(&[]).unwrap_err().to_string(), "missing format operand");
        assert_eq!(
            p(&["yaml"]).unwrap_err().to_string(),
            "invalid format ‘yaml’ (formats: jsonl, ljsonl, csv, tsv, msgpack, cbor, bson)"
        );
        assert_eq!(
            p(&["parquet"]).unwrap_err().to_string(),
            "format 'parquet' is not supported by gvnix yet"
        );
        for f in [
            &["--infer=5", "jsonl"][..],
            &["--header", "csv"],
            &["--flatten", "jsonl"],
            &["--on-error=skip", "jsonl"],
        ] {
            let e = p(f).unwrap_err().to_string();
            assert!(e.contains("is not supported by gvnix yet"), "{f:?}: {e}");
        }
    }
}
