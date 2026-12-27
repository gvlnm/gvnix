use gvnix_applet_api::prelude::*;

// In-scope (spec card §2): `[TEMPLATE]`, `-d/--directory`, `-u/--dry-run`, `-q/--quiet`,
// `-p DIR/--tmpdir[=DIR]`, `-t`, `--suffix=SUFF`. Nothing in GNU's option table is out of
// scope (card §3: "None"), so `parse()` refuses no option of its own; the core's glibc
// model answers invalid, unrecognized and ambiguous ones (04 §2).
//
// `command()` starts from upstream's `uu_app()` (08 §1.1 approach 3); every change is
// listed in UPSTREAM.md. Two of them are worth seeing here:
//   * the long options are declared in GNU's `long_options` order (src/mktemp.c:46-56),
//     because the core prints glibc's ambiguity list in that order (measured:
//     `mktemp --d` → `option '--d' is ambiguous; possibilities: '--directory' '--dry-run'`);
//   * `-V` is GNU's undocumented version alias (the `V` in its optstring is `"dp:qtuV"`, mktemp.c:169, and its case is :197-199) and there is no `-h` (measured: `mktemp -h` → `invalid option -- 'h'`).
//
// GNU's optstring has no leading `+`, so options may follow the TEMPLATE
// (`mktemp aXXX --suffix=.txt` is legal — measured): no `trailing_var_arg`.

/// The option ids, as in upstream `src/uu/mktemp/src/mktemp.rs`. `HELP` and `VERSION` are
/// ours (upstream takes them from clap).
mod options {
    pub const DIRECTORY: &str = "directory";
    pub const QUIET: &str = "quiet";
    pub const DRY_RUN: &str = "dry-run";
    pub const SUFFIX: &str = "suffix";
    pub const TMPDIR: &str = "tmpdir";
    pub const P: &str = "p";
    pub const T: &str = "t";
    pub const TEMPLATE: &str = "template";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// What `run()` needs: the path to create with its X's still in place, and where the
/// random part goes. Everything is bytes, as in GNU — a TEMPLATE need not be valid UTF-8
/// (measured: `mktemp $'a\377XXX'` creates a file whose name carries that byte).
#[derive(Clone, Debug)]
pub struct MktempArgs {
    /// `-d`: make a directory instead of a file.
    pub make_dir: bool,
    /// `-u`: print a name that does not exist; create nothing.
    pub dry_run: bool,
    /// `-q`: say nothing when creating fails (`suppress_file_err`, mktemp.c:180-182, used at :308 and :319).
    pub quiet: bool,
    /// The full path template: the resolved directory, the separator, and the TEMPLATE with
    /// its `--suffix` appended — GNU's `dest_name` before `gen_tempname` (mktemp.c:293, :301).
    pub path: Vec<u8>,
    /// Where the `x_len` random characters go: GNU's `XXXXXX = &tmpl[len - x_len -
    /// suffix_len]` (lib/tempname.c:228-237).
    pub x_start: usize,
    /// The number of X's to replace, at least 3 (mktemp.c:256-257).
    pub x_len: usize,
    /// The directory the name is created in — the `Path` resource of card §5. The
    /// `-p`/`--tmpdir`/`TMPDIR` value as typed when one of them was used, and the
    /// TEMPLATE's own parent otherwise.
    pub directory: Vec<u8>,
}

pub fn command() -> clap::Command {
    use options::*;
    clap::Command::new("mktemp")
        // the version clap prints for `-V`/`--version`; the core sets the same one on its
        // copy of the command, and clap's `ArgAction::Version` debug-asserts it exists.
        .version(<crate::Mktemp as AppletImpl>::META.version)
        .about(concat!(
            "Create a temporary file or directory, safely, and print its name.\n",
            "TEMPLATE must contain at least 3 consecutive 'X's in last component.\n",
            "If TEMPLATE is not specified, use tmp.XXXXXXXXXX, and --tmpdir is implied.\n",
            "Files are created u+rw, and directories u+rwx, minus umask restrictions."
        ))
        .override_usage("mktemp [OPTION]... [TEMPLATE]")
        // GNU has no `-h` (its optstring is `"dp:qtuV"`), so clap's automatic help flag
        // must be turned off; `-V` is its undocumented version alias.
        .disable_help_flag(true)
        .disable_version_flag(true)
        // a repeated option means its last occurrence (upstream's `overrides_with`)
        .args_override_self(true)
        .infer_long_args(true)
        // GNU's long_options order (mktemp.c:46-56): directory, quiet, dry-run, suffix,
        // tmpdir, help, version.
        .arg(
            Arg::new(DIRECTORY)
                .short('d')
                .long(DIRECTORY)
                .action(ArgAction::SetTrue)
                .help("create a directory, not a file"),
        )
        .arg(
            Arg::new(QUIET)
                .short('q')
                .long(QUIET)
                .action(ArgAction::SetTrue)
                .help("suppress diagnostics about file/dir-creation failure"),
        )
        // `--dry-run` is a core option (04 §8); `Mktemp::CLAIMED_OPTIONS` keeps it ours,
        // and the gvnix meaning still works after the `--gvnix` marker.
        .arg(
            Arg::new(DRY_RUN)
                .short('u')
                .long(DRY_RUN)
                .action(ArgAction::SetTrue)
                .help("do not create anything; merely print a name (unsafe)"),
        )
        .arg(
            Arg::new(SUFFIX)
                .long(SUFFIX)
                .value_name("SUFF")
                .num_args(1)
                // glibc takes the next word as the value of an option that requires one,
                // however it starts (`--suffix -x aXXX` appends `-x`): measured
                // `mktemp -p -d fXXX` creates `-d/fXXX`. 04 §2: `allow_hyphen_values` on
                // the option; upstream's table does not have it, and answers
                // "a value is required for '-p <DIR>'" for that row instead.
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("append SUFF to TEMPLATE; SUFF must not contain a slash"),
        )
        // `-p DIR` (a required value) and `--tmpdir[=DIR]` (an optional one, `=` only) are
        // one glibc option (`{"tmpdir", optional_argument, nullptr, 'p'}`, mktemp.c:52);
        // clap cannot spell both in one argument, so they are two ids that override each
        // other: the last one on the command line wins, exactly like `dest_dir_arg`.
        .arg(
            Arg::new(P)
                .short('p')
                .value_name("DIR")
                .num_args(1)
                .allow_hyphen_values(true) // glibc: the value may start with `-`, see above
                .value_parser(value_parser!(OsString))
                .help("interpret TEMPLATE relative to DIR (see --tmpdir)"),
        )
        .arg(
            Arg::new(TMPDIR)
                .long(TMPDIR)
                .value_name("DIR")
                .num_args(0..=1)
                .require_equals(true)
                .overrides_with(P)
                .value_parser(value_parser!(OsString))
                .help(
                    "interpret TEMPLATE relative to DIR; if DIR is not specified, use \
                     $TMPDIR if set, else /tmp",
                ),
        )
        .arg(Arg::new(T).short('t').action(ArgAction::SetTrue).help(
            "interpret TEMPLATE as a single file name component, relative to a \
                     directory: $TMPDIR, if set; else the directory specified via -p; else \
                     /tmp [deprecated]",
        ))
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::Help)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .short('V')
                .long(VERSION)
                .action(ArgAction::Version)
                .help("output version information and exit"),
        )
        // upstream has `num_args(..=1)` here; we take them all and answer GNU's
        // `too many templates` (mktemp.c:205-210) in `parse()`, with GNU's exit code.
        .arg(
            Arg::new(TEMPLATE)
                .num_args(0..)
                .value_parser(value_parser!(OsString)),
        )
}

/// GNU's `error (EXIT_FAILURE, 0, …)` while the options are read: `<prog>: <msg>`, exit 1,
/// and no "Try 'mktemp --help'" line (measured:
/// `cargo xtask gnu-run mktemp -- --suffix= x aXXXb`).
fn die(msg: impl Into<String>) -> UsageError {
    UsageError::fatal(msg, 1)
}

/// `error (0, 0, "too many templates"); usage (EXIT_FAILURE);` (mktemp.c:205-210): the
/// message, the Try line, and exit **1** — mktemp's `usage()` exits `EXIT_FAILURE`, not 2.
fn too_many_templates() -> UsageError {
    UsageError::new("too many templates").with_code(1)
}

/// GNU's `quote (s)` (lib/quote.c): ‘…’ in a UTF-8 locale, used by every mktemp
/// diagnostic. The bytes go through the platform's path encoding so that a TEMPLATE that is
/// not valid UTF-8 is quoted as written, not replaced.
fn quote_bytes(b: &[u8]) -> String {
    quote_name(
        crate::platform::path_from_bytes(b).as_os_str(),
        QuoteStyle::Locale,
    )
}

pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<MktempArgs, UsageError> {
    use options::*;
    // mktemp.c:205-210: two or more operands is `too many templates`.
    let operands: Vec<OsString> = m
        .get_many::<OsString>(TEMPLATE)
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    if operands.len() >= 2 {
        return Err(too_many_templates());
    }
    // glibc stops option processing at the first operand when POSIXLY_CORRECT is in the
    // environment, so everything after it is an operand too. Upstream models that by
    // requiring the TEMPLATE to be the last argument (`uumain`), which is what this does:
    // `c.args` is what the user typed (04 §8, api-0.3). Measured:
    // `POSIXLY_CORRECT=1 mktemp aXXXX --suffix=b` → `too many templates`, exit 1, while
    // `POSIXLY_CORRECT=1 mktemp --suffix=b aXXXX` succeeds.
    if c.env.contains_key(OsStr::new("POSIXLY_CORRECT"))
        && operands.len() == 1
        && c.args.last() != operands.first()
    {
        return Err(too_many_templates());
    }

    // `upstream::options_from` (upstream's `Options`, adapted): which directory to create
    // in, and what the TEMPLATE is. `tmpdir: Some(_)` is GNU's `use_dest_dir`.
    let opts = crate::upstream::options_from(m, c);
    let crate::upstream::Options {
        directory: make_dir,
        dry_run,
        quiet,
        tmpdir,
        suffix,
        treat_as_template,
        template,
    } = opts;

    // mktemp.c:222-237: `--suffix` is appended to the TEMPLATE, which must then end in X.
    // `suf_at` is where the suffix starts in `path`.
    let mut path = template;
    let suf_at = match &suffix {
        Some(s) => {
            if path.last() != Some(&b'X') {
                return Err(die(format!(
                    "with --suffix, template {} must end in X",
                    quote_bytes(&path)
                )));
            }
            let at = path.len();
            path.extend_from_slice(s);
            at
        }
        // mktemp.c:238-246: without `--suffix` the suffix is whatever follows the last X.
        None => path
            .iter()
            .rposition(|&b| b == b'X')
            .map_or(path.len(), |i| i + 1),
    };

    // mktemp.c:250-255: `if (suffix_len && last_component (suffix) != suffix)`.
    let suffix_len = path.len() - suf_at;
    if suffix_len > 0 && last_component(&path[suf_at..]) != 0 {
        return Err(die(format!(
            "invalid suffix {}, contains directory separator",
            quote_bytes(&path[suf_at..])
        )));
    }
    // mktemp.c:104-111 and :240-241: the X's must be contiguous with the start of the
    // suffix; anything earlier is literal text.
    let x_len = count_consecutive_x_s(&path[..suf_at]);
    if x_len < 3 {
        return Err(die(format!(
            "too few X's in template {}",
            quote_bytes(&path)
        )));
    }

    // mktemp.c:260-297: the directory, and the two TEMPLATE rejections that belong to it.
    // Both are answered about the TEMPLATE, before the concatenation.
    let directory = match tmpdir {
        None => Vec::new(),
        Some(dir) => {
            if treat_as_template {
                if last_component(&path) != 0 {
                    return Err(die(format!(
                        "invalid template, {}, contains directory separator",
                        quote_bytes(&path)
                    )));
                }
            } else if is_absolute(&path) {
                return Err(die(format!(
                    "invalid template, {}; with --tmpdir, it may not be absolute",
                    quote_bytes(&path)
                )));
            }
            path = file_name_concat(&dir, &path);
            dir
        }
    };
    // card §5: the action's Path is the directory the name is created in. With no
    // `-p`/`-t`/default TEMPLATE the TEMPLATE itself says where it goes (`mktemp a/bXXX`
    // creates in `a`), so the directory is its parent.
    let directory = if directory.is_empty() {
        parent_of(&path)
    } else {
        directory
    };

    // lib/tempname.c:228-237: the run of X's is found from the end of the path.
    let x_start = path.len() - x_len - suffix_len;
    Ok(MktempArgs {
        make_dir,
        dry_run,
        quiet,
        path,
        x_start,
        x_len,
        directory,
    })
}

// ---------------------------------------------------------------------------------------
// gnulib's filename helpers, on bytes (coreutils-9.4/lib), and mktemp's X count
// ---------------------------------------------------------------------------------------

/// `ISSLASH` (coreutils-9.4/lib/filename.h): `/`, and `\` where the platform accepts it.
/// `std::path::is_separator` is that test without a `cfg` (04 §6).
fn is_slash(b: u8) -> bool {
    b == b'/' || std::path::is_separator(char::from(b))
}

/// `FILE_SYSTEM_PREFIX_LEN` (coreutils-9.4/lib/filename.h): a leading `//` is a distinct
/// root on POSIX (`///` is not).
fn fs_prefix_len(s: &[u8]) -> usize {
    if s.len() >= 2 && is_slash(s[0]) && is_slash(s[1]) && !(s.len() >= 3 && is_slash(s[2])) {
        2
    } else {
        0
    }
}

/// `last_component` (coreutils-9.4/lib/basename-lgpl.c:29-50): the index of the start of
/// the last component of `s`; `0` when `s` is a single component.
fn last_component(s: &[u8]) -> usize {
    let mut base = fs_prefix_len(s);
    while s.get(base).is_some_and(|&b| is_slash(b)) {
        base += 1;
    }
    // the C `for (p = base; *p; p++)` (basename-lgpl.c:38-47), on bytes
    let mut last_was_slash = false;
    let mut p = base;
    while p < s.len() {
        if is_slash(s[p]) {
            last_was_slash = true;
        } else if last_was_slash {
            base = p;
            last_was_slash = false;
        }
        p += 1;
    }
    base
}

/// `base_len` (coreutils-9.4/lib/basename-lgpl.c:52-69): the length of the last component,
/// its trailing separators removed.
fn base_len(s: &[u8]) -> usize {
    let prefix = fs_prefix_len(s);
    let mut len = s.len();
    while len > prefix + 1 && is_slash(s[len - 1]) {
        len -= 1;
    }
    // `DOUBLE_SLASH_IS_DISTINCT_ROOT`: `//` is a root, of length 2.
    if prefix == 2 && len == 2 {
        return 2;
    }
    len
}

/// `mfile_name_concat` (coreutils-9.4/lib/filenamecat-lgpl.c:47-90): `dir` up to the end
/// of its last component, a separator when one is needed, then `base`.
fn file_name_concat(dir: &[u8], base: &[u8]) -> Vec<u8> {
    let at = last_component(dir);
    let dirbaselen = base_len(&dir[at..]);
    let dirlen = at + dirbaselen;
    let base_slash = base.first().is_some_and(|&b| is_slash(b));
    // the C tests `dirbaselen`, not `dirlen`: `/` is a file system root even though it has
    // one character of its own (`filenamecat-lgpl.c:55-69`).
    let sep = if dirbaselen > 0 {
        // DIR is not a file system root, so separate with `/` if needed.
        if !is_slash(dir[dirlen - 1]) && !base_slash {
            gvnix_applet_api::joint(&dir[..dirlen]).bytes().next()
        } else {
            None
        }
    } else if base_slash {
        // DIR is a root and BASE starts with a slash: `/./f`, not `//f`.
        Some(b'.')
    } else {
        None
    };
    let mut out = Vec::with_capacity(dirlen + sep.is_some() as usize + base.len());
    out.extend_from_slice(&dir[..dirlen]);
    if let Some(s) = sep {
        out.push(s);
    }
    out.extend_from_slice(base);
    out
}

/// `IS_ABSOLUTE_FILE_NAME` (coreutils-9.4/lib/filename.h): a leading separator.
fn is_absolute(s: &[u8]) -> bool {
    s.first().is_some_and(|&b| is_slash(b))
}

/// The directory part of a path, in the form `file_name_concat` would have produced it
/// (card §5 asks for the target directory, and a bare TEMPLATE names one itself):
/// `a/bXXX` → `a`, `./bXXX` → `.`, `/bXXX` → `/`, `//bXXX` → `//`, `bXXX` → `.`.
fn parent_of(p: &[u8]) -> Vec<u8> {
    let at = last_component(p);
    if at == 0 {
        return b".".to_vec();
    }
    let mut n = at;
    while n > 0 && is_slash(p[n - 1]) {
        n -= 1;
    }
    // a path of only separators keeps them, as `file_name_concat` does for a root
    p[..if n == 0 { at } else { n }].to_vec()
}

/// `count_consecutive_X_s` (coreutils-9.4/src/mktemp.c:104-111): the X's at the end of
/// `s`, which is the TEMPLATE up to where its suffix begins.
fn count_consecutive_x_s(s: &[u8]) -> usize {
    s.iter().rev().take_while(|&&b| b == b'X').count()
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "mktemp".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("mktemp").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> MktempArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    fn p_env(args: &[&str], env: &[(&str, &str)]) -> MktempArgs {
        let m = matches_for(args);
        let mut c = ctx_for(args);
        c.env = env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        parse(&m, &c).expect("parse")
    }

    fn err(args: &[&str]) -> UsageError {
        parse(&matches_for(args), &ctx_for(args)).expect_err("usage error")
    }

    /// G3 item 1: every in-scope option, alone and in combinations, long forms with `=`
    /// and with a separate value, abbreviations, and the `--` end of options.
    #[test]
    fn the_in_scope_flags() {
        // the default TEMPLATE implies the tmpdir (measured: `mktemp` → /tmp/tmp.xxxxxxxx)
        let a = p(&[]);
        assert_eq!(a.path, b"/tmp/tmp.XXXXXXXXXX");
        assert_eq!(a.directory, b"/tmp");
        assert_eq!(a.x_start, "/tmp/tmp.".len());
        assert_eq!(a.x_len, 10);
        assert!(!a.make_dir && !a.dry_run && !a.quiet);
        let a = p(&["-d", "fXXX"]);
        assert!(a.make_dir);
        assert_eq!(a.path, b"fXXX");
        let a = p(&["--directory", "fXXX"]);
        assert!(a.make_dir);
        assert!(p(&["--dir", "fXXX"]).make_dir, "long option abbreviation");
        let a = p(&["-u", "fXXX"]);
        assert!(a.dry_run);
        assert!(p(&["--dry-run", "fXXX"]).dry_run);
        let a = p(&["-q", "fXXX"]);
        assert!(a.quiet);
        let a = p(&["--quiet", "--suffix=.txt", "fXXX"]);
        assert!(a.quiet);
        assert_eq!(a.path, b"fXXX.txt");
        assert_eq!(a.x_start, 1);
        assert_eq!(a.x_len, 3);
        let a = p(&["--suffix", ".txt", "fXXX"]);
        assert_eq!(a.path, b"fXXX.txt");
        assert_eq!(p(&["--su", ".txt", "fXXX"]).path, b"fXXX.txt");
        // clusters: `-dq`, and `-p` taking the rest of the cluster as its value
        let a = p(&["-dq", "fXXX"]);
        assert!(a.make_dir && a.quiet);
        let a = p(&["-pq", "fXXX"]);
        assert_eq!(
            a.directory, b"q",
            "glibc: the value of -p is the rest of the cluster"
        );
        // `-p` and `--tmpdir` are one glibc option: the last one wins (measured both ways)
        assert_eq!(p(&["--tmpdir=a", "-p", "b", "fXXX"]).directory, b"b");
        assert_eq!(p(&["-p", "a", "--tmpdir=b", "fXXX"]).directory, b"b");
        assert_eq!(
            p(&["-p", "a", "--tmpdir", "fXXX"]).directory,
            b"/tmp",
            "a bare --tmpdir resets the value, as `dest_dir_arg = \"\"` does"
        );
        // `-t` implies a directory and keeps the TEMPLATE as one component
        let a = p(&["-t", "f.XXXX"]);
        assert_eq!(a.path, b"/tmp/f.XXXX");
        assert_eq!(a.directory, b"/tmp");
        // `--` ends the options
        let a = p(&["--", "-fXXX"]);
        assert_eq!(a.path, b"-fXXX");
        assert_eq!(a.directory, b".");
    }

    /// The TMPDIR rules of mktemp.c:260-297, including `-t`'s different precedence.
    #[test]
    fn tmpdir_precedence_is_gnus() {
        // without `-t`: `-p` beats `$TMPDIR` (measured: `-p sub --tmpdir=a` → `a`)
        assert_eq!(
            p_env(&["-p", "x", "fXXX"], &[("TMPDIR", "/t")]).directory,
            b"x"
        );
        // with `-t`: `$TMPDIR` beats `-p` (measured; upstream's
        // test_t_ensure_tmpdir_has_higher_priority_than_p)
        assert_eq!(
            p_env(&["-t", "-p", "x", "fXXX"], &[("TMPDIR", "/t")]).directory,
            b"/t"
        );
        // an empty `$TMPDIR` is no `$TMPDIR` (measured: `TMPDIR= mktemp -t f.XXXX` → /tmp)
        assert_eq!(
            p_env(&["-t", "f.XXXX"], &[("TMPDIR", "")]).directory,
            b"/tmp"
        );
        // an empty `-p` is no `-p` (measured: `mktemp -p ''` → /tmp, or $TMPDIR)
        assert_eq!(
            p_env(&["-p", "", "fXXX"], &[("TMPDIR", "/t")]).directory,
            b"/t"
        );
        assert_eq!(p_env(&["--tmpdir=", "fXXX"], &[]).directory, b"/tmp");
        // the default TEMPLATE implies $TMPDIR, else /tmp
        assert_eq!(p_env(&[], &[("TMPDIR", "/t")]).path, b"/t/tmp.XXXXXXXXXX");
        assert_eq!(
            p_env(&["--tmpdir"], &[("TMPDIR", "/t")]).path,
            b"/t/tmp.XXXXXXXXXX"
        );
        // a plain TEMPLATE names no directory: the file goes where the TEMPLATE says
        assert_eq!(p_env(&["fXXX"], &[("TMPDIR", "/t")]).path, b"fXXX");
        assert_eq!(p(&["d/fXXX"]).directory, b"d");
    }

    /// TEMPLATE rules: the X run, `--suffix`, and the two directory rejections. The exit
    /// code and the absent Try line are GNU's `error (EXIT_FAILURE, 0, …)`.
    #[test]
    fn template_rules_are_gnus() {
        // at least 3 consecutive X's, contiguous with the start of the suffix
        assert_eq!(p(&["XXX_XXX"]).x_start, 4);
        assert_eq!(p(&["XXX_XXX"]).x_len, 3);
        assert_eq!(p(&["aaXXXbb"]).x_start, 2);
        assert_eq!(p(&["XXXXXXX"]).x_len, 7);
        for t in ["", "X", "XX", "aXbXcX", "XXXaXX", "aXXbXX", "/"] {
            let e = err(&[t]);
            assert_eq!(
                e.message,
                format!("too few X's in template {}", quote_bytes(t.as_bytes())),
                "{t:?}"
            );
            assert_eq!(e.code, Some(1), "{t:?}");
            assert!(!e.hint, "{t:?}");
        }
        // `--suffix` is appended first, so the message carries the concatenation
        // (measured: `mktemp --suffix=X aXX` → `too few X's in template ‘aXXX’`).
        assert_eq!(
            err(&["--suffix=x", "aXX"]).message,
            "too few X's in template ‘aXXx’"
        );
        for t in ["", "aXXXb", "aXX", "tmp"] {
            let e = err(&["--suffix=x", t]);
            if t == "aXX" || t == "tmp" {
                continue; // those are the "too few X's" rows above
            }
            assert_eq!(
                e.message,
                format!(
                    "with --suffix, template {} must end in X",
                    quote_bytes(t.as_bytes())
                ),
                "{t:?}"
            );
            assert_eq!(e.code, Some(1), "{t:?}");
            assert!(!e.hint, "{t:?}");
        }
        // The X's are counted up to the start of the suffix, and the run is located from
        // the end of the path, so with `--suffix` the name is `a` + 3 random + `XX` — the
        // X's of the suffix are not replaced (measured: `mktemp --suffix=XX aXXX` →
        // `aTMeXX`).
        let a = p(&["--suffix=XX", "aXXX"]);
        assert_eq!(a.path, b"aXXXXX");
        assert_eq!(a.x_start, 1);
        assert_eq!(a.x_len, 3);
        // a suffix may not contain a separator, but a trailing one is not one:
        // `last_component("b/") == "b/"` (measured: `mktemp 'aXXXb/'` is an ENOTDIR row,
        // not a usage error)
        for (t, suf) in [
            ("aXXX/b", "/b"),
            ("XXX/..", "/.."),
            ("XXX/", "/"),
            ("XXXa/b", "a/b"),
        ] {
            let e = err(&[t]);
            assert_eq!(
                e.message,
                format!(
                    "invalid suffix {}, contains directory separator",
                    quote_bytes(suf.as_bytes())
                ),
                "{t:?}"
            );
            assert_eq!(e.code, Some(1), "{t:?}");
        }
        assert_eq!(
            err(&["-t", "a/bXXX"]).message,
            "invalid template, ‘a/bXXX’, contains directory separator"
        );
        assert_eq!(
            err(&["-t", "/XXX"]).message,
            "invalid template, ‘/XXX’, contains directory separator"
        );
        assert_eq!(
            err(&["--tmpdir=a", "/XXX"]).message,
            "invalid template, ‘/XXX’; with --tmpdir, it may not be absolute"
        );
        assert_eq!(
            err(&["-p", ".", "/XXX"]).message,
            "invalid template, ‘/XXX’; with --tmpdir, it may not be absolute"
        );
        // the suffix and X checks come before the directory ones (mktemp.c:250-258)
        assert_eq!(
            err(&["-p", ".", "aXX/b"]).message,
            "invalid suffix ‘/b’, contains directory separator"
        );
    }

    /// mktemp.c:205-210: two operands, exit 1 **with** the Try line.
    #[test]
    fn two_templates_is_gnus_too_many() {
        for args in [
            vec!["aXXX", "bXXX"],
            vec!["-q", "a", "b"],
            vec!["--tmpdir", "aXXX", "b"],
            vec!["-", "-"],
        ] {
            let e = err(&args);
            assert_eq!(e.message, "too many templates", "{args:?}");
            assert_eq!(e.code, Some(1), "{args:?}");
            assert!(e.hint, "{args:?}");
        }
    }

    /// glibc stops at the first operand with POSIXLY_CORRECT (upstream's
    /// `test_mktemp_with_posixly_correct`; measured in the reference).
    #[test]
    fn posixly_correct_puts_the_template_last() {
        let c = |args: &[&str]| {
            let m = matches_for(args);
            let mut pc = ctx_for(args);
            pc.env.insert("POSIXLY_CORRECT".into(), "1".into());
            parse(&m, &pc)
        };
        assert_eq!(
            c(&["aXXXX", "--suffix=b"]).expect_err("x").message,
            "too many templates"
        );
        assert!(c(&["--suffix=b", "aXXXX"]).is_ok());
        assert!(c(&["aXXXX"]).is_ok());
        assert!(c(&["aXXXX", "-d"]).is_err());
    }

    /// `file_name_concat` and its helpers, pinned by rows measured in the reference
    /// (`mktemp -p DIR fXXX` for each DIR; see NOTES.md for the command).
    #[test]
    fn concatenation_is_gnulibs() {
        for (dir, base, want) in [
            (".", "fXXX", "./fXXX"),
            ("./", "fXXX", "./fXXX"),
            (".//", "fXXX", "./fXXX"),
            ("././/", "fXXX", "././fXXX"),
            ("sub/", "fXXX", "sub/fXXX"),
            ("sub//", "fXXX", "sub/fXXX"),
            ("/", "fXXX", "/fXXX"),
            ("//", "fXXX", "//fXXX"),
            ("///", "fXXX", "///fXXX"),
            ("a/b//", "fXXX", "a/b/fXXX"),
            ("a/./b//", "fXXX", "a/./b/fXXX"),
            ("", "fXXX", "fXXX"),
            ("/", "/f", "/./f"),
            ("//", "/f", "//./f"),
            ("//x/y", "f", "//x/y/f"),
        ] {
            assert_eq!(
                file_name_concat(dir.as_bytes(), base.as_bytes()),
                want.as_bytes(),
                "-p {dir:?} {base:?}"
            );
        }
        // `last_component`: `b/` is one component (which is why `mktemp 'aXXXb/'` reaches
        // the file system instead of being an "invalid suffix"), `/b` and `//b` are not.
        for (s, want) in [
            ("b", 0usize),
            ("b/", 0),
            ("/b", 1),
            ("//b", 2),
            ("///b", 3),
            ("a/b", 2),
            ("./", 0),
            (".//", 0),
            ("././/", 2),
            ("/", 1),
            ("", 0),
            ("//", 2),
        ] {
            assert_eq!(last_component(s.as_bytes()), want, "{s:?}");
        }
        for (s, want) in [("b", 1usize), ("b/", 1), ("//", 2), ("/", 1), ("", 0)] {
            assert_eq!(base_len(s.as_bytes()), want, "{s:?}");
        }
        for (p, want) in [
            ("fXXX", "."),
            ("a/fXXX", "a"),
            ("./fXXX", "."),
            ("/fXXX", "/"),
            ("//fXXX", "//"),
            ("a//fXXX", "a"),
            ("a/b/fXXX", "a/b"),
        ] {
            assert_eq!(parent_of(p.as_bytes()), want.as_bytes(), "{p:?}");
        }
    }

    /// The X run is found the way GNU's `count_consecutive_X_s` does, not the way
    /// upstream's `find_last_contiguous_block_of_xs` does: it must be contiguous with the
    /// suffix, so an earlier block is literal text (measured: `mktemp 'XXX_XX'` fails,
    /// and `--suffix=XX aXXX` keeps one X).
    #[test]
    fn x_runs_must_be_contiguous_with_the_suffix() {
        assert_eq!(count_consecutive_x_s(b"XXX"), 3);
        assert_eq!(count_consecutive_x_s(b"XXX_XXX"), 3);
        assert_eq!(count_consecutive_x_s(b"aaXXXbb"), 0);
        assert_eq!(count_consecutive_x_s(b"aXXX"), 3);
        assert!(err(&["XXX_XX"]).message.starts_with("too few X's"));
    }

    /// glibc takes the next word as the value of an option that requires one, however it
    /// starts (measured: `mktemp -p -d fXXX` makes `-d/fXXX`).
    #[test]
    fn an_option_value_may_start_with_a_dash() {
        assert_eq!(p(&["-p", "-d", "fXXX"]).directory, b"-d");
        assert_eq!(p(&["-p", "-d", "fXXX"]).path, b"-d/fXXX");
        assert_eq!(p(&["--suffix", "-x", "aXXX"]).path, b"aXXX-x");
        assert_eq!(p(&["-p", "-q", "-t", "f.XXXX"]).directory, b"-q");
    }

    /// The options `--help` lists (G11): every in-scope one.
    #[test]
    fn help_lists_every_option() {
        let h = command().render_help().to_string();
        for want in [
            "-d, --directory",
            "-u, --dry-run",
            "-q, --quiet",
            "--suffix <SUFF>",
            "-p <DIR>",
            "--tmpdir",
            "-t",
            "--help",
            "-V, --version",
        ] {
            assert!(h.contains(want), "help must show {want:?}:\n{h}");
        }
    }
}
