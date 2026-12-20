use gvnix_applet_api::formats::Compress;
use gvnix_applet_api::prelude::*;

// Spec card §2: the operands and the four options, all of them in scope for M6. `to` is
// gvnix-native, so the shapes of the messages are `from`'s (its reader half) rather than a
// GNU `getopt` port, and §3's out-of-scope names are listed in `--help` and refused by name.

/// What `to` prints, with no rows read and no file looked at, and exits 0 (`--help`,
/// `--version`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The formats `to` writes: `formats::ENCODERS` without `text` (spec card §2). `text` is not
/// something rows need `to` for — leaving the format out is what the core already does — so
/// it is refused with the list, like any name that is not in it.
pub const FORMATS: &[&str] = &["jsonl", "ljsonl", "csv", "tsv", "msgpack", "cbor", "bson"];

/// The formats of spec card §3 (after release 0.1), refused by name rather than folded into
/// the list, so the message says what is missing instead of what is there.
const LATER_FORMATS: &[&str] = &["arrow", "parquet"];

/// The options of spec card §3, same rule: `--batch` is the Arrow/Parquet batch size,
/// `--union` the csv/tsv answer to a schema change (§7.1).
const LATER_OPTIONS: &[&str] = &["batch", "union"];

#[derive(Clone, Debug)]
pub struct ToArgs {
    /// One of [`FORMATS`]: what the rows are serialized into.
    pub format: &'static str,
    /// `None`, or `-`: the stage's own output (spec card §2). `Some` is a file to write.
    pub file: Option<OsString>,
    /// `--compress`: never inferred from `file`'s name.
    pub compress: Compress,
    /// `--header`/`--no-header`: csv/tsv's line of field names. On unless told otherwise.
    pub header: bool,
    /// `--force`: replace an existing FILE.
    pub force: bool,
    /// Set alone: everything else is ignored, and nothing is read or written.
    pub display: Option<Display>,
}

impl ToArgs {
    fn show(d: Display) -> ToArgs {
        ToArgs {
            // No format is needed to print the help; `--help` wins before the operands are
            // looked at, as an option loop reaches it first.
            format: FORMATS[0],
            file: None,
            compress: Compress::None,
            header: true,
            force: false,
            display: Some(d),
        }
    }
}

pub fn command() -> clap::Command {
    clap::Command::new("to")
        .about("Serialize the rows of the stage input into FORMAT, to a file or standard output.")
        .override_usage("to [OPTION]... FORMAT [FILE]")
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{all-args}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(
            Arg::new("format")
                .value_name("FORMAT")
                .help("jsonl, ljsonl, csv, tsv, msgpack, cbor or bson")
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new("file")
                .value_name("FILE")
                .help("where to write it; with none, or -, standard output")
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new("compress")
                .long("compress")
                .value_name("METHOD")
                .action(ArgAction::Set)
                .default_value("none")
                .help("compress the output: zstd, gzip or none (never chosen from FILE's name)"),
        )
        // One switch, two spellings: each overrides the other, so the last one given is the
        // answer and only it survives in the matches.
        .arg(
            Arg::new("header")
                .long("header")
                .action(ArgAction::SetTrue)
                .overrides_with("no-header")
                .help("csv/tsv: write the field names as the first line (the default)"),
        )
        .arg(
            Arg::new("no-header")
                .long("no-header")
                .action(ArgAction::SetTrue)
                .overrides_with("header")
                .help("csv/tsv: no line of field names"),
        )
        .arg(
            Arg::new("force")
                .long("force")
                .action(ArgAction::SetTrue)
                .help("replace an existing FILE (without it, an existing FILE is an error)"),
        )
        // Acceptable to clap and refused by name below (§3): `num_args(0..=1)` so that
        // `--batch`, `--batch=N` and `--batch N` all reach the refusal rather than a
        // "too many values" error about a option `to` says the word for.
        .arg(
            Arg::new("batch")
                .long("batch")
                .value_name("N")
                .num_args(0..=1)
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                .help("rows per Arrow/Parquet batch (not supported yet)"),
        )
        .arg(
            Arg::new("union")
                .long("union")
                .value_name("SEP")
                .num_args(0..=1)
                .action(ArgAction::Set)
                .value_parser(value_parser!(OsString))
                .help("one csv/tsv file across a schema change (not supported yet)"),
        )
        .arg(
            Arg::new("help")
                .long("help")
                .action(ArgAction::SetTrue)
                .help("print this help and exit"),
        )
        .arg(
            Arg::new("version")
                .long("version")
                .action(ArgAction::SetTrue)
                .help("print the version and exit"),
        )
        .after_help(
            "FORMAT chooses the core's own encoder, so `… | to csv out.csv` writes what \
             `… --emit csv > out.csv` writes.\n\
             \n\
             A FILE is written to a temporary file in its own directory and renamed into \
             place once the\n\
             output is complete: an error, a cancelled pipeline or a full disk leaves \
             nothing under FILE's\n\
             name. Exit status: 0, 1 for any error (usage, a refused FILE, an unreadable \
             input), 126 for\n\
             a denied one.\n",
        )
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<ToArgs, UsageError> {
    if m.get_flag("help") {
        return Ok(ToArgs::show(Display::Help));
    }
    if m.get_flag("version") {
        return Ok(ToArgs::show(Display::Version));
    }
    // Neither has a default of its own to answer for, so a value source of the command line
    // is what says "given" — and it is the only test that suits both `--union`, a switch,
    // and `--batch N`, which takes a value.
    for name in LATER_OPTIONS {
        if m.contains_id(name)
            && m.value_source(name) == Some(clap::parser::ValueSource::CommandLine)
        {
            return Err(UsageError::unsupported(&format!("--{name}")));
        }
    }
    let Some(f) = m.get_one::<OsString>("format") else {
        return Err(UsageError::new("missing format operand".to_string()));
    };
    let f = f.to_str().unwrap_or("");
    let format = match FORMATS.iter().find(|x| **x == f) {
        Some(x) => *x,
        None if LATER_FORMATS.contains(&f) => {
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
    // `Compress::parse`'s own words: `unknown compression 'xz' (none, zstd, gzip)`.
    let compress = match Compress::parse(
        m.get_one::<String>("compress")
            .map_or("none", String::as_str),
    ) {
        Ok(c) => c,
        Err(msg) => return Err(UsageError::new(msg)),
    };
    // `--header` and `--no-header` are one switch given twice over: whichever survived the
    // other is the one that was given last, and neither being given leaves the default, a
    // header (spec card §2).
    let (header, header_flag) = match (m.get_flag("header"), m.get_flag("no-header")) {
        (true, false) => (true, Some("--header")),
        (false, true) => (false, Some("--no-header")),
        _ => (true, None),
    };
    if let Some(flag) = header_flag
        && !matches!(format, "csv" | "tsv")
    {
        return Err(UsageError::new(format!(
            "{flag} is a csv/tsv option, not a {format} one"
        )));
    }
    // `-` is standard output, like no operand at all (spec card §2); everything else is a
    // path, and a URI sink is §3's.
    let file = m
        .get_one::<OsString>("file")
        .filter(|f| f.as_os_str() != "-")
        .cloned();
    if let Some(u) = file.as_ref().and_then(|f| f.to_str())
        && u.contains("://")
    {
        return Err(UsageError::new(format!(
            "URI sink {} is not supported by gvnix yet (FILE is a path)",
            quote_arg(u)
        )));
    }
    Ok(ToArgs {
        format,
        file,
        compress,
        header,
        force: m.get_flag("force"),
        display: None,
    })
}

/// The text of `to --help` (stdout, exit 0): clap's rendering of [`command`], which is
/// written to read like a GNU `--help`.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

/// The text of `to --version`: gvnix's own (there is no upstream to name).
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::To as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<ToArgs, UsageError> {
        let mut v = vec!["to"];
        v.extend_from_slice(args);
        parse(
            &command().try_get_matches_from(v).expect("clap"),
            &ParseCtx::default(),
        )
    }

    /// Spec card §2: FORMAT is required and names one of the encoders; FILE is optional.
    #[test]
    fn format_and_file_operands() {
        let a = p(&["jsonl"]).expect("jsonl");
        assert_eq!(a.format, "jsonl");
        assert_eq!(a.file, None);
        assert_eq!(a.compress, Compress::None);
        assert!(a.header, "the default is a header line");
        assert!(!a.force);
        let a = p(&["csv", "out.csv"]).expect("csv");
        assert_eq!(a.format, "csv");
        assert_eq!(a.file, Some(OsString::from("out.csv")));
        // `-` is standard output, so it is no file at all (spec card §2)
        assert_eq!(p(&["tsv", "-"]).expect("dash").file, None);
    }

    /// A name that is not a format is a usage error naming the list; the §3 formats are
    /// refused as out of scope instead.
    #[test]
    fn an_unknown_format_lists_the_formats() {
        for (bad, want) in [
            ("yaml", "invalid format ‘yaml’ (formats: jsonl, "),
            ("text", "invalid format ‘text’ (formats: jsonl, "),
            ("JSONL", "invalid format ‘JSONL’ (formats: jsonl, "),
            ("arrow", "format 'arrow' is not supported by gvnix yet"),
            ("parquet", "format 'parquet' is not supported by gvnix yet"),
        ] {
            let e = p(&[bad]).expect_err(bad);
            assert!(e.message.starts_with(want), "{bad}: {}", e.message);
        }
        assert_eq!(
            p(&[]).expect_err("no format").message,
            "missing format operand"
        );
    }

    /// Every format of the card's list is accepted, with every compression.
    #[test]
    fn every_format_and_compression_is_accepted() {
        for f in FORMATS {
            for (flag, want) in [
                ("none", Compress::None),
                ("zstd", Compress::Zstd),
                ("gzip", Compress::Gzip),
            ] {
                let a = p(&[f, &format!("--compress={flag}")]).expect(f);
                assert_eq!(a.format, *f);
                assert_eq!(a.compress, want, "{f} --compress={flag}");
            }
            assert_eq!(p(&[f]).expect(f).compress, Compress::None, "{f}");
        }
    }

    /// A compression that is not one of the three says which three there are.
    #[test]
    fn an_unknown_compression_is_refused() {
        assert_eq!(
            p(&["jsonl", "--compress=xz"]).expect_err("xz").message,
            "unknown compression 'xz' (none, zstd, gzip)"
        );
        // `--compress` takes its value separately too
        assert_eq!(
            p(&["jsonl", "--compress", "gzip"])
                .expect("separate")
                .compress,
            Compress::Gzip
        );
    }

    /// Spec card §2: `--header`/`--no-header` are csv/tsv's; last one wins; with another
    /// format either is a usage error.
    #[test]
    fn the_header_switch() {
        assert!(p(&["csv"]).expect("csv").header);
        assert!(!p(&["csv", "--no-header"]).expect("no-header").header);
        assert!(p(&["tsv", "--header"]).expect("header").header);
        assert!(!p(&["csv", "--header", "--no-header"]).expect("both").header);
        assert!(
            p(&["csv", "--no-header", "--header"]).expect("both").header,
            "the last one wins"
        );
        for (f, flag) in [("jsonl", "--header"), ("msgpack", "--no-header")] {
            let e = p(&[f, flag]).expect_err(flag);
            assert_eq!(
                e.message,
                format!("{flag} is a csv/tsv option, not a {f} one")
            );
        }
    }

    /// Spec card §2 and §5: `--force` is an attribute of the one action, not another action.
    #[test]
    fn force_is_a_flag() {
        assert!(p(&["jsonl", "f", "--force"]).expect("force").force);
        assert!(!p(&["jsonl", "f"]).expect("no force").force);
    }

    /// Spec card §3: refused by name, with §3's options and a URI sink.
    #[test]
    fn the_out_of_scope_options_are_refused_by_name() {
        assert_eq!(
            p(&["jsonl", "--union"]).expect_err("union").message,
            "option '--union' is not supported by gvnix yet"
        );
        assert_eq!(
            p(&["jsonl", "--batch=1024"]).expect_err("batch").message,
            "option '--batch' is not supported by gvnix yet"
        );
        assert!(
            p(&["jsonl", "s3://bucket/key"])
                .expect_err("uri")
                .message
                .starts_with("URI sink ‘s3://bucket/key’ is not supported by gvnix yet")
        );
    }

    /// `--help`/`--version` are answered before the operands are looked at.
    #[test]
    fn help_and_version_need_no_format() {
        assert_eq!(p(&["--help"]).expect("help").display, Some(Display::Help));
        assert_eq!(
            p(&["--version"]).expect("version").display,
            Some(Display::Version)
        );
        assert_eq!(
            p(&["--help", "nope"]).expect("help first").display,
            Some(Display::Help)
        );
    }

    /// G11: `--help` lists every in-scope option, and in GNU's layout (usage line first).
    #[test]
    fn help_lists_the_options() {
        let h = help_text();
        assert!(h.starts_with("Usage: to [OPTION]... FORMAT [FILE]"), "{h}");
        for o in ["--compress", "--header", "--no-header", "--force"] {
            assert!(h.contains(o), "{o} missing from --help:\n{h}");
        }
        assert!(h.contains("jsonl, ljsonl, csv, tsv, msgpack, cbor or bson"));
        assert!(version_text().starts_with("to (gvnix) 0.1.0\nCopyright"));
    }
}
