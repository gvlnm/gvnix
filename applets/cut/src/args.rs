use crate::upstream::{Range, RangeErrorKind, list_items, list_to_ranges};
use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). `command()` starts from upstream `uu_app()`
// (src/uu/cut/src/cut.rs, 08 §1.1 approach 3) with these changes, each of them to follow
// the reference:
//
//   * The long options are declared in GNU 9.4 `cut.c`'s `longopts` order (cut.c:109 —
//     bytes, characters, fields, only-delimited, delimiter, output-delimiter, complement,
//     zero-terminated, help, version), because the core's usage check lists the candidates
//     of an ambiguous abbreviation in that order: `cut --c` answers "possibilities:
//     '--characters' '--complement'", `cut --o` answers "possibilities:
//     '--only-delimited' '--output-delimiter'" (measured). GNU's *help* text prints its
//     own hand-written order, which is not `longopts` order; clap follows the
//     declaration, and G11 only asks that every in-scope option be listed.
//   * Upstream's `-w`/`--whitespace-delimited`, `-F`, `-O` and `-n`/`--no-partial` are
//     dropped: GNU 9.4 has no `-w`, no `-F` and no short `-O` (`cut -F`, `cut -w`,
//     `cut -O` are "invalid option"), and its `-n` has no long name at all
//     (`cut --no-partial` is "unrecognized option") — measured, and pinned by the
//     `cut-err-upstream-only-options` / `cut-err-upstream-no-partial` /
//     `cut-err-upstream-out-short` golden cases. `-n` itself stays, as GNU's ignored
//     option.
//   * `--help`/`--version` are long-only: `cut -h` and `cut -V` are "invalid option".
//   * No `default_value("-")` on the operands: `StageIo::open_operands` reads the stage
//     input when there are none.
//
// The *values* are read back from `ctx.args` by `scan` below (08 §1.1 approach 2 for the
// option handling — the same choice `head` made). glibc hands an option the rest of its
// own token, so `-d=` is the delimiter `=`, `-d=,` is the two-character delimiter `=,`
// (which GNU refuses), and `-f=1` is the list `=1`; clap drops that `=`. Upstream fixes
// only the `-d=` spelling by rewriting the argument before parsing; taking the values from
// the argv the core handed over gets every spelling at once, and in argv order, which is
// what decides *which* of GNU's errors is printed (`-d ab -f 1 -f 2` names the delimiter,
// `-f 1 -f 2 -d ab` names the lists). The structure was already checked by the core's
// glibc model (04 §2), so `scan` never sees an unknown, ambiguous or value-less option.

/// Option ids: upstream's names (`src/uu/cut/src/cut.rs`, `mod options`) without
/// `-w`/`-F`/`-O`/`--no-partial`, plus `IGNORED_N`/`HELP`/`VERSION`.
mod options {
    pub const BYTES: &str = "bytes";
    pub const CHARACTERS: &str = "characters";
    pub const FIELDS: &str = "fields";
    pub const ONLY_DELIMITED: &str = "only-delimited";
    pub const DELIMITER: &str = "delimiter";
    pub const OUTPUT_DELIMITER: &str = "output-delimiter";
    pub const COMPLEMENT: &str = "complement";
    pub const ZERO_TERMINATED: &str = "zero-terminated";
    pub const IGNORED_N: &str = "ignored-n";
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// Which of the three lists was asked for. `-c` behaves exactly like `-b` — the reference
/// treats a character list as a byte list in every locale of the pinned image (spec card
/// §2) — but the mode is kept because the wording of a bad list hangs off it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Bytes,
    Characters,
    Fields,
}

/// The field-mode options `-d` and `-s`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldOptions {
    /// The field delimiter: always exactly one byte. `-d ''` is NUL, as in the reference.
    pub delimiter: Vec<u8>,
    pub only_delimited: bool,
}

/// An option that describes delimited *text* — a field delimiter, records that have one, a
/// separator between selected positions, a record terminator — asked for with a list of
/// field names. Kept as data so the row path can refuse it by the name it was given under
/// (`run::not_for_names`); `--complement` is deliberately not one of these, because it
/// selects fields rather than reading text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOnly {
    Delimiter,
    OnlyDelimited,
    OutputDelimiter,
    ZeroTerminated,
}

/// `-f` written as field names instead of positions — the gvnix extension (spec card §1:
/// "with structured input, `-f` also accepts field names"). Only a structured upstream can
/// answer for them, so `describe` decides; for a text input the list is a plain GNU error,
/// kept in `message`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldNames {
    pub names: Vec<String>,
    /// `--complement` with a name list: the fields *not* named. It is the set operation
    /// `-f` itself performs, and a row edge has a fixed field set to complement over, so it
    /// is honoured (`FieldNames::select`, spec card §4.1). The options that describe a
    /// *delimited text* request are refused on the row path instead — `run::not_for_names`.
    pub complement: bool,
    /// Which of the delimited-text options the arguments asked for, in the order
    /// `run::cut_projection` refuses them. `parse` is the only place that can tell `-d`
    /// from the default TAB delimiter, and the row path is the only place that can say the
    /// option does not apply: for a text input the list itself is what the reference
    /// refuses, and G5's `-d , -f input` rows keep that message.
    pub text_only: Vec<TextOnly>,
    /// What the reference prints for that list in text mode, `Try '… --help'` line
    /// included: a plan error is printed as `<applet>: <message>` with no usage hint,
    /// so the message carries it (see CONTRACT_REQUEST.md).
    pub message: String,
}

impl FieldNames {
    /// Which fields of `upstream` this list asks for, as `(name, id in that schema)`, in
    /// the order they are printed: the names as given, or — with `--complement` — the
    /// upstream's present fields that are not named, in the schema's own order. A name
    /// repeated selects that field once: a row has one column per field, whatever GNU's
    /// `-f 1,1` prints (NOTES.md).
    ///
    /// `Err(name)` is a name the upstream schema does not have (spec card §7.5); the caller
    /// words it, because `describe` answers with the plan error and `run` never expects one.
    ///
    /// One function for both halves on purpose: `describe` turns the answer into the output
    /// schema and the `project_fields` lowering, and `run::cut_projection` into the columns
    /// it copies, so the plan and the run cannot disagree about what was asked for.
    pub fn select(&self, upstream: &Schema) -> Result<Vec<(String, FieldId)>, String> {
        let mut out: Vec<(String, FieldId)> = Vec::with_capacity(self.names.len());
        for n in &self.names {
            let id = match upstream.field_id(n) {
                Some(id) => id,
                None => return Err(n.clone()),
            };
            if !out.iter().any(|(f, _)| f == n) {
                out.push((n.clone(), id));
            }
        }
        if self.complement {
            out = upstream
                .present_names()
                .into_iter()
                .filter(|f| !out.iter().any(|(n, _)| n == f))
                .filter_map(|f| upstream.field_id(f).map(|id| (f.to_string(), id)))
                .collect();
        }
        Ok(out)
    }
}

#[derive(Clone, Debug)]
pub struct CutArgs {
    pub mode: Mode,
    /// The selected positions, merged and sorted — with `--complement` already applied.
    pub ranges: Vec<Range>,
    pub field: FieldOptions,
    /// `--output-delimiter`: the bytes to print between selected fields or positions.
    /// `None` is GNU's default: the input delimiter in field mode, nothing in byte mode.
    pub out_delim: Option<Vec<u8>>,
    pub zero: bool,
    pub operands: Vec<OsString>,
    pub display: Option<Display>,
    /// Set only when the `-f` list did not parse as positions and every item is a field
    /// name; see [`FieldNames`].
    pub names: Option<FieldNames>,
}

/// `--help`/`--version`: glibc prints from inside the option loop and exits, so it wins
/// over what follows it and loses only to an error before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// A value-taking option. `short` is `None` for the ones GNU spells only as a long
/// option: `--output-delimiter` has the letter `O` in `longopts` (cut.c:109), but `O` is
/// not in its optstring — `getopt_long (argc, argv, "b:c:d:f:nsz", longopts, nullptr)`,
/// cut.c:502 — so `cut -O x` is "invalid option -- 'O'" in the reference (measured).
fn opt_value(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let mut a = Arg::new(id).long(long);
    if let Some(c) = short {
        a = a.short(c);
    }
    a = a.value_name(match id {
        options::DELIMITER => "DELIM",
        options::OUTPUT_DELIMITER => "STRING",
        _ => "LIST",
    });
    // glibc takes the next token as the value whatever it looks like: `-b -1` and
    // `-d -` are values, not operands.
    a = a.allow_hyphen_values(true);
    // Every occurrence is kept: `scan` reads the values in argv order, and the count of
    // `-b`/`-c`/`-f` is what makes the reference answer "only one list may be specified".
    a = a.action(ArgAction::Append);
    a = a.value_parser(clap::builder::ValueParser::os_string());
    a.help(help)
}

fn opt_flag(id: &'static str, short: Option<char>, long: &'static str, help: &'static str) -> Arg {
    let a = Arg::new(id).action(ArgAction::SetTrue).help(help);
    match short {
        Some(c) => a.short(c).long(long),
        None => a.long(long),
    }
}

/// A short option with no long name, as GNU's `-n` is. `cut --no-partial` (upstream's
/// long name for it) is "unrecognized option" in the reference, so it must not exist.
fn opt_short_only(id: &'static str, short: char, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .action(ArgAction::SetTrue)
        .help(help)
}

// upstream: src/uu/cut/src/cut.rs (`uu_app`), adapted as described at the top of this file.
pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("cut")
        .about(concat!(
            "Print selected parts of lines from each FILE to standard output.\n\n",
            "With no FILE, or when FILE is -, read standard input.",
        ))
        .override_usage("cut OPTION... [FILE]...")
        // GNU's layout: usage, summary, options, the range grammar.
        .help_template("{usage-heading} {usage}\n\n{about-with-newline}\n{options}\n{after-help}")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .arg(opt_value(
            BYTES,
            Some('b'),
            BYTES,
            "select only these bytes",
        ))
        .arg(opt_value(
            CHARACTERS,
            Some('c'),
            CHARACTERS,
            "select only these characters",
        ))
        .arg(opt_value(
            FIELDS,
            Some('f'),
            FIELDS,
            "select only these fields; also print any line that contains no \
             delimiter character, unless the -s option is specified",
        ))
        .arg(opt_flag(
            ONLY_DELIMITED,
            Some('s'),
            ONLY_DELIMITED,
            "do not print lines not containing delimiters",
        ))
        .arg(opt_value(
            DELIMITER,
            Some('d'),
            DELIMITER,
            "use DELIM instead of TAB for field delimiter",
        ))
        .arg(opt_value(
            OUTPUT_DELIMITER,
            None,
            OUTPUT_DELIMITER,
            "use STRING as the output delimiter (the default is the input delimiter)",
        ))
        .arg(opt_flag(
            COMPLEMENT,
            None,
            COMPLEMENT,
            "complement the set of selected bytes, characters or fields",
        ))
        .arg(opt_flag(
            ZERO_TERMINATED,
            Some('z'),
            ZERO_TERMINATED,
            "line delimiter is NUL, not newline",
        ))
        .arg(opt_short_only(IGNORED_N, 'n', "(ignored)"))
        .arg(
            Arg::new(FILE)
                .hide(true)
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString)),
        )
        .arg(opt_flag(HELP, None, HELP, "display this help and exit"))
        .arg(opt_flag(
            VERSION,
            None,
            VERSION,
            "output version information and exit",
        ))
        .after_help(concat!(
            "Use one, and only one of -b, -c or -f. Each LIST is made up of one\n",
            "range, or many ranges separated by commas. Selected input is written\n",
            "in the same order that it is read, and is written exactly once.\n",
            "Each range is one of:\n\n",
            "  N     N'th byte, character or field, counted from 1\n",
            "  N-    from N'th byte, character or field, to end of line\n",
            "  N-M   from N'th to M'th (included) byte, character or field\n",
            "  -M    from first to M'th (included) byte, character or field\n",
        ))
}

/// The text of `cut --help` (stdout, exit 0) and of `cut --version`. G11 asks that every
/// in-scope option be listed; the wording follows the reference's usage.
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    t
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Cut as gvnix_applet_api::AppletImpl>::META)
}

/// One option occurrence, as `cut.c`'s option loop sees it.
#[derive(Debug)]
struct Opt {
    /// The letter the reference's `switch` is on: `b`, `c`, `f`, `s`, `d`, `O`, `C`, `z`,
    /// `n`, `h` (help), `v` (version).
    id: u8,
    /// The value for an option that takes one, exactly as glibc would hand it over: the
    /// rest of the token for `-d,` and `-d=,`, the next token for `-d ,`.
    val: Option<Vec<u8>>,
}

/// The long options, in GNU's `longopts` order (cut.c:109), mapped to those letters. The
/// core has already resolved abbreviations and rejected the unknown and ambiguous ones the
/// way glibc does, so following this table is enough here.
const LONGS: &[(&str, u8)] = &[
    ("bytes", b'b'),
    ("characters", b'c'),
    ("fields", b'f'),
    ("only-delimited", b's'),
    ("delimiter", b'd'),
    ("output-delimiter", b'O'),
    ("complement", b'C'),
    ("zero-terminated", b'z'),
    ("help", b'h'),
    ("version", b'v'),
];

/// The letters of GNU's optstring `nbcs:d:f:z` that carry a value. `O` is reached only by
/// its long name, exactly as in the reference (its short form is not in the optstring).
const TAKES_VALUE: &[u8] = b"bcdfO";

/// Read the option occurrences out of the arguments, in argv order, the way the reference's
/// option loop does them. Fresh code (08 §1.1 approach 4) for one reason: the values must
/// survive every glibc spelling (`-d=`, `-d=,`, `-f1`, `-sb1`), and clap turns `-d=` into
/// an empty value and `-d=,` into `,`. `parse` explains the consequences.
fn scan(args: &[OsString]) -> Vec<Opt> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut only_operands = false;
    while i < args.len() {
        let tok = args[i].as_encoded_bytes();
        i += 1;
        if only_operands || tok.len() < 2 || tok[0] != b'-' {
            continue; // an operand, or a lone `-`
        }
        if tok == b"--" {
            only_operands = true;
            continue;
        }
        let (id, attached) = if let Some(long) = tok.strip_prefix(b"--") {
            let (name, attached) = match long.iter().position(|&b| b == b'=') {
                Some(k) => (&long[..k], Some(&long[k + 1..])),
                None => (long, None),
            };
            // the exact name, else the unique abbreviation the core accepted
            match LONGS
                .iter()
                .find(|(l, _)| l.as_bytes() == name)
                .or_else(|| LONGS.iter().find(|(l, _)| l.as_bytes().starts_with(name)))
            {
                Some(&(_, id)) => (id, attached),
                None => continue,
            }
        } else {
            // a cluster of short options; the first value-taking one takes the rest
            let mut k = 1;
            while k < tok.len() {
                let id = tok[k];
                k += 1;
                if !matches!(id, b'b' | b'c' | b'f' | b's' | b'd' | b'z' | b'n') {
                    // `-h`, `-V`, `-O`, `-C`, `-w`, `-F`: the core refused them as
                    // `invalid option`, so this branch is defensive only.
                    continue;
                }
                if TAKES_VALUE.contains(&id) {
                    let rest = &tok[k..];
                    let val = if rest.is_empty() {
                        next_value(args, &mut i)
                    } else {
                        rest.to_vec()
                    };
                    out.push(Opt { id, val: Some(val) });
                    break;
                }
                out.push(Opt { id, val: None });
            }
            continue;
        };
        let val = if TAKES_VALUE.contains(&id) {
            Some(match attached {
                Some(v) => v.to_vec(),
                None => next_value(args, &mut i),
            })
        } else {
            None
        };
        out.push(Opt { id, val });
    }
    out
}

/// A value given as a separate token. The core has already answered
/// `option requires an argument`, so there is one.
fn next_value(args: &[OsString], i: &mut usize) -> Vec<u8> {
    let v = args.get(*i).map(|a| a.as_encoded_bytes().to_vec());
    *i += 1;
    v.unwrap_or_default()
}

/// Whether every byte of `s` is one of the schema field names this applet may project.
/// Used only for the structured extension, and shaped so that no argument GNU accepts can
/// be read as a name list: a name starts with a letter or `_` and continues with letters,
/// digits, `_` and `.`.
///
/// Where that grammar comes from (review follow-up 1 asked for the comparison): the core
/// has no name *validator* (`is_valid_name` does not exist in `crates/`), and names are
/// resolved by exact match (`Schema::with_present`). The one place a name's shape is
/// decided is `define_schema!`, whose field paths are parsed as `syn::Ident`s separated by
/// `.` (`crates/gvnix-macros/src/lib.rs:34`); nested fields are addressed as `owner.name`
/// (`FieldDef::path`, `crates/gvnix-core/src/schema.rs:74`). So this is that grammar with
/// one difference: ASCII only — `syn` allows any XID identifier, and a schema field named
/// `café` would exist but could not be projected by name. The table test in `mod tests`
/// pins both halves.
fn is_field_name(s: &[u8]) -> bool {
    // one or more `.`-separated segments; a segment starts with a letter or `_` and
    // continues with letters, digits or `_`
    let mut seg_open = false;
    for &c in s {
        match c {
            b'.' => {
                if !seg_open {
                    return false; // a leading, doubled or trailing dot is not a path
                }
                seg_open = false;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => seg_open = true,
            b'0'..=b'9' => {
                if !seg_open {
                    return false; // a segment may not start with a digit
                }
            }
            _ => return false,
        }
    }
    seg_open
}

// upstream: src/uu/cut/src/cut.rs (`uumain`'s option handling, `get_mode_arg`,
// `get_delimiters`), adapted: the values come from `scan`, the messages are the
// reference's own words, and a delimiter that is not one byte is refused here (upstream
// asks its locale's character map, which accepts `é` in a UTF-8 locale — the reference
// does not, measured, and neither does it accept a lone 0xAD).
pub fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<CutArgs, UsageError> {
    // clap has already checked the structure of the arguments (and the core's glibc model
    // before it); the values are taken from argv by `scan` for the reasons above.
    let mut mode: Option<Mode> = None;
    let mut list: Option<Vec<u8>> = None;
    let mut delim: Option<Vec<u8>> = None;
    let mut out_delim: Option<Vec<u8>> = None;
    let mut only_delimited = false;
    let mut complement = false;
    let mut zero = false;

    for o in scan(&ctx.args) {
        match o.id {
            // glibc prints and exits where the option is reached: what came before it won.
            b'h' | b'v' => {
                return Ok(display_only(
                    if o.id == b'h' {
                        Display::Help
                    } else {
                        Display::Version
                    },
                    m,
                ));
            }
            b'b' | b'c' | b'f' => {
                if mode.is_some() {
                    return Err(UsageError::new("only one list may be specified"));
                }
                mode = Some(match o.id {
                    b'b' => Mode::Bytes,
                    b'c' => Mode::Characters,
                    _ => Mode::Fields,
                });
                list = Some(o.val.unwrap_or_default());
            }
            b'd' => {
                let v = o.val.unwrap_or_default();
                // `cut.c:519-526`: `-d ''` is the NUL byte (`delim = optarg[0]`), and
                // anything with a second character is refused
                // (`if (optarg[0] != '\0' && optarg[1] != '\0')`). One byte, then, in
                // every locale of the reference image (measured for `é` = c3 a9 and for
                // `ab`).
                if v.len() > 1 {
                    return Err(UsageError::new("the delimiter must be a single character"));
                }
                delim = Some(if v.is_empty() { vec![0] } else { v });
            }
            b'O' => {
                let v = o.val.unwrap_or_default();
                out_delim = Some(if v.is_empty() { vec![0] } else { v });
            }
            b's' => only_delimited = true,
            b'C' => complement = true,
            b'z' => zero = true,
            b'n' => {} // `(ignored)`, as the reference documents it
            _ => {}
        }
    }

    let mode = match mode {
        Some(m) => m,
        None => {
            return Err(UsageError::new(
                "you must specify a list of bytes, characters, or fields",
            ));
        }
    };
    // `cut.c`, after its option loop: an input delimiter and `-s` belong to field mode.
    // Both are checked once every option has been read, so `cut -b 1 -s -d ,` names the
    // delimiter whichever order they were given in (measured).
    if mode != Mode::Fields {
        if delim.is_some() {
            return Err(UsageError::new(
                "an input delimiter may be specified only when operating on fields",
            ));
        }
        if only_delimited {
            return Err(UsageError::new(
                "suppressing non-delimited lines makes sense\n\tonly when operating on fields",
            ));
        }
    }

    let list = list.unwrap_or_default();
    let is_field = mode == Mode::Fields;
    let ranges = match list_to_ranges(&list, complement, is_field) {
        Ok(r) => r,
        Err(e) => {
            if is_field && e.kind == RangeErrorKind::NotANumber {
                // The gvnix extension: items that are field names are a projection, but
                // only a structured upstream can say whether it has such a field. Keep
                // the names *and* the text-mode message, and let `describe` choose.
                let items: Vec<&[u8]> = list_items(&list)
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if items.iter().all(|s| is_field_name(s)) {
                    // A name list is deferred to `describe`, which is the only place that
                    // knows what the edge carries. The options that describe a delimited
                    // *text* request are refused in `run::cut_projection`, not here: in a
                    // text run this very list is what the reference refuses, and G5's nine
                    // `-d , -f input` rows keep that message. `--complement` is not one of
                    // them: it is the set operation `-f` performs, and a row edge has a
                    // fixed field set to complement over — it is carried to
                    // `FieldNames::select`, and NOTES.md has the decisions.
                    let mut text_only: Vec<TextOnly> = Vec::new();
                    if delim.is_some() {
                        text_only.push(TextOnly::Delimiter);
                    }
                    if only_delimited {
                        text_only.push(TextOnly::OnlyDelimited);
                    }
                    if out_delim.is_some() {
                        text_only.push(TextOnly::OutputDelimiter);
                    }
                    if zero {
                        text_only.push(TextOnly::ZeroTerminated);
                    }
                    return Ok(CutArgs {
                        mode,
                        ranges: Vec::new(),
                        field: FieldOptions {
                            delimiter: delim.unwrap_or_else(|| b"\t".to_vec()),
                            only_delimited,
                        },
                        out_delim,
                        zero,
                        operands: operands(m),
                        display: None,
                        names: Some(FieldNames {
                            names: items
                                .iter()
                                .map(|s| String::from_utf8_lossy(s).into_owned())
                                .collect(), // lint: allow(lossy) a field name is ASCII by construction (is_field_name)
                            complement,
                            text_only,
                            message: format!(
                                "{}\nTry 'cut --help' for more information.",
                                e.message
                            ),
                        }),
                    });
                }
            }
            return Err(UsageError::new(e.message));
        }
    };

    Ok(CutArgs {
        mode,
        ranges,
        field: FieldOptions {
            delimiter: delim.unwrap_or_else(|| b"\t".to_vec()),
            only_delimited,
        },
        out_delim,
        zero,
        operands: operands(m),
        display: None,
        names: None,
    })
}

/// `--help`/`--version`: nothing else of the arguments matters, and no list is required.
fn display_only(d: Display, m: &clap::ArgMatches) -> CutArgs {
    CutArgs {
        mode: Mode::Fields,
        ranges: Vec::new(),
        field: FieldOptions {
            delimiter: b"\t".to_vec(),
            only_delimited: false,
        },
        out_delim: None,
        zero: false,
        operands: operands(m),
        display: Some(d),
        names: None,
    }
}

/// The operands in order, `-` included: `open_operands` reads the stage input for it.
fn operands(m: &clap::ArgMatches) -> Vec<OsString> {
    m.get_many::<OsString>(options::FILE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `parse` sees: the core hands clap and `parse` the same argv, the way
    /// `registry::Adapter::parse` does (its glibc model has already accepted it).
    fn parsed(argv: &[OsString]) -> Result<CutArgs, UsageError> {
        let m = command()
            .try_get_matches_from(
                std::iter::once(OsString::from("cut")).chain(argv.iter().cloned()),
            )
            .unwrap_or_else(|e| panic!("clap should accept {argv:?}: {e}"));
        let ctx = ParseCtx {
            prog: "cut".into(),
            args: argv.to_vec(),
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    fn p(args: &[&str]) -> CutArgs {
        parsed(&os(args)).expect("parse")
    }

    /// for arguments that are not valid UTF-8
    fn p_os(args: &[&OsString]) -> CutArgs {
        parsed(&args.iter().map(|a| (*a).clone()).collect::<Vec<_>>()).expect("parse")
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn err(args: &[&str]) -> String {
        parsed(&os(args))
            .err()
            .map(|e| e.message)
            .expect("a usage error")
    }

    #[test]
    fn the_three_modes() {
        assert_eq!(p(&["-b", "1"]).mode, Mode::Bytes);
        assert_eq!(p(&["--bytes=1"]).mode, Mode::Bytes);
        assert_eq!(p(&["-c", "1"]).mode, Mode::Characters);
        assert_eq!(p(&["-f", "1"]).mode, Mode::Fields);
        assert_eq!(p(&["--fie", "1"]).mode, Mode::Fields, "abbreviations");
        assert_eq!(p(&["-f1"]).ranges, vec![Range { low: 1, high: 1 }]);
        assert_eq!(p(&["-f", "1"]).ranges, vec![Range { low: 1, high: 1 }]);
        assert_eq!(p(&["--fields=2-4"]).ranges, vec![Range { low: 2, high: 4 }]);
    }

    #[test]
    fn the_flags() {
        let a = p(&["-f1", "-s", "--complement", "-z"]);
        assert!(a.field.only_delimited);
        assert_eq!(
            a.ranges,
            vec![Range {
                low: 2,
                high: usize::MAX - 1
            }]
        );
        assert!(a.zero);
        assert_eq!(
            p(&["-f1", "-n"]).ranges,
            vec![Range { low: 1, high: 1 }],
            "-n is ignored"
        );
        assert!(p(&["-f1", "--only-del"]).field.only_delimited);
    }

    #[test]
    fn every_delimiter_spelling_the_reference_accepts() {
        // `-d` and the `=` forms: glibc hands the option the rest of its own token.
        assert_eq!(p(&["-f1", "-d", ","]).field.delimiter, vec![b',']);
        assert_eq!(p(&["-f1", "-d,"]).field.delimiter, vec![b',']);
        assert_eq!(p(&["-f1", "-d="]).field.delimiter, vec![b'=']);
        assert_eq!(p(&["-f1", "--delimiter=="]).field.delimiter, vec![b'=']);
        assert_eq!(p(&["-f1", "--delimiter=,"]).field.delimiter, vec![b',']);
        assert_eq!(p(&["-f1", "--del", ";"]).field.delimiter, vec![b';']);
        assert_eq!(p(&["-f1", "-d-"]).field.delimiter, vec![b'-']);
        assert_eq!(p(&["-f1", "-d", "-"]).field.delimiter, vec![b'-']);
        // an empty delimiter is NUL, as the reference reads it
        assert_eq!(p(&["-f1", "-d", ""]).field.delimiter, vec![0u8]);
        assert_eq!(p(&["-f1", "--delimiter="]).field.delimiter, vec![0u8]);
        // the last one wins, and a tab is the default
        assert_eq!(p(&["-f1", "-d,", "-d;"]).field.delimiter, vec![b';']);
        assert_eq!(p(&["-f1"]).field.delimiter, b"\t".to_vec());
        // `-b=1` is the list `=1`, not `1` — the reference refuses it the same way
        assert_eq!(
            &err(&["-b=1"])[..],
            "invalid byte/character position \u{2018}=1\u{2019}"
        );
    }

    #[test]
    fn an_output_delimiter_of_its_own() {
        assert_eq!(
            p(&["-f1,2", "--output-delimiter=:", "-d", ","]).out_delim,
            Some(b":".to_vec())
        );
        assert_eq!(p(&["-f1,2", "--out", "x"]).out_delim, Some(b"x".to_vec()));
        assert_eq!(
            p(&["-f1,2", "--output-delimiter="]).out_delim,
            Some(vec![0u8])
        );
        assert_eq!(
            p(&["-f1,2", "--output-delimiter=\u{ff}"]).out_delim,
            Some("\u{ff}".to_string().into_bytes())
        );
        assert_eq!(p(&["-f1"]).out_delim, None);
    }

    #[test]
    fn a_delimiter_must_be_one_byte() {
        assert_eq!(
            err(&["-f1", "-d", "ab"]),
            "the delimiter must be a single character"
        );
        assert_eq!(
            err(&["-f1", "-d=,"]),
            "the delimiter must be a single character"
        );
        assert_eq!(
            err(&["-f1", "-d", "\u{e9}"]),
            "the delimiter must be a single character"
        );
        // a byte on its own, however it looks to a UTF-8 decoder, is a delimiter; what
        // the reference refuses is *more than one byte*.
        let raw = crate::platform::os_from_bytes(&[b'-', b'd', 0xad]);
        assert_eq!(
            p_os(&[&OsString::from("-f1"), &raw]).field.delimiter,
            vec![0xad]
        );
        let raw = crate::platform::os_from_bytes(&[b'-', b'd', 0xff]);
        assert_eq!(
            p_os(&[&OsString::from("-f1"), &raw]).field.delimiter,
            vec![0xff]
        );
    }

    #[test]
    fn one_list_only() {
        for args in [
            vec!["-b1", "-b2"],
            vec!["-c1", "-c2"],
            vec!["-f1", "-f2"],
            vec!["-b1", "-c2"],
            vec!["-b1", "-f2"],
            vec!["-c1", "-f2"],
            vec!["-b1", "-c2", "-f3"],
        ] {
            assert_eq!(err(&args), "only one list may be specified", "{args:?}");
        }
    }

    #[test]
    fn a_list_is_required() {
        for args in [
            vec![],
            vec!["-n"],
            vec!["-z"],
            vec!["--complement"],
            vec!["-d", ","],
        ] {
            assert_eq!(
                err(&args),
                "you must specify a list of bytes, characters, or fields",
                "{args:?}"
            );
        }
    }

    #[test]
    fn field_only_options_outside_field_mode() {
        assert_eq!(
            err(&["-b", "1", "-d", ","]),
            "an input delimiter may be specified only when operating on fields"
        );
        assert_eq!(
            err(&["-c", "1", "-d", ","]),
            "an input delimiter may be specified only when operating on fields"
        );
        assert_eq!(
            err(&["-b", "1", "-s"]),
            "suppressing non-delimited lines makes sense\n\tonly when operating on fields"
        );
        // the delimiter is named first, whatever the order of the arguments
        assert_eq!(
            err(&["-b", "1", "-s", "-d", ","]),
            "an input delimiter may be specified only when operating on fields"
        );
        assert_eq!(
            err(&["-b", "1", "-d", ",", "-s"]),
            "an input delimiter may be specified only when operating on fields"
        );
    }

    #[test]
    fn errors_come_in_the_order_glibc_reaches_them() {
        // `-d` is validated inside the option loop, the lists after it.
        assert_eq!(
            err(&["-f", "x", "-d", "ab"]),
            "the delimiter must be a single character"
        );
        assert_eq!(
            err(&["-d", "ab", "-f", "x"]),
            "the delimiter must be a single character"
        );
        // … and the second list is refused at its own position
        assert_eq!(
            err(&["-f1", "-f2", "-d", "ab"]),
            "only one list may be specified"
        );
        assert_eq!(
            err(&["-d", "ab", "-f1", "-f2"]),
            "the delimiter must be a single character"
        );
    }

    #[test]
    fn help_and_version_end_the_option_loop() {
        assert_eq!(p(&["--help"]).display, Some(Display::Help));
        assert_eq!(p(&["--version"]).display, Some(Display::Version));
        assert_eq!(p(&["--he"]).display, Some(Display::Help));
        // after an error that came first, and not before one
        assert_eq!(
            err(&["-d", "ab", "--help"]),
            "the delimiter must be a single character"
        );
        assert_eq!(
            err(&["-f1", "-f2", "--help"]),
            "only one list may be specified"
        );
    }

    #[test]
    fn operands_are_untouched_by_the_option_replay() {
        let a = p(&["-f1", "a", "-", "--", "-z"]);
        assert_eq!(
            a.operands,
            vec![
                OsString::from("a"),
                OsString::from("-"),
                OsString::from("-z")
            ]
        );
        assert!(!a.zero, "after `--` it is an operand");
        assert_eq!(p(&["-f1"]).operands, Vec::<OsString>::new());
        // a value that looks like an option stays a value (and two bytes are two
        // characters, which the reference refuses)
        let a = p(&["-f1", "-d", "-"]);
        assert_eq!(a.field.delimiter, b"-");
        assert_eq!(
            err(&["-f1", "-d", "-x"]),
            "the delimiter must be a single character"
        );
        let a = p(&["-f", "-1"]);
        assert_eq!(a.ranges, vec![Range { low: 1, high: 1 }], "-1 is a range");
    }

    #[test]
    fn a_field_name_list_is_deferred_to_the_plan() {
        let a = p(&["-f", "name,size"]);
        let n = a.names.expect("names");
        assert_eq!(n.names, vec!["name", "size"]);
        assert_eq!(
            n.message,
            "invalid field value \u{2018}name,size\u{2019}\nTry 'cut --help' for more information.",
            "the reference names the rest of the list, not one item"
        );
        // but a value that is not a name is refused where the reference refuses it
        assert_eq!(
            err(&["-f", "7k"]),
            format!("invalid field value \u{2018}k\u{2019}")
        );
        assert_eq!(
            err(&["-f", "name,1"]),
            format!("invalid field value \u{2018}name,1\u{2019}")
        );
        assert_eq!(
            err(&["-b", "name"]),
            "invalid byte/character position \u{2018}name\u{2019}"
        );
    }

    /// A name list keeps the text-only options as data for the row path to refuse, and the
    /// list of names itself is still deferred to `describe` (`run::not_for_names` says why
    /// the refusal is not made here or in the plan).
    #[test]
    fn a_name_list_records_the_text_only_options_it_was_given() {
        use TextOnly::{Delimiter, OnlyDelimited, OutputDelimiter, ZeroTerminated};
        let cases: &[(&[&str], Vec<TextOnly>)] = &[
            (&["-f", "name"], vec![]),
            (&["-f", "name", "-d", ","], vec![Delimiter]),
            (&["-f", "name", "--delimiter=,"], vec![Delimiter]),
            (&["-f", "name", "-s"], vec![OnlyDelimited]),
            (
                &["-f", "name", "--output-delimiter=,"],
                vec![OutputDelimiter],
            ),
            (&["-f", "name", "-z"], vec![ZeroTerminated]),
            // the order of the refusals is the order `build()` declares the options, not
            // the order they were typed
            (
                &["-f", "name", "-z", "--output-delimiter=|", "-d", ",", "-s"],
                vec![Delimiter, OnlyDelimited, OutputDelimiter, ZeroTerminated],
            ),
        ];
        for (args, want) in cases {
            assert_eq!(p(args).names.expect("names").text_only, *want, "{args:?}");
        }
        // `--complement` is not one of them: it selects fields, so it reaches the plan
        let n = p(&["-f", "name", "--complement"]).names.expect("names");
        assert!(n.complement);
        assert!(n.text_only.is_empty());
        // and a numeric list is untouched by all of this: the reference takes every one of
        // them with positions
        let a = p(&[
            "-f",
            "1,2",
            "-d",
            ",",
            "-s",
            "--output-delimiter=:",
            "-z",
            "--complement",
        ]);
        assert!(a.names.is_none());
        assert_eq!(a.out_delim, Some(b":".to_vec()));
        // the reference's own order is kept for what it checks first: `-d` with a byte list
        // is still GNU's message, whatever the list says
        assert_eq!(
            err(&["-b", "1", "-d", ","]),
            "an input delimiter may be specified only when operating on fields"
        );
    }

    #[test]
    fn the_name_shape_is_a_schema_name_and_nothing_gnu_would_accept() {
        // `define_schema!` spells a field path as `syn::Ident`s joined by `.`: a leading
        // letter or `_`, then alphanumerics and `_`. Ours adds the dots (the schema
        // layer's own spelling for a nested field) and stops at ASCII.
        const NAMES: &[&str] = &[
            "name",
            "size",
            "_x",
            "X9",
            "a_b.c",
            "owner.name",
            "line",
            "lineno",
        ];
        // Every one of these is an argument GNU reads as a field list, so none of them may
        // be taken as a name: a digit first, a `-` anywhere, or a bare number.
        const NOT_NAMES: &[&str] = &[
            "",
            "2",
            "2-1",
            "1,2",
            "a-b",
            "7k",
            "-1",
            "name,1",
            "1name",
            "a b",
            "a,b",
            "9",
            ".a",
            "a.",
            "caf\u{e9}",
            "\u{e9}k",
        ];
        for n in NAMES {
            assert!(is_field_name(n.as_bytes()), "{n} should be a name");
        }
        for n in NOT_NAMES {
            assert!(!is_field_name(n.as_bytes()), "{n:?} should not be a name");
        }
        // The one deliberate gap, in both directions: `syn` would allow these names, and
        // the applet cannot project them (NOTES.md, open question 1).
        assert!(!is_field_name("caf\u{e9}".as_bytes()));
        assert!(!is_field_name("cafe\u{301}".as_bytes()));
    }

    #[test]
    fn huge_lists_are_ranges_not_allocations() {
        let a = p(&["-b", "1-18446744073709551614"]);
        assert_eq!(
            a.ranges,
            vec![Range {
                low: 1,
                high: 18446744073709551614
            }]
        );
        assert_eq!(
            err(&["-b", "1-18446744073709551615"]),
            "byte/character offset \u{2018}18446744073709551615\u{2019} is too large"
        );
        assert_eq!(
            err(&["-b", "1e999999999"]),
            "invalid byte/character position \u{2018}e999999999\u{2019}"
        );
    }
}
