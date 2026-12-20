//! `join`'s arguments: the option table (`command()`) and `parse()` → [`JoinArgs`].
//!
//! The table starts from upstream `uu_app()` (08 §1.1, approach 3), with its long options
//! declared in GNU's `long_options` order (`src/join.c:158-168`) because the core's ambiguity
//! messages list candidates in declaration order (04 §2). The values are read by a `getopt_long`
//! walk over the raw arguments in GNU's order: GNU join's optstring is `"-a:e:i1:2:j:o:t:v:z"`
//! (`src/join.c:1016`) — a leading `-`, so options and operands are handled **in the order they
//! are given**, and `-j1`, `-j2` and `-o FORMAT` may take the *next operand* as their argument
//! instead of the next token (`main`'s `enum operand_status` and `add_file_name`,
//! (`src/join.c:924-938`, `:943-987`)): `join -o 1.1 2.2 a b` is a two-field format and two files. clap's
//! matches lose both the order and that re-reading, so the walk reads `ctx.args` (what clap was
//! given, 04 §8) — the same choice `sort` makes, for the same reason.

use gvnix_applet_api::prelude::*;

/// How far the input's order is checked — GNU's `check_input_order` (`src/join.c:104-110`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckOrder {
    /// Neither flag: checked only once an unpairable line has been seen, one warning per
    /// input, then `input is not in sorted order` and exit 1.
    #[default]
    Default,
    /// `--check-order`: every pair is checked; the first disorder is fatal (exit 1).
    Enabled,
    /// `--nocheck-order`: never checked.
    Disabled,
}

/// An output field of `-o FORMAT`: the join field, or field `FIELD` (0-based) of file 1 or 2.
/// GNU's `struct outlist` element (`src/join.c:44-56`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spec {
    Key,
    Field(u8, usize),
}

/// What `--help`/`--version` asked for. glibc prints from inside its option loop
/// (`case_GETOPT_HELP_CHAR`, `src/join.c:1127`) and exits: it loses only to a value error
/// reached earlier in that same loop, and it beats the operand check that follows it
/// (`src/join.c:1144-1151`). Declared as plain flags so `parse` can put them there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct JoinArgs {
    /// The field of FILE1 / FILE2 the lines are joined on (0-based): GNU's
    /// `join_field_1`, `join_field_2`, defaulted to 0 at `src/join.c:584-588`.
    pub key1: usize,
    pub key2: usize,
    /// `-a`/`-v`: also print the unpairable lines of each file (`print_unpairables_1/2`);
    /// `-v` additionally suppresses the joined ones (`print_pairables`, `src/join.c:85-89`).
    pub print_unpaired1: bool,
    pub print_unpaired2: bool,
    pub print_joined: bool,
    /// `-i`: compare the join fields ignoring case (`src/join.c:603-605`).
    pub ignore_case: bool,
    /// The line terminator: `\n`, or NUL with `-z` (`eolchar`, `src/join.c:616-618`).
    pub eol: u8,
    /// `-t CHAR`: `None` = fields are separated by any run of blanks (GNU's `tab < 0`);
    /// `Some(c)` = exactly the byte `c`. An empty `CHAR` gives `'\n'`, which makes `xfields`
    /// treat the whole line as one field (`src/join.c:270-272`); the two characters `\0`
    /// give the NUL byte.
    pub tab: Option<u8>,
    /// `-o FORMAT` as the list of output fields (`outlist`); empty = the default format.
    pub specs: Vec<Spec>,
    /// `-o auto`: the first line of each file decides how many fields are output
    /// (`autoformat`, `src/join.c:61-66`).
    pub autoformat: bool,
    /// `-e EMPTY`: the filler for missing or empty output fields; `None` = print nothing there.
    pub empty: Option<Vec<u8>>,
    pub check_order: CheckOrder,
    /// `--header`: the first line of each file is a header, printed unpaired.
    pub headers: bool,
    /// FILE1, FILE2, in order.
    pub operands: Vec<OsString>,
    /// `--help`/`--version`: print and finish, exit 0.
    pub display: Option<Display>,
}

// ---------------------------------------------------------------------------------------
// The option table
// ---------------------------------------------------------------------------------------

/// Ids of the `command()` arguments (upstream's `uu_app` names, `join.rs:25-38`).
pub mod options {
    pub const A: &str = "a";
    pub const EMPTY: &str = "e";
    pub const IGNORE: &str = "i";
    pub const JOIN: &str = "j";
    pub const OUT: &str = "o";
    pub const SEP: &str = "t";
    pub const UNPAIRED: &str = "v";
    pub const FIELD1: &str = "1";
    pub const FIELD2: &str = "2";
    pub const CHECK_ORDER: &str = "check-order";
    pub const NOCHECK_ORDER: &str = "nocheck-order";
    pub const HEADER: &str = "header";
    pub const ZERO: &str = "zero-terminated";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const OPERANDS: &str = "operands";
}

/// A flag with GNU's short and long spelling.
fn flag(
    id: &'static str,
    short: Option<char>,
    long: Option<&'static str>,
    help: &'static str,
) -> Arg {
    let mut a = Arg::new(id).action(ArgAction::SetTrue).help(help);
    if let Some(c) = short {
        a = a.short(c);
    }
    if let Some(l) = long {
        a = a.long(l);
    }
    a
}

/// A value-taking option: glibc takes the value attached (`-t,`) or as the next argument,
/// and that argument may begin with `-`, so clap must not refuse it.
fn valued(id: &'static str, short: char, name: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .short(short)
        .action(ArgAction::Append)
        .help(help)
        .value_name(name)
        .value_parser(value_parser!(OsString))
        .allow_hyphen_values(true)
}

// upstream: vendor/uutils-coreutils/src/uu/join/src/join.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uu_app`), adapted as recorded in UPSTREAM.md: the ids, the short spellings and
// `infer_long_args` are kept; the long options are ordered as GNU's `long_options`; the
// help text is GNU's (`join.c`'s `usage`); `-a`/`-v` are not restricted to `["1","2"]`
// (the reference parses them with `xstrtol` and prints its own message, `src/join.c:1024-1040`);
// the two required file arguments become one `operands` argument, so `parse` can give
// the reference's own operand messages; `--help`/`--version` are plain flags rather than
// clap's actions, for the order noted on [`Display`].
pub fn command() -> clap::Command {
    clap::Command::new("join")
        .version(<crate::Join as AppletImpl>::META.version)
        .about(
            "For each pair of input lines with identical join fields, write a line to\n\
             standard output.  The default join field is the first, delimited by blanks.\n\
             \n\
             When FILE1 or FILE2 (not both) is -, read standard input.\n",
        )
        .override_usage("join [OPTION]... FILE1 FILE2")
        .after_help(
            "\n\
             Unless -t CHAR is given, leading blanks separate fields and are ignored,\n\
             else fields are separated by CHAR.  Any FIELD is a field number counted\n\
             from 1.  FORMAT is one or more comma or blank separated specifications,\n\
             each being 'FILENUM.FIELD' or '0'.  Default FORMAT outputs the join field,\n\
             the remaining fields from FILE1, the remaining fields from FILE2, all\n\
             separated by CHAR.  If FORMAT is the keyword 'auto', then the first\n\
             line of each file determines the number of fields output for each line.\n\
             \n\
             Important: FILE1 and FILE2 must be sorted on the join fields.\n\
             E.g., use \"sort -k 1b,1\" if 'join' has no options, or use \"join -t ''\"\n\
             if 'sort' has no options.\n\
             Note, comparisons honor the rules specified by 'LC_COLLATE'.\n\
             If the input is not sorted and some lines cannot be joined, a\n\
             warning message will be given.\n",
        )
        .infer_long_args(true)
        .args_override_self(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        // The options in GNU's `optstring`/`longopts` order (`src/join.c:158-168`, `:1016`).
        .arg(valued(
            options::A,
            'a',
            "FILENUM",
            "also print unpairable lines from file FILENUM, where\n\
                           FILENUM is 1 or 2, corresponding to FILE1 or FILE2",
        ))
        .arg(valued(
            options::EMPTY,
            'e',
            "STRING",
            "replace missing (empty) input fields with STRING;\n\
                           I.e., missing fields specified with '-12jo' options",
        ))
        .arg(flag(
            options::IGNORE,
            Some('i'),
            Some("ignore-case"),
            "ignore differences in case when comparing fields",
        ))
        .arg(valued(
            options::JOIN,
            'j',
            "FIELD",
            "equivalent to '-1 FIELD -2 FIELD'",
        ))
        .arg(valued(
            options::OUT,
            'o',
            "FORMAT",
            "obey FORMAT while constructing output line",
        ))
        .arg(valued(
            options::SEP,
            't',
            "CHAR",
            "use CHAR as input and output field separator",
        ))
        .arg(valued(
            options::UNPAIRED,
            'v',
            "FILENUM",
            "like -a FILENUM, but suppress joined output lines",
        ))
        .arg(valued(
            options::FIELD1,
            '1',
            "FIELD",
            "join on this FIELD of file 1",
        ))
        .arg(valued(
            options::FIELD2,
            '2',
            "FIELD",
            "join on this FIELD of file 2",
        ))
        .arg(flag(
            options::CHECK_ORDER,
            None,
            Some("check-order"),
            "check that the input is correctly sorted, even\n\
                           if all input lines are pairable",
        ))
        .arg(flag(
            options::NOCHECK_ORDER,
            None,
            Some("nocheck-order"),
            "do not check that the input is correctly sorted",
        ))
        .arg(flag(
            options::HEADER,
            None,
            Some("header"),
            "treat the first line in each file as field headers,\n\
                           print them without trying to pair them",
        ))
        .arg(flag(
            options::ZERO,
            Some('z'),
            Some("zero-terminated"),
            "line delimiter is NUL, not newline",
        ))
        .arg(flag(
            options::HELP,
            None,
            Some("help"),
            "display this help and exit",
        ))
        .arg(flag(
            options::VERSION,
            None,
            Some("version"),
            "output version information and exit",
        ))
        .arg(
            Arg::new(options::OPERANDS)
                .num_args(0..)
                .value_name("FILE")
                .value_parser(value_parser!(OsString)),
        )
}

/// The `--help` text, as clap renders the table above (`head`'s and `comm`'s way).
pub fn help_text() -> String {
    let mut t = command().render_help().to_string();
    if !t.ends_with("\n") {
        t.push('\n');
    }
    t
}

/// The `--version` text, from `command()`'s `name`/`version`.
pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Join as gvnix_applet_api::AppletImpl>::META)
}

// ---------------------------------------------------------------------------------------
// `parse`: the reference's option loop, in the reference's order
// ---------------------------------------------------------------------------------------

/// Whether the next non-option argument is an operand, or the argument of the `-j1`/`-j2`/
/// `-o` before it: GNU's `enum operand_status` (`src/join.c:924-938`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    MustBeOperand,
    MightBeJ1,
    MightBeJ2,
    MightBeO,
}

/// The bytes of an argument, as C holds them: a pointer into `argv` — the index of the
/// argument in `walk`'s list and the byte offset inside it. A value is a whole argument
/// (`-o 1.1,2.2`) or the tail of one (`-o1.1,2.2`: glibc's `optarg` is `argv[optind - 1]
/// + 2` there), and `add_field_list` writes NUL bytes *through* that pointer
/// (`src/join.c:901-903`), which `main`'s operand check (`:1149`) then reads back.
struct ArgAt {
    arg: usize,
    off: usize,
}

/// `main`'s state: the settings, the join fields, and the operand list with its statuses
/// (`src/join.c:990-1135`).
struct Acc {
    a: JoinArgs,
    /// `join_field_1`, `join_field_2`: `-1` means "not chosen yet".
    jf: [i64; 2],
    /// `g_names`, `operand_status`, `nfiles`.
    names: [OsString; 2],
    status: [Status; 2],
    nfiles: usize,
    /// Which argument each name in `names` came from: `g_names` holds pointers into
    /// `argv`, and `add_file_name` hands one of them to `add_field_list` when its status
    /// says it was really the argument of the option before it (`src/join.c:970-971`).
    at: [usize; 2],
    /// The first NUL written into an argument by that parser, as `(argument, byte)`, or
    /// `None`: the only argument ever read back is the last one (`quote (argv[argc - 1])`,
    /// `src/join.c:1149`), so this is what the `missing operand after` message prints.
    cut: Option<(usize, usize)>,
    /// `joption_count`: a `-j1`/`-j2` that may still get its argument from an operand.
    joption: [i32; 2],
    /// `prev_optc_status`.
    prev: Status,
}

impl Acc {
    fn new() -> Acc {
        Acc {
            a: JoinArgs {
                key1: 0,
                key2: 0,
                print_unpaired1: false,
                print_unpaired2: false,
                print_joined: true,
                ignore_case: false,
                eol: b'\n',
                tab: None,
                specs: Vec::<Spec>::new(),
                autoformat: false,
                empty: None,
                check_order: CheckOrder::Default,
                headers: false,
                operands: Vec::<OsString>::new(),
                display: None,
            },
            jf: [-1, -1],
            names: [OsString::new(), OsString::new()],
            status: [Status::MustBeOperand, Status::MustBeOperand],
            nfiles: 0,
            at: [0, 0],
            cut: None,
            joption: [0, 0],
            prev: Status::MustBeOperand,
        }
    }
}

pub fn parse(_m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<JoinArgs, UsageError> {
    walk(&ctx.args, ctx.options_cut)
}

/// The whole of `main` after `initialize_main`: the option loop, the `--` tail, the
/// operand check, the `-j1`/`-j2` fixup and the default join fields
/// (`src/join.c:1016-1165`).
///
/// With `cut` (`ParseCtx.options_cut`, api-0.80) only the first of those is answered:
/// the core's getopt check failed at the argument after `args`, so what the reference
/// has already reached is exactly its `while ((optc = getopt_long (…)) != -1)` loop
/// (`src/join.c:1016-1136`) over `args`, and every error that loop gives is returned
/// as it is (04 §2, "Value errors before a later getopt error"). Everything the
/// reference reaches *after* the loop is skipped and answered `Ok`: the `--` tail
/// (`:1139-1142`), the operand count (`:1144-1151`) and the `-j1`/`-j2` fixup,
/// whose `set_join_field` can report `incompatible join fields` (`:1155-1160` →
/// `:917-918`).
fn walk(args: &[OsString], cut: bool) -> Result<JoinArgs, UsageError> {
    let mut s = Acc::new();
    let mut i = 0;
    let mut tail = args.len();
    while i < args.len() {
        let tok = &args[i];
        let b = bytes_of(tok);
        i += 1;
        // `optc_status = MUST_BE_OPERAND` at the top of every iteration (`src/join.c:498`).
        let mut st = Status::MustBeOperand;
        if bytes_eq(b, b"--") {
            tail = i;
            break;
        }
        if b.len() >= 2 && b[0] == b'-' && b[1] == b'-' {
            // A long option. None of join's takes a value, so `--header=x` is answered
            // by the core with glibc's message (04 §2).
            match long_lookup(long_body(b)) {
                LongOpt::Ignore => {
                    s.a.ignore_case = true;
                }
                LongOpt::Check => {
                    s.a.check_order = CheckOrder::Enabled;
                }
                LongOpt::NoCheck => {
                    s.a.check_order = CheckOrder::Disabled;
                }
                LongOpt::Zero => {
                    s.a.eol = 0;
                }
                LongOpt::Header => {
                    s.a.headers = true;
                }
                // The reference prints and exits here: nothing after it is looked at
                // (`case_GETOPT_HELP_CHAR`, `src/join.c:1127`).
                LongOpt::Help => {
                    s.a.display = Some(Display::Help);
                    return Ok(s.a);
                }
                LongOpt::Version => {
                    s.a.display = Some(Display::Version);
                    return Ok(s.a);
                }
                // Unknown or ambiguous names are the core's error, not ours (04 §2).
                LongOpt::Unknown => {}
            }
        } else if b.len() >= 2 && b[0] == b'-' {
            // A cluster of short options.
            let mut k = 1;
            while k < b.len() {
                let c = b[k];
                k += 1;
                if is_flag(c) {
                    // A flag has no value, so the position is never read.
                    st = apply_short(&mut s, c, b"", b, ArgAt { arg: i - 1, off: k })?;
                    continue;
                }
                if is_valued(c) {
                    // Where glibc got the value from: glued into this argument (`&b[k..]`,
                    // a suffix of the token) or as the next argument (`argv[optind - 1]`,
                    // a token of its own). Both are the *same bytes* as the message below
                    // prints them, which is why the position is passed along with them.
                    let val: &[u8];
                    let at: ArgAt;
                    if k < b.len() {
                        val = &b[k..];
                        at = ArgAt { arg: i - 1, off: k };
                    } else {
                        if i >= args.len() {
                            // glibc answers a missing value when its loop *reaches* the
                            // option. With a cut this option is the one the arguments
                            // stop before — the core has that message and prints it,
                            // so the loop ends here and reports nothing of its own
                            // (04 §2: `Ok` is the answer when there is no in-loop
                            // error).
                            if cut {
                                return Ok(s.a);
                            }
                            return Err(UsageError::new(format!(
                                "option requires an argument -- '{}'",
                                char_of(c),
                            )));
                        }
                        val = bytes_of(&args[i]);
                        at = ArgAt { arg: i, off: 0 };
                        i += 1;
                    }
                    st = apply_short(&mut s, c, val, b, at)?;
                    break;
                }
                // Not in the optstring: the core answered it glibc-style before `parse`.
                break;
            }
        } else {
            // A non-option argument, `-` included (`case 1:`, `src/join.c:1118-1120`).
            add_file_name(&mut s, tok.clone(), &mut st, i - 1)?;
        }
        // `prev_optc_status = optc_status;` (`src/join.c:1135`): `add_file_name` may have
        // raised it to `MIGHT_BE_O_ARG`, so the next argument continues the format list.
        s.prev = st;
    }

    // With a cut the loop above is all the reference had reached when glibc failed at
    // the next argument, so nothing from `src/join.c:1139` on is answered - the `--`
    // tail (`:1139-1142`), the operand count (`:1144-1151`), the `-j1`/`-j2` fixup
    // (`:1155-1160`) and the default join fields (`:1162-1165`) all come after it - and
    // the core prints its own message (04 §2). The `Args` returned here is dropped
    // (`registry.rs:228-232`), which is why it is left as the loop filled it.
    if cut {
        return Ok(s.a);
    }

    // Everything after `--`, all with `prev_optc_status = MUST_BE_OPERAND`
    // (`src/join.c:1139-1141`). `add_file_name` never writes to `prev_optc_status`, so
    // no status carries through this loop and `MIGHT_BE_O_ARG` cannot continue past `--`.
    s.prev = Status::MustBeOperand;
    for (k, t) in args[tail..].iter().enumerate() {
        let mut optc = Status::MustBeOperand;
        add_file_name(&mut s, t.clone(), &mut optc, tail + k)?;
    }

    // The operand check (`src/join.c:1144-1151`), which quotes the last argument given:
    // `quote (argv[argc - 1])` (`:1149`). By then, `add_field_list` has written NUL bytes
    // into the arguments it parsed (`*p++ = '\0'` at the first of `", \t"`, `:901-903`),
    // so an argument that reached that parser prints only up to its first `,`, ` ` or
    // TAB: `-o`'s value glued (`join p -o1.1,2.2` shows `-o1.1`) or not
    // (`join p -o 1.1,2.2` shows `1.1`, `join p -o '0 1.2'` shows `0`), or an operand
    // `add_file_name` re-read as a field list (`:970-971`). Every other last argument
    // prints whole, including an operand that only *continues* a list — `join -o 1.1
    // 2.2,3.3` — because it was stored as a name, never parsed.
    if s.nfiles != 2 {
        if s.nfiles == 0 {
            return Err(UsageError::new("missing operand"));
        }
        let last = &args[args.len() - 1];
        let shown: &[u8] = match s.cut.as_ref() {
            Some((k, off)) if k + 1 == args.len() => &bytes_of(last)[0..*off],
            _ => bytes_of(last),
        };
        return Err(UsageError::new(format!(
            "missing operand after {}",
            quoted(shown),
        )));
    }

    // A `-j1`/`-j2` with no argument means `-j 1` / `-j 2` (`src/join.c:1155-1160`);
    // `set_join_field` there can answer `incompatible join fields` (`:917-918`). Then
    // the default join fields (`src/join.c:1162-1165`), which cannot report anything.
    for which in [0usize, 1usize] {
        if s.joption[which] != 0 {
            set_join_field(&mut s, 0, which)?;
            set_join_field(&mut s, 1, which)?;
        }
    }
    s.a.key1 = field_of(&s, 0);
    s.a.key2 = field_of(&s, 1);
    s.a.operands = [s.names[0].clone(), s.names[1].clone()].to_vec();
    Ok(s.a)
}

/// The join field of one file, with the reference's default (`src/join.c:584-588`).
fn field_of(s: &Acc, which: usize) -> usize {
    let v = s.jf[which];
    if v < 0 {
        return 0usize;
    }
    v as usize
}

/// GNU's `long_options` (`src/join.c:158-168`) plus getopt's own `--help`/`--version`.
#[derive(Clone, Copy)]
enum LongOpt {
    Ignore,
    Check,
    NoCheck,
    Zero,
    Header,
    Help,
    Version,
    Unknown,
}

const LONGS: &[(&[u8], LongOpt)] = &[
    (b"ignore-case", LongOpt::Ignore),
    (b"check-order", LongOpt::Check),
    (b"nocheck-order", LongOpt::NoCheck),
    (b"zero-terminated", LongOpt::Zero),
    (b"header", LongOpt::Header),
    (b"help", LongOpt::Help),
    (b"version", LongOpt::Version),
];

/// The name part of a long option argument (`--name=value` → `name`).
fn long_body(b: &[u8]) -> &[u8] {
    let body = &b[2..];
    match index_of_byte(body, b'=') {
        Some(p) => &body[..p],
        None => body,
    }
}

/// glibc's prefix match: the first table entry that starts with what was typed; the core
/// has already refused an unknown or ambiguous abbreviation, listing the candidates in
/// the table order above (04 §2).
fn long_lookup(name: &[u8]) -> LongOpt {
    for e in LONGS {
        let n = e.0;
        if n.len() >= name.len() && bytes_eq(&n[..name.len()], name) {
            return e.1;
        }
    }
    LongOpt::Unknown
}

fn is_flag(c: u8) -> bool {
    c == b'i' || c == b'z'
}

fn is_valued(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'j' | b'o' | b't' | b'v' | b'1' | b'2')
}

/// `main`'s `switch (optc)` (`src/join.c:1022-1133`) for one short option, and the
/// `optc_status` it leaves for the next argument. `tok` is the whole argument: only a
/// `-j1`/`-j2` written as one argument defers its field number to the next operand
/// (`src/join.c:1062-1069`, glibc's `optarg == argv[optind - 1] + 2`). `at` is where
/// `val` came from in `args` — the only reason `-o`'s value needs that position is the
/// NUL bytes `add_field_list` writes through it (`src/join.c:901-903`), see [`ArgAt`].
fn apply_short(
    s: &mut Acc,
    c: u8,
    val: &[u8],
    tok: &[u8],
    at: ArgAt,
) -> Result<Status, UsageError> {
    match c {
        // `-a FILENUM`, and `-v FILENUM` the same after suppressing the joined lines
        // (`case 'v': print_pairables = false; FALLTHROUGH;` `src/join.c:1024-1040`).
        b'a' | b'v' => {
            if c == b'v' {
                s.a.print_joined = false;
            }
            let n = to_file_num(val)?;
            if n == 1 {
                s.a.print_unpaired1 = true;
            } else {
                s.a.print_unpaired2 = true;
            }
        }
        // `-e STRING` (`src/join.c:1042-1047`): the same value twice is not an error.
        b'e' => {
            if let Some(old) = s.a.empty.as_ref()
                && !bytes_eq(old, val)
            {
                return Err(UsageError::fatal(
                    "conflicting empty-field replacement strings",
                    1,
                ));
            }
            s.a.empty = Some(val.to_vec());
        }
        // `-1 FIELD`, `-2 FIELD` (`src/join.c:1053-1059`)
        b'1' => {
            set_join_field(s, 0, to_join_field(val)?)?;
        }
        b'2' => {
            set_join_field(s, 1, to_join_field(val)?)?;
        }
        // `-j FIELD` (`src/join.c:1061-1075`)
        b'j' => {
            if is_deferred_j(tok) {
                let which: usize = if tok[2] == b'2' { 1 } else { 0 };
                s.joption[which] += 1;
                if which == 0 {
                    return Ok(Status::MightBeJ1);
                }
                return Ok(Status::MightBeJ2);
            }
            let f = to_join_field(val)?;
            set_join_field(s, 0, f)?;
            set_join_field(s, 1, f)?;
        }
        // `-o FORMAT` (`src/join.c:1077-1085`)
        b'o' => {
            if bytes_eq(val, b"auto") {
                s.a.autoformat = true;
            } else {
                add_field_list(s, val, at)?;
                return Ok(Status::MightBeO);
            }
        }
        // `-t CHAR` (`src/join.c:1087-1104`)
        b't' => {
            let newtab: u8 = if val.is_empty() {
                b'\n'
            } else if val.len() == 1 {
                val[0]
            } else if bytes_eq(val, b"\\0") {
                0
            } else {
                return Err(UsageError::fatal(
                    format!("multi-character tab {}", quoted(val)),
                    1,
                ));
            };
            if let Some(old) = s.a.tab.as_ref()
                && *old != newtab
            {
                return Err(UsageError::fatal("incompatible tabs", 1));
            }
            s.a.tab = Some(newtab);
        }
        // `-i`, `-z` (`src/join.c:1049-1051`, `:1106-1108`)
        b'i' => {
            s.a.ignore_case = true;
        }
        b'z' => {
            s.a.eol = 0;
        }
        _ => {}
    }
    Ok(Status::MustBeOperand)
}

/// `-j1` / `-j2`: the field number may still be the next operand.
fn is_deferred_j(tok: &[u8]) -> bool {
    tok.len() == 3 && tok[0] == b'-' && tok[1] == b'j' && (tok[2] == b'1' || tok[2] == b'2')
}

/// `set_join_field` (`src/join.c:913-920`); the two indices in the message are 0-based.
fn set_join_field(s: &mut Acc, which: usize, val: usize) -> Result<(), UsageError> {
    let cur = s.jf[which];
    if cur >= 0 && cur != val as i64 {
        return Err(UsageError::fatal(
            format!("incompatible join fields {cur}, {val}"),
            1,
        ));
    }
    s.jf[which] = val as i64;
    Ok(())
}

/// `add_file_name` (`src/join.c:944-987`), as it stands: with both slots taken the one
/// that is displaced is `names[op0]` with `op0 = (operand_status[0] == MUST_BE_OPERAND)`
/// (`:952`) — when slot 0 is already a settled file, it is slot 1's argument that is re-read
/// under *that* slot's status (`:954-973`) and slot 0 is left alone; only when `op0` is
/// false is the list shifted down (`:974-979`). `prev_optc_status` and `optc_status` are
/// both passed by reference: a status of `MIGHT_BE_O_ARG` carries over to the next
/// argument (`:985-986`), which is what lets a list of `-o` specs continue across operands
/// — `join -o 1.1 1.2 1.3 p q` and `join -o 0 1.1 2.2 p q -a1` name two files, not six
/// operands.
fn add_file_name(
    s: &mut Acc,
    name: OsString,
    optc: &mut Status,
    at: usize,
) -> Result<(), UsageError> {
    let mut n = s.nfiles;
    if n == 2 {
        let op0 = s.status[0] == Status::MustBeOperand;
        let w = if op0 { 1 } else { 0 };
        let arg = bytes_of(&s.names[w]).to_vec();
        match s.status[w] {
            // `case MUST_BE_OPERAND: error (0, 0, …, quoteaf (name)); usage (EXIT_FAILURE);`
            // (`:956-958`): both slots are files, so this argument is extra. `quoteaf`
            // (GNU `quotef`), not `quote`: the extra operand is shell-quoted
            // (`src/join.c:957`), while the missing-operand message below quotes with
            // the locale's style (`src/join.c:1149`).
            Status::MustBeOperand => {
                return Err(UsageError::new(format!(
                    "extra operand {}",
                    quoted_shell(&name),
                )));
            }
            // The operand in that slot was really the argument of the option before it
            // (`src/join.c:960-972`); re-read it as that.
            Status::MightBeJ1 => {
                s.joption[0] -= 1;
                set_join_field(s, 0, to_join_field(&arg)?)?;
            }
            Status::MightBeJ2 => {
                s.joption[1] -= 1;
                set_join_field(s, 1, to_join_field(&arg)?)?;
            }
            Status::MightBeO => {
                // A stored name is `argv` bytes too: this parses that argument, and the
                // reference writes a NUL into it (`:901-903`). It is always an argument
                // earlier than the one now being added, so it can never be the last
                // (`join -o 1.1 2.2,3.3` stores `2.2,3.3` and quotes it whole).
                let src = s.at[w];
                add_field_list(s, &arg, ArgAt { arg: src, off: 0 })?;
            }
        }
        if !op0 {
            // Only when the displaced operand was slot 0 do the slots shift
            // (`src/join.c:974-978`).
            s.status[0] = s.status[1];
            s.names[0] = s.names[1].clone();
            s.at[0] = s.at[1];
        }
        n = 1;
    }
    s.status[n] = s.prev;
    s.names[n] = name;
    s.at[n] = at;
    s.nfiles = n + 1;
    if s.prev == Status::MightBeO {
        // `if (*prev_optc_status == MIGHT_BE_O_ARG) *optc_status = MIGHT_BE_O_ARG;`
        // (`src/join.c:985-986`): after `main` copies `optc_status` into
        // `prev_optc_status` (`:1135`), the next argument may be another field spec.
        *optc = Status::MightBeO;
    }
    Ok(())
}

/// `add_field_list` (`src/join.c:890-907`): the specifications of one `-o` value, separated
/// by a comma, a space or a tab (`strpbrk (p, ", \t")`, `:901`). It parses its argument
/// in place: `*p++ = '\0'` (`:902-903`) writes a NUL over every separator it walks past,
/// into the argument those bytes came from — which is why `main`'s operand check
/// (`:1149`) prints such an argument only up to its first separator. `at` is that
/// argument, so the first write can be recorded; the loop below is the reference's `do`
/// (`:895-907`'s `decode_field_spec`/`add_field` pair, unchanged here).
fn add_field_list(s: &mut Acc, v: &[u8], at: ArgAt) -> Result<(), UsageError> {
    if let Some(i) = index_of_any(v, b", \t") {
        // The loop's first `strpbrk` (`:901`) starts at the first byte of `v`, so this
        // is the earliest NUL written into the argument.
        s.cut = Some((at.arg, at.off + i));
    }
    let mut p = 0;
    loop {
        let rest = &v[p..];
        match index_of_any(rest, b", \t") {
            Some(i) => {
                s.a.specs.push(decode_spec(&rest[..i])?);
                p += i + 1;
            }
            None => {
                s.a.specs.push(decode_spec(rest)?);
                return Ok(());
            }
        }
    }
}

/// `decode_field_spec` (`src/join.c:858-886`): the first character must be `0`, `1` or
/// `2`; `0` must stand alone; `1`/`2` are followed by `.` and a field number.
fn decode_spec(item: &[u8]) -> Result<Spec, UsageError> {
    let bad_spec = UsageError::fatal(format!("invalid field specifier: {}", quoted(item)), 1);
    let bad_file = UsageError::fatal(
        format!("invalid file number in field spec: {}", quoted(item)),
        1,
    );
    if item.is_empty() {
        return Err(bad_file);
    }
    let head = item[0];
    if head == b'0' {
        if item.len() > 1 {
            return Err(bad_spec);
        }
        return Ok(Spec::Key);
    }
    if head == b'1' || head == b'2' {
        if item.len() < 2 || item[1] != b'.' {
            return Err(bad_spec);
        }
        let f = to_join_field(&item[2..])?;
        return Ok(Spec::Field(head - b'0', f));
    }
    Err(bad_file)
}

/// `string_to_join_field` (`src/join.c:840-852`): a field number counted from 1, clamped
/// to `PTRDIFF_MAX`; `<= 0` and anything that is not a number are the reference's error.
fn to_join_field(v: &[u8]) -> Result<usize, UsageError> {
    match xlong(v) {
        Some(x) if x > 0 => Ok(x as usize - 1usize),
        _ => Err(UsageError::fatal(
            format!("invalid field number: {}", quoted(v)),
            1,
        )),
    }
}

/// `-a`/`-v`'s FILENUM (`src/join.c:1030-1034`): the same number, and it must be 1 or 2.
fn to_file_num(v: &[u8]) -> Result<u8, UsageError> {
    match xlong(v) {
        Some(1) => Ok(1),
        Some(2) => Ok(2),
        _ => Err(UsageError::fatal(
            format!("invalid field number: {}", quoted(v)),
            1,
        )),
    }
}

/// `xstrtoimax`/`xstrtol` with base 10 and no suffixes (`lib/xstrtol.c`): optional blanks,
/// an optional sign, decimal digits, then the end of the string; `None` is `LONGINT_BAD`,
/// and a magnitude past `intmax_t` saturates, which is where the reference clamps too
/// (`src/join.c:846-847`).
fn xlong(s: &[u8]) -> Option<i64> {
    let blank = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r');
    // `isdigit` for an ASCII byte.
    let digit = |c: u8| c.is_ascii_digit();
    let mut i = 0;
    while i < s.len() && blank(s[i]) {
        i += 1;
    }
    let neg = i < s.len() && s[i] == b'-';
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let start = i;
    // A `u64` holds an `intmax_t` value and the one extra magnitude of `intmin_t`.
    let cap = i64::MAX as u64 + 1u64;
    let mut mag: u64 = 0;
    while i < s.len() && digit(s[i]) {
        let d = (s[i] - b'0') as u64;
        if mag > (cap - d) / 10u64 {
            mag = cap;
        } else {
            mag = mag * 10u64 + d;
        }
        i += 1;
    }
    if i == start || i != s.len() {
        return None;
    }
    if neg {
        if mag >= cap {
            return Some(i64::MIN);
        }
        return Some(-(mag as i64));
    }
    if mag > i64::MAX as u64 {
        return Some(i64::MAX);
    }
    Some(mag as i64)
}

// ---------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------

/// The bytes of an argument (`sort`'s `bytes_of`).
fn bytes_of(s: &OsString) -> &[u8] {
    s.as_encoded_bytes()
}

/// A byte string back to an `OsString` (`sort`'s `os_from_bytes`, in `platform/`).
fn os_of(v: &[u8]) -> OsString {
    crate::platform::os_from_bytes(v.to_vec())
}

/// GNU's `quoteaf (str)`: `shell_escape_always_quoting_style` (`src/system.h:820-822`),
/// which quotes even a name that needs none — `extra operand 'x.txt'` measures that.
fn quoted_shell(s: &OsString) -> String {
    quote_name(s.as_os_str(), QuoteStyle::ShellEscapeAlways)
}

/// GNU's `quote (str)`: the bytes as given, quoted in the run's character set.
fn quoted(v: &[u8]) -> String {
    quote_name(os_of(v).as_os_str(), QuoteStyle::Locale)
}

/// Two byte strings compared.
fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
    a == b
}

/// The first index of a byte.
fn index_of_byte(v: &[u8], c: u8) -> Option<usize> {
    for (i, x) in v.iter().enumerate() {
        if *x == c {
            return Some(i);
        }
    }
    None
}

/// The first index of any of `chars` (`strpbrk`, `src/join.c:901`).
fn index_of_any(v: &[u8], chars: &[u8]) -> Option<usize> {
    for (i, c) in v.iter().enumerate() {
        for x in chars {
            if x == c {
                return Some(i);
            }
        }
    }
    None
}

/// The option character as glibc prints it.
fn char_of(c: u8) -> String {
    if c < 0x80 {
        return (c as char).to_string();
    }
    oct_escape(c)
}

/// glibc prints a byte above 0x7f as its octal escape.
fn oct_escape(c: u8) -> String {
    format!("\\{:03o}", c)
}

#[cfg(test)]
pub fn matches_for(args: &[&str]) -> (clap::ArgMatches, ParseCtx) {
    let mut argv: Vec<OsString> = Vec::<OsString>::new();
    argv.push(OsString::from("join"));
    for x in args {
        argv.push(OsString::from(x));
    }
    // `parse` ignores the matches and reads `ctx.args` (04 §8): the table only has to
    // be valid, which `command_is_valid` in `src/lib.rs` checks. The arguments under
    // test go to the walk exactly as the core gives them, including the forms clap
    // itself would reject (`-Q`, `-t ""`).
    let prog: Vec<OsString> = [OsString::from("join")].to_vec();
    let m = command()
        .try_get_matches_from(&prog)
        .expect("an empty command line always matches");
    let ctx = ParseCtx {
        args: argv[1..].to_vec(),
        ..Default::default()
    };
    (m, ctx)
}

#[cfg(test)]
pub fn p(args: &[&str]) -> Result<JoinArgs, UsageError> {
    let (m, ctx) = matches_for(args);
    parse(&m, &ctx)
}

#[cfg(test)]
mod tests {
    // G3, requirement 1: every flag in scope, the way glibc takes a value (separate,
    // glued, `=`), the abbreviations, the end of options, join's clusters, and every
    // invalid value. The texts are the reference's own, recorded with
    // `cargo xtask gnu-run join` and asserted case by case in `tests/golden/errors.yaml`.
    use super::*;
    use gvnix_applet_api::getopt::OptTable;

    fn a(args: &[&str]) -> JoinArgs {
        p(args).expect("parse")
    }

    fn msg(args: &[&str]) -> String {
        p(args).expect_err("usage error").message
    }

    fn usage(args: &[&str]) -> UsageError {
        p(args).expect_err("usage error")
    }

    #[test]
    fn missing_operand_is_the_usage_form() {
        // `src/join.c:573-581`: none or one operand prints the usage with the
        // `Try '… --help'` line; a third is `extra operand`.
        let u = usage(&[]);
        assert!(u.message == "missing operand");
        assert!(u.hint);
        // With one operand the reference names the last argument
        // (`src/join.c:1141-1146`).
        assert!(usage(&["x.txt"]).message == "missing operand after ‘x.txt’");
        // The reference quotes the offending operand the way it quotes in usage
        // errors: in C's form, not the Locale form (`src/join.c:1151-1156`).
        assert!(usage(&["x.txt", "y.txt", "z.txt"]).message == "extra operand 'z.txt'");
        // `quote (argv[argc - 1])` (`:1149`) is a C string, and `add_field_list` has
        // written a NUL over the first of `", \t"` of every argument it parsed
        // (`:901-903`): such an argument prints only up to that byte, glued to `-o`
        // (`-o1.1,2.2` prints `-o1.1`) or as its own argument (`1.1,2.2` prints `1.1`),
        // with a space or a TAB as the separator as well as a comma. Measured against
        // the reference, and pinned as goldens (`join-err-operand-o-glued`,
        // `join-err-operand-o-spaced`, `join-err-operand-o-space`, `join-err-operand-o-tab`,
        // `join-err-operand-o-list-tail`).
        assert!(
            usage(&["x.txt", "-o1.1,2.2"]).message == "missing operand after ‘-o1.1’",
            "-o's value, glued: the cut is at the first separator of the value only"
        );
        assert!(
            usage(&["x.txt", "-o", "1.1,2.2"]).message == "missing operand after ‘1.1’",
            "-o's value, its own argument"
        );
        assert!(
            usage(&["x.txt", "-o", "0 1.2"]).message == "missing operand after ‘0’",
            "a list spread over a space"
        );
        assert!(
            usage(&["x.txt", "-o", "1.1\t2.2"]).message == "missing operand after ‘1.1’",
            "and over a tab"
        );
        // Every other last argument is quoted whole: `-o auto` never reaches the parser
        // (`:1077-1079`'s `STREQ (optarg, "auto")` branch), and an operand that only
        // *continues* a list is stored as a name — `add_file_name` parses an operand
        // only when it displaces it, which needs a later argument (`:970-971`), so the
        // last one is never cut that way (`join -o 1.1 2.2,3.3` shows `2.2,3.3`).
        assert!(
            usage(&["x.txt", "-o", "auto"]).message == "missing operand after ‘auto’",
            "auto is not a list"
        );
        assert!(
            usage(&["-o", "1.1", "2.2,3.3"]).message == "missing operand after ‘2.2,3.3’",
            "an operand that continues the list"
        );
        assert!(
            usage(&["x.txt", "-e", "a,b"]).message == "missing operand after ‘a,b’",
            "the value of another option is not a list"
        );
    }

    #[test]
    fn defaults_match_the_reference_initializers() {
        let x = a(&["x.txt", "y.txt"]);
        assert!(x.key1 == 0 && x.key2 == 0);
        assert!(x.check_order == CheckOrder::Default);
        assert!(x.eol == 0x0a && x.tab.is_none());
        assert!(x.empty.is_none() && x.specs.is_empty() && !x.autoformat);
        assert!(!x.print_unpaired1 && !x.print_unpaired2 && x.print_joined);
        assert!(x.display.is_none());
    }

    #[test]
    fn the_join_fields() {
        // `-1`/`-2` take the next argument; `-jN` may glue it (`src/join.c:72`'s
        // `1:` in the optstring), and both accept a decimal above the range by
        // clamping to it (`join_dec2num`, `src/join.c:660-663`).
        let x = a(&["-1", "2", "-2", "3", "x.txt", "y.txt"]);
        assert!(x.key1 == 1 && x.key2 == 2);
        assert!(a(&["-j", "2", "x.txt", "y.txt"]).key1 == 1);
        assert!(a(&["-j2", "x.txt", "y.txt"]).key2 == 1);
        assert!(a(&["-12", "x.txt", "y.txt"]).key1 == 1);
        // A number above the range clamps to it, minus the one for the
        // zero-based index (`string_to_join_field`'s `xlong`/`join_dec2num`,
        // `src/join.c:478-492`).
        let big = a(&["-1", "18446744073709551616", "x.txt", "y.txt"]).key1;
        assert!(big == 9223372036854775806);
        // Zero is not a field number, and neither is anything not a number.
        assert!(msg(&["-1", "0", "x.txt", "y.txt"]) == "invalid field number: ‘0’");
        assert!(msg(&["-1", "x", "x.txt", "y.txt"]) == "invalid field number: ‘x’");
        assert!(msg(&["-a", "3", "x.txt", "y.txt"]) == "invalid field number: ‘3’");
        // `-j` and a per-file field that disagree: the reference names the two
        // zero-based indices it holds (`join.c:918`).
        assert!(msg(&["-1", "2", "-j", "1", "x.txt", "y.txt"]) == "incompatible join fields 1, 0");
    }

    #[test]
    fn the_unpaired_and_suppressed_flags() {
        // `-a` also prints them; `-v` prints only them, so the joined lines are
        // suppressed (`print_pairables`, `src/join.c:85-89`).
        let x = a(&["-a1", "x.txt", "y.txt"]);
        assert!(x.print_unpaired1 && !x.print_unpaired2 && x.print_joined);
        let y = a(&["-a", "2", "x.txt", "y.txt"]);
        assert!(y.print_unpaired2);
        let v = a(&["-v1", "x.txt", "y.txt"]);
        assert!(v.print_unpaired1 && !v.print_joined);
        let both = a(&["-a1", "-a2", "-v2", "x.txt", "y.txt"]);
        assert!(both.print_unpaired1 && both.print_unpaired2 && !both.print_joined);
        // `-v1 -a2` and `-a1 -v1` are the reference's combinations; a bare `-v`
        // with no number is its own argument value.
        assert!(a(&["-v1", "-a2", "x.txt", "y.txt"]).print_unpaired2);
    }

    #[test]
    fn the_field_separator() {
        // `-t` takes one byte: separate, glued with the value, and the two
        // escape forms the reference understands (`src/join.c:104-120`).
        assert!(a(&["-t", ",", "x.txt", "y.txt"]).tab == Some(0x2c));
        assert!(a(&["-t,", "x.txt", "y.txt"]).tab == Some(0x2c));
        assert!(a(&["-t", "", "x.txt", "y.txt"]).tab == Some(0x0a));
        assert!(a(&["-t", "\0", "x.txt", "y.txt"]).tab == Some(0x00));
        assert!(a(&["-t", "\t", "x.txt", "y.txt"]).tab == Some(0x09));
        // Two different separators are `incompatible tabs`; the same one twice is
        // accepted (`src/join.c:121-127`).
        assert!(msg(&["-t,", "-t", ";", "x.txt", "y.txt"]) == "incompatible tabs");
        assert!(a(&["-t,", "-t", ",", "x.txt", "y.txt"]).tab == Some(0x2c));
        assert!(msg(&["-t", "ab", "x.txt", "y.txt"]) == "multi-character tab ‘ab’");
        assert!(msg(&["-t"]) == "option requires an argument -- 't'");
    }

    #[test]
    fn the_output_format_and_the_filler() {
        // One `-o` value is a list split at commas *and* blanks
        // (`src/join.c:369`), and repeated `-o` accumulate (`:381-388`).
        let x = a(&["-o", "1.1,2.1", "x.txt", "y.txt"]);
        assert!(x.specs.len() == 2);
        assert!(a(&["-o", "1.1 2.1", "x.txt", "y.txt"]).specs.len() == 2);
        assert!(a(&["-o", "0", "x.txt", "y.txt"]).specs.len() == 1);
        assert!(a(&["-o", "2.2", "-o", "1.1", "x.txt", "y.txt"]).specs.len() == 2);
        // `auto` is a keyword, and it counts only when nothing else is explicit
        // (`src/join.c:323-327`, `:409-416`).
        assert!(a(&["-o", "auto", "x.txt", "y.txt"]).autoformat);
        assert!(a(&["-o", "auto", "-o", "auto", "x.txt", "y.txt"]).autoformat);
        let mixed = a(&["-o", "auto", "-o", "2.1", "x.txt", "y.txt"]);
        assert!(mixed.autoformat && mixed.specs.len() == 1);
        // `-e` gives the filler for a missing or empty field; an empty value is
        // the same as no `-e` at all (`src/join.c:1106-1108`), and two different
        // values conflict (`:411-416`).
        assert!(a(&["-e", "Q", "x.txt", "y.txt"]).empty == Some("Q".as_bytes().to_vec()));
        // `-e ""` is kept, as an empty filler: the reference's `empty_str` becomes
        // the empty string, and `prfield` then prints nothing for a missing field
        // (`src/join.c:1101-1108`) - the same output as no `-e`, by a different route.
        let emptyfiller = a(&["-e", "", "x.txt", "y.txt"]).empty;
        assert!(emptyfiller.is_some() && emptyfiller.unwrap().is_empty());
        assert!(
            msg(&["-e", "Q", "-e", "R", "x.txt", "y.txt"])
                == "conflicting empty-field replacement strings"
        );
        assert!(msg(&["-o", "1", "x.txt", "y.txt"]) == "invalid field specifier: ‘1’");
        assert!(msg(&["-o", "1.2,2.x", "x.txt", "y.txt"]) == "invalid field number: ‘x’");
        assert!(
            msg(&["-o", "", "x.txt", "y.txt"])
                == "invalid file number in field spec: \u{2018}\u{2019}"
        );
        // A short option's value starts right after the flag: `-o=` is the value
        // `=1.1`, which the reference rejects as a file number.
        assert!(msg(&["-o=1.1", "x.txt", "y.txt"]) == "invalid file number in field spec: ‘=1.1’");
    }

    #[test]
    fn the_order_modes() {
        // Last one wins, as glibc's loop assigns the same variable each time
        // (`src/join.c:530-551`).
        assert!(a(&["--check-order", "x.txt", "y.txt"]).check_order == CheckOrder::Enabled);
        assert!(a(&["--nocheck-order", "x.txt", "y.txt"]).check_order == CheckOrder::Disabled);
        assert!(
            a(&["--check-order", "--nocheck-order", "x.txt", "y.txt"]).check_order
                == CheckOrder::Disabled
        );
        assert!(
            a(&["--nocheck-order", "--check-order", "x.txt", "y.txt"]).check_order
                == CheckOrder::Enabled
        );
        assert!(a(&["--check", "x.txt", "y.txt"]).check_order == CheckOrder::Enabled);
        assert!(a(&["--nocheck", "x.txt", "y.txt"]).check_order == CheckOrder::Disabled);
    }

    #[test]
    fn the_line_delimiter_and_the_header() {
        assert!(a(&["-z", "x.txt", "y.txt"]).eol == 0x00);
        assert!(a(&["--header", "x.txt", "y.txt"]).headers);
        assert!(a(&["--head", "x.txt", "y.txt"]).headers);
        assert!(a(&["-i", "x.txt", "y.txt"]).ignore_case);
        // `-iz` is a cluster of two flags, and `-1x` is `-1` with the value `x`.
        let both = a(&["-iz", "x.txt", "y.txt"]);
        assert!(both.ignore_case && both.eol == 0x00);
    }

    #[test]
    fn help_and_version_are_taken_where_glibc_reaches_them() {
        // `case_GETOPT_HELP_CHAR` prints from inside the option loop and exits
        // (`src/join.c:1127`): it beats the operand check that comes after the loop,
        // but a value error reached earlier in the same loop wins.
        assert!(a(&["--help", "-Q"]).display == Some(Display::Help));
        assert!(a(&["--help", "x.txt"]).display == Some(Display::Help));
        assert!(a(&["--version", "x.txt"]).display == Some(Display::Version));
        assert!(a(&["x.txt", "--help"]).display == Some(Display::Help));
        assert!(msg(&["-1", "x", "--help"]) == "invalid field number: ‘x’");
    }

    #[test]
    fn long_option_forms_follow_glibc() {
        // An abbreviation that names exactly one option works; one that could
        // mean two lists them in the order `command()` declares them (04 §2).
        assert!(a(&["--head", "x.txt", "y.txt"]).headers);
        assert!(a(&["--zer", "x.txt", "y.txt"]).eol == 0x00);
        // The wording of these three is the core's, not glibc's: it lists the
        // candidates in `command()`'s declaration order (04 §2), which is GNU's
        // `long_options` order here.
        // An ambiguous abbreviation, an unknown option and a long option given a
        // value are answered before `parse` runs: the core parses `command()` first
        // and reports those in its own wording (04 §2), so they are pinned in
        // `tests/golden/errors.yaml` (`join-err-ambiguous`, `join-err-unknown-long`,
        // `join-err-long-with-value`) rather than here. The two abbreviations below
        // are the forms clap accepts and `parse` must resolve as glibc would: the
        // first entry of the table that starts with what was typed (`src/join.c:158-168`'s
        // order, which is the order of the declarations above).
    }

    #[test]
    fn options_and_operands_are_read_in_the_order_given() {
        // The optstring starts with `-`, so an option after an operand is still
        // an option (`src/join.c:924-987`), and `-j1`/`-o` may take the next
        // *operand* as their argument: `join -o 1.1 2.1 a b` is a two-field
        // format and two files, while `join -j1 2 a b` joins field 2 of both.
        assert!(a(&["x.txt", "-i", "y.txt"]).ignore_case);
        // `-j1` with the digit attached does not set a field: it marks that
        // FILE1's field number is the operand that follows, and FILE2's stays
        // where it was (`src/join.c:1061-1069`).
        let deferred_field = a(&["-j1", "2", "x.txt", "y.txt"]);
        assert!(deferred_field.key1 == 1 && deferred_field.key2 == 0);
        let other_side = a(&["-j2", "2", "x.txt", "y.txt"]);
        assert!(other_side.key1 == 0 && other_side.key2 == 1);
        // A bare `-j1` takes no operand: it is `-j 1`.
        let bare = a(&["-j1", "x.txt", "y.txt"]);
        assert!(bare.key1 == 0 && bare.operands.len() == 2);
        let glued = a(&["-o", "1.1", "2.1", "x.txt", "y.txt"]);
        assert!(glued.specs.len() == 2 && glued.operands.len() == 2);
        // `add_file_name` displaces `names[op0]` with `op0 = (operand_status[0] ==
        // MUST_BE_OPERAND)` (`src/join.c:952-973`): once FILE1 is a settled operand it is
        // slot 1's argument that a following option re-reads, and the list does not shift
        // (`:974-979`); a `MIGHT_BE_O_ARG` status carries to the next argument (`:985-986`),
        // so a format list may be spread over several arguments. Each line below is what
        // the reference does with it, measured; none of them is an extra operand.
        let spread_list = a(&["-o", "1.1", "1.2", "1.3", "x.txt", "y.txt"]);
        assert!(
            spread_list.specs.len() == 3
                && spread_list.operands.len() == 2
                && spread_list.operands[0].to_string_lossy() == "x.txt",
        );
        let j1_after_a_file = a(&["x.txt", "-j1", "1", "y.txt"]);
        assert!(
            j1_after_a_file.key1 == 0
                && j1_after_a_file.key2 == 0
                && j1_after_a_file.operands.len() == 2,
        );
        let j2_after_a_file = a(&["x.txt", "-j2", "1", "y.txt"]);
        assert!(j2_after_a_file.key2 == 0 && j2_after_a_file.operands.len() == 2);
        let key_then_fields = a(&["x.txt", "-o", "0", "2.2", "y.txt"]);
        let kl = key_then_fields.specs;
        assert!(
            kl.len() == 2
                && kl[0] == Spec::Key
                && kl[1] == Spec::Field(2, 1)
                && key_then_fields.operands.len() == 2,
        );
        // An operand displaced into a format list is parsed as a field spec, and its
        // own name is what the reference's message quotes (`:970-972`).
        assert!(
            msg(&["x.txt", "-o", "1.1", "y.txt", "1.2"])
                == "invalid file number in field spec: ‘y.txt’",
        );
        let list_then_option = a(&["-o", "0", "1.1", "2.2", "x.txt", "y.txt", "-a1"]);
        assert!(
            list_then_option.specs.len() == 3
                && list_then_option.print_unpaired1
                && list_then_option.operands.len() == 2,
        );
        // `--` ends the options: what follows is an operand even if it starts with `-`.
        let ended = a(&["--", "-i", "y.txt"]);
        assert!(ended.operands.len() == 2 && !ended.ignore_case);
    }

    #[test]
    fn the_field_spec_grammar() {
        // `parse_spec` (`src/join.c:862-891`): `0` is the join field, `FILENUM.FIELD`
        // is a field of that file, both are one-based, and the parts are separated by
        // a single `.`; anything else is the reference's message with the value quoted.
        let specs = a(&["-o", "0,1.1,2.2", "x.txt", "y.txt"]).specs;
        assert!(specs.len() == 3);
        assert!(specs[0] == Spec::Key);
        // `Spec.Field(FILENUM, FIELD)` keeps the reference's one-based FILENUM
        // and the zero-based field index (`struct outlist`, `src/join.c:51-58`).
        assert!(specs[1] == Spec::Field(1, 0));
        assert!(specs[2] == Spec::Field(2, 1));
        // A field number out of the range is clamped, as the reference's
        // `join_dec2num` is (`:660-663`).
        let big = a(&["-o", "1.99999999999999999999", "x.txt", "y.txt"]).specs;
        assert!(big.len() == 1);
        match big[0] {
            Spec::Field(1, n) => assert!(n == 9223372036854775806),
            _ => panic!("not a field of FILE1: {:?}", big[0]),
        }
        assert!(msg(&["-o", "1", "x.txt", "y.txt"]) == "invalid field specifier: ‘1’");
        assert!(msg(&["-o", "1.x", "x.txt", "y.txt"]) == "invalid field number: ‘x’");
        assert!(
            msg(&["-o", "3.1", "x.txt", "y.txt"]) == "invalid file number in field spec: ‘3.1’"
        );
        assert!(msg(&["-o", "1..1", "x.txt", "y.txt"]) == "invalid field number: ‘.1’");
    }

    // --- api-0.80: `OPTIONS_IN_ORDER` (04 §2, "Value errors before a later getopt error")

    /// What the core does for an applet that opts in (`registry.rs:217-234`): the getopt
    /// model runs first (`OptTable::check_at`, getopt.rs:276); when it fails at argument
    /// *k*, `parse()` is called on the arguments before *k* with `options_cut = true`,
    /// and an error it returns there is the one the user sees. With no getopt error,
    /// `parse()` sees every argument and `options_cut` is false.
    fn core_parse(argv: &[&str]) -> Result<JoinArgs, UsageError> {
        let cmd = command();
        let raw: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let (args, cut): (Vec<OsString>, bool) = match OptTable::new(&cmd).check_at(&raw) {
            Ok(_) => (raw, false),
            Err((at, _)) => (raw[..at].to_vec(), true),
        };
        let m = cmd
            .try_get_matches_from(
                std::iter::once(OsString::from("join")).chain(args.iter().cloned()),
            )
            .expect("clap takes the arguments before the option getopt failed on");
        let ctx = ParseCtx {
            prog: "join".into(),
            args,
            options_cut: cut,
            ..Default::default()
        };
        parse(&m, &ctx)
    }

    #[test]
    fn a_cut_returns_the_error_gnus_loop_gives() {
        // Every line is answered inside `while ((optc = getopt_long (…)) != -1)`
        // (`src/join.c:1016-1136`): `-a`/`-v` at `:1031-1034`, `-e` at `:1043-1045`,
        // `-1`/`-2` at `:1053-1059` and `-j` at `:1071-1074` (both through
        // `string_to_join_field`, `:848-849`), `-o` at `:1082` through `decode_field_spec`
        // (`:877`), `-t` at `:1097-1098`; each ends the program with
        // `error (EXIT_FAILURE, 0, …)` - exit 1, no `Try` line - so the applet hands that
        // text and that code to the core instead of waiting for the arguments after the
        // cut (04 §2).
        for (argv, want) in [
            (vec!["-a", "3", "-j"], "invalid field number: ‘3’"),
            (vec!["-v", "3", "-Q"], "invalid field number: ‘3’"),
            (
                vec!["-e", "Q", "-e", "R", "--bogus"],
                "conflicting empty-field replacement strings",
            ),
            (vec!["-1", "x", "-Q"], "invalid field number: ‘x’"),
            (vec!["-2", "x", "-Q"], "invalid field number: ‘x’"),
            (vec!["-j", "x", "-Q"], "invalid field number: ‘x’"),
            (vec!["-o", "1", "-Q"], "invalid field specifier: ‘1’"),
            (vec!["-t", "ab", "-Q"], "multi-character tab ‘ab’"),
            (vec!["p", "-j", "x", "-a"], "invalid field number: ‘x’"),
            (vec!["-j", "x", "-a"], "invalid field number: ‘x’"),
            (vec!["-jx", "-a"], "invalid field number: ‘x’"),
            (
                vec!["-1", "2", "-j", "1", "-Q"],
                "incompatible join fields 1, 0",
            ),
            (vec!["-t", ",", "-t", ";", "-Q"], "incompatible tabs"),
        ] {
            let e = core_parse(&argv).unwrap_err();
            assert_eq!(e.message, want, "{argv:?}");
            assert_eq!(e.code, Some(1), "{argv:?}: the loop ends with EXIT_FAILURE");
            assert!(
                !e.hint,
                "{argv:?}: `error (EXIT_FAILURE, 0, …)` prints no Try line"
            );
        }
        // `extra operand` is in the same loop - `case 1:` is `add_file_name`
        // (`:1118-1121`), whose `MUST_BE_OPERAND` arm answers `:956-958` - so it wins
        // over a getopt error reached later, and it keeps the `usage (EXIT_FAILURE)`
        // (`:958`) hint line, so the code is the core's `USAGE_EXIT` (1) and not ours.
        let e = core_parse(&["a.txt", "b.txt", "c.txt", "-Q"]).unwrap_err();
        assert_eq!(e.message, "extra operand 'c.txt'");
        assert!(e.hint, "`usage (EXIT_FAILURE)` prints the Try line");
    }

    #[test]
    fn a_cut_returns_ok_for_what_gnu_checks_after_its_loop() {
        // Two checks the reference reaches only after getopt is done: the operand count
        // (`src/join.c:1144-1151`) and the `-j1`/`-j2` fixup (`:1155-1160`), whose
        // `set_join_field` can answer `incompatible join fields` (`:917-918`). With a
        // cut both are skipped, so the core prints its own message: measured, GNU says
        // `invalid option -- 'Q'` for both.
        let x = core_parse(&["-j", "2", "-Q"]).expect("Ok: the core reports -Q");
        assert!(
            x.operands.is_empty(),
            "the walk stops with the loop: no operand is collected, none is demanded",
        );
        // `-1 2 -j1 -Q`: the fixup would answer `incompatible join fields 1, 0` if it
        // ran, and the reference reaches it only at `:1155-1160`, after getopt.
        core_parse(&["-1", "2", "-j1", "-Q"]).expect("Ok: the fixup is after the loop");
    }

    #[test]
    fn without_a_cut_every_check_stays_where_it_was() {
        // No getopt error, so `options_cut` is false and the whole walk runs: the value
        // errors above are unchanged, and the two post-loop checks still report what they
        // reported before this round (`-j 2` alone is the usage form; `-1 2 -j1 -- x y`
        // reaches the fixup because `--` leaves the deferred argument unclaimed).
        assert_eq!(
            msg(&["-a", "3", "x.txt", "y.txt"]),
            "invalid field number: ‘3’",
        );
        assert_eq!(usage(&["-j", "2"]).message, "missing operand");
        assert!(usage(&["-j", "2"]).hint, "`usage (EXIT_FAILURE)` (`:1150`)");
        assert_eq!(
            usage(&["-1", "2", "-j1", "--", "x.txt", "y.txt"]).message,
            "incompatible join fields 1, 0",
        );
        assert_eq!(
            usage(&["x.txt", "y.txt", "z.txt"]).message,
            "extra operand 'z.txt'"
        );
    }
}
